//! Client TLS for wss:// (M6).
//!
//! The server is self-signed (no domain, just an IP), so instead of a CA chain the
//! client **pins** the server's certificate by its SHA-256 fingerprint — the operator
//! copies the `C2LY_CERT_SHA256` the server prints at startup. This mirrors the device
//! identity model from M4: each end is verified by a pinned public key / cert, not by a
//! third party. It is deliberately a danger-mode verifier: hostname and CA checks are
//! replaced by an exact fingerprint match; the handshake's signatures are still checked
//! against that certificate's key (the pin names the key, the signature proves it).

use anyhow::{anyhow, Result};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::ring;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, Error as TlsError, SignatureScheme};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use tokio_tungstenite::Connector;

/// The pin the window set (an app opened from the Finder has no environment); it wins
/// over `C2LY_CERT_SHA256`.
static PIN: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub fn set_pin(pin: Option<String>) {
    *PIN.lock().unwrap_or_else(|e| e.into_inner()) = pin.filter(|p| !p.trim().is_empty());
}

/// The server cert fingerprint to pin: the window's, else `C2LY_CERT_SHA256`.
pub fn pin() -> Option<String> {
    let set = PIN.lock().unwrap_or_else(|e| e.into_inner()).clone();
    set.or_else(|| std::env::var("C2LY_CERT_SHA256").ok())
}

/// Build a tungstenite TLS connector that accepts exactly the cert whose SHA-256 is
/// `pin_hex` (64 hex chars), and no other.
pub fn pinned_connector(pin_hex: &str) -> Result<Connector> {
    Ok(Connector::Rustls(pinned_config(pin_hex)?))
}

/// The client TLS settings that accept exactly the pinned certificate.
pub fn pinned_config(pin_hex: &str) -> Result<Arc<ClientConfig>> {
    let want = parse_hex32(pin_hex)?;
    let verifier = Arc::new(PinnedCert { want });
    let config = ClientConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|e| anyhow!("rustls versions: {e}"))?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

#[derive(Debug)]
struct PinnedCert {
    want: [u8; 32],
}

impl ServerCertVerifier for PinnedCert {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        let got = Sha256::digest(end_entity.as_ref());
        if got.as_slice() == self.want {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(TlsError::General("server certificate fingerprint does not match pin".into()))
        }
    }

    // The pin says which certificate is the server's; the handshake must still be signed
    // by that certificate's private key. Without this check anyone holding a copy of the
    // (public) certificate could stand in for the server.
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &ring::default_provider().signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &ring::default_provider().signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        ring::default_provider().signature_verification_algorithms.supported_schemes()
    }
}

/// Check the server's proof at login: `cert_b64` is the certificate the pin names (its
/// SHA-256), and `sig_b64` is that certificate's key signing `message` (ECDSA P-256).
pub fn check_server_proof(pin_hex: &str, cert_b64: &str, sig_b64: &str, message: &[u8]) -> Result<()> {
    use base64::Engine as _;
    let b64 = base64::engine::general_purpose::STANDARD;
    let cert = b64.decode(cert_b64).map_err(|_| anyhow!("the certificate is not base64"))?;
    let sig = b64.decode(sig_b64).map_err(|_| anyhow!("the signature is not base64"))?;
    if Sha256::digest(&cert).as_slice() != parse_hex32(pin_hex)? {
        return Err(anyhow!("its certificate is not the pinned one"));
    }
    let der = CertificateDer::from(cert);
    let ee = webpki::EndEntityCert::try_from(&der).map_err(|e| anyhow!("its certificate cannot be read: {e:?}"))?;
    ee.verify_signature(webpki::ring::ECDSA_P256_SHA256, message, &sig).map_err(|_| anyhow!("the signature does not match its certificate"))
}

