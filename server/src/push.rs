//! Web Push: telling a browser with no Schatter open that there is a
//! message (docs/ARCHITECTURE.md → "Notifications with no client open").
//! Off unless the operator starts the server with `--web-push`.
//!
//! The endpoint is a URL a client hands in and the server then sends
//! requests to. So it is held to the few hosts browsers get theirs from,
//! over HTTPS on its own port, to an address on the public internet; no
//! redirect is followed, and of an answer only its status line is read.
//!
//! What goes out is encrypted to the browser (RFC 8291, `aes128gcm` of RFC
//! 8188), always of one length, and signed with the server's own key for
//! this (VAPID, RFC 8292). It names a channel by its id and nothing else.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, ensure};
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair as _};
use aws_lc_rs::{aead, agreement, hkdf};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use rustls::pki_types::{CertificateDer, ServerName};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use crate::app::App;
use crate::config::Config;
use crate::db::{self, Db};

/// Where browsers get their endpoints from. Google: the second is what
/// Chrome before its stable release and plain Chromium use. Mozilla.
const HOSTS: [&str; 3] = [
    "fcm.googleapis.com",
    "jmt17.google.com",
    "updates.push.services.mozilla.com",
];
/// Apple and Microsoft, who name a host of theirs under these.
const DOMAINS: [&str; 2] = [".push.apple.com", ".notify.windows.com"];

const MAX_ENDPOINT_LEN: usize = 1024;
/// Browsers one member is notified in. One more lets the oldest go.
pub const MAX_SUBS: usize = 8;
/// Messages remembered for one member until their next notification: the
/// newest that still counts when it goes out is the one it is about.
const MAX_WAITING: usize = 32;
/// Members whose browsers are being told at a time.
const AT_ONCE: usize = 32;
/// The whole of one request, from looking up the name to the answer.
const TIMEOUT: Duration = Duration::from_secs(10);
/// How long a push service keeps one for a browser that is off.
const TTL_SECS: u32 = 86_400;
/// A token is good for twice as long as it is used; Apple wants none made
/// more often than once an hour.
const TOKEN_USED: Duration = Duration::from_secs(6 * 3600);
/// Every payload is filled up to this, so that its length tells nothing (a
/// conversation's id is longer than a channel's).
const RECORD: usize = 256;

/// A browser that asked to be told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subscription {
    pub endpoint: String,
    /// The browser's public key and its secret, as it writes them (base64url).
    pub p256dh: String,
    pub auth: String,
}

impl Subscription {
    /// Whether it is one the server would send to: a push service it knows,
    /// and keys that something can be encrypted to.
    pub fn check(&self) -> Result<(), &'static str> {
        place(&self.endpoint).ok_or("This server does not send to that push service.")?;
        // Tried, not only measured: a point that is on no curve is no key.
        sealed(self, "").map_err(|_| "Those are not the keys of a push subscription.")?;
        Ok(())
    }
}

/// The host and the path of an endpoint, if it is one of a push service.
/// Everything up to the first slash has to be a known host as it stands, so
/// there is no port, no user and no other spelling in it.
fn place(endpoint: &str) -> Option<(&str, &str)> {
    if endpoint.len() > MAX_ENDPOINT_LEN {
        return None;
    }
    let rest = endpoint.strip_prefix("https://")?;
    let (host, path) = rest.split_at(rest.find('/')?);
    let under = |domain: &&str| {
        host.strip_suffix(*domain).is_some_and(|name| {
            !name.is_empty()
                && name.split('.').all(|label| {
                    !label.is_empty()
                        && label
                            .bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                })
        })
    };
    let known = HOSTS.contains(&host) || DOMAINS.iter().any(under);
    // It is written into a request as it is.
    let fine = path.len() > 1 && path.bytes().all(|b| b.is_ascii_graphic() && b != b'#');
    (known && fine).then_some((host, path))
}

/// Whether an address is on the public internet. Whatever the name of a push
/// service is made to resolve to, nothing inside is ever reached for it.
fn public(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            !(ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_documentation()
                || a == 0
                || a >= 224
                || (a == 100 && b & 0xc0 == 64)
                || (a == 192 && b == 0)
                || (a == 198 && b & 0xfe == 18))
        }
        // Global unicast, without the ranges that carry an IPv4 address
        // (6to4, Teredo) or are for examples.
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            a & 0xe000 == 0x2000 && a != 0x2002 && !(a == 0x2001 && (b == 0 || b == 0xdb8))
        }
    }
}

