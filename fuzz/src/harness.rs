//! A real server, bound to a random port in this process, with an owner
//! (who claimed it) and a member (who joined with an invite), and real
//! WebSocket clients for them, as in `server/tests/protocol.rs`.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clap::Parser;
use ed25519_dalek::{Signer, SigningKey};
use futures_util::{SinkExt, StreamExt};
use schatter_server::app::App;
use schatter_server::config::Config;
use schatter_server::{Server, auth};
use serde_json::{Value, json};
use tokio::runtime::Runtime;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

pub type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

pub struct Fixture {
    pub rt: Runtime,
    pub addr: SocketAddr,
    pub app: Arc<App>,
    pub server_id: String,
    pub owner: SigningKey,
    pub state: Mutex<State>,
}

/// What the harness knows and keeps between inputs.
pub struct State {
    pub member: SigningKey,
    pub stranger: String,
    pub channels: Vec<String>,
    pub voice: Vec<String>,
    pub msgs: Vec<String>,
}

pub struct Client {
    pub ws: Ws,
    pub key: SigningKey,
    pub id: String,
    /// The last SDP the server sent, for answers that answer something.
    pub server_sdp: Option<String>,
}

pub fn key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

pub fn id_of(key: &SigningKey) -> String {
    hex::encode(key.verifying_key().to_bytes())
}

/// The frame a request answers with: an `error` naming `r`, or anything for
/// which `done` holds.
pub enum Verdict {
    Frame(Value),
    Closed,
}

impl Client {
    pub async fn connect(
        addr: SocketAddr,
        server_id: &mut String,
        key: SigningKey,
        name: &str,
        invite: Option<&str>,
        claim: Option<&str>,
    ) -> Option<(Client, Value)> {
        let mut cfg = WebSocketConfig::default();
        cfg.max_message_size = Some(64 << 20);
        cfg.max_frame_size = Some(64 << 20);
        let (ws, _) = tokio_tungstenite::connect_async_with_config(
            format!("ws://{addr}/ws"),
            Some(cfg),
            false,
        )
        .await
        .ok()?;
        let id = id_of(&key);
        let mut c = Client {
            ws,
            key,
            id,
            server_sdp: None,
        };
        let nonce = auth::random_hex::<32>();
        c.send(&json!({"t": "hello", "nonce": nonce}).to_string())
            .await;
        let challenge = c.recv().await?;
        let sid = challenge["server"]["id"].as_str()?.to_owned();
        let server_nonce = challenge["nonce"].as_str()?.to_owned();
        assert!(auth::verify(
            &sid,
            &auth::server_proof_payload(&nonce, &server_nonce),
            challenge["sig"].as_str()?,
        ));
        let host = addr.to_string();
        let sig = hex::encode(
            c.key
                .sign(auth::auth_payload(&sid, &host, &server_nonce).as_bytes())
                .to_bytes(),
        );
        *server_id = sid;
        c.send(
            &json!({
                "t": "auth", "user": c.id, "sig": sig, "name": name,
                "host": host, "invite": invite, "claim": claim,
            })
            .to_string(),
        )
        .await;
        let verdict = c.recv().await?;
        Some((c, verdict))
    }

    pub async fn send(&mut self, text: &str) -> bool {
        if tracing() {
            eprintln!(">> {} {}", &self.id[..8], cut(text, 600));
        }
        self.ws.send(Message::Text(text.into())).await.is_ok()
    }

    /// Next JSON frame; `None` once the connection is over.
    pub async fn recv(&mut self) -> Option<Value> {
        loop {
            match self.ws.next().await? {
                Ok(Message::Text(t)) => {
                    let v: Value = serde_json::from_str(t.as_str())
                        .unwrap_or_else(|e| panic!("server sent invalid JSON ({e}): {t}"));
                    if tracing() {
                        eprintln!("<< {} {}", &self.id[..8], cut(&v.to_string(), 400));
                    }
                    if let Some(sdp) = v["sdp"].as_str() {
                        self.server_sdp = Some(sdp.to_owned());
                    }
                    return Some(v);
                }
                Ok(Message::Close(_)) | Err(_) => return None,
                Ok(_) => {}
            }
        }
    }

