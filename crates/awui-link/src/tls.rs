//! Mutual TLS 1.3 carries the linked computers' long-lived identity keys directly.
//! A fingerprint check replaces CA and DNS trust, but never the TLS handshake signature check.
//! The only unpinned path is an explicitly opened pairing window; RPC separately limits that path's methods.

use std::{
    collections::BTreeSet,
    io,
    net::SocketAddr,
    sync::{Arc, RwLock, atomic::{AtomicBool, Ordering}},
    time::Duration,
};

use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, Error, ServerConfig, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    pki_types::{CertificateDer, ServerName, UnixTime},
    crypto::{WebPkiSupportedAlgorithms as CryptoSupportedAlgorithms, verify_tls13_signature},
    server::ParsedCertificate,
    server::danger::{ClientCertVerified, ClientCertVerifier},
    version::TLS13,
};
use thiserror::Error;
use tokio::{net::{TcpListener, TcpStream}, time::timeout};
use tokio_rustls::{TlsAcceptor, TlsConnector, TlsStream};

use crate::{cert::IdentityCertificate, identity::fingerprint_of_public_key_der};

pub const ALPN: &[u8] = b"awui-link/1";
pub(crate) const REDEEM_LABEL: &[u8] = b"awui-link redeem";
const HANDSHAKE_DEADLINE: Duration = Duration::from_secs(10);

#[derive(Debug, Error)]
pub enum TlsError {
    #[error("link TLS handshake deadline elapsed")]
    HandshakeTimeout,
    #[error("the peer did not negotiate {0}")]
    WrongProtocol(String),
    #[error("the peer did not present an identity certificate")]
    MissingIdentity,
    #[error("the TLS channel could not derive its redemption key")]
    ExporterUnavailable,
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Config(#[from] Error),
    #[error("peer identity was not accepted")]
    IdentityRejected,
}

/// An authenticated peer is named by its identity key, not by an address or a DNS name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fingerprint(pub [u8; 32]);
impl Ord for Fingerprint { fn cmp(&self, other: &Self) -> std::cmp::Ordering { self.0.cmp(&other.0) } }
impl PartialOrd for Fingerprint { fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> { Some(self.cmp(other)) } }

impl Fingerprint {
    pub fn to_hex(self) -> String {
        self.0.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

/// The transport must remember whether a computer was trusted by a pin or admitted only for pairing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerTrust {
    Pinned,
    Pairing,
}

#[derive(Debug, Clone)]
pub struct PairingWindow(Arc<AtomicBool>);

impl PairingWindow {
    pub fn closed() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }

    pub fn open(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn close(&self) {
        self.0.store(false, Ordering::Release);
    }

    pub fn is_open(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// Tests and the server's pairing settings share this policy; opening it never changes existing pins.
#[derive(Clone)]
pub struct TrustStore {
    pins: Arc<RwLock<BTreeSet<Fingerprint>>>,
    pairing: PairingWindow,
    algorithms: CryptoSupportedAlgorithms,
}

impl std::fmt::Debug for TrustStore {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("TrustStore").field("pinned", &self.pins.read().map(|pins| pins.len()).unwrap_or(0)).field("pairing", &self.pairing.is_open()).finish()
    }
}

impl TrustStore {
    pub fn new(pins: impl IntoIterator<Item = [u8; 32]>, pairing: PairingWindow) -> Self {
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        Self {
            algorithms: provider.signature_verification_algorithms,
            pins: Arc::new(RwLock::new(pins.into_iter().map(Fingerprint).collect())),
            pairing,
        }
    }

    pub fn pinning(fingerprint: [u8; 32], pairing: PairingWindow) -> Self {
        Self::new([fingerprint], pairing)
    }

    pub fn add(&self, fingerprint: [u8; 32]) -> bool {
        self.pins.write().expect("link pins lock poisoned").insert(Fingerprint(fingerprint))
    }

    pub fn remove(&self, fingerprint: &[u8; 32]) -> bool {
        self.pins.write().expect("link pins lock poisoned").remove(&Fingerprint(*fingerprint))
    }

    pub fn is_pinned(&self, fingerprint: [u8; 32]) -> bool { self.pins.read().expect("link pins lock poisoned").contains(&Fingerprint(fingerprint)) }

    pub fn pairing(&self) -> &PairingWindow {
        &self.pairing
    }

    pub fn authenticate_now(&self, certificate: &CertificateDer<'_>) -> Result<(Fingerprint, PeerTrust), Error> {
        let parsed = ParsedCertificate::try_from(certificate)?;
        let spki = parsed.subject_public_key_info();
        let fingerprint = fingerprint_of_public_key_der(spki.as_ref());
        let fp = Fingerprint(fingerprint);
        let pinned = self.pins.read().expect("link pins lock poisoned").contains(&fp);
        if pinned {
            return Ok((fp, PeerTrust::Pinned));
        }
        if self.pairing.is_open() {
            return Ok((fp, PeerTrust::Pairing));
        }
        Err(Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure))
    }
}

#[derive(Debug)]
struct PinnedVerifier {
    trust: TrustStore,
}

impl PinnedVerifier {
    fn verify(&self, certificate: &CertificateDer<'_>) -> Result<(), Error> {
        self.trust.authenticate_now(certificate).map(|_| ())
    }

    fn signature(&self, message: &[u8], certificate: &CertificateDer<'_>, signed: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, certificate, signed, &self.trust.algorithms)
    }

    fn schemes(&self) -> Vec<SignatureScheme> {
        self.trust.algorithms.supported_schemes()
    }
}

impl ServerCertVerifier for PinnedVerifier {
    fn verify_server_cert(&self, end_entity: &CertificateDer<'_>, _intermediates: &[CertificateDer<'_>], _server_name: &ServerName<'_>, _ocsp_response: &[u8], _now: UnixTime) -> Result<ServerCertVerified, Error> {
        // A pin authenticates the encryption key even when an address or a certificate's hostname changes.
        self.verify(end_entity)?;
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(&self, _message: &[u8], _cert: &CertificateDer<'_>, _dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("awui-link permits TLS 1.3 only".into()))
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        self.signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> { self.schemes() }
}

impl ClientCertVerifier for PinnedVerifier {
    fn root_hint_subjects(&self) -> &[rustls::DistinguishedName] { &[] }

