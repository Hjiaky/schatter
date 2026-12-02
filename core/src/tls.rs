//! TLS to the server: 1.3 with the hybrid post-quantum key exchange where
//! the server has it, certificates checked against the usual authorities
//! and whatever roots the caller adds.

use std::sync::Arc;

use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, RootCertStore};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

use crate::error::{Error, Result, brief};

pub(crate) async fn connect(
    tcp: TcpStream,
    host: &str,
    extra_roots: &[Vec<u8>],
) -> Result<TlsStream<TcpStream>> {
    let tls = |e: &dyn std::fmt::Display| Error::Network(brief(&format!("TLS: {e}"), 200));
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    for der in extra_roots {
        roots
            .add(CertificateDer::from(der.clone()))
            .map_err(|e| tls(&e))?;
    }
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        // Every Schatter server speaks only 1.3; a 1.2 answer is not one.
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| tls(&e))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = ServerName::try_from(host.to_owned()).map_err(|e| tls(&e))?;
    TlsConnector::from(Arc::new(config))
        .connect(name, tcp)
        .await
        .map_err(|e| tls(&e))
}
