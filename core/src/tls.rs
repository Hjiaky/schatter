//! TLS to the server: 1.3 with the hybrid post-quantum key exchange where
//! the server has it, certificates checked against the usual authorities,
//! the ones this computer trusts and whatever roots the caller adds.
//!
//! Where none of them vouches for a certificate the server's own key can: it
//! signs the certificate it shows, over a number made up here
//! (`proto::tls_payload`), and is asked for that before anything else is
//! said on the connection. The key is the one the caller expects, so
//! whoever is in between, with another certificate, has nothing to show:
//! the real server signs its own certificate and not theirs.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, TrustAnchor, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

use crate::address::Address;
use crate::error::{Error, Result, brief};
use crate::identity::random_hex;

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

/// The longest answer read to the question for the server's word.
const MAX_WORD: usize = 1024;

/// The servers this program is connected to on their key's word, by
/// address, and the certificate that was last shown to be theirs: requests
/// beside a session (pictures, files, uploads, updates) go to the same
/// server or to none. As many as there are addresses a session was let in
/// at.
static BY_KEY: LazyLock<Mutex<HashMap<String, Known>>> = LazyLock::new(Mutex::default);

#[derive(Debug, Clone)]
struct Known {
    server: String,
    certificate: String,
}

/// Whose word is taken for a certificate.
#[derive(Debug, Default)]
pub(crate) struct Trust {
    /// The key the server has to have, where it is known.
    pub server: Option<String>,
    /// Only that key's word counts, whatever an authority says: it was what
    /// let the server in before.
    pub by_key: bool,
    /// The certificate that key has vouched for already.
    certificate: Option<String>,
}

impl Trust {
    /// For a session: the key is asked anew, whatever it said before.
    pub(crate) fn new(server: Option<String>, by_key: bool) -> Self {
        Self {
            server,
            by_key,
            certificate: None,
        }
    }

    /// For a request beside a session: what the session found out.
    pub(crate) fn known(address: &Address) -> Self {
        match known().get(&address.host_header()).cloned() {
            Some(known) => Self {
                server: Some(known.server),
                by_key: true,
                certificate: Some(known.certificate),
            },
            None => Self::default(),
        }
    }
}

fn known() -> std::sync::MutexGuard<'static, HashMap<String, Known>> {
    BY_KEY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the authorities say of a certificate, without ending the handshake
/// over it: [`connect`] does, unless the server's key vouches for it. That
/// whoever shows the certificate holds its key is checked here as ever.
#[derive(Debug)]
struct Heard {
    authorities: Arc<WebPkiServerVerifier>,
    refused: Mutex<Option<rustls::Error>>,
}

impl ServerCertVerifier for Heard {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        let said = self
            .authorities
            .verify_server_cert(end_entity, intermediates, name, ocsp, now);
        *self.refused.lock().unwrap_or_else(PoisonError::into_inner) = said.err();
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        self.authorities.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        self.authorities.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.authorities.supported_verify_schemes()
    }
}

/// Whose key vouches for `certificate` (its SHA-256, hex), asked of the
/// server at the other end of `io`; `None` if nobody's does.
async fn word_for(
    io: &mut TlsStream<TcpStream>,
    address: &Address,
    certificate: &str,
) -> Result<Option<String>> {
    #[derive(serde::Deserialize)]
    struct Word {
        server: String,
        sig: String,
    }
    let nonce = random_hex::<32>()?;
    let answer =
        crate::http::ask(io, address, &format!("/api/tls?nonce={nonce}"), MAX_WORD).await?;
    if answer.status == 429 || answer.status >= 500 {
        // Not now, which is not no.
        return Err(Error::Network(format!("status {}", answer.status)));
    }
    Ok(Some(answer)
        .filter(crate::http::Response::ok)
        .and_then(|a| serde_json::from_slice::<Word>(&a.body).ok())
        .filter(|w| {
            let said = schatter_proto::tls_payload(&nonce, certificate);
            schatter_proto::verify(&w.server, &said, &w.sig)
        })
        .map(|w| w.server))
}

/// TLS to the server at `address`, and whether it is its key's word that
/// its certificate was taken on. That its key vouches no more is only said
/// once it did not twice: a server that renews its certificate in between
/// vouches for the new one while the old one is still looked at.
pub(crate) async fn connect(
    address: &Address,
    extra_roots: &[Vec<u8>],
    trust: &Trust,
) -> Result<(TlsStream<TcpStream>, bool)> {
    match connect_once(address, extra_roots, trust).await {
        Err(Error::NotVouched) => connect_once(address, extra_roots, trust).await,
        done => done,
    }
}

/// TLS to the server at `address`, and whether it is its key's word that
/// its certificate was taken on.
async fn connect_once(
    address: &Address,
    extra_roots: &[Vec<u8>],
    trust: &Trust,
) -> Result<(TlsStream<TcpStream>, bool)> {
    let tcp = address.connect().await?;
    // Small frames should not wait for more to come.
    let _ = tcp.set_nodelay(true);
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
    let heard = Arc::new(Heard {
        authorities: WebPkiServerVerifier::builder_with_provider(roots.into(), provider.clone())
            .build()
            .map_err(|e| tls(&e))?,
        refused: Mutex::new(None),
    });
    let config = ClientConfig::builder_with_provider(provider)
        // Every Schatter server speaks only 1.3; a 1.2 answer is not one.
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| tls(&e))?
        .dangerous()
        .with_custom_certificate_verifier(heard.clone())
        .with_no_client_auth();
    let name = ServerName::try_from(address.host.clone()).map_err(|e| tls(&e))?;
    let mut stream = TlsConnector::from(Arc::new(config))
        .connect(name, tcp)
        .await
        .map_err(|e| tls(&e))?;
    let refused = heard
        .refused
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    if refused.is_none() && !trust.by_key {
        known().remove(&address.host_header());
        return Ok((stream, false));
    }

    let certificate = match stream.get_ref().1.peer_certificates() {
        Some([first, ..]) => {
            use sha2::Digest;
            hex::encode(sha2::Sha256::digest(first))
        }
        _ => return Err(tls(&"no certificate")),
    };
    if trust.certificate.as_ref() == Some(&certificate) {
        return Ok((stream, true));
    }
    match (
        word_for(&mut stream, address, &certificate).await?,
        &trust.server,
        refused,
    ) {
        (Some(found), Some(expected), _) if found == *expected => {
            let server = found;
            known().insert(
                address.host_header(),
                Known {
                    server,
                    certificate,
                },
            );
            Ok((stream, true))
        }
        (Some(found), Some(expected), _) => Err(Error::ServerChanged {
            expected: brief(expected, 64),
            found,
        }),
        (Some(found), None, _) => Err(Error::NewServer { found }),
        // As it is without any of this: the authorities' no.
        (None, _, Some(refused)) if !trust.by_key => Err(tls(&refused)),
        (None, ..) => Err(Error::NotVouched),
    }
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