    fn verify_client_cert(&self, end_entity: &CertificateDer<'_>, _intermediates: &[CertificateDer<'_>], _now: UnixTime) -> Result<ClientCertVerified, Error> {
        self.verify(end_entity)?;
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(&self, _message: &[u8], _cert: &CertificateDer<'_>, _dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("awui-link permits TLS 1.3 only".into()))
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        self.signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> { self.schemes() }
}

/// A deliberately outbound-only probe accepts a candidate target key solely to ask its hello,
/// not to trust it. The manager pins its own discovery admission afterwards.
#[derive(Debug)]
struct NearbyVerifier(PinnedVerifier);
impl ServerCertVerifier for NearbyVerifier {
    fn verify_server_cert(&self,_:&CertificateDer<'_>,_:&[CertificateDer<'_>],_:&ServerName<'_>,_:&[u8],_:UnixTime)->Result<ServerCertVerified,Error>{Ok(ServerCertVerified::assertion())}
    fn verify_tls12_signature(&self,message:&[u8],cert:&CertificateDer<'_>,dss:&DigitallySignedStruct)->Result<HandshakeSignatureValid,Error>{ServerCertVerifier::verify_tls12_signature(&self.0,message,cert,dss)}
    fn verify_tls13_signature(&self,message:&[u8],cert:&CertificateDer<'_>,dss:&DigitallySignedStruct)->Result<HandshakeSignatureValid,Error>{ServerCertVerifier::verify_tls13_signature(&self.0,message,cert,dss)}
    fn supported_verify_schemes(&self)->Vec<SignatureScheme>{ServerCertVerifier::supported_verify_schemes(&self.0)}
}
fn server_config(certificate: &IdentityCertificate, trust: TrustStore) -> Result<Arc<ServerConfig>, TlsError> {
    let verifier = Arc::new(PinnedVerifier { trust });
    #[allow(deprecated)]
    let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
    let mut config = ServerConfig::builder_with_provider(provider).with_protocol_versions(&[&TLS13])?
        .with_client_cert_verifier(verifier)
        .with_single_cert(certificate.certificates()?, certificate.private_key()?)?;
    // The identity certificate remains fresh whenever the manager rebuilds its TLS configuration.
    config.alpn_protocols = vec![ALPN.to_vec()];
    config.max_fragment_size = Some(16 * 1024);
    Ok(Arc::new(config))
}

fn client_config(certificate: &IdentityCertificate, trust: TrustStore) -> Result<Arc<ClientConfig>, TlsError> {
    let verifier = Arc::new(PinnedVerifier { trust });
    #[allow(deprecated)]
    let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
    let mut config = ClientConfig::builder_with_provider(provider).with_protocol_versions(&[&TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_client_auth_cert(certificate.certificates()?, certificate.private_key()?)?;
    config.alpn_protocols = vec![ALPN.to_vec()];
    config.max_fragment_size = Some(16 * 1024);
    // A pinned self-signed identity must not be mistaken for an ordinary resumable web-TLS session.
    config.resumption = rustls::client::Resumption::disabled();
    Ok(Arc::new(config))
}

pub fn certificate_fingerprint(cert:&CertificateDer<'_>)->Option<Fingerprint>{
    Some(Fingerprint(fingerprint_of_public_key_der(ParsedCertificate::try_from(cert).ok()?.subject_public_key_info().as_ref())))
}

pub struct LinkStream {
    pub stream: TlsStream<TcpStream>,
    pub fingerprint: Fingerprint,
    pub trust: PeerTrust,
    pub address: SocketAddr,
}

impl LinkStream {
    pub fn into_stream(self) -> TlsStream<TcpStream> { self.stream }

    pub fn socket(&self) -> &TcpStream { self.stream.get_ref().0 }
}

/// Returns one listening socket; the manager owns its accept capacity and lifecycle.
pub async fn listen(address: SocketAddr) -> io::Result<TcpListener> {
    TcpListener::bind(address).await
}

pub async fn checked_stream(stream: TlsStream<TcpStream>, address: SocketAddr, trust: &TrustStore) -> Result<LinkStream, TlsError> {
    let (_, connection) = stream.get_ref();
    if connection.alpn_protocol() != Some(ALPN) {
        return Err(TlsError::WrongProtocol(String::from_utf8_lossy(ALPN).into_owned()));
    }
    let certificate = connection.peer_certificates().and_then(|chain| chain.first()).ok_or(TlsError::MissingIdentity)?;
    let (fingerprint, peer_trust) = trust.authenticate_now(certificate)?;
    Ok(LinkStream { stream, fingerprint, trust: peer_trust, address })
}

pub fn server_config_for_manager(certificate: Arc<IdentityCertificate>, trust: TrustStore) -> Result<Arc<ServerConfig>, TlsError> { server_config(certificate.as_ref(), trust) }
pub fn client_config_for_manager(certificate: Arc<IdentityCertificate>, trust: TrustStore) -> Result<Arc<ClientConfig>, TlsError> { client_config(certificate.as_ref(), trust) }
pub async fn checked(stream: TlsStream<TcpStream>, address: SocketAddr, trust: &TrustStore) -> Result<LinkStream, TlsError> { checked_stream(stream, address, trust).await }

pub async fn accept(listener: &TcpListener, certificate: &IdentityCertificate, trust: TrustStore) -> Result<LinkStream, TlsError> {
    let (socket, address) = listener.accept().await?;
    socket.set_nodelay(true)?;
    let config = server_config(certificate, trust.clone())?;
    let stream = timeout(HANDSHAKE_DEADLINE, TlsAcceptor::from(config).accept(socket)).await.map_err(|_| TlsError::HandshakeTimeout)??;
    checked_stream(TlsStream::Server(stream), address, &trust).await
}

pub async fn dial(address: SocketAddr, certificate: &IdentityCertificate, trust: TrustStore) -> Result<LinkStream, TlsError> {
    let socket = timeout(HANDSHAKE_DEADLINE, TcpStream::connect(address)).await.map_err(|_| TlsError::HandshakeTimeout)??;
    socket.set_nodelay(true)?;
    let config = client_config(certificate, trust.clone())?;
    // SNI is present for protocol conformity; pinning is exclusively the SPKI equality check above.
    let name = ServerName::try_from("awui-link".to_owned()).map_err(|_| TlsError::Config(Error::General("the fixed link SNI is invalid".into())))?;
    let stream = timeout(HANDSHAKE_DEADLINE, TlsConnector::from(config).connect(name, socket)).await.map_err(|_| TlsError::HandshakeTimeout)??;
    checked_stream(TlsStream::Client(stream), address, &trust).await
}

pub fn nearby_client_config_for_manager(certificate:Arc<IdentityCertificate>,trust:TrustStore)->Arc<ClientConfig>{
    let verifier=Arc::new(NearbyVerifier(PinnedVerifier{trust}));
    #[allow(deprecated)]
    let provider=std::sync::Arc::new(rustls::crypto::ring::default_provider());
    let mut config=ClientConfig::builder_with_provider(provider).with_protocol_versions(&[&TLS13]).expect("TLS 1.3 is supported").dangerous().with_custom_certificate_verifier(verifier).with_client_auth_cert(certificate.certificates().expect("identity"),certificate.private_key().expect("identity")).expect("identity TLS config");
    config.alpn_protocols=vec![ALPN.to_vec()];config.max_fragment_size=Some(16*1024);config.resumption=rustls::client::Resumption::disabled();Arc::new(config)
}

/// Exposed for testing the framing cap with a raw socket after a normal authenticated handshake.
pub type SecureTcpStream = TlsStream<TcpStream>;

/// Both sides derive the same 32 bytes from the channel, with a role-independent fingerprint context.
/// Lexical ordering avoids treating an inbound socket's client/server roles as different identities.
pub(crate) fn redeem_key_before_rpc<S: rustls::SideData>(connection: &rustls::ConnectionCommon<S>, local: [u8; 32], remote: [u8; 32]) -> Result<[u8; 32], TlsError> {
    let (first, second) = if local <= remote { (local, remote) } else { (remote, local) };
    let mut context = [0_u8; 64];
    context[..32].copy_from_slice(&first);
    context[32..].copy_from_slice(&second);
    let output = [0_u8; 32];
    connection.export_keying_material(output, REDEEM_LABEL, Some(&context)).map_err(|_| TlsError::ExporterUnavailable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::Identity;

    #[test]
    fn pairing_is_explicitly_reversible() {
        let window = PairingWindow::closed();
        assert!(!window.is_open());
        window.open();
        assert!(window.is_open());
        window.close();
        assert!(!window.is_open());
    }

    #[test]
    fn trust_does_not_depend_on_loopback() {
        let certificate = crate::cert::IdentityCertificate::for_identity(&Identity::generate()).unwrap();
        let trust = TrustStore::new([], PairingWindow::closed());
        let certificates = certificate.certificates().unwrap();
        assert!(trust.authenticate_now(&certificates[0]).is_err());
        trust.add([0_u8; 32]);
        assert!(trust.authenticate_now(&certificates[0]).is_err());
    }
}
