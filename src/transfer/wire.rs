//! BWPair/1. No credential-bearing type implements Debug or Serialize.
use super::{Fault, Result};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{
    Deserialize, Serialize,
    de::DeserializeOwned,
    de::{self, Deserializer, Visitor},
};
use spake2plus::{ConfirmV, Context, P256Sha256, Prover, ProverSecret, ShareV};
use std::{
    fmt,
    io::{Read, Write},
    net::Ipv4Addr,
};
use zeroize::Zeroizing;

pub const PROVER: &[u8] = b"BWPair/1/windows";
pub const VERIFIER: &[u8] = b"BWPair/1/ios";
pub const LABEL: &[u8] = b"EXPORTER-Channel-Binding";
pub const DISPLAY: &[u8] = b"EXPORTER-BWPair-Display-v1";
pub type Pin = Zeroizing<[u8; 8]>;

pub fn code(text: &[u16]) -> Result<([u8; 4], Pin)> {
    let mut digits = Zeroizing::new([0u8; 12]);
    let mut n = 0;
    for c in text {
        if matches!(c, 32 | 45) {
            continue;
        }
        if !(48..=57).contains(c) || n >= 12 {
            return Err(Fault::Code);
        }
        digits[n] = *c as u8;
        n += 1;
    }
    if n != 12 {
        return Err(Fault::Code);
    }
    let mut pin = Zeroizing::new([0; 8]);
    pin.copy_from_slice(&digits[4..]);
    Ok((digits[..4].try_into().unwrap(), pin))
}
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|v| format!("{v:02x}")).collect()
}
pub fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
pub fn kdf_output(pin: &Pin, sid: &[u8; 16]) -> Zeroizing<[u8; 80]> {
    let mut input = Zeroizing::new(Vec::<u8>::with_capacity(96));
    for part in [&pin[..], PROVER, VERIFIER] {
        input.extend_from_slice(&(part.len() as u64).to_le_bytes());
        input.extend_from_slice(part);
    }
    let mut out = Zeroizing::new([0u8; 80]);
    pbkdf2::pbkdf2_hmac::<sha2::Sha256>(&input, sid, 100000, &mut out[..]);
    out
}
pub fn bound_context(sid: &[u8; 16], hint: &[u8; 4], cb: &[u8; 32]) -> Zeroizing<Vec<u8>> {
    Zeroizing::new([b"BWPair/1/ios-to-windows".as_slice(), sid, hint, cb].concat())
}
pub struct Auth {
    pub sid: [u8; 16],
    pub hint: [u8; 4],
    pub pin: Pin,
}
impl Auth {
    pub fn secret(&self) -> Result<ProverSecret<P256Sha256>> {
        ProverSecret::from_pbkdf_output(&kdf_output(&self.pin, &self.sid)[..])
            .map_err(|_| Fault::Auth)
    }
    pub fn prove(&self, io: &mut (impl Read + Write), cb: &[u8; 32]) -> Result<()> {
        let sid = hex(&self.sid);
        let binding = bound_context(&self.sid, &self.hint, cb);
        let ctx = Context {
            context: &binding,
            prover_id: PROVER,
            verifier_id: VERIFIER,
        };
        let (prover, x) = Prover::start(&self.secret()?, &ctx, &mut rand::rng());
        send(
            io,
            &sid,
            1,
            "shareP",
            &P {
                x: STANDARD.encode(x.as_bytes()),
            },
        )?;
        let v: V = read(io, &sid, 2, "shareV")?;
        let y = ShareV::<P256Sha256>::from_bytes(&decode(&v.y)?).map_err(|_| Fault::Auth)?;
        let mac = ConfirmV::from_bytes(&decode(&v.confirm_v)?).map_err(|_| Fault::Auth)?;
        let (out, _) = prover
            .receive(&y)
            .and_then(|s| s.finish(&mac))
            .map_err(|_| Fault::Auth)?;
        send(
            io,
            &sid,
            3,
            "confirmP",
            &Proof {
                confirm_p: STANDARD.encode(out.as_bytes()),
            },
        )
    }
}
pub fn decode(s: &str) -> Result<Vec<u8>> {
    if s.len() > 88 {
        return Err(Fault::Auth);
    }
    STANDARD.decode(s).map_err(|_| Fault::Auth)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame<T> {
    v: u8,
    sid: String,
    seq: u8,
    #[serde(rename = "type")]
    kind: String,
    body: T,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct P {
    #[serde(rename = "X")]
    pub x: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct V {
    #[serde(rename = "Y")]
    pub y: String,
    #[serde(rename = "confirmV")]
    pub confirm_v: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proof {
    #[serde(rename = "confirmP")]
    pub confirm_p: String,
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub model: String,
    pub sn: String,
    pub ip: Ipv4Addr,
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    pub items: Vec<Item>,
}
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Op {
    Add,
    Update,
    ReplaceAccess,
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Pick {
    pub id: String,
    pub action: Op,
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Accept {
    pub selection: Vec<Pick>,
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Outcome {
    pub status: String,
    pub added: usize,
    pub updated: usize,
    pub skipped: usize,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub entries: Vec<Entry>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub action: Op,
    #[serde(default, rename = "accessCode", deserialize_with = "parse_access")]
    pub access: Option<Zeroizing<[u8; 8]>>,
}
fn parse_access<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Zeroizing<[u8; 8]>>, D::Error> {
    struct Access;
    impl<'de> Visitor<'de> for Access {
        type Value = Zeroizing<[u8; 8]>;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("protected field")
        }
        fn visit_str<E: de::Error>(self, s: &str) -> std::result::Result<Self::Value, E> {
            if s.len() != 8 || !s.bytes().all(|b| (32..=126).contains(&b)) {
                return Err(E::custom("bad field"));
            }
            let mut secret = Zeroizing::new([0; 8]);
            secret.copy_from_slice(s.as_bytes());
            Ok(secret)
        }
    }
    d.deserialize_str(Access).map(Some)
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reject {
    pub reason: String,
}
pub fn send(
    io: &mut impl Write,
    sid: &str,
    seq: u8,
    kind: &str,
    body: &impl Serialize,
) -> Result<()> {
    let msg = Zeroizing::new(
        serde_json::to_vec(&Frame {
            v: 1,
            sid: sid.into(),
            seq,
            kind: kind.into(),
            body,
        })
        .map_err(|_| Fault::Invalid)?,
    );
    if msg.len() > 65536 {
        return Err(Fault::Invalid);
    }
    io.write_all(&(msg.len() as u32).to_be_bytes())?;
    io.write_all(&msg)?;
    io.flush()?;
    Ok(())
}
pub fn read<T: DeserializeOwned>(io: &mut impl Read, sid: &str, seq: u8, kind: &str) -> Result<T> {
    let mut len = [0; 4];
    io.read_exact(&mut len)?;
    let n = u32::from_be_bytes(len) as usize;
    if !(1..=65536).contains(&n) {
        return Err(Fault::Invalid);
    }
    let mut bytes = Zeroizing::new(vec![0; n]);
    io.read_exact(&mut bytes)?;
    // Decode directly to strict structs, never to a credential-bearing JSON map.
    let matches = |v: u8, s: &str, i: u8| v == 1 && s == sid && i == seq;
    if let Ok(msg) = serde_json::from_slice::<Frame<T>>(&bytes) {
        if msg.kind == kind && matches(msg.v, &msg.sid, msg.seq) {
            return Ok(msg.body);
        }
    } else if seq >= 4
        && let Ok(m) = serde_json::from_slice::<Frame<Reject>>(&bytes)
        && matches(m.v, &m.sid, m.seq)
        && matches!(m.kind.as_str(), "cancel" | "error")
    {
        return Err(match m.body.reason.as_str() {
            "cancelled" => Fault::Cancelled,
            "expired" => Fault::Expired,
            "conflict" => Fault::Conflict,
            "saveFailed" => Fault::Save,
            _ => Fault::Invalid,
        });
    }
    Err(Fault::Invalid)
}
