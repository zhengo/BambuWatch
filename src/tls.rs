use schannel::{
    cert_context::CertContext,
    cert_store::Memory,
    schannel_cred::{Direction, SchannelCred},
    tls_stream::{Builder, TlsStream},
};
use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, TcpStream},
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
    time::Instant,
};
// Explicit local performance sessions only. Count encrypted bytes below Schannel,
// never save buffers, endpoints, or per-printer information.
static START: OnceLock<Instant> = OnceLock::new();
static BYTES: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
pub fn begin_measurement() {
    let _ = START.set(Instant::now());
}
pub fn measuring() -> bool {
    START
        .get()
        .is_some_and(|t| t.elapsed() < Duration::from_secs(600))
}
pub fn bytes(index: usize) -> u64 {
    BYTES.get(index).map_or(0, |n| n.load(Ordering::Relaxed))
}
pub struct Transport {
    socket: TcpStream,
    base: usize,
}
impl std::fmt::Debug for Transport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Transport")
    }
}
impl std::ops::Deref for Transport {
    type Target = TcpStream;
    fn deref(&self) -> &TcpStream {
        &self.socket
    }
}
impl Read for Transport {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let n = self.socket.read(b)?;
        if measuring() {
            BYTES[self.base].fetch_add(n as u64, Ordering::Relaxed);
        }
        Ok(n)
    }
}
impl Write for Transport {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let n = self.socket.write(b)?;
        if measuring() {
            BYTES[self.base + 1].fetch_add(n as u64, Ordering::Relaxed);
        }
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.socket.flush()
    }
}

fn store() -> io::Result<Memory> {
    let mut roots = Memory::new()?;
    for pem in include_str!("printer.pem").split_inclusive("-----END CERTIFICATE-----") {
        if pem.contains("-----BEGIN CERTIFICATE-----") {
            roots.add_encoded_certificate(CertContext::from_pem(pem.trim())?.to_der())?;
        }
    }
    Ok(roots)
}
pub fn connect(ip: Ipv4Addr, sn: &str) -> io::Result<TlsStream<Transport>> {
    let sock = TcpStream::connect_timeout(&(ip, 8883).into(), Duration::from_secs(5))?;
    sock.set_read_timeout(Some(Duration::from_secs(8)))?;
    sock.set_write_timeout(Some(Duration::from_secs(5)))?;
    secure(sock, sn, false)
}
pub fn secure(sock: TcpStream, sn: &str, video: bool) -> io::Result<TlsStream<Transport>> {
    let cred = SchannelCred::builder().acquire(Direction::Outbound)?;
    let roots = store()?.into_store();
    let trusted: Vec<_> = roots.certs().map(|c| c.to_der().to_vec()).collect();
    Builder::new()
        .domain(sn)
        .use_sni(false)
        .cert_store(roots)
        .verify_callback(move |result| {
            result.result()?;
            if result.chain().is_some_and(|chain| {
                chain
                    .certificates()
                    .skip(1)
                    .any(|c| trusted.iter().any(|b| *b == c.to_der()))
            }) {
                Ok(())
            } else {
                Err(io::Error::other("未匹配拓竹打印机证书"))
            }
        })
        .connect(
            cred,
            Transport {
                socket: sock,
                base: if video { 2 } else { 0 },
            },
        )
        .map_err(|e| io::Error::new(io::ErrorKind::PermissionDenied, e.to_string()))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn load_roots() {
        assert!(store().unwrap().into_store().certs().count() >= 3)
    }
}
