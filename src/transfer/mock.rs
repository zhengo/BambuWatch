//! In-memory iPhone counterpart. No listener, credentials, printer or filesystem needed.
use super::*;
use crate::store::Device;
use base64::{Engine, engine::general_purpose::STANDARD};
use spake2plus::{ConfirmP, Context, P256Sha256, ShareP, Verifier};
use std::io::Cursor;
use zeroize::Zeroizing;
pub const SAMPLE: &str = "0012-0034-5678";
pub const SID: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
pub fn original() -> Config {
    let mut cfg = Config::default();
    cfg.devices.push(Device {
        name: "已有设备 · 样机 B".into(),
        sn: "239MOCK00000002".into(),
        model: "H2D Pro".into(),
        ip: [10, 77, 0, 52].into(),
        protected: vec![],
    });
    for j in 1..=2 {
        cfg.devices.push(Device {
            name: format!("保留样机 {j}"),
            sn: format!("239MOCK0000001{j}"),
            model: "H2D Pro".into(),
            ip: [10, 77, 0, 60 + j].into(),
            protected: vec![],
        })
    }
    for d in &mut cfg.devices {
        d.protected = crate::store::crypt(b"00MOCK00", true).unwrap_or_default()
    }
    cfg
}
pub fn offer() -> Offer {
    Offer {
        items: (1..=3u8)
            .map(|i| Item {
                name: format!("测试打印机 {}", (b'A' + i - 1) as char),
                model: "H2D Pro".into(),
                ip: [10, 77, 0, 40 + i].into(),
                id: format!("{i:032x}"),
                sn: format!("239MOCK0000000{i}"),
            })
            .collect(),
    }
}
pub struct Pipe {
    tx: Sender<Vec<u8>>,
    rx: Receiver<Vec<u8>>,
    pending: Cursor<Vec<u8>>,
    gate: Arc<Gate>,
}
pub fn pipe(gate: Arc<Gate>) -> (Pipe, Pipe) {
    let (ta, ra) = mpsc::channel();
    let (tb, rb) = mpsc::channel();
    (
        Pipe {
            tx: ta,
            rx: rb,
            pending: Cursor::default(),
            gate: gate.clone(),
        },
        Pipe {
            tx: tb,
            rx: ra,
            pending: Cursor::default(),
            gate,
        },
    )
}
impl Read for Pipe {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if b.is_empty() {
            return Ok(0);
        }
        loop {
            self.gate
                .check()
                .map_err(|_| io::ErrorKind::ConnectionAborted)?;
            let n = self.pending.read(b)?;
            if n > 0 {
                return Ok(n);
            }
            match self.rx.recv_timeout(Duration::from_millis(75)) {
                Ok(data) => self.pending = Cursor::new(data),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => return Ok(0),
            }
        }
    }
}
impl Write for Pipe {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.tx
            .send(b.to_vec())
            .map_err(|_| io::ErrorKind::BrokenPipe)?;
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
pub fn simulated(g: Arc<Gate>, hint: [u8; 4]) -> Result<(Pipe, [u8; 16])> {
    if hint != *b"0012" {
        return Err(Fault::NoPeer);
    }
    let (a, b) = pipe(g.clone());
    thread::spawn(move || {
        let _ = phone(b, g, "bwpair.local", false);
    });
    Ok((a, SID))
}
pub fn phone(io: Pipe, g: Arc<Gate>, host: &str, wrong_binding: bool) -> Result<Outcome> {
    let pair =
        rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).map_err(|_| Fault::Tls)?;
    let mut params =
        rcgen::CertificateParams::new(vec![host.to_owned()]).map_err(|_| Fault::Tls)?;
    params.key_usages = vec![rcgen::KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ServerAuth];
    params.is_ca = rcgen::IsCa::ExplicitNoCa;
    let cert = params.self_signed(&pair).map_err(|_| Fault::Tls)?;
    let key = rustls::pki_types::PrivatePkcs8KeyDer::from(pair.serialize_der());
    let mut cfg = rustls::ServerConfig::builder_with_provider(Arc::new(channel::provider()))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|_| Fault::Tls)?
        .with_no_client_auth()
        .with_single_cert(vec![cert.der().clone()], key.into())
        .map_err(|_| Fault::Tls)?;
    cfg.send_tls13_tickets = 0;
    let conn = rustls::ServerConnection::new(Arc::new(cfg)).map_err(|_| Fault::Tls)?;
    let mut s = rustls::StreamOwned::new(conn, io);
    let sid = hex(&SID);
    let x: P = read(&mut s, &sid, 1, "shareP")?;
    let mut cb = Zeroizing::new(
        s.conn
            .export_keying_material([0; 32], LABEL, Some(&[]))
            .map_err(|_| Fault::Tls)?,
    );
    if wrong_binding {
        cb[0] ^= 1
    }
    let display = s
        .conn
        .export_keying_material([0; 4], DISPLAY, Some(&SID))
        .map_err(|_| Fault::Tls)?;
    let auth = Auth {
        sid: SID,
        hint: *b"0012",
        pin: Zeroizing::new(*b"00345678"),
    };
    let binding = bound_context(&auth.sid, &auth.hint, &cb);
    let ctx = Context {
        context: &binding,
        prover_id: PROVER,
        verifier_id: VERIFIER,
    };
    let (verifier, y) = Verifier::start(&auth.secret()?.verifier_record(), &ctx, &mut rand::rng());
    let (wait, m) = verifier
        .receive(&ShareP::<P256Sha256>::from_bytes(&decode(&x.x)?).map_err(|_| Fault::Auth)?)
        .map_err(|_| Fault::Auth)?;
    send(
        &mut s,
        &sid,
        2,
        "shareV",
        &V {
            y: STANDARD.encode(y.as_bytes()),
            confirm_v: STANDARD.encode(m.as_bytes()),
        },
    )?;
    let check: Proof = read(&mut s, &sid, 3, "confirmP")?;
    let _key = wait
        .finish(&ConfirmP::from_bytes(&decode(&check.confirm_p)?).map_err(|_| Fault::Auth)?)
        .map_err(|_| Fault::Auth)?;
    *g.mock_display.lock().unwrap() = hex(&display).to_ascii_uppercase();
    #[cfg(feature = "lab")]
    let use_lab = g.scope == network::test_lab_scope();
    #[cfg(not(feature = "lab"))]
    let use_lab = false;
    #[cfg(feature = "lab")]
    let offered = if use_lab { lab::fixtures() } else { offer() };
    #[cfg(not(feature = "lab"))]
    let offered = offer();
    send(&mut s, &sid, 4, "offer", &offered)?;
    let picks: Accept = read(&mut s, &sid, 5, "accept")?;
    if picks.selection.is_empty() {
        return Err(Fault::Empty);
    }
    let mut remaining = offered.items.iter();
    for p in &picks.selection {
        if !remaining.any(|b| b.id == p.id) {
            return Err(Fault::Invalid);
        }
    }
    while !g.phone.load(Ordering::Acquire) {
        g.check()?;
        thread::sleep(Duration::from_millis(35))
    }
    // Only fictional data, generated after the second user action.
    let entries: Vec<_> = picks
        .selection
        .iter()
        .map(|p| {
            let mut e = serde_json::json!({"id":p.id,"action":p.action});
            if p.action != Op::Update {
                e["accessCode"] = if use_lab { "TESTONLY" } else { "00MOCK01" }.into()
            }
            e
        })
        .collect();
    send(
        &mut s,
        &sid,
        6,
        "grant",
        &serde_json::json!({"entries":entries}),
    )?;
    read(&mut s, &sid, 7, "result")
}
