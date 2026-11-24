//! Built-in HTTPS, so a server needs no reverse proxy.
//!
//! Three ways to get a certificate:
//! - `--domain`: obtained and renewed automatically via ACME (Let's Encrypt),
//!   validated over the HTTPS port itself (TLS-ALPN-01), so no second port.
//! - `--tls-cert` / `--tls-key`: bring your own, e.g. from a private CA.
//! - `--tls-self-signed`: generated on first start, for LAN use and testing.
//!
//! TLS 1.3 only: a client that has nothing newer than 1.2 is refused. The
//! key exchange prefers the hybrid post-quantum group X25519MLKEM768, so
//! traffic recorded today cannot be decrypted by a future quantum computer.
//! Certificates themselves still use classical signatures.
//!
//! One handshake is not ours: with `--domain`, the one by which the
//! certificate authority checks the domain (ALPN `acme-tls/1`) is answered by
//! rustls-acme with its own settings, which include TLS 1.2. It shows a
//! certificate made for that check and ends there; no request is read on it.

use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};
use axum_server::tls_rustls::RustlsConfig;
use futures_util::StreamExt;
use rustls::ServerConfig;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls_acme::AcmeConfig;
use rustls_acme::axum::AxumAcceptor;
use rustls_acme::caches::DirCache;
use tracing::{info, warn};

use crate::config::{Config, TlsMode};

pub enum Tls {
    /// Plain HTTP; something else terminates TLS (or it is localhost).
    Off,
    Static(RustlsConfig),
    Acme(AxumAcceptor),
}

fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

/// What the server speaks. TLS 1.2 has no hybrid key exchange, so what a
/// client sent over it could be read later by whoever recorded it.
const VERSIONS: &[&rustls::SupportedProtocolVersion] = &[&rustls::version::TLS13];

fn alpn() -> Vec<Vec<u8>> {
    vec![b"http/1.1".to_vec()]
}

pub fn setup(cfg: &Config) -> Result<Tls> {
    match cfg.tls_mode() {
        TlsMode::Off => Ok(Tls::Off),
        TlsMode::Files { cert, key } => Ok(Tls::Static(load(&cert, &key)?)),
        TlsMode::SelfSigned => {
            let dir = cfg.data_dir.join("tls");
            let (cert, key) = (dir.join("cert.pem"), dir.join("key.pem"));
            if !cert.exists() || !key.exists() {
                std::fs::create_dir_all(&dir)?;
                generate_self_signed(cfg, &cert, &key)?;
            }
            Ok(Tls::Static(load(&cert, &key)?))
        }
        TlsMode::Acme => Ok(Tls::Acme(acme(cfg)?)),
    }
}

fn load(cert: &Path, key: &Path) -> Result<RustlsConfig> {
    let chain = CertificateDer::pem_file_iter(cert)
        .and_then(|certs| certs.collect::<Result<Vec<_>, _>>())
        .with_context(|| format!("reading certificate {}", cert.display()))?;
    let key = PrivateKeyDer::from_pem_file(key)
        .with_context(|| format!("reading private key {}", key.display()))?;
    let mut config = ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(VERSIONS)?
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .context("certificate and key do not fit together")?;
    config.alpn_protocols = alpn();
    Ok(RustlsConfig::from_config(Arc::new(config)))
}

fn generate_self_signed(cfg: &Config, cert: &Path, key: &Path) -> Result<()> {
    let mut names = vec!["localhost".to_owned()];
    names.extend(cfg.domain.iter().cloned());
    names.extend(
        crate::voice::candidate_ips(&cfg.voice_ip)
            .iter()
            .map(|ip| ip.to_string()),
    );
    names.sort();
    names.dedup();
    let generated = rcgen::generate_simple_self_signed(names.clone())?;
    std::fs::write(cert, generated.cert.pem())?;
    write_private(key, &generated.signing_key.serialize_pem())?;
    info!(
        "generated a self-signed certificate for {}",
        names.join(", ")
    );
    Ok(())
}

fn write_private(path: &Path, contents: &str) -> Result<()> {
    std::fs::write(path, contents)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

fn acme(cfg: &Config) -> Result<AxumAcceptor> {
    let mut state = AcmeConfig::new_with_provider(cfg.domain.clone(), provider())
        .contact(cfg.acme_email.iter().map(|e| format!("mailto:{e}")))
        .cache(DirCache::new(cfg.data_dir.join("acme")))
        .directory_lets_encrypt(!cfg.acme_staging)
        .state();

    let mut config = ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(VERSIONS)?
        .with_no_client_auth()
        .with_cert_resolver(state.resolver());
    config.alpn_protocols = alpn();
    let acceptor = state.axum_acceptor(Arc::new(config));

    // Drives issuance and renewal for as long as the server runs.
    tokio::spawn(async move {
        use futures_util::FutureExt as _;
        loop {
            // If this loop ends, the certificate is never renewed again and
            // runs out weeks later with nobody having been told.
            let next = std::panic::AssertUnwindSafe(state.next())
                .catch_unwind()
                .await;
            match next {
                Ok(Some(Ok(ok))) => info!("certificate: {ok:?}"),
                Ok(Some(Err(e))) => warn!("certificate: {e:?}"),
                Ok(None) => break,
                Err(_) => {
                    warn!("certificate: renewal hit an internal error; trying again in a minute");
                    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                }
            }
        }
    });
    Ok(acceptor)
}
