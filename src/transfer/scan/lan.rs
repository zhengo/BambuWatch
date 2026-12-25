//! Only one inbound TCP stream on the chosen physical interface. No discovery or relay.
#![cfg(any(not(test), not(feature = "scan")))]
use super::*;
#[cfg(not(test))]
use crate::transfer::scope::{list, routed};

// Opt-in socket regression tests can bind only to this PC's IPv4 loopback.
// No system interfaces, real invitations, discovery, or printer data.
#[cfg(test)]
pub(super) const LOCAL: Scope = Scope {
    ip: Ipv4Addr::LOCALHOST,
    mask: 0xff000000,
    index: 0,
};
#[cfg(test)]
fn list() -> Vec<Scope> {
    vec![LOCAL]
}
#[cfg(test)]
fn routed(scope: Scope, peer: Ipv4Addr) -> bool {
    scope == LOCAL && peer == Ipv4Addr::LOCALHOST
}
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
pub struct Listener(TcpListener, Scope);
impl Listener {
    pub fn new(scope: Scope) -> Result<Self> {
        if !list().contains(&scope) {
            return Err(Error::Network);
        }
        let sock = TcpListener::bind((scope.ip, 0)).map_err(|_| Error::Network)?;
        sock.set_nonblocking(true)?;
        Ok(Self(sock, scope))
    }
    pub fn port(&self) -> Result<u16> {
        Ok(self.0.local_addr()?.port())
    }
    pub fn accept(self, gate: Arc<Gate>) -> Result<Channel> {
        let mut noted = false;
        let mut last = Instant::now();
        loop {
            gate.check()?;
            if last.elapsed() >= Duration::from_millis(500) {
                if !list().contains(&self.1) {
                    return Err(Error::Network);
                }
                last = Instant::now()
            }
            match self.0.accept() {
                Ok((socket, SocketAddr::V4(from))) => {
                    let ip = *from.ip();
                    if !routed(self.1, ip) {
                        if !noted {
                            record_diag(Diag::PeerRejected);
                            noted = true;
                        }
                        continue;
                    }
                    if socket.local_addr()?.ip() != self.1.ip || !list().contains(&self.1) {
                        return Err(Error::Network);
                    }
                    socket.set_nonblocking(false)?;
                    socket.set_read_timeout(Some(Duration::from_millis(150)))?;
                    socket.set_write_timeout(Some(Duration::from_secs(2)))?;
                    // Returning drops the listening socket, so a second scanner cannot take over.
                    record_diag(Diag::PeerConnected);
                    return Ok(Channel {
                        socket,
                        gate,
                        ip,
                        start: Instant::now(),
                        last: Instant::now(),
                        authorized: Arc::new(AtomicBool::new(false)),
                    });
                }
                Ok(_) => continue,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(60))
                }
                _ => return Err(Error::Network),
            }
        }
    }
}
pub struct Channel {
    socket: TcpStream,
    gate: Arc<Gate>,
    ip: Ipv4Addr,
    start: Instant,
    last: Instant,
    authorized: Arc<AtomicBool>,
}
impl Channel {
    pub fn peer_ip(&self) -> Ipv4Addr {
        self.ip
    }
    pub fn check_peer(&self) -> Result<impl Fn() -> Result<()> + use<>> {
        let scope = self.gate.scope;
        let ip = self.ip;
        let auth = self.authorized.clone();
        let peer = self.socket.try_clone()?;
        Ok(move || {
            if !list().contains(&scope) || !routed(scope, ip) {
                return Err(Error::Network);
            }
            match peer.peek(&mut [0; 1]) {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) => {}
                _ => return Err(Error::Cancelled),
            }
            auth.store(true, Ordering::Release);
            Ok(())
        })
    }
    fn guard(&mut self) -> io::Result<()> {
        if self.gate.check().is_err()
            || (!self.authorized.load(Ordering::Acquire)
                && self.start.elapsed() >= Duration::from_secs(10))
        {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        if self.last.elapsed() >= Duration::from_millis(400) {
            if !list().contains(&self.gate.scope) || !routed(self.gate.scope, self.ip) {
                return Err(io::ErrorKind::ConnectionAborted.into());
            }
            self.last = Instant::now();
        }
        Ok(())
    }
}
impl Read for Channel {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        loop {
            self.guard()?;
            match self.socket.read(b) {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                    ) =>
                {
                    continue;
                }
                other => return other,
            }
        }
    }
}
impl Write for Channel {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.guard()?;
        self.socket.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.guard()?;
        self.socket.flush()
    }
}
