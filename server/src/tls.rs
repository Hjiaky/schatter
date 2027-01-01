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
//! Whichever it is, the server vouches for it with its own key when asked
//! ([`Shown`], `/api/tls`), so that an app needs no authority to know it.
//!
//! One handshake is not ours: with `--domain`, the one by which the
//! certificate authority checks the domain (ALPN `acme-tls/1`) is answered by
//! rustls-acme with its own settings, which include TLS 1.2. It shows a
//! certificate made for that check and ends there; no request is read on it.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context, Result};
use axum_server::tls_rustls::RustlsConfig;
use futures_util::StreamExt;
use rustls::ServerConfig;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use rustls_acme::AcmeConfig;
use rustls_acme::axum::AxumAcceptor;
use rustls_acme::caches::DirCache;
use tracing::{Level, error, info, warn};

use crate::config::{Config, TlsMode};

pub enum Tls {
    /// Plain HTTP; something else terminates TLS (or it is localhost).
    Off,
    Static(RustlsConfig),
    Acme(AxumAcceptor),
}

/// The certificate this server shows, as SHA-256 of its DER in hex: what
/// it vouches for. None while it shows none, as behind a proxy.
#[derive(Debug, Clone, Default)]
pub struct Shown(Arc<Mutex<Option<String>>>);

impl Shown {
    pub fn get(&self) -> Option<String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set(&self, certificate: &[u8]) {
        use sha2::Digest as _;
        let hash = hex::encode(sha2::Sha256::digest(certificate));
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(hash);
    }
}

/// Notes each certificate as it is handed out, so that what the server
/// vouches for follows a renewal.
#[derive(Debug)]
struct Noted {
    from: Arc<dyn ResolvesServerCert>,
    shown: Shown,
}

impl ResolvesServerCert for Noted {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        let key = self.from.resolve(hello)?;
        if let Some(first) = key.cert.first() {
            self.shown.set(first);
        }
        Some(key)
    }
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

pub fn setup(cfg: &Config, shown: &Shown) -> Result<Tls> {
    match cfg.tls_mode() {
        TlsMode::Off => Ok(Tls::Off),
        TlsMode::Files { cert, key } => Ok(Tls::Static(load(&cert, &key, shown)?)),
        TlsMode::SelfSigned => {
            let dir = cfg.data_dir.join("tls");
            let (cert, key) = (dir.join("cert.pem"), dir.join("key.pem"));
            if !cert.exists() || !key.exists() {
                std::fs::create_dir_all(&dir)?;
                generate_self_signed(cfg, &cert, &key)?;
            }
            Ok(Tls::Static(load(&cert, &key, shown)?))
        }
        TlsMode::Acme => Ok(Tls::Acme(acme(cfg, shown)?)),
    }
}

