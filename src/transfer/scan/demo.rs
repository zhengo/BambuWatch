//! A simulated phone using the same TLS framing and pin as a QR scan. No network.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use rustls::{
    ClientConfig, ClientConnection, RootCertStore, StreamOwned,
    pki_types::{CertificateDer, ServerName},
};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io::Cursor, net::Ipv4Addr};
use zeroize::Zeroizing;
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

pub type Inventory = BTreeMap<String, Ipv4Addr>;
pub fn parse(qr: &str) -> Result<Invite> {
    if qr.len() > 1024 {
        return Err(Error::Invalid);
    }
    let b = Zeroizing::new(
        STANDARD
            .decode(qr.strip_prefix("PD3:").ok_or(Error::Invalid)?)
            .map_err(|_| Error::Invalid)?,
    );
    let invite: Invite = serde_json::from_slice(&b).map_err(|_| Error::Invalid)?;
    let peer_scope = Scope {
        ip: [10, 77, 0, 4].into(),
        ..DEMO
    };
    if !invite.valid(peer_scope) {
        return Err(Error::Invalid);
    }
    Ok(invite)
}
pub fn import(g: &Grant, expected: usize, current: &mut Inventory) -> Result<Receipt> {
    if g.devices.len() != expected || !(1..=16).contains(&expected) {
        return Err(Error::Invalid);
    }
    let mut last = 0;
    let mut candidate = current.clone();
    let mut added = 0;
    for d in &g.devices {
        let n = d.ip.octets()[3];
        if n <= last || n > 16 || *d != fixture(n) {
            return Err(Error::Invalid);
        }
        last = n;
        if candidate.contains_key(&d.sn) {
            continue;
        }
        if candidate.values().any(|ip| ip == &d.ip) {
            return Err(Error::Conflict);
        }
        candidate.insert(d.sn.clone(), d.ip);
        added += 1;
    }
    *current = candidate;
    Ok(Receipt {
        status: "committed".into(),
        added,
        skipped: expected - added,
    })
}
pub fn phone(
    socket: Pipe,
    qr: &str,
    cert: CertificateDer<'static>,
    mut current: Inventory,
) -> Result<(Receipt, String)> {
    let invite = parse(qr)?;
    receive(socket, invite, cert, |grant, count| {
        import(grant, count, &mut current)
    })
}
pub fn receive(
    socket: impl Read + Write,
    mut invite: Invite,
    cert: CertificateDer<'static>,
    commit: impl FnOnce(&Grant, usize) -> Result<Receipt>,
) -> Result<(Receipt, String)> {
    let mut roots = RootCertStore::empty();
    roots.add(cert).map_err(|_| Error::Tls)?;
    let mut cfg = ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|_| Error::Tls)?
        .with_root_certificates(roots)
        .with_no_client_auth();
    cfg.resumption = rustls::client::Resumption::disabled();
    cfg.enable_early_data = false;
    let conn = ClientConnection::new(
        Arc::new(cfg),
        ServerName::try_from(HOST).map_err(|_| Error::Tls)?,
    )
    .map_err(|_| Error::Tls)?;
    let mut tls = StreamOwned::new(conn, socket);
    while tls.conn.is_handshaking() {
        tls.conn
            .complete_io(&mut tls.sock)
            .map_err(|_| Error::Tls)?;
    }
    let Some([leaf]) = tls.conn.peer_certificates() else {
        return Err(Error::Tls);
    };
    if hex(&Sha256::digest(leaf.as_ref())) != invite.pin {
        return Err(Error::Tls);
    }
    let display = tls
        .conn
        .export_keying_material([0; 4], LABEL, Some(&invite.sid_bytes()?))
        .map_err(|_| Error::Tls)?;
    let sid = &invite.sid;
    send(
        &mut tls,
        sid,
        1,
        "request",
        &Request {
            token: std::mem::take(&mut invite.token),
        },
    )?;
    let pending: Pending = read(&mut tls, sid, 2, "pending")?;
    if !(1..=16).contains(&pending.count) {
        return Err(Error::Invalid);
    }
    let grant: Grant = read(&mut tls, sid, 3, "grant")?;
    let receipt = commit(&grant, pending.count)?;
    send(&mut tls, sid, 4, "result", &receipt)?;
    Ok((receipt, hex(&display).to_ascii_uppercase()))
}