    /// Reads until `want` says a frame is the one.
    pub async fn until(&mut self, want: impl Fn(&Value) -> bool) -> Verdict {
        loop {
            match self.recv().await {
                Some(v) if want(&v) => return Verdict::Frame(v),
                Some(_) => {}
                None => return Verdict::Closed,
            }
        }
    }

    pub fn sign(&self, payload: &str) -> String {
        hex::encode(self.key.sign(payload.as_bytes()).to_bytes())
    }

    /// Signs and sends an action; returns its id.
    pub async fn act(&mut self, server_id: &str, act: Value) -> String {
        let id = auth::random_hex::<10>();
        let ts = crate::frames::now_ms();
        let act = act.to_string();
        let sig = self.sign(&auth::act_payload(server_id, &id, ts, &act));
        self.send(&json!({"t": "act", "id": id, "ts": ts, "act": act, "sig": sig}).to_string())
            .await;
        id
    }

    pub async fn invite(&mut self, server_id: &str) -> Option<String> {
        self.act(server_id, json!({"k": "invite_create"})).await;
        match self
            .until(|v| v["t"] == "invite" || v["t"] == "error")
            .await
        {
            Verdict::Frame(v) => v["code"].as_str().map(str::to_owned),
            Verdict::Closed => None,
        }
    }
}

pub fn channels_of(ready: &Value) -> Vec<String> {
    channels_where(ready, |_| true)
}

pub fn voice_of(ready: &Value) -> Vec<String> {
    channels_where(ready, |c| c["kind"] == "voice")
}