fn load(cert: &Path, key: &Path, shown: &Shown) -> Result<RustlsConfig> {
    let chain = CertificateDer::pem_file_iter(cert)
        .and_then(|certs| certs.collect::<Result<Vec<_>, _>>())
        .with_context(|| format!("reading certificate {}", cert.display()))?;
    if let Some(first) = chain.first() {
        shown.set(first);
    }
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

fn acme(cfg: &Config, shown: &Shown) -> Result<AxumAcceptor> {
    let mut state = AcmeConfig::new_with_provider(cfg.domain.clone(), provider())
        .contact(cfg.acme_email.iter().map(|e| format!("mailto:{e}")))
        .cache(DirCache::new(cfg.data_dir.join("acme")))
        .directory_lets_encrypt(!cfg.acme_staging)
        .state();

    let mut config = ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(VERSIONS)?
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(Noted {
            from: state.resolver(),
            shown: shown.clone(),
        }));
    config.alpn_protocols = alpn();
    let acceptor = state.axum_acceptor(Arc::new(config));

    // Drives issuance and renewal for as long as the server runs.
    tokio::spawn(async move {
        use futures_util::FutureExt as _;
        let mut failing_since: Option<std::time::Instant> = None;
        loop {
            // If this loop ends, the certificate is never renewed again and
            // runs out weeks later with nobody having been told.
            let next = std::panic::AssertUnwindSafe(state.next())
                .catch_unwind()
                .await;
            let failed = |since: &mut Option<std::time::Instant>| {
                loudness(since.get_or_insert_with(std::time::Instant::now).elapsed())
            };
            match next {
                Ok(Some(Ok(ok))) => {
                    failing_since = None;
                    info!("certificate: {ok:?}");
                }
                Ok(Some(Err(e))) => match failed(&mut failing_since) {
                    Level::ERROR => error!(
                        "certificate: renewal has failed for a day or more, and the \
                         certificate runs out unless it succeeds: {e:?}"
                    ),
                    _ => warn!("certificate: {e:?}"),
                },
                Ok(None) => {
                    error!(
                        "certificate: renewal has stopped and will not run again; \
                         restart the server before the certificate runs out"
                    );
                    break;
                }
                Err(_) => {
                    match failed(&mut failing_since) {
                        Level::ERROR => error!(
                            "certificate: renewal has failed for a day or more and hit an \
                             internal error; trying again in a minute"
                        ),
                        _ => warn!(
                            "certificate: renewal hit an internal error; trying again in a minute"
                        ),
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                }
            }
        }
    });
    Ok(acceptor)
}

/// How loudly a failed renewal is logged, by how long renewals have failed
/// without one succeeding. A failure or a few are ordinary (the authority
/// is busy, the network is down for a moment) and are retried. Failing for
/// a day is not: renewal starts when a third of the certificate's life is
/// left, so from here the certificate runs out in weeks, and an operator
/// who watches only errors has to be told.
fn loudness(failing_for: std::time::Duration) -> Level {
    const LOUD_AFTER: std::time::Duration = std::time::Duration::from_secs(24 * 3600);
    if failing_for >= LOUD_AFTER {
        Level::ERROR
    } else {
        Level::WARN
    }
}

#[cfg(test)]
mod tests {
    // A renewal swaps the certificate under a running server: what is
    // vouched for is the one that was handed out last.
    #[test]
    fn what_is_vouched_for_follows_a_renewal() {
        use super::*;
        use sha2::Digest as _;
        #[derive(Debug)]
        struct Renewed(Mutex<Arc<CertifiedKey>>);
        impl ResolvesServerCert for Renewed {
            fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
                Some(self.0.lock().unwrap().clone())
            }
        }
        let make = || {
            let made = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
            let key = PrivateKeyDer::Pkcs8(made.signing_key.serialize_der().into());
            let chain = vec![made.cert.der().clone()];
            Arc::new(CertifiedKey::from_der(chain, key, &provider()).unwrap())
        };
        let from = Arc::new(Renewed(Mutex::new(make())));
        let shown = Shown::default();
        let noted = Noted {
            from: from.clone(),
            shown: shown.clone(),
        };
        let server = Arc::new(
            ServerConfig::builder_with_provider(provider())
                .with_protocol_versions(VERSIONS)
                .unwrap()
                .with_no_client_auth()
                .with_cert_resolver(Arc::new(noted)),
        );
        assert_eq!(shown.get(), None);
        for _ in 0..2 {
            let now = make();
            *from.0.lock().unwrap() = now.clone();
            let client = rustls::ClientConfig::builder_with_provider(provider())
                .with_protocol_versions(VERSIONS)
                .unwrap()
                .with_root_certificates(rustls::RootCertStore::empty())
                .with_no_client_auth();
            let name = "localhost".try_into().unwrap();
            let mut client = rustls::ClientConnection::new(Arc::new(client), name).unwrap();
            let mut server = rustls::ServerConnection::new(server.clone()).unwrap();
            let mut hello = Vec::new();
            client.write_tls(&mut hello).unwrap();
            server.read_tls(&mut hello.as_slice()).unwrap();
            server.process_new_packets().unwrap();
            let hash = hex::encode(sha2::Sha256::digest(&now.cert[0]));
            assert_eq!(shown.get(), Some(hash));
        }
    }

    // fix-04: renewal failures that last are errors.
    #[test]
    fn renewal_failures_grow_louder_after_a_day() {
        use super::loudness;
        use std::time::Duration;
        use tracing::Level;
        assert_eq!(loudness(Duration::ZERO), Level::WARN);
        assert_eq!(loudness(Duration::from_secs(23 * 3600)), Level::WARN);
        assert_eq!(loudness(Duration::from_secs(24 * 3600)), Level::ERROR);
        assert_eq!(loudness(Duration::from_secs(30 * 86400)), Level::ERROR);
    }
}
