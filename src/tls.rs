use schannel::{
    cert_context::CertContext,
    cert_store::Memory,
    schannel_cred::{Direction, SchannelCred},
    tls_stream::{Builder, TlsStream},
};
use std::{
    io,
    net::{Ipv4Addr, TcpStream},
    time::Duration,
};
fn store() -> io::Result<Memory> {
    let mut roots = Memory::new()?;
    for pem in include_str!("printer.pem").split_inclusive("-----END CERTIFICATE-----") {
        if pem.contains("-----BEGIN CERTIFICATE-----") {
            roots.add_encoded_certificate(CertContext::from_pem(pem.trim())?.to_der())?;
        }
    }
    Ok(roots)
}
pub fn connect(ip: Ipv4Addr, sn: &str) -> io::Result<TlsStream<TcpStream>> {
    let sock = TcpStream::connect_timeout(&(ip, 8883).into(), Duration::from_secs(5))?;
    sock.set_read_timeout(Some(Duration::from_secs(8)))?;
    sock.set_write_timeout(Some(Duration::from_secs(5)))?;
    secure(sock, sn)
}
pub fn secure(sock: TcpStream, sn: &str) -> io::Result<TlsStream<TcpStream>> {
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
        .connect(cred, sock)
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
