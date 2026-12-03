use crate::config::ServerConfig;
use anyhow::{bail, Context, Result};
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::BufReader;
use std::sync::Arc;
use tokio_rustls::TlsAcceptor;

#[derive(Clone)]
pub struct TlsContext {
    pub signal_acceptor: TlsAcceptor,
    pub admin_acceptor: TlsAcceptor,
    pub fingerprint_sha256: String,
    pub cert_der: Vec<u8>,
}

pub fn build_tls_context(cfg: &ServerConfig) -> Result<Option<TlsContext>> {
    let has_files = !cfg.tls_cert.trim().is_empty() || !cfg.tls_key.trim().is_empty();
    if !has_files && !cfg.tls_self_signed {
        return Ok(None);
    }

    let _ = rustls::crypto::ring::default_provider().install_default();

    let (certs, key): (Vec<CertificateDer<'static>>, PrivateKeyDer<'static>) = if has_files {
        let cert_path = cfg.tls_cert.trim();
        let key_path = cfg.tls_key.trim();
        if cert_path.is_empty() || key_path.is_empty() {
            bail!("Both --tls-cert and --tls-key must be specified when using PEM files");
        }
        let mut cert_reader = BufReader::new(
            File::open(cert_path)
                .with_context(|| format!("Failed to open TLS certificate {cert_path}"))?,
        );
        let certs: Vec<CertificateDer<'static>> = rustls_pemfile::certs(&mut cert_reader)
            .collect::<std::result::Result<Vec<_>, _>>()
            .with_context(|| format!("Failed to parse PEM certificates from {cert_path}"))?;
        if certs.is_empty() {
            bail!("No certificates found in {cert_path}");
        }

        let mut key_reader = BufReader::new(
            File::open(key_path)
                .with_context(|| format!("Failed to open TLS private key {key_path}"))?,
        );
        let key = rustls_pemfile::private_key(&mut key_reader)
            .with_context(|| format!("Failed to parse PEM private key from {key_path}"))?
            .with_context(|| format!("No private key found in {key_path}"))?;
        (certs, key)
    } else {
        let mut sans = vec![
            "localhost".to_string(),
            "127.0.0.1".to_string(),
            "::1".to_string(),
            "nyan-desk-service".to_string(),
        ];
        let bind_str = cfg.bind_addr.to_string();
        if !sans.contains(&bind_str) && bind_str != "0.0.0.0" && bind_str != "::" {
            sans.push(bind_str);
        }
        let certified = rcgen::generate_simple_self_signed(sans)
            .context("Failed to generate self-signed TLS certificate")?;
        let cert_der = CertificateDer::from(certified.cert.der().to_vec());
        let key_der = PrivateKeyDer::try_from(certified.key_pair.serialize_der())
            .map_err(|e| anyhow::anyhow!("Failed to encode generated private key: {e}"))?;
        (vec![cert_der], key_der)
    };

    let leaf_der = certs[0].as_ref().to_vec();
    let fingerprint_sha256 = format_sha256_fingerprint(&leaf_der);

    let signal_cfg = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(certs.clone(), key.clone_key())
        .context("Failed to build Signaling TLS ServerConfig")?;

    let mut admin_cfg = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .context("Failed to build Admin HTTPS ServerConfig")?;
    admin_cfg.alpn_protocols = vec![b"http/1.1".to_vec()];

    Ok(Some(TlsContext {
        signal_acceptor: TlsAcceptor::from(Arc::new(signal_cfg)),
        admin_acceptor: TlsAcceptor::from(Arc::new(admin_cfg)),
        fingerprint_sha256,
        cert_der: leaf_der,
    }))
}

pub fn format_sha256_fingerprint(der: &[u8]) -> String {
    let digest = Sha256::digest(der);
    digest
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}