fn channels_where(ready: &Value, keep: impl Fn(&Value) -> bool) -> Vec<String> {
    ready["channels"]
        .as_array()
        .map(|l| {
            l.iter()
                .filter(|c| keep(c))
                .filter_map(|c| c["id"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

impl Fixture {
    /// Starts the server, claims it and lets a member in.
    pub fn start(extra: &[&str]) -> Fixture {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("schatter-fuzz-{}", auth::random_hex::<8>()));
        let mut args = vec![
            "schatter".to_owned(),
            "--listen=127.0.0.1:0".to_owned(),
            "--voice-port=0".to_owned(),
            "--voice-ip=127.0.0.1".to_owned(),
            format!("--data-dir={}", dir.display()),
            "--max-connects-per-minute=0".to_owned(),
            "--max-connections-per-ip=0".to_owned(),
            "--upload-daily-mb=1000000".to_owned(),
            "--text-daily-kb=0".to_owned(),
        ];
        // A new server starts in guest mode, in which the member would see
        // next to nothing.
        if !extra.iter().any(|a| a.starts_with("--guest-mode")) {
            args.push("--guest-mode=off".to_owned());
        }
        args.extend(extra.iter().map(|s| (*s).to_owned()));
        let (addr, claim, app) = rt.block_on(async {
            let server = Server::bind(Config::parse_from(args)).await.unwrap();
            let addr = server.addr;
            let claim = server.claim_token.clone().unwrap();
            let app = server.app.clone();
            tokio::spawn(server.serve(std::future::pending()));
            (addr, claim, app)
        });
        let owner = key(1);
        let member = key(2);
        let mut server_id = String::new();
        let (channels, voice) = rt.block_on(async {
            let (mut o, ready) = Client::connect(
                addr,
                &mut server_id,
                owner.clone(),
                "Owner",
                None,
                Some(&claim),
            )
            .await
            .expect("owner connects");
            assert_eq!(ready["t"], "ready", "{ready}");
            let channels = (channels_of(&ready), voice_of(&ready));
            // Tables are off unless switched on; on, so that `table_*`
            // frames get further than the switch.
            o.act(&server_id, json!({"k": "tables", "on": true})).await;
            let code = o.invite(&server_id).await.expect("an invite");
            let (_, ready) = Client::connect(
                addr,
                &mut server_id,
                member.clone(),
                "Member",
                Some(&code),
                None,
            )
            .await
            .expect("member connects");
            assert_eq!(ready["t"], "ready", "{ready}");
            channels
        });
        Fixture {
            rt,
            addr,
            app,
            server_id,
            owner,
            state: Mutex::new(State {
                member,
                stranger: id_of(&key(3)),
                channels,
                voice,
                msgs: Vec::new(),
            }),
        }
    }

    /// Connects the owner, and the member, letting the member in again
    /// (unbanned, with a new invite, or as a new identity) if an earlier
    /// input took them out. Refreshes the channel list.
    pub async fn connect_both(&self) -> (Client, Option<Client>) {
        let mut sid = String::new();
        let (mut owner, ready) =
            Client::connect(self.addr, &mut sid, self.owner.clone(), "Owner", None, None)
                .await
                .expect("the owner can always connect");
        assert_eq!(ready["t"], "ready", "the owner was refused: {ready}");
        let member_key = self.state.lock().unwrap().member.clone();
        let mut member = None;
        for attempt in 0..3u8 {
            let invite = if attempt == 0 {
                None
            } else {
                let id = id_of(&member_key);
                owner
                    .act(&self.server_id, json!({"k": "unban", "user": id}))
                    .await;
                owner.invite(&self.server_id).await
            };
            let key = if attempt == 2 {
                // A fresh identity: the old one may be beyond repair.
                let k = SigningKey::from_bytes(&auth::random_bytes::<32>());
                self.state.lock().unwrap().member = k.clone();
                k
            } else {
                member_key.clone()
            };
            if let Some((c, v)) =
                Client::connect(self.addr, &mut sid, key, "Member", invite.as_deref(), None).await
                && v["t"] == "ready"
            {
                member = Some(c);
                break;
            }
        }
        let channels = channels_of(&ready);
        let mut st = self.state.lock().unwrap();
        if !channels.is_empty() {
            st.channels = channels;
        }
        st.voice = voice_of(&ready);
        (owner, member)
    }
}

/// Watches over an input: if it takes longer than `limit` in real time,
/// the process aborts with `what` (libFuzzer then keeps the input as a
/// crash). Dropped when the input is done.
///
/// Counted in sleeps, not with a timed wait: std's timed waits take an
/// absolute deadline from the (shifted) monotonic clock and hand it to the
/// kernel, which would wait the offset as well.
pub struct Watchdog(Arc<std::sync::atomic::AtomicBool>);

impl Watchdog {
    pub fn new(limit: Duration, what: String) -> Watchdog {
        use std::sync::atomic::Ordering;
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let seen = done.clone();
        std::thread::spawn(move || {
            let step = Duration::from_millis(50);
            let mut waited = Duration::ZERO;
            while !seen.load(Ordering::SeqCst) {
                if waited >= limit {
                    eprintln!("HANG: {what} did not finish in {limit:?}");
                    std::process::abort();
                }
                std::thread::sleep(step);
                waited += step;
            }
        });
        Watchdog(done)
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// The start of an input's description, cut at a character boundary.
pub fn describe(input: &impl std::fmt::Debug) -> String {
    cut(&format!("{input:?}"), 4000).to_owned()
}

/// At most `n` bytes of `s`, cut at a character boundary.
pub fn cut(s: &str, n: usize) -> &str {
    let mut at = s.len().min(n);
    while !s.is_char_boundary(at) {
        at -= 1;
    }
    &s[..at]
}

/// Whether `SCHATTER_FUZZ_TRACE` is set: the targets then print what they
/// send and what comes back, for triage.
pub fn tracing() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("SCHATTER_FUZZ_TRACE").is_some())
}
