//! Desktop and isolated previews use the same PD3 TLS exchange.
#[cfg(any(test, feature = "scan"))]
mod demo;
#[cfg(any(feature = "scan-lan", not(feature = "scan")))]
mod lan;
#[cfg(feature = "scan")]
mod panel;
#[cfg(not(feature = "scan"))]
#[path = "desktop.rs"]
mod panel;
mod protocol;
#[cfg(not(feature = "scan"))]
mod receive;
#[cfg(test)]
mod tests;
use super::scope::Scope;
use crate::{Diag, record_diag};
pub use panel::{PairAction as Action, Panel};
use protocol::*;
use std::{
    io::{self, Read, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};
use zeroize::Zeroize;

#[cfg(any(test, feature = "scan"))]
const DEMO: Scope = Scope {
    ip: std::net::Ipv4Addr::new(10, 77, 0, 2),
    mask: 0xffffff00,
    index: 0,
};
#[cfg(feature = "scan")]
const SAMPLES: u8 = 4;

#[cfg(feature = "scan")]
pub fn simulation_config() -> crate::Config {
    let mut cfg = crate::Config::default();
    for i in 1..=SAMPLES {
        cfg.devices.push(crate::store::Device {
            name: format!("{i:02} 号机"),
            model: "H2D Pro".into(),
            sn: format!("SIMULATED{i:04}"),
            ip: [10, 0, 0, i].into(),
            protected: vec![],
        })
    }
    cfg
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Error {
    Network,
    Invalid,
    Cancelled,
    Expired,
    Tls,
    Conflict,
    Disconnected,
    Unknown,
    Privacy,
    #[cfg(not(feature = "scan"))]
    Credentials,
    #[cfg(not(feature = "scan"))]
    Save,
    #[cfg(not(feature = "scan"))]
    Changed,
}
impl From<io::Error> for Error {
    fn from(_: io::Error) -> Self {
        Self::Disconnected
    }
}
type Result<T> = std::result::Result<T, Error>;
enum Update {
    Pending(String),
    #[cfg(not(feature = "scan"))]
    Incoming(String, usize),
    #[cfg(not(feature = "scan"))]
    Prepared(Vec<crate::store::Device>, Sender<Result<Receipt>>),
    Finished(Result<Receipt>),
}
#[derive(Clone, Copy)]
enum Input {
    #[cfg(any(test, feature = "scan"))]
    Scan,
    #[cfg(not(feature = "scan"))]
    ReceiverReady,
    Allow,
    Reject,
}
struct Gate {
    closed: AtomicBool,
    issued: u64,
    end: Instant,
    transferred: AtomicBool,
    scope: Scope,
}
impl Gate {
    fn new(scope: Scope) -> Self {
        Self {
            closed: AtomicBool::new(false),
            issued: now(),
            end: Instant::now() + Duration::from_secs(TTL),
            transferred: AtomicBool::new(false),
            scope,
        }
    }
    fn check(&self) -> Result<()> {
        if self.closed.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        if Instant::now() >= self.end || now() >= self.issued + TTL {
            return Err(Error::Expired);
        }
        Ok(())
    }
    fn wait(&self, rx: &Receiver<Input>, check_peer: impl Fn() -> Result<()>) -> Result<Input> {
        let mut last = Instant::now();
        loop {
            self.check()?;
            match rx.recv_timeout(Duration::from_millis(60)) {
                Ok(m) => {
                    self.check()?;
                    return Ok(m);
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(Error::Cancelled),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if last.elapsed() >= Duration::from_secs(1) {
                        check_peer()?;
                        last = Instant::now();
                    }
                }
            }
        }
    }
}
struct Job {
    gate: Arc<Gate>,
    updates: Receiver<Update>,
    commands: Sender<Input>,
    qr: Option<qrcodegen::QrCode>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.gate.closed.store(true, Ordering::Release)
    }
}
#[cfg(any(test, feature = "scan"))]
fn valid_indices(picks: &[u8]) -> bool {
    (1..=16).contains(&picks.len())
        && picks.iter().all(|i| (1..=16).contains(i))
        && picks.windows(2).all(|p| p[0] < p[1])
}
#[cfg(any(test, feature = "scan"))]
impl Job {
    fn start(scope: Scope, picks: Vec<u8>) -> Result<Self> {
        if !valid_indices(&picks) {
            return Err(Error::Invalid);
        }

        let gate = Arc::new(Gate::new(scope));
        let (tx, updates) = mpsc::channel();
        let (commands, rx) = mpsc::channel();
        let g = gate.clone();
        if scope == DEMO {
            let session = Session::new(scope, 51382)?;
            let encoded = session.offer.encode()?;
            let qr =
                qrcodegen::QrCode::encode_binary(encoded.as_bytes(), qrcodegen::QrCodeEcc::Medium)
                    .map_err(|_| Error::Invalid)?;
            thread::Builder::new().spawn(move || {
                let result = (|| {
                    if !matches!(g.wait(&rx, || Ok(()))?, Input::Scan) {
                        return Err(Error::Cancelled);
                    }
                    let (host, phone) = demo::pipe(g.clone());
                    let der = session.der.clone();
                    let inner = thread::spawn(move || {
                        demo::phone(phone, &encoded, der, Default::default())
                    });
                    let result = serve(host, session, &picks, &g, &tx, &rx, || Ok(()));
                    let received = inner.join().map_err(|_| Error::Invalid)?;
                    if let Ok(receipt) = &result {
                        let (mobile, display) = received?;
                        if &mobile != receipt || display.is_empty() {
                            return Err(Error::Invalid);
                        }
                    }
                    result
                })();
                finish(result, &g, &tx);
            })?;
            return Ok(Self {
                gate,
                updates,
                commands,
                qr: Some(qr),
            });
        }
        #[cfg(all(feature = "scan-lan", not(test)))]
        {
            let endpoint = lan::Listener::new(scope)?;
            let session = Session::new(scope, endpoint.port()?)?;
            let encoded = session.offer.encode()?;
            let qr =
                qrcodegen::QrCode::encode_binary(encoded.as_bytes(), qrcodegen::QrCodeEcc::Medium)
                    .map_err(|_| Error::Invalid)?;
            thread::Builder::new().spawn(move || {
                let result = endpoint.accept(g.clone()).and_then(|socket| {
                    let check = socket.check_peer()?;
                    serve(socket, session, &picks, &g, &tx, &rx, check)
                });
                finish(result, &g, &tx);
            })?;
            Ok(Self {
                gate,
                updates,
                commands,
                qr: Some(qr),
            })
        }
        #[cfg(any(test, not(feature = "scan-lan")))]
        Err(Error::Network)
    }
}
fn finish(r: Result<Receipt>, g: &Gate, tx: &Sender<Update>) {
    let state = match r {
        Err(Error::Conflict) => Err(Error::Conflict),
        Err(_) if g.transferred.load(Ordering::Acquire) => Err(Error::Unknown),
        Err(e) => Err(g.check().err().unwrap_or(e)),
        ok => ok,
    };
    let _ = tx.send(Update::Finished(state));
}
#[cfg(any(test, feature = "scan"))]
fn serve<S: Read + Write>(
    socket: S,
    session: Session,
    picks: &[u8],
    gate: &Gate,
    tx: &Sender<Update>,
    rx: &Receiver<Input>,
    valid_peer: impl Fn() -> Result<()>,
) -> Result<Receipt> {
    if !valid_indices(picks) {
        return Err(Error::Invalid);
    }
    serve_with(
        socket,
        session,
        picks.len(),
        gate,
        tx,
        rx,
        valid_peer,
        || {
            Ok(Grant {
                devices: picks.iter().copied().map(fixture).collect(),
            })
        },
    )
}
fn handshake<S: Read + Write>(
    socket: S,
    config: Arc<rustls::ServerConfig>,
    offer: &Invite,
    gate: &Gate,
) -> Result<(rustls::StreamOwned<rustls::ServerConnection, S>, [u8; 4])> {
    gate.check()?;
    let conn = rustls::ServerConnection::new(config).map_err(|_| Error::Tls)?;
    let mut tls = rustls::StreamOwned::new(conn, socket);
    while tls.conn.is_handshaking() {
        gate.check()?;
        tls.conn
            .complete_io(&mut tls.sock)
            .map_err(|_| Error::Tls)?;
    }
    if tls.conn.server_name() != Some(HOST) || tls.conn.alpn_protocol().is_some() {
        return Err(Error::Tls);
    }
    record_diag(Diag::Secure);
    let context = offer.sid_bytes()?;
    let display = tls
        .conn
        .export_keying_material([0u8; 4], LABEL, Some(&context))
        .map_err(|_| Error::Tls)?;
    Ok((tls, display))
}
fn serve_with<S: Read + Write>(
    socket: S,
    mut session: Session,
    count: usize,
    gate: &Gate,
    tx: &Sender<Update>,
    rx: &Receiver<Input>,
    valid_peer: impl Fn() -> Result<()>,
    get_grant: impl FnOnce() -> Result<Grant>,
) -> Result<Receipt> {
    gate.check()?;
    if !(1..=16).contains(&count) {
        return Err(Error::Invalid);
    }
    let (mut tls, display) = handshake(socket, session.config.clone(), &session.offer, gate)?;
    let sid = session.offer.sid.clone();
    let request: Request = read(&mut tls, &sid, 1, "request")?;
    if !session.offer.accepts(&request.token) {
        return Err(Error::Invalid);
    }
    drop(request);
    session.offer.token.zeroize();
    gate.check()?;
    valid_peer()?;
    send(&mut tls, &sid, 2, "pending", &Pending { count })?;
    tx.send(Update::Pending(hex(&display).to_ascii_uppercase()))
        .map_err(|_| Error::Cancelled)?;
    if !matches!(gate.wait(rx, &valid_peer)?, Input::Allow) {
        let _ = send(
            &mut tls,
            &sid,
            3,
            "cancel",
            &Reason {
                reason: "cancelled".into(),
            },
        );
        return Err(Error::Cancelled);
    }
    gate.check()?;
    valid_peer()?;
    gate.check()?;
    // Only one scanner. Never accept a pre-sent receipt or release credentials on cancellation.
    if !matches!(tls.conn.reader().read(&mut [0u8;1]),Err(e) if e.kind()==io::ErrorKind::WouldBlock)
    {
        return Err(Error::Invalid);
    }
    let grant = get_grant()?;
    valid_peer()?;
    gate.check()?;
    if grant.devices.len() != count || gate.transferred.swap(true, Ordering::AcqRel) {
        return Err(Error::Invalid);
    }
    send(&mut tls, &sid, 3, "grant", &grant)?;
    drop(grant);
    record_diag(Diag::Sent);
    let receipt: Receipt = read(&mut tls, &sid, 4, "result")?;
    if receipt.status != "committed" || receipt.added.checked_add(receipt.skipped) != Some(count) {
        return Err(Error::Invalid);
    }
    tls.conn.send_close_notify();
    let _ = tls.flush();
    Ok(receipt)
}
