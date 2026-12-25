//! Dedicated TLS 1.3 transport. The self-signed certificate proves possession only.
//! Identity is established by SPAKE2+ bound to this exact TLS channel.
use super::{Fault, Result, wire};
use rustls::{
    ClientConfig, ClientConnection, DigitallySignedStruct, Error, RootCertStore, SignatureScheme,
    StreamOwned,
    client::{
        Resumption, WebPkiServerVerifier,
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    },
    crypto,
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use std::{
    io::{Read, Write},
    sync::Arc,
};
use zeroize::Zeroizing;
// Match the current mobile BWPair/1 test stack (classic TLS groups).
#[allow(deprecated)]
pub(super) fn provider() -> crypto::CryptoProvider {
    crypto::ring::default_provider()
}
#[derive(Debug)]
struct Ephemeral;
impl ServerCertVerifier for Ephemeral {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        chain: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, Error> {
        if !chain.is_empty() || cert.len() > 8192 {
            return Err(Error::General("unexpected certificate chain".into()));
        }
        let mut one = RootCertStore::empty();
        one.add(cert.clone().into_owned())?;
        let verifier =
            WebPkiServerVerifier::builder_with_provider(Arc::new(one), Arc::new(provider()))
                .build()
                .map_err(|_| Error::General("certificate".into()))?;
        verifier.verify_server_cert(cert, chain, name, ocsp, now)
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, Error> {
        Err(Error::General("TLS 1.3 required".into()))
    }
    fn verify_tls13_signature(
        &self,
        msg: &[u8],
        cert: &CertificateDer<'_>,
        sig: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, Error> {
        crypto::verify_tls13_signature(
            msg,
            cert,
            sig,
            &provider().signature_verification_algorithms,
        )
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ECDSA_NISTP256_SHA256]
    }
}
pub fn connect<S: Read + Write>(
    transport: S,
    auth: wire::Auth,
) -> Result<(StreamOwned<ClientConnection, S>, String)> {
    let mut config = ClientConfig::builder_with_provider(Arc::new(provider()))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|_| Fault::Tls)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Ephemeral))
        .with_no_client_auth();
    config.resumption = Resumption::disabled();
    config.enable_early_data = false;
    let name = ServerName::try_from("bwpair.local").map_err(|_| Fault::Tls)?;
    let client = ClientConnection::new(Arc::new(config), name).map_err(|_| Fault::Tls)?;
    let mut conn = StreamOwned::new(client, transport);
    while conn.conn.is_handshaking() {
        conn.conn
            .complete_io(&mut conn.sock)
            .map_err(|_| Fault::Tls)?;
    }
    let cb = Zeroizing::new(
        conn.conn
            .export_keying_material([0; 32], wire::LABEL, Some(&[]))
            .map_err(|_| Fault::Tls)?,
    );
    let display = conn
        .conn
        .export_keying_material([0; 4], wire::DISPLAY, Some(&auth.sid))
        .map_err(|_| Fault::Tls)?;
    auth.prove(&mut conn, &cb)?;
    Ok((conn, wire::hex(&display).to_ascii_uppercase()))
}
