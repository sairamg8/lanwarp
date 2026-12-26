use std::sync::Arc;

use anyhow::Result;
use quinn::crypto::rustls::{QuicClientConfig, QuicServerConfig};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{ring as ring_provider, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, Error as TlsError, SignatureScheme};

pub const ALPN_WARPDROP: &[u8] = b"warpdrop/1";

pub struct GeneratedIdentity {
    pub server_config: quinn::ServerConfig,
    pub cert_fingerprint: String,
}

#[allow(deprecated)]
fn ring_crypto_provider() -> Arc<CryptoProvider> {
    Arc::new(ring_provider::default_provider())
}

/// Generates an ephemeral self-signed certificate and returns a QUIC `ServerConfig`
/// paired with its 32-byte BLAKE3 fingerprint for ticket pinning.
pub fn generate_quic_server_config() -> Result<GeneratedIdentity> {
    let certified = rcgen::generate_simple_self_signed(vec!["warpdrop.p2p".to_string()])?;
    let cert_der: CertificateDer<'static> = certified.cert.der().clone();
    let cert_fingerprint = blake3::hash(cert_der.as_ref()).to_hex().to_string();

    let key_der = PrivatePkcs8KeyDer::from(certified.key_pair.serialize_der());
    let priv_key = PrivateKeyDer::Pkcs8(key_der);

    let provider = ring_crypto_provider();
    let mut tls_cfg = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(vec![cert_der], priv_key)?;
    tls_cfg.alpn_protocols = vec![ALPN_WARPDROP.to_vec()];

    let quic_tls = QuicServerConfig::try_from(tls_cfg)?;
    let mut server_config = quinn::ServerConfig::with_crypto(Arc::new(quic_tls));
    let mut transport = quinn::TransportConfig::default();
    transport.max_concurrent_bidi_streams(64u32.into());
    server_config.transport_config(Arc::new(transport));

    Ok(GeneratedIdentity {
        server_config,
        cert_fingerprint,
    })
}

/// Builds a QUIC `ClientConfig` that pins the peer certificate's BLAKE3 fingerprint.
pub fn build_pinned_client_config(expected_fingerprint: &str) -> Result<quinn::ClientConfig> {
    let provider = ring_crypto_provider();
    let verifier = Arc::new(PinnedCertVerifier {
        expected_fp: expected_fingerprint.to_lowercase(),
        provider: provider.clone(),
    });

    let mut tls_cfg = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    tls_cfg.alpn_protocols = vec![ALPN_WARPDROP.to_vec()];

    let quic_tls = QuicClientConfig::try_from(tls_cfg)?;
    let mut client_cfg = quinn::ClientConfig::new(Arc::new(quic_tls));
    let mut transport = quinn::TransportConfig::default();
    transport.max_concurrent_bidi_streams(64u32.into());
    client_cfg.transport_config(Arc::new(transport));
    Ok(client_cfg)
}

#[derive(Debug)]
struct PinnedCertVerifier {
    expected_fp: String,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for PinnedCertVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, TlsError> {
        let actual = blake3::hash(end_entity.as_ref()).to_hex();
        if actual.as_str() == self.expected_fp {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(TlsError::General(
                "peer certificate fingerprint mismatch".into(),
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        Err(TlsError::General(
            "TLS 1.2 disabled; TLS 1.3 required".into(),
        ))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}