struct Len(usize);
impl hkdf::KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}

/// HKDF-SHA256, `N` bytes of it.
fn derive<const N: usize>(salt: &[u8], secret: &[u8], info: &[&[u8]]) -> Result<[u8; N]> {
    let mut out = [0; N];
    hkdf::Salt::new(hkdf::HKDF_SHA256, salt)
        .extract(secret)
        .expand(info, Len(N))
        .and_then(|okm| okm.fill(&mut out))
        .map_err(|_| anyhow!("deriving a key"))?;
    Ok(out)
}

/// `record` (with its delimiter and padding) encrypted to a browser: RFC
/// 8291 with the one record of RFC 8188.
fn seal(
    browser: &[u8],
    auth: &[u8],
    mine: &agreement::PrivateKey,
    salt: [u8; 16],
    mut record: Vec<u8>,
) -> Result<Vec<u8>> {
    let public = mine
        .compute_public_key()
        .map_err(|_| anyhow!("no public key"))?;
    let peer = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, browser);
    let key: [u8; 32] =
        agreement::agree(mine, peer, anyhow!("the browser's key is none"), |shared| {
            let info: [&[u8]; 3] = [b"WebPush: info\0", browser, public.as_ref()];
            derive(auth, shared, &info)
        })?;
    let cek: [u8; 16] = derive(&salt, &key, &[b"Content-Encoding: aes128gcm\0"])?;
    let nonce: [u8; 12] = derive(&salt, &key, &[b"Content-Encoding: nonce\0"])?;
    let cek = aead::UnboundKey::new(&aead::AES_128_GCM, &cek).map_err(|_| anyhow!("no key"))?;
    aead::LessSafeKey::new(cek)
        .seal_in_place_append_tag(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::empty(),
            &mut record,
        )
        .map_err(|_| anyhow!("encrypting"))?;
    let mut out = salt.to_vec();
    out.extend(4096u32.to_be_bytes());
    out.push(65);
    out.extend(public.as_ref());
    out.extend(record);
    Ok(out)
}

/// What a browser is sent about a message in `channel`.
fn sealed(to: &Subscription, channel: &str) -> Result<Vec<u8>> {
    let browser = B64.decode(&to.p256dh)?;
    let auth = B64.decode(&to.auth)?;
    ensure!(browser.len() == 65 && auth.len() == 16, "not those keys");
    let mine = agreement::PrivateKey::generate(&agreement::ECDH_P256)
        .map_err(|_| anyhow!("making a key"))?;
    let mut record = serde_json::json!({ "channel_id": channel })
        .to_string()
        .into_bytes();
    record.push(2);
    ensure!(record.len() <= RECORD, "too long a payload");
    record.resize(RECORD, 0);
    seal(&browser, &auth, &mine, crate::auth::random_bytes(), record)
}

/// A stand-in for every push service, for tests: where it listens and its
/// certificate. Set in code only ([`Config::push_stand_in`]). What may be an
/// endpoint is the same with it.
#[derive(Debug, Clone)]
pub struct StandIn {
    pub addr: SocketAddr,
    pub cert: CertificateDer<'static>,
}

