//! TLS to the server: 1.3 with the hybrid post-quantum key exchange where
//! the server has it, certificates checked against the usual authorities,
//! the ones this computer trusts and whatever roots the caller adds.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use rustls::pki_types::{CertificateDer, ServerName, TrustAnchor};
use rustls::{ClientConfig, RootCertStore};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

use crate::error::{Error, Result, brief};

/// Most roots taken from the system's store: a full one holds a few
/// hundred.
const MAX_SYSTEM_ROOTS: usize = 1024;
/// Largest certificate taken from it: one is a kilobyte or two.
const MAX_ROOT_LEN: usize = 16 * 1024;
/// How long a connection waits for the store to be read. Later it is
/// used when it is there, and nobody waits for it again.
const SYSTEM_ROOTS_WITHIN: Duration = Duration::from_secs(3);

/// The authorities this computer trusts beyond the usual ones: what a
/// company or a person put into the system's store, as a browser honours
/// it. Read once, on a thread of its own.
static SYSTEM: Roots = Roots::new();

pub(crate) async fn connect(
    tcp: TcpStream,
    host: &str,
    extra_roots: &[Vec<u8>],
) -> Result<TlsStream<TcpStream>> {
    let tls = |e: &dyn std::fmt::Display| Error::Network(brief(&format!("TLS: {e}"), 200));
    let mut roots = RootCertStore::empty();
    // The usual authorities come with the program: a computer whose store
    // is empty or cannot be read connects all the same.
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    roots.extend(
        SYSTEM
            .get(system_roots, SYSTEM_ROOTS_WITHIN)
            .await
            .iter()
            .cloned(),
    );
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

/// What the system's store holds, read now. A store that cannot be read,
/// or a part of it that cannot, is as if it were not there.
fn system_roots() -> Vec<TrustAnchor<'static>> {
    anchors(rustls_native_certs::load_native_certs().certs)
}

/// The certificates that can be authorities, up to [`MAX_SYSTEM_ROOTS`];
/// what is no certificate, or too long for one, is passed over.
fn anchors(certs: Vec<CertificateDer<'static>>) -> Vec<TrustAnchor<'static>> {
    let mut store = RootCertStore::empty();
    store.add_parsable_certificates(
        certs
            .into_iter()
            .filter(|c| c.len() <= MAX_ROOT_LEN)
            .take(MAX_SYSTEM_ROOTS),
    );
    store.roots
}

/// Roots read once by a thread of their own, so that a store that is slow
/// to answer (a network drive, a service that hangs) holds up a
/// connection for a bounded time and only the first: one thread is
/// started, ever, and whoever comes after the wait was given up goes on
/// without and takes the roots once they are there.
struct Roots {
    read: OnceLock<Vec<TrustAnchor<'static>>>,
    started: AtomicBool,
    given_up: AtomicBool,
}

impl Roots {
    const fn new() -> Self {
        Self {
            read: OnceLock::new(),
            started: AtomicBool::new(false),
            given_up: AtomicBool::new(false),
        }
    }

    async fn get(
        &'static self,
        load: fn() -> Vec<TrustAnchor<'static>>,
        within: Duration,
    ) -> &'static [TrustAnchor<'static>] {
        if !self.started.swap(true, Ordering::SeqCst) {
            let started = std::thread::Builder::new()
                .name("schatter-roots".into())
                .spawn(move || {
                    let _ = self.read.set(load());
                });
            if started.is_err() {
                // No thread to be had: without the system's roots, then.
                let _ = self.read.set(Vec::new());
            }
        }
        // The thread is none of the runtime's, so it is looked for, not
        // awaited: a few steps where the store is a file on this disk.
        let mut waited = Duration::ZERO;
        let step = Duration::from_millis(5);
        while self.read.get().is_none() && waited < within && !self.given_up.load(Ordering::SeqCst)
        {
            tokio::time::sleep(step).await;
            waited += step;
        }
        match self.read.get() {
            Some(roots) => roots,
            None => {
                self.given_up.store(true, Ordering::SeqCst);
                &[]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn what_is_no_certificate_is_passed_over_and_the_roots_have_an_end() {
        let real = || CertificateDer::from(a_root());
        assert_eq!(anchors(vec![real()]).len(), 1);
        let odd = vec![
            CertificateDer::from(b"not a certificate".to_vec()),
            CertificateDer::from(Vec::new()),
            CertificateDer::from(vec![0x30; MAX_ROOT_LEN + 1]),
            real(),
        ];
        assert_eq!(anchors(odd).len(), 1);
        let many = (0..MAX_SYSTEM_ROOTS + 50).map(|_| real()).collect();
        assert_eq!(anchors(many).len(), MAX_SYSTEM_ROOTS);
        assert!(anchors(Vec::new()).is_empty());
    }

    /// A certificate that can be an authority: a self-signed one, made
    /// once and kept here.
    fn a_root() -> Vec<u8> {
        use base64::Engine;
        let body: String = include_str!("../tests/root.pem")
            .lines()
            .filter(|l| !l.starts_with("-----"))
            .collect();
        base64::engine::general_purpose::STANDARD
            .decode(body)
            .unwrap()
    }

    // The store is read on this computer as it is: whatever it holds, the
    // answer comes, within its time and count.
    #[tokio::test]
    async fn the_systems_store_is_read_within_its_bounds() {
        let before = std::time::Instant::now();
        let roots = SYSTEM.get(system_roots, SYSTEM_ROOTS_WITHIN).await;
        assert!(roots.len() <= MAX_SYSTEM_ROOTS);
        assert!(before.elapsed() < SYSTEM_ROOTS_WITHIN + Duration::from_secs(2));
    }

    #[tokio::test]
    async fn a_store_that_does_not_answer_holds_up_one_connection_for_a_while() {
        static SLOW: Roots = Roots::new();
        static THREADS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        fn hang() -> Vec<TrustAnchor<'static>> {
            THREADS.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_secs(2));
            anchors(vec![CertificateDer::from(a_root())])
        }
        let within = Duration::from_millis(200);
        let before = std::time::Instant::now();
        assert!(SLOW.get(hang, within).await.is_empty());
        let first = before.elapsed();
        assert!(
            first >= within && first < Duration::from_millis(1500),
            "{first:?}"
        );
        // Nobody waits again, and no second thread reads.
        let before = std::time::Instant::now();
        for _ in 0..20 {
            assert!(SLOW.get(hang, within).await.is_empty());
        }
        assert!(before.elapsed() < Duration::from_millis(150));
        // Once the store has answered, its roots are used.
        tokio::time::sleep(Duration::from_millis(2500)).await;
        assert_eq!(SLOW.get(hang, within).await.len(), 1);
        assert_eq!(THREADS.load(Ordering::SeqCst), 1);
    }
}