fn parse_hex32(s: &str) -> Result<[u8; 32]> {
    let s = s.trim();
    if s.len() != 64 {
        return Err(anyhow!("cert fingerprint must be 64 hex chars, got {}", s.len()));
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16)
            .map_err(|_| anyhow!("invalid hex in cert fingerprint"))?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A TLS server on a local port that shows `cert` and signs with `key`. Built without
    /// rustls's own check that the two belong together: an impostor's server would not check.
    async fn serve(cert: Vec<u8>, key: Vec<u8>) -> u16 {
        let key = ring::sign::any_supported_type(&PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key))).unwrap();
        let shown = rustls::sign::CertifiedKey::new(vec![CertificateDer::from(cert)], key);
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(ring::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(rustls::sign::SingleCertAndKey::from(shown)));
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                if let Ok(mut tls) = acceptor.accept(tcp).await {
                    let _ = tls.write_all(b"hello").await;
                }
            }
        });
        port
    }

    async fn reach(port: u16, pin: &str) -> bool {
        let Connector::Rustls(config) = pinned_connector(pin).unwrap() else { panic!("rustls") };
        let tcp = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let name = ServerName::try_from("c2ly").unwrap().to_owned();
        match tokio_rustls::TlsConnector::from(config).connect(name, tcp).await {
            Ok(mut tls) => {
                let mut buf = [0u8; 5];
                tls.read_exact(&mut buf).await.is_ok() && &buf == b"hello"
            }
            Err(_) => false,
        }
    }

    #[test]
    fn the_servers_proof_is_its_pinned_keys_signature() {
        use base64::Engine as _;
        let b64 = base64::engine::general_purpose::STANDARD;
        let sign = |key_der: &[u8], msg: &[u8]| {
            let rng = ::ring::rand::SystemRandom::new();
            let k = ::ring::signature::EcdsaKeyPair::from_pkcs8(&::ring::signature::ECDSA_P256_SHA256_ASN1_SIGNING, key_der, &rng).unwrap();
            b64.encode(k.sign(&rng, msg).unwrap().as_ref())
        };
        let real = rcgen::generate_simple_self_signed(vec!["c2ly".to_string()]).unwrap();
        let cert = real.cert.der().to_vec();
        let pin: String = Sha256::digest(&cert).iter().map(|b| format!("{b:02x}")).collect();
        let msg = b"c2ly server proof v1\0nonce\0device";
        let good = sign(&real.key_pair.serialize_der(), msg);
        assert!(check_server_proof(&pin, &b64.encode(&cert), &good, msg).is_ok());
        // Another message, another key, another certificate: refused.
        assert!(check_server_proof(&pin, &b64.encode(&cert), &good, b"other").is_err());
        let other = rcgen::KeyPair::generate().unwrap();
        assert!(check_server_proof(&pin, &b64.encode(&cert), &sign(&other.serialize_der(), msg), msg).is_err());
        let fake = rcgen::generate_simple_self_signed(vec!["c2ly".to_string()]).unwrap();
        assert!(check_server_proof(&pin, &b64.encode(fake.cert.der().as_ref()), &sign(&fake.key_pair.serialize_der(), msg), msg).is_err(), "not the pinned certificate");
    }

    #[tokio::test]
    async fn the_pinned_certificate_must_also_sign_the_handshake() {
        let real = rcgen::generate_simple_self_signed(vec!["c2ly".to_string()]).unwrap();
        let cert = real.cert.der().to_vec();
        let pin: String = Sha256::digest(&cert).iter().map(|b| format!("{b:02x}")).collect();
        // The real server: its certificate, its key.
        let good = serve(cert.clone(), real.key_pair.serialize_der()).await;
        assert!(reach(good, &pin).await, "the real server is reached");
        // Someone with a copy of the (public) certificate and a key of their own.
        let other = rcgen::KeyPair::generate().unwrap();
        let fake = serve(cert, other.serialize_der()).await;
        assert!(!reach(fake, &pin).await, "a copied certificate without its key is refused");
    }
}