pub struct Push {
    key: EcdsaKeyPair,
    /// The public half, as browsers take it (base64url).
    pub public: String,
    /// Who sends, for the push service: this server's own address.
    contact: Option<String>,
    tls: TlsConnector,
    stand_in: Option<SocketAddr>,
    /// Tokens in use, by host, and since when.
    tokens: Mutex<HashMap<String, (Instant, String)>>,
    /// By member: messages they are to be told of, oldest first.
    waiting: Mutex<HashMap<String, Vec<(String, i64)>>>,
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Push {
    pub fn open(db: &Db, cfg: &Config) -> Result<Self> {
        let stored = match db.meta("push_key")? {
            Some(stored) => stored,
            None => {
                let made = EcdsaKeyPair::generate_pkcs8(
                    &ECDSA_P256_SHA256_FIXED_SIGNING,
                    &SystemRandom::new(),
                )
                .map_err(|_| anyhow!("making the key for web push"))?;
                let made = hex::encode(made.as_ref());
                db.set_meta("push_key", &made)?;
                made
            }
        };
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &hex::decode(stored)?)
            .map_err(|e| anyhow!("the stored key for web push is corrupt: {e}"))?;
        let mut roots = rustls::RootCertStore::empty();
        match &cfg.push_stand_in {
            Some(stand_in) => roots.add(stand_in.cert.clone())?,
            None => roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned()),
        }
        let tls = rustls::ClientConfig::builder_with_provider(crate::tls::provider())
            .with_safe_default_protocol_versions()?
            .with_root_certificates(roots)
            .with_no_client_auth();
        Ok(Self {
            public: B64.encode(key.public_key().as_ref()),
            key,
            contact: cfg
                .public_url
                .clone()
                .filter(|url| url.starts_with("https://")),
            tls: TlsConnector::from(Arc::new(tls)),
            stand_in: cfg.push_stand_in.as_ref().map(|s| s.addr),
            tokens: Mutex::default(),
            waiting: Mutex::default(),
        })
    }

    /// `users` are to be told of the message `seq` in `channel`.
    pub fn wait(&self, users: impl IntoIterator<Item = String>, channel: &str, seq: i64) {
        let mut waiting = locked(&self.waiting);
        for user in users {
            let list = waiting.entry(user).or_default();
            if list.len() >= MAX_WAITING {
                list.remove(0);
            }
            list.push((channel.to_owned(), seq));
        }
    }

    /// Who is waiting and was not told anything for a while.
    fn due(&self, app: &App) -> Vec<String> {
        let users: Vec<String> = locked(&self.waiting).keys().cloned().collect();
        users
            .into_iter()
            .filter(|user| app.budgets(user).pushes.has_one())
            .collect()
    }

    /// What `user` is to be told of now, and where: the newest message of
    /// those waiting that is still one to tell them of. Decided from the
    /// database, here, as it goes out.
    fn next(&self, app: &App, user: &str) -> Result<Option<(String, Vec<Subscription>)>> {
        let Some(list) = locked(&self.waiting).remove(user) else {
            return Ok(None);
        };
        for (channel, seq) in list.into_iter().rev() {
            if !app.push_wanted(&channel, seq, Some(user))?.is_empty() {
                let subs = app.db.push_subs(user)?;
                let told = !subs.is_empty() && app.budgets(user).pushes.take();
                return Ok(told.then_some((channel, subs)));
            }
        }
        Ok(None)
    }

    /// The `Authorization` of a request to `host`.
    fn authorization(&self, host: &str) -> Result<String> {
        let mut tokens = locked(&self.tokens);
        if let Some((_, token)) = tokens.get(host).filter(|(at, _)| at.elapsed() < TOKEN_USED) {
            return Ok(token.clone());
        }
        let expires = db::now_ms() / 1000 + 2 * TOKEN_USED.as_secs() as i64;
        let mut claims = serde_json::json!({ "aud": format!("https://{host}"), "exp": expires });
        if let Some(contact) = &self.contact {
            claims["sub"] = contact.as_str().into();
        }
        let token = format!(
            "{}.{}",
            B64.encode(r#"{"typ":"JWT","alg":"ES256"}"#),
            B64.encode(claims.to_string())
        );
        let sig = self
            .key
            .sign(&SystemRandom::new(), token.as_bytes())
            .map_err(|_| anyhow!("signing"))?;
        let token = format!("vapid t={token}.{}, k={}", B64.encode(sig), self.public);
        // Members name the hosts, some of which could be made up.
        if tokens.len() >= 64 {
            tokens.clear();
        }
        tokens.insert(host.to_owned(), (Instant::now(), token.clone()));
        Ok(token)
    }

    async fn connect(&self, host: &str) -> Result<TcpStream> {
        if let Some(stand_in) = self.stand_in {
            return Ok(TcpStream::connect(stand_in).await?);
        }
        let found: Vec<SocketAddr> = tokio::net::lookup_host((host, 443))
            .await?
            .filter(|addr| public(addr.ip()))
            .collect();
        ensure!(!found.is_empty(), "it has no public address");
        Ok(TcpStream::connect(&found[..]).await?)
    }

    /// Sends one and returns the status of the answer.
    async fn post(&self, to: &Subscription, channel: &str) -> Result<u16> {
        // Looked at again: the list of hosts may be another than when it was stored.
        let (host, path) = place(&to.endpoint).context("not a push service")?;
        let body = sealed(to, channel)?;
        let head = format!(
            "POST {path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: {}\r\n\
             Content-Type: application/octet-stream\r\nContent-Encoding: aes128gcm\r\n\
             Content-Length: {}\r\nTTL: {TTL_SECS}\r\nUrgency: high\r\nTopic: m\r\n\
             Connection: close\r\n\r\n",
            self.authorization(host)?,
            body.len()
        );
        let tcp = self.connect(host).await?;
        let name = ServerName::try_from(host.to_owned())?;
        let mut tls = self.tls.connect(name, tcp).await?;
        tls.write_all(&[head.as_bytes(), &body].concat()).await?;
        tls.flush().await?;
        let mut line = String::new();
        BufReader::new(tls.take(256)).read_line(&mut line).await?;
        line.strip_prefix("HTTP/1.")
            .and_then(|rest| rest.split(' ').nth(1)?.trim_end().parse().ok())
            .context("that was no answer")
    }
}

