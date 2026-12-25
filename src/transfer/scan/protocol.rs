//! PD3 v1. The QR contains a one-time invitation, never printer data.
use super::{Error, Result, Scope};
use base64::{Engine, engine::general_purpose::STANDARD};
use ring::rand::{SecureRandom, SystemRandom};
use rustls::{ServerConfig, pki_types::PrivatePkcs8KeyDer};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    net::Ipv4Addr,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, Zeroizing};

pub const HOST: &str = "bwpair.local";
pub const LABEL: &[u8] = b"EXPORTER-BWPair-Display-v1";
pub const TTL: u64 = 120;
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub fn hex(b: &[u8]) -> String {
    const DIGITS: &[u8] = b"0123456789abcdef";
    let mut out = String::with_capacity(b.len() * 2);
    for &v in b {
        out.push(DIGITS[(v >> 4) as usize] as char);
        out.push(DIGITS[(v & 15) as usize] as char)
    }
    out
}
#[allow(deprecated)]
pub fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Invite {
    pub v: u8,
    pub mode: String,
    pub host: Ipv4Addr,
    pub port: u16,
    pub sid: String,
    pub token: String,
    pub pin: String,
    pub issued: u64,
}
impl Drop for Invite {
    fn drop(&mut self) {
        self.token.zeroize()
    }
}
impl Invite {
    pub fn encode(&self) -> Result<Zeroizing<String>> {
        let mut plain = Zeroizing::new(Vec::with_capacity(512));
        serde_json::to_writer(&mut *plain, self).map_err(|_| Error::Invalid)?;
        let mut text = Zeroizing::new(String::with_capacity(768));
        text.push_str("PD3:");
        STANDARD.encode_string(&plain[..], &mut text);
        Ok(text)
    }
    #[cfg(any(test, feature = "scan"))]
    pub fn valid(&self, scope: Scope) -> bool {
        let lower = |s: &str, n: usize| {
            s.len() == n
                && s.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        };
        self.v == 1
            && self.mode == "mock"
            && self.port >= 1024
            && scope.permits(self.host)
            && lower(&self.sid, 32)
            && lower(&self.pin, 64)
            && lower(&self.token, 64)
            && self.issued <= now().saturating_add(5)
            && now() < self.issued.saturating_add(TTL)
    }
    pub fn accepts(&self, token: &str) -> bool {
        token.len() == 64 && bool::from(self.token.as_bytes().ct_eq(token.as_bytes()))
    }
    pub fn sid_bytes(&self) -> Result<[u8; 16]> {
        if self.sid.len() != 32 || !self.sid.is_ascii() {
            return Err(Error::Invalid);
        }
        let mut out = [0; 16];
        for (n, b) in out.iter_mut().enumerate() {
            *b = u8::from_str_radix(&self.sid[n * 2..n * 2 + 2], 16).map_err(|_| Error::Invalid)?;
        }
        Ok(out)
    }
}
pub struct Session {
    pub offer: Invite,
    pub config: Arc<ServerConfig>,
    #[cfg(any(test, feature = "scan"))]
    pub der: rustls::pki_types::CertificateDer<'static>,
}
impl Session {
    #[cfg(any(test, feature = "scan"))]
    pub fn new(scope: Scope, port: u16) -> Result<Self> {
        Self::issue(scope, port, "mock")
    }
    #[cfg(not(feature = "scan"))]
    pub fn live(scope: Scope, port: u16) -> Result<Self> {
        Self::issue(scope, port, "live")
    }
    #[cfg(not(feature = "scan"))]
    pub fn receive(scope: Scope, port: u16) -> Result<Self> {
        Self::issue(scope, port, "receive")
    }
    fn issue(scope: Scope, port: u16, mode: &str) -> Result<Self> {
        if !scope.ip.is_private() || port < 1024 {
            return Err(Error::Network);
        }
        let rng = SystemRandom::new();
        let mut sid = [0; 16];
        let mut token = Zeroizing::new([0; 32]);
        rng.fill(&mut sid).map_err(|_| Error::Tls)?;
        rng.fill(&mut token[..]).map_err(|_| Error::Tls)?;
        let key =
            rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).map_err(|_| Error::Tls)?;
        let mut params =
            rcgen::CertificateParams::new(vec![HOST.to_owned()]).map_err(|_| Error::Tls)?;
        params.key_usages = vec![rcgen::KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ServerAuth];
        params.is_ca = rcgen::IsCa::ExplicitNoCa;
        let time = time::OffsetDateTime::now_utc();
        params.not_before = time - time::Duration::seconds(60);
        params.not_after = time + time::Duration::seconds(180);
        let der = params
            .self_signed(&key)
            .map_err(|_| Error::Tls)?
            .der()
            .clone();
        let pin = hex(&Sha256::digest(der.as_ref()));
        let secret = PrivatePkcs8KeyDer::from(key.serialize_der());
        let mut cfg = ServerConfig::builder_with_provider(provider())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|_| Error::Tls)?
            .with_no_client_auth()
            .with_single_cert(vec![der.clone()], secret.into())
            .map_err(|_| Error::Tls)?;
        cfg.send_tls13_tickets = 0;
        cfg.max_early_data_size = 0;
        cfg.session_storage = Arc::new(rustls::server::NoServerSessionStorage {});
        Ok(Self {
            offer: Invite {
                v: 1,
                mode: mode.into(),
                host: scope.ip,
                port,
                sid: hex(&sid),
                token: hex(&token[..]),
                pin,
                issued: now(),
            },
            config: Arc::new(cfg),
            #[cfg(any(test, feature = "scan"))]
            der,
        })
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame<T> {
    // Stable alphabetical order for the shared Mac byte fixtures.
    body: T,
    seq: u8,
    sid: String,
    #[serde(rename = "type")]
    kind: String,
    v: u8,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub token: String,
}
impl Drop for Request {
    fn drop(&mut self) {
        self.token.zeroize()
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pending {
    pub count: usize,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reason {
    pub reason: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub devices: Vec<Record>,
}
#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub code: String,
    pub ip: Ipv4Addr,
    pub model: String,
    pub name: String,
    pub sn: String,
}
impl Drop for Record {
    fn drop(&mut self) {
        self.code.zeroize()
    }
}
#[cfg(any(test, feature = "scan"))]
pub fn fixture(i: u8) -> Record {
    Record {
        name: format!("{i:02} 号机"),
        model: "H2D Pro".into(),
        sn: format!("SIMULATED{i:04}"),
        ip: [10, 0, 0, i].into(),
        code: "TESTONLY".into(),
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub added: usize,
    pub skipped: usize,
    pub status: String,
}
pub fn send(
    w: &mut impl Write,
    sid: &str,
    seq: u8,
    kind: &str,
    body: &impl Serialize,
) -> Result<()> {
    let mut buf = Zeroizing::new(Vec::with_capacity(8192));
    serde_json::to_writer(
        &mut *buf,
        &Frame {
            v: 1,
            sid: sid.to_owned(),
            seq,
            kind: kind.into(),
            body,
        },
    )
    .map_err(|_| Error::Invalid)?;
    if buf.len() > 65536 {
        return Err(Error::Invalid);
    }
    w.write_all(&(buf.len() as u32).to_be_bytes())?;
    w.write_all(&buf)?;
    w.flush()?;
    Ok(())
}
pub fn read<T: DeserializeOwned>(r: &mut impl Read, sid: &str, seq: u8, kind: &str) -> Result<T> {
    let mut head = [0; 4];
    r.read_exact(&mut head)?;
    let n = u32::from_be_bytes(head) as usize;
    if !(1..=65536).contains(&n) {
        return Err(Error::Invalid);
    }
    let mut buf = Zeroizing::new(vec![0; n]);
    r.read_exact(&mut buf)?;
    if let Ok(msg) = serde_json::from_slice::<Frame<T>>(&buf) {
        if msg.v == 1 && msg.sid == sid && msg.seq == seq && msg.kind == kind {
            return Ok(msg.body);
        }
    } else if let Ok(msg) = serde_json::from_slice::<Frame<Reason>>(&buf)
        && msg.v == 1
        && msg.sid == sid
        && msg.seq == seq
        && matches!(msg.kind.as_str(), "cancel" | "error")
    {
        return Err(match msg.body.reason.as_str() {
            "cancelled" => Error::Cancelled,
            "expired" => Error::Expired,
            "conflict" => Error::Conflict,
            _ => Error::Invalid,
        });
    }
    Err(Error::Invalid)
}