/// Tells the browser of `user` at `to`; one that is there no more is forgotten.
async fn tell(app: &App, push: &Push, user: &str, to: &Subscription, channel: &str) {
    let host = place(&to.endpoint).map_or("", |(host, _)| host);
    let answer = tokio::time::timeout(TIMEOUT, push.post(to, channel)).await;
    // The endpoint is a secret of the browser's: the log names the host.
    match answer.unwrap_or_else(|_| Err(anyhow!("it took too long"))) {
        Ok(200..300) => {}
        Ok(404 | 410) => {
            let _turn = app.turn().await;
            if let Err(e) = app.db.drop_push_sub(user, &to.endpoint) {
                tracing::error!("forgetting a push subscription: {e:#}");
            }
        }
        Ok(status) => tracing::warn!("the push service {host} answered {status}"),
        Err(e) => tracing::warn!("the push service {host} was not reached: {e:#}"),
    }
}

/// Sends what is waiting, for as long as the server runs.
pub async fn run(app: Arc<App>) {
    let room = Arc::new(tokio::sync::Semaphore::new(AT_ONCE));
    let mut every = tokio::time::interval(Duration::from_secs(1));
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let Some(push) = &app.push else { return };
        for user in push.due(&app) {
            let Ok(place) = room.clone().acquire_owned().await else {
                return;
            };
            let next = {
                let _turn = app.turn().await;
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| push.next(&app, &user)))
            };
            let (channel, subs) = match next {
                Ok(Ok(Some(next))) => next,
                Ok(Ok(None)) => continue,
                Ok(Err(e)) => {
                    tracing::error!("looking whom to notify: {e:#}");
                    continue;
                }
                Err(_) => {
                    tracing::error!("looking whom to notify did not finish");
                    continue;
                }
            };
            let app = app.clone();
            tokio::spawn(async move {
                let _place = place;
                let Some(push) = &app.push else { return };
                let all = subs.iter().map(|to| tell(&app, push, &user, to, &channel));
                futures_util::future::join_all(all).await;
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 8291, section 5 and appendix A.
    #[test]
    fn a_message_is_sealed_as_in_the_rfc() {
        let hex = |s: &str| hex::decode(s).unwrap();
        let mine = agreement::PrivateKey::from_private_key(
            &agreement::ECDH_P256,
            &hex("c9f58f89813e9f8e872e71f42aa64e1757c9254dcc62b72ddc010bb4043ea11c"),
        )
        .unwrap();
        let out = seal(
            &hex(
                "042571b2becdfde360551aaf1ed0f4cd366c11cebe555f89bcb7b186a53339173168ece2ebe0185\
                 97bd30479b86e3c8f8eced577ca59187e9246990db682008b0e",
            ),
            &hex("05305932a1c7eabe13b6cec9fda48882"),
            &mine,
            hex("0c6bfaadad67958803092d454676f397").try_into().unwrap(),
            b"When I grow up, I want to be a watermelon\x02".to_vec(),
        )
        .unwrap();
        assert_eq!(
            hex::encode(out),
            "0c6bfaadad67958803092d454676f397000010004104fe33f4ab0dea71914db55823f73b54948f4130\
             6d920732dbb9a59a53286482200e597a7b7bc260ba1c227998580992e93973002f3012a28ae8f06bbb\
             78e5ec0ff297de5b429bba7153d3a4ae0caa091fd425f3b4b5414add8ab37a19c1bbb05cf5cb5b2a2e\
             0562d558635641ec52812c6c8ff42e95ccb86be7cd"
        );
    }

    #[test]
    fn only_a_push_service_is_an_endpoint() {
        for (endpoint, host) in [
            (
                "https://fcm.googleapis.com/fcm/send/a:B_c-d",
                "fcm.googleapis.com",
            ),
            ("https://jmt17.google.com/fcm/send/a", "jmt17.google.com"),
            (
                "https://updates.push.services.mozilla.com/wpush/v2/g",
                "updates.push.services.mozilla.com",
            ),
            ("https://web.push.apple.com/Qa", "web.push.apple.com"),
            (
                "https://wns2-par02p.notify.windows.com/w/?token=B%2b",
                "wns2-par02p.notify.windows.com",
            ),
        ] {
            assert_eq!(place(endpoint).map(|p| p.0), Some(host), "{endpoint}");
        }
        for bad in [
            "",
            "https://",
            "https://fcm.googleapis.com",
            "https://fcm.googleapis.com/",
            "http://fcm.googleapis.com/x",
            "HTTPS://fcm.googleapis.com/x",
            "https://FCM.googleapis.com/x",
            "https://fcm.googleapis.com./x",
            "https://fcm.googleapis.com:443/x",
            "https://fcm.googleapis.com:22/x",
            "https://a@fcm.googleapis.com/x",
            "https://fcm.googleapis.com@127.0.0.1/x",
            "https://fcm.googleapis.com\\@127.0.0.1/x",
            "https://fcm.googleapis.com.evil.example/x",
            "https://evilfcm.googleapis.com/x",
            "https://storage.googleapis.com/x",
            "https://push.apple.com/x",
            "https://.push.apple.com/x",
            "https://a..push.apple.com/x",
            "https://evil.example?.push.apple.com/x",
            "https://evil.example#.push.apple.com/x",
            "https://evilpush.apple.com/x",
            "https://127.0.0.1/x",
            "https://localhost/x",
            "https://[::1]/x",
            "https://fcm.googleapis.com/x y",
            "https://fcm.googleapis.com/x\r\nHost: a",
            "https://fcm.googleapis.com/x#y",
            "https://fcm.googleapis.com/ü",
        ] {
            assert_eq!(place(bad), None, "{bad:?}");
        }
        assert_eq!(
            place(&format!("https://fcm.googleapis.com/{}", "a".repeat(1024))),
            None
        );
    }

    #[test]
    fn nothing_inside_is_reached() {
        for ip in [
            "17.188.143.34",
            "142.250.1.95",
            "172.32.0.1",
            "2a00:1450:4001::5f",
        ] {
            assert!(public(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "0.0.0.0",
            "10.1.2.3",
            "127.0.0.1",
            "169.254.169.254",
            "172.16.0.1",
            "192.168.1.1",
            "192.0.0.1",
            "100.64.0.1",
            "198.18.0.1",
            "198.19.255.255",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "fc00::1",
            "fe80::1",
            "ff02::1",
            "64:ff9b::7f00:1",
            "2002:7f00:1::",
            "2001::1",
            "2001:db8::1",
        ] {
            assert!(!public(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn keys_that_are_none_are_refused_and_every_payload_is_as_long() {
        let browser = agreement::PrivateKey::generate(&agreement::ECDH_P256).unwrap();
        let good = Subscription {
            endpoint: "https://fcm.googleapis.com/fcm/send/a".to_owned(),
            p256dh: B64.encode(browser.compute_public_key().unwrap()),
            auth: B64.encode([7; 16]),
        };
        assert_eq!(good.check(), Ok(()));
        let long = |n: usize| sealed(&good, &"a".repeat(n)).map(|s| s.len());
        assert_eq!(long(24).unwrap(), long(64).unwrap());
        assert!(long(300).is_err());
        let mut off_curve = vec![9; 65];
        off_curve[0] = 4;
        for p256dh in [
            String::new(),
            "!".to_owned(),
            B64.encode([4; 64]),
            B64.encode(off_curve),
        ] {
            let bad = Subscription {
                p256dh,
                ..good.clone()
            };
            assert!(bad.check().is_err(), "{bad:?}");
        }
        for auth in [String::new(), B64.encode([7; 15]), B64.encode([7; 17])] {
            let bad = Subscription {
                auth,
                ..good.clone()
            };
            assert!(bad.check().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_member_waits_with_so_many_messages_and_no_more() {
        let db = Db::in_memory().unwrap();
        let cfg = <Config as clap::Parser>::parse_from(["schatter", "--web-push"]);
        let push = Push::open(&db, &cfg).unwrap();
        // The key is made once.
        assert_eq!(push.public, Push::open(&db, &cfg).unwrap().public);
        for seq in 0..100 {
            push.wait(["u".to_owned()], "c", seq);
        }
        let waiting = locked(&push.waiting);
        assert_eq!(waiting["u"].len(), MAX_WAITING);
        assert_eq!(waiting["u"].last().unwrap().1, 99);
    }
}
