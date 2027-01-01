//! End-to-end protocol tests: a real server on a random port, real WebSocket
//! clients with real keys.

// Tests may end on what they did not expect; the code they test may not.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;
use std::time::Duration;

use clap::Parser;
use ed25519_dalek::{Signer, SigningKey};
use futures_util::{SinkExt, StreamExt};
use schatter_server::config::Config;
use schatter_server::{Server, auth};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

struct TestServer {
    addr: SocketAddr,
    claim: String,
    dir: std::path::PathBuf,
}

/// The servers this test binary runs, by data directory: a directory is
/// one server's at a time, so a test that starts a second one in it stops
/// the first ([`stop`]), as a restart does.
static RUNNING: std::sync::Mutex<Vec<Running>> = std::sync::Mutex::new(Vec::new());

/// A data directory, what stops the server in it, and its task.
type Running = (
    std::path::PathBuf,
    tokio::sync::oneshot::Sender<()>,
    tokio::task::JoinHandle<()>,
);

/// Serves `server`, whose data directory is `dir`, until [`stop`].
fn serving(server: Server, dir: &std::path::Path) {
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        let _ = server
            .serve(async move {
                // Dropped without a word (the test ended): serve on.
                if stopped.await.is_err() {
                    std::future::pending::<()>().await;
                }
            })
            .await;
    });
    RUNNING.lock().unwrap().push((dir.to_owned(), stop, task));
}

/// Stops the server running in `dir`, if this test started one, and waits
/// until it has let go of the directory.
async fn stop(dir: &std::path::Path) {
    let found = {
        let mut running = RUNNING.lock().unwrap();
        running
            .iter()
            .position(|(d, _, _)| d == dir)
            .map(|at| running.swap_remove(at))
    };
    if let Some((_, stop, task)) = found {
        let _ = stop.send(());
        let _ = task.await;
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn start(extra_args: &[&str]) -> TestServer {
    let dir = std::env::temp_dir().join(format!("schatter-test-{}", auth::random_hex::<8>()));
    start_in(dir, extra_args).await
}

async fn start_in(dir: std::path::PathBuf, extra_args: &[&str]) -> TestServer {
    start_as(config_in(&dir, extra_args), dir).await.0
}

fn config_in(dir: &std::path::Path, extra_args: &[&str]) -> Config {
    let mut args = vec![
        "schatter".to_owned(),
        "--listen=127.0.0.1:0".to_owned(),
        "--voice-port=0".to_owned(),
        "--voice-ip=127.0.0.1".to_owned(),
        format!("--data-dir={}", dir.display()),
    ];
    // Guest mode is what a new server starts with; most tests are about a
    // server on which whoever joins sees the channels.
    if !extra_args.iter().any(|a| a.starts_with("--guest-mode")) {
        args.push("--guest-mode=off".to_owned());
    }
    args.extend(extra_args.iter().map(|s| (*s).to_owned()));
    Config::parse_from(args)
}

/// The server, and what it runs on.
async fn start_as(
    cfg: Config,
    dir: std::path::PathBuf,
) -> (TestServer, std::sync::Arc<schatter_server::app::App>) {
    let server = Server::bind(cfg).await.unwrap();
    let addr = server.addr;
    let claim = server.claim_token.clone().unwrap();
    let app = server.app.clone();
    serving(server, dir.as_ref());
    (TestServer { addr, claim, dir }, app)
}

struct Client {
    ws: Ws,
    key: SigningKey,
    id: String,
    server_id: String,
}

#[derive(Default)]
struct Join<'a> {
    name: &'a str,
    invite: Option<&'a str>,
    claim: Option<&'a str>,
    host: Option<&'a str>,
    /// What the connection carries as X-Forwarded-For.
    forwarded: Option<&'a [u8]>,
}

impl Client {
    /// Runs the handshake. Returns the client and the server's verdict
    /// (`ready` or `error`).
    async fn connect(server: &TestServer, key: SigningKey, join: Join<'_>) -> (Client, Value) {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
        use tokio_tungstenite::tungstenite::http::HeaderValue;
        let url = format!("ws://{}/ws", server.addr);
        let mut request = url.into_client_request().unwrap();
        if let Some(forwarded) = join.forwarded {
            let value = HeaderValue::from_bytes(forwarded).unwrap();
            request.headers_mut().insert("x-forwarded-for", value);
        }
        let (ws, _) = tokio_tungstenite::connect_async(request).await.unwrap();
        let id = hex::encode(key.verifying_key().to_bytes());
        let mut client = Client {
            ws,
            key,
            id,
            server_id: String::new(),
        };

        let client_nonce = auth::random_hex::<32>();
        client
            .send(json!({"t": "hello", "nonce": client_nonce}))
            .await;
        let challenge = client.recv().await;
        assert_eq!(challenge["t"], "challenge");
        let server_id = challenge["server"]["id"].as_str().unwrap().to_owned();
        let server_nonce = challenge["nonce"].as_str().unwrap();
        // The server must prove possession of its key.
        assert!(auth::verify(
            &server_id,
            &auth::server_proof_payload(&client_nonce, server_nonce),
            challenge["sig"].as_str().unwrap(),
        ));

        let host = join
            .host
            .map(str::to_owned)
            .unwrap_or_else(|| server.addr.to_string());
        let sig = client.sign(&auth::auth_payload(&server_id, &host, server_nonce));
        client.server_id = server_id;
        client
            .send(json!({
                "t": "auth", "user": client.id, "sig": sig, "name": join.name,
                "host": host, "invite": join.invite, "claim": join.claim,
            }))
            .await;
        let verdict = client.recv().await;
        (client, verdict)
    }

    fn sign(&self, payload: &str) -> String {
        hex::encode(self.key.sign(payload.as_bytes()).to_bytes())
    }

    async fn send(&mut self, value: Value) {
        self.ws
            .send(Message::Text(value.to_string().into()))
            .await
            .unwrap();
    }

    async fn recv(&mut self) -> Value {
        loop {
            let msg = tokio::time::timeout(Duration::from_secs(5), self.ws.next())
                .await
                .expect("timed out waiting for a frame")
                .expect("connection closed")
                .unwrap();
            if let Message::Text(text) = msg {
                return serde_json::from_str(text.as_str()).unwrap();
            }
        }
    }

    /// Next frame of type `t`, skipping unrelated broadcasts.
    async fn recv_t(&mut self, t: &str) -> Value {
        loop {
            let value = self.recv().await;
            if value["t"] == t {
                return value;
            }
        }
    }

    async fn say(&mut self, channel: &str, id: &str, content: &str) {
        let ts = 1_700_000_000_000i64;
        let sig = self.sign(&auth::message_payload(
            &self.server_id,
            channel,
            id,
            ts,
            content,
        ));
        self.send(json!({
            "t": "send", "channel": channel, "id": id, "ts": ts, "content": content, "sig": sig,
        }))
        .await;
    }
}

impl Client {
    /// Sends a signed action and returns its id.
    async fn act(&mut self, act: Value) -> String {
        let id = auth::random_hex::<10>();
        let ts = 1_700_000_000_000i64;
        let act = act.to_string();
        let sig = self.sign(&auth::act_payload(&self.server_id, &id, ts, &act));
        self.send(json!({"t": "act", "id": id, "ts": ts, "act": act, "sig": sig}))
            .await;
        id
    }
}

fn new_key() -> SigningKey {
    SigningKey::from_bytes(&auth::random_bytes::<32>())
}

fn channel_id(ready: &Value, kind: &str) -> String {
    ready["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["kind"] == kind)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn claim_invite_chat_and_permissions() {
    let server = start(&[]).await;

    // Nobody gets in without an invite or the claim token.
    let (_, verdict) = Client::connect(
        &server,
        new_key(),
        Join {
            name: "Mallory",
            ..Default::default()
        },
    )
    .await;
    assert_eq!(verdict["code"], "invite_required");

    let (_, verdict) = Client::connect(
        &server,
        new_key(),
        Join {
            name: "Mallory",
            claim: Some("wrong-token"),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(verdict["code"], "forbidden");

    // The claim token makes the first user the owner.
    let owner_key = new_key();
    let (mut owner, ready) = Client::connect(
        &server,
        owner_key.clone(),
        Join {
            name: "Olivia",
            claim: Some(&server.claim),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(ready["t"], "ready");
    assert_eq!(ready["me"]["role"], "owner");
    assert_eq!(ready["me"]["name"], "Olivia");
    let general = channel_id(&ready, "text");

    // ...and works exactly once.
    let (_, verdict) = Client::connect(
        &server,
        new_key(),
        Join {
            name: "Mallory",
            claim: Some(&server.claim),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(verdict["code"], "forbidden");

    // Single-use invite.
    owner
        .act(json!({"k": "invite_create", "max_uses": 1}))
        .await;
    let code = owner.recv_t("invite").await["code"]
        .as_str()
        .unwrap()
        .to_owned();

    let (mut guest, ready) = Client::connect(
        &server,
        new_key(),
        Join {
            name: "Gus",
            invite: Some(&code),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(ready["t"], "ready");
    assert_eq!(ready["me"]["role"], "member");
    assert_eq!(ready["members"].as_array().unwrap().len(), 2);

    let (_, verdict) = Client::connect(
        &server,
        new_key(),
        Join {
            name: "Late",
            invite: Some(&code),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(verdict["code"], "invite_required");

    // The owner sees the guest come online.
    let joined = owner.recv_t("member").await;
    assert_eq!(joined["member"]["name"], "Gus");
    assert_eq!(joined["member"]["online"], true);

    // A signed message reaches everyone, with the signature intact.
    owner
        .say(&general, "msg0000000000000001", "hello\nworld")
        .await;
    for client in [&mut owner, &mut guest] {
        let m = client.recv_t("message").await["m"].clone();
        assert_eq!(m["content"], "hello\nworld");
        assert_eq!(
            m["author"],
            hex::encode(owner_key.verifying_key().to_bytes())
        );
        let payload = auth::message_payload(
            &client.server_id,
            &general,
            "msg0000000000000001",
            m["ts"].as_i64().unwrap(),
            "hello\nworld",
        );
        assert!(auth::verify(
            m["author"].as_str().unwrap(),
            &payload,
            m["sig"].as_str().unwrap()
        ));
    }

    // A message whose signature does not match its content is refused.
    let sig = guest.sign(&auth::message_payload(
        &guest.server_id,
        &general,
        "msg0000000000000002",
        1,
        "what I signed",
    ));
    guest
        .send(json!({
            "t": "send", "channel": general, "id": "msg0000000000000002", "ts": 1,
            "content": "what the server got", "sig": sig,
        }))
        .await;
    let err = guest.recv_t("error").await;
    assert_eq!(err["code"], "bad_signature");
    assert_eq!(err["ref"], "msg0000000000000002");

    // Replaying a message id is refused.
    owner
        .say(&general, "msg0000000000000001", "hello\nworld")
        .await;
    assert_eq!(owner.recv_t("error").await["code"], "bad_request");

    // History returns what was said.
    guest
        .send(json!({"t": "history", "channel": general}))
        .await;
    let history = guest.recv_t("history").await;
    assert_eq!(history["more"], false);
    let messages = history["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["id"], "msg0000000000000001");

    // Members cannot administrate; owners can.
    guest
        .act(json!({"k": "channel_create", "name": "mine", "kind": "text"}))
        .await;
    assert_eq!(guest.recv_t("error").await["code"], "forbidden");

    owner
        .act(json!({"k": "channel_create", "name": "  Gaming  ", "kind": "voice"}))
        .await;
    let created = guest.recv_t("channel").await;
    assert_eq!(created["channel"]["name"], "Gaming");
    assert_eq!(created["channel"]["kind"], "voice");

    // Promotion takes effect immediately.
    owner
        .act(json!({"k": "role", "user": guest.id, "role": "admin"}))
        .await;
    assert_eq!(guest.recv_t("member").await["member"]["role"], "admin");
    guest
        .act(json!({"k": "channel_create", "name": "mine", "kind": "text"}))
        .await;
    assert_eq!(guest.recv_t("channel").await["channel"]["name"], "mine");

    // Going offline is announced.
    drop(guest);
    loop {
        let update = owner.recv_t("member").await;
        assert_eq!(update["member"]["name"], "Gus");
        if update["member"]["online"] == false {
            break;
        }
    }
}

#[tokio::test]
async fn identity_persists_and_open_servers_need_no_invite() {
    let server = start(&["--open"]).await;
    let key = new_key();

    let (first, ready) = Client::connect(
        &server,
        key.clone(),
        Join {
            name: "Ada",
            ..Default::default()
        },
    )
    .await;
    assert_eq!(ready["t"], "ready");
    assert_eq!(ready["server"]["open"], true);
    drop(first);

    // Same key later: recognised as the same member, name is kept.
    let (_again, ready) = Client::connect(
        &server,
        key,
        Join {
            name: "Someone else",
            ..Default::default()
        },
    )
    .await;
    assert_eq!(ready["me"]["name"], "Ada");
    assert_eq!(ready["members"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn login_is_bound_to_the_public_host() {
    let server = start(&["--open", "--public-url=https://chat.example.org"]).await;

    // A signature made for another host (e.g. harvested by a rogue server
    // relaying the handshake) is useless here.
    let (_, verdict) = Client::connect(
        &server,
        new_key(),
        Join {
            name: "Ada",
            host: Some("evil.example.net"),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(verdict["code"], "bad_signature");

    let (_, verdict) = Client::connect(
        &server,
        new_key(),
        Join {
            name: "Ada",
            host: Some("chat.example.org"),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(verdict["t"], "ready");
}

#[tokio::test]
async fn voice_membership_is_tracked_and_cleaned_up() {
    let server = start(&["--open"]).await;
    let (mut a, ready) = Client::connect(
        &server,
        new_key(),
        Join {
            name: "A",
            ..Default::default()
        },
    )
    .await;
    let lounge = channel_id(&ready, "voice");
    let (mut b, _) = Client::connect(
        &server,
        new_key(),
        Join {
            name: "B",
            ..Default::default()
        },
    )
    .await;

    // Text channels cannot be joined as voice.
    let general = channel_id(&ready, "text");
    a.send(json!({"t": "voice_join", "channel": general, "sdp": "x"}))
        .await;
    assert_eq!(a.recv_t("error").await["code"], "not_found");

    // Screens can only be shared or watched from inside a voice channel.
    a.send(json!({"t": "screen_start", "audio": true})).await;
    assert_eq!(a.recv_t("error").await["code"], "bad_request");
    a.send(json!({"t": "screen_watch", "user": b.id, "watch": true}))
        .await;
    assert_eq!(a.recv_t("error").await["code"], "not_found");

    // A garbage offer is refused before anyone hears of a join (fix-03,
    // R04-6): not announced as a join and a leave.
    a.send(json!({"t": "voice_join", "channel": lounge, "sdp": "not sdp"}))
        .await;
    let refused = a.recv_t("error").await;
    assert_eq!(refused["code"], "bad_request", "{refused}");
    assert_eq!(refused["ref"], "voice_join", "{refused}");
    b.expect_no("voice_state").await;
    a.expect_no("voice_closed").await;

    // So is a real offer that names four hundred streams of its own: more
    // than a connection has sections for, and each one named would be kept.
    let mut greedy = include_str!("fixtures/chrome_offer.sdp").to_owned();
    for n in 0..400 {
        greedy.push_str(&format!("a=ssrc:{} cname:x\r\n", 5000 + n));
    }
    a.send(json!({"t": "voice_join", "channel": lounge, "sdp": greedy}))
        .await;
    assert_eq!(
        a.recv_t("voice_closed").await["reason"],
        "negotiation_failed"
    );
    // The offer without them is taken.
    a.send(json!({"t": "voice_join", "channel": lounge,
                  "sdp": include_str!("fixtures/chrome_offer.sdp")}))
        .await;
    a.recv_t("voice_answer").await;
}

/// Built-in HTTPS: a real TLS 1.3 handshake against the self-signed mode,
/// checking that the hybrid post-quantum key exchange is what gets negotiated.
#[tokio::test]
async fn https_negotiates_post_quantum_key_exchange() {
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_rustls::rustls::pki_types::pem::PemObject;
    use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName};
    use tokio_rustls::rustls::{self, ClientConfig, RootCertStore};

    let server = start(&["--open", "--tls-self-signed"]).await;

    // Trust exactly the certificate the server generated for itself.
    let mut roots = RootCertStore::empty();
    for cert in CertificateDer::pem_file_iter(server.dir.join("tls/cert.pem")).unwrap() {
        roots.add(cert.unwrap()).unwrap();
    }
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();

    let tcp = tokio::net::TcpStream::connect(server.addr).await.unwrap();
    let mut tls = tokio_rustls::TlsConnector::from(Arc::new(config))
        .connect(ServerName::try_from("localhost").unwrap(), tcp)
        .await
        .expect("TLS handshake");

    let (_, conn) = tls.get_ref();
    assert_eq!(
        conn.protocol_version(),
        Some(rustls::ProtocolVersion::TLSv1_3)
    );
    assert_eq!(
        conn.negotiated_key_exchange_group().unwrap().name(),
        rustls::NamedGroup::X25519MLKEM768
    );

    tls.write_all(b"GET /api/info HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut response = String::new();
    tls.read_to_string(&mut response).await.ok();
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.contains("\"open\":true"));
}

/// A client that has nothing newer than TLS 1.2 is refused: over that, the
/// key exchange would be one a recording can be opened with later.
#[tokio::test]
async fn https_refuses_a_client_that_offers_only_tls_1_2() {
    use std::sync::Arc;
    use tokio_rustls::rustls::pki_types::pem::PemObject;
    use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName};
    use tokio_rustls::rustls::{self, ClientConfig, RootCertStore};

    let server = start(&["--open", "--tls-self-signed"]).await;
    let mut roots = RootCertStore::empty();
    for cert in CertificateDer::pem_file_iter(server.dir.join("tls/cert.pem")).unwrap() {
        roots.add(cert.unwrap()).unwrap();
    }
    let handshake = async |versions: &[&'static rustls::SupportedProtocolVersion]| {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = ClientConfig::builder_with_provider(provider)
            .with_protocol_versions(versions)
            .unwrap()
            .with_root_certificates(roots.clone())
            .with_no_client_auth();
        let tcp = tokio::net::TcpStream::connect(server.addr).await.unwrap();
        tokio_rustls::TlsConnector::from(Arc::new(config))
            .connect(ServerName::try_from("localhost").unwrap(), tcp)
            .await
    };

    let refused = handshake(&[&rustls::version::TLS12])
        .await
        .expect_err("a TLS 1.2 handshake must not complete");
    // Refused for the version, not for anything else about this client.
    assert!(refused.to_string().contains("ProtocolVersion"), "{refused}");
    // The same client, offering 1.3 as well, gets in.
    handshake(&[&rustls::version::TLS12, &rustls::version::TLS13])
        .await
        .expect("TLS handshake");
}

/// Logs a new identity in over the server's own HTTPS, with a login signed
/// for `host`, as a browser makes it that opened the page there. Returns
/// the server's verdict.
async fn login_over_https(server: &TestServer, host: &str) -> Value {
    use std::sync::Arc;
    use tokio_rustls::rustls::pki_types::pem::PemObject;
    use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName};
    use tokio_rustls::rustls::{self, ClientConfig, RootCertStore};

    let mut roots = RootCertStore::empty();
    for cert in CertificateDer::pem_file_iter(server.dir.join("tls/cert.pem")).unwrap() {
        roots.add(cert.unwrap()).unwrap();
    }
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let tcp = tokio::net::TcpStream::connect(server.addr).await.unwrap();
    let tls = tokio_rustls::TlsConnector::from(Arc::new(config))
        .connect(ServerName::try_from("localhost").unwrap(), tcp)
        .await
        .expect("TLS handshake");
    let (mut ws, _) = tokio_tungstenite::client_async("ws://localhost/ws", tls)
        .await
        .unwrap();
    let next = async |ws: &mut tokio_tungstenite::WebSocketStream<_>, frame: Value| -> Value {
        ws.send(Message::Text(frame.to_string().into()))
            .await
            .unwrap();
        loop {
            let msg = tokio::time::timeout(Duration::from_secs(5), ws.next())
                .await
                .expect("timed out waiting for a frame")
                .expect("connection closed")
                .unwrap();
            if let Message::Text(text) = msg {
                return serde_json::from_str(text.as_str()).unwrap();
            }
        }
    };

    let key = new_key();
    let nonce = auth::random_hex::<32>();
    let challenge = next(&mut ws, json!({"t": "hello", "nonce": nonce})).await;
    assert_eq!(challenge["t"], "challenge");
    let server_id = challenge["server"]["id"].as_str().unwrap();
    let payload = auth::auth_payload(server_id, host, challenge["nonce"].as_str().unwrap());
    let auth = json!({
        "t": "auth", "user": hex::encode(key.verifying_key().to_bytes()),
        "sig": hex::encode(key.sign(payload.as_bytes()).to_bytes()),
        "name": "Ada", "host": host,
    });
    next(&mut ws, auth).await
}

/// `--domain` takes several names. The certificate is for all of them, so
/// people arrive through all of them, and a login made at any of them is a
/// login to this server. One made anywhere else is still worth nothing here.
#[tokio::test]
async fn a_login_is_taken_through_each_of_the_server_s_domains() {
    let domains = "--domain=one.example,two.example";
    let server = start(&["--open", "--tls-self-signed", domains]).await;
    let port = server.addr.port();
    for own in ["one.example", "two.example", "TWO.example"] {
        let verdict = login_over_https(&server, &format!("{own}:{port}")).await;
        assert_eq!(verdict["t"], "ready", "{own}: {verdict}");
    }
    for other in [
        format!("three.example:{port}"),
        format!("two.example.evil.example:{port}"),
        // Its name, on a port it is not reached at.
        "two.example".to_owned(),
        format!("two.example:{}", port.wrapping_add(1)),
        format!("localhost:{port}"),
    ] {
        let verdict = login_over_https(&server, &other).await;
        assert_eq!(verdict["code"], "bad_signature", "{other}: {verdict}");
    }

    // A public URL that is none of the domains is the one address there is.
    let url = "--public-url=https://chat.example";
    let server = start(&["--open", "--tls-self-signed", domains, url]).await;
    let verdict = login_over_https(&server, "chat.example").await;
    assert_eq!(verdict["t"], "ready", "{verdict}");
    for other in ["one.example", "two.example"] {
        let verdict = login_over_https(&server, other).await;
        assert_eq!(verdict["code"], "bad_signature", "{other}: {verdict}");
    }
}

#[tokio::test]
async fn signed_actions_leaving_and_message_metadata() {
    let server = start(&[]).await;
    let (mut owner, ready) = Client::connect(
        &server,
        new_key(),
        Join {
            name: "Olivia",
            claim: Some(&server.claim),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(ready["t"], "ready");
    let features = ready["server"]["features"].as_array().unwrap();
    assert!(features.contains(&json!("act")) && features.contains(&json!("msg2")));
    assert_eq!(ready["server"]["limits"]["content"], 4000);
    // What a client must stay below with a screen share (`--screen-max-mbit`).
    assert_eq!(ready["server"]["limits"]["screen_mbit"], 20);
    assert!(features.contains(&json!("codecs")));
    let text = channel_id(&ready, "text");

    // A signed action is applied and acknowledged; repeating it is not
    // applied twice.
    let id = owner
        .act(json!({"k": "channel_create", "name": "plans", "kind": "text"}))
        .await;
    assert_eq!(owner.recv_t("acted").await["id"], id.as_str());
    assert_eq!(owner.recv_t("channel").await["channel"]["name"], "plans");

    // An action signed for something else is refused, and so is one this
    // server does not know.
    let act = json!({"k": "server_update", "name": "Mine"}).to_string();
    let sig = owner.sign(&auth::act_payload(
        &owner.server_id,
        "aaaaaaaaaaaaaaaaaaaa",
        1,
        &act,
    ));
    owner
        .send(json!({"t": "act", "id": "bbbbbbbbbbbbbbbbbbbb", "ts": 1, "act": act, "sig": sig}))
        .await;
    let error = owner.recv_t("error").await;
    assert_eq!(error["code"], "bad_signature");
    assert_eq!(error["ref"], "bbbbbbbbbbbbbbbbbbbb");
    owner.act(json!({"k": "from_the_future"})).await;
    assert_eq!(owner.recv_t("error").await["code"], "unsupported");
    // The owner cannot walk away from the server.
    owner.act(json!({"k": "leave"})).await;
    assert_eq!(owner.recv_t("error").await["code"], "bad_request");

    owner
        .act(json!({"k": "invite_create", "max_uses": 1}))
        .await;
    let code = owner.recv_t("invite").await["code"]
        .as_str()
        .unwrap()
        .to_owned();
    let member_key = new_key();
    let (mut member, ready) = Client::connect(
        &server,
        member_key.clone(),
        Join {
            name: "Mia",
            invite: Some(&code),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(ready["t"], "ready");
    // Members may not administrate, signed or not.
    member.act(json!({"k": "channel_delete", "id": text})).await;
    assert_eq!(member.recv_t("error").await["code"], "forbidden");

    // A message with metadata is signed over both and comes back unchanged.
    let meta = r#"{"x": [1,  2]}"#;
    let ts = 1_700_000_000_000i64;
    let sig = member.sign(&auth::message_payload_v2(
        &member.server_id,
        &text,
        "metametametameta",
        ts,
        meta,
        "with meta",
    ));
    let frame = json!({
        "t": "send", "channel": text, "id": "metametametameta", "ts": ts,
        "content": "with meta", "meta": meta, "sig": sig,
    });
    member.send(frame.clone()).await;
    let got = owner.recv_t("message").await;
    assert_eq!(got["m"]["meta"], meta);
    assert_eq!(got["m"]["sig"], sig.as_str());
    // The version 1 signature of the same text does not cover the metadata.
    let v1 = member.sign(&auth::message_payload(
        &member.server_id,
        &text,
        "metametametametb",
        ts,
        "with meta",
    ));
    let mut forged = frame.clone();
    forged["id"] = json!("metametametametb");
    forged["sig"] = json!(v1);
    member.send(forged).await;
    assert_eq!(member.recv_t("error").await["code"], "bad_signature");
    // Keys the server checks are refused when they are wrong.
    let mut early = frame;
    early["id"] = json!("metametametametc");
    early["meta"] = json!(r#"{"files":[]}"#);
    member.send(early).await;
    assert_eq!(member.recv_t("error").await["code"], "bad_request");
    member.say(&text, "plainplainplainp", "plain").await;
    assert!(owner.recv_t("message").await["m"].get("meta").is_none());

    // Leaving: acknowledged, announced, and the connection ends.
    let id = member.act(json!({"k": "leave"})).await;
    assert_eq!(member.recv_t("acted").await["id"], id.as_str());
    let gone = loop {
        let frame = owner.recv_t("member").await;
        if frame["member"]["gone"] == true {
            break frame;
        }
    };
    assert_eq!(gone["member"]["id"], member.id.as_str());
    let closed = tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(Ok(frame)) = member.ws.next().await {
            if frame.is_close() {
                break;
            }
        }
    })
    .await;
    assert!(
        closed.is_ok(),
        "the server ends the connection of someone who left"
    );

    // Their messages keep a name; they are not a member, and the used-up
    // invite does not let them back in.
    owner
        .send(json!({"t": "members_get", "ids": [member.id, owner.id, "nonsense"]}))
        .await;
    let names = owner.recv_t("members").await;
    let names = names["members"].as_array().unwrap();
    assert_eq!(names.len(), 2);
    let left = names
        .iter()
        .find(|m| m["id"] == member.id.as_str())
        .unwrap();
    assert_eq!(
        (left["name"].as_str(), left["gone"].as_bool()),
        (Some("Mia"), Some(true))
    );
    let (_, verdict) = Client::connect(
        &server,
        member_key.clone(),
        Join {
            name: "Mia",
            invite: Some(&code),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(verdict["code"], "invite_required");

    // A new invite brings them back as a member.
    owner.act(json!({"k": "invite_create"})).await;
    let code = owner.recv_t("invite").await["code"]
        .as_str()
        .unwrap()
        .to_owned();
    let (_, ready) = Client::connect(
        &server,
        member_key,
        Join {
            name: "Mia again",
            invite: Some(&code),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(ready["me"]["name"], "Mia again");
    assert_eq!(ready["members"].as_array().unwrap().len(), 2);
}

/// Claims the server and lets `names` in through one invite.
async fn server_with(names: &[&str]) -> (TestServer, Client, Value, Vec<Client>) {
    server_with_args(&[], names).await
}

async fn server_with_args(
    args: &[&str],
    names: &[&str],
) -> (TestServer, Client, Value, Vec<Client>) {
    let server = start(args).await;
    let (owner, ready, others) = people_at(&server, names).await;
    (server, owner, ready, others)
}

async fn people_at(server: &TestServer, names: &[&str]) -> (Client, Value, Vec<Client>) {
    let (mut owner, ready) = Client::connect(
        server,
        new_key(),
        Join {
            name: "Olivia",
            claim: Some(&server.claim),
            ..Default::default()
        },
    )
    .await;
    owner.act(json!({"k": "invite_create"})).await;
    let code = owner.recv_t("invite").await["code"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut others = Vec::new();
    for name in names {
        let (client, verdict) = Client::connect(
            server,
            new_key(),
            Join {
                name,
                invite: Some(&code),
                ..Default::default()
            },
        )
        .await;
        assert_eq!(verdict["t"], "ready");
        others.push(client);
    }
    (owner, ready, others)
}

impl Client {
    /// Sends an action and waits until the server confirms it.
    async fn acted(&mut self, act: Value) {
        let id = self.act(act).await;
        loop {
            let frame = self.recv().await;
            assert_ne!(frame["t"], "error", "{frame}");
            if frame["t"] == "acted" && frame["id"] == id.as_str() {
                return;
            }
        }
    }

    /// Sends an action that must be refused; returns the error code.
    async fn refused(&mut self, act: Value) -> String {
        self.act(act).await;
        self.recv_t("error").await["code"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    async fn delete(&mut self, channel: &str, id: &str) {
        let ts = 1_700_000_000_001i64;
        let sig = self.sign(&auth::delete_payload(&self.server_id, channel, id, ts));
        self.send(json!({"t": "delete", "channel": channel, "id": id, "ts": ts, "sig": sig}))
            .await;
    }

    /// Waits for the server to end the connection; returns the last error
    /// it sent before doing so.
    async fn closed_with(&mut self) -> String {
        let mut last = String::new();
        loop {
            let next = tokio::time::timeout(Duration::from_secs(5), self.ws.next())
                .await
                .expect("the server should end the connection");
            match next {
                Some(Ok(Message::Text(text))) => {
                    let frame: Value = serde_json::from_str(text.as_str()).unwrap();
                    if frame["t"] == "error" {
                        last = frame["code"].as_str().unwrap().to_owned();
                    }
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return last,
                Some(Ok(_)) => {}
            }
        }
    }
}

#[tokio::test]
async fn moderators_act_only_on_those_below_them() {
    let (server, mut owner, ready, mut others) = server_with(&["Mo", "Mia", "Max"]).await;
    let text = channel_id(&ready, "text");
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let mut mo = others.pop().unwrap();

    // Members moderate nobody; a mod is appointed by an admin or the owner.
    assert_eq!(
        mia.refused(json!({"k": "kick", "user": max.id})).await,
        "forbidden"
    );
    assert_eq!(
        mia.refused(json!({"k": "role", "user": mia.id, "role": "mod"}))
            .await,
        "forbidden"
    );
    owner
        .acted(json!({"k": "role", "user": mo.id, "role": "mod"}))
        .await;
    // A mod cannot touch the owner, another role, or make invites for
    // nobody: they can make invites.
    assert_eq!(
        mo.refused(json!({"k": "kick", "user": owner.id})).await,
        "forbidden"
    );
    assert_eq!(
        mo.refused(json!({"k": "role", "user": mia.id, "role": "mod"}))
            .await,
        "forbidden"
    );
    // A mod gives and takes "Mitglied" (regular), and nothing above it.
    mo.acted(json!({"k": "role", "user": max.id, "role": "regular"}))
        .await;
    assert_eq!(
        mo.refused(json!({"k": "role", "user": max.id, "role": "admin"}))
            .await,
        "forbidden"
    );
    mo.acted(json!({"k": "role", "user": max.id, "role": "member"}))
        .await;
    mo.act(json!({"k": "invite_create", "max_uses": 5})).await;
    let code = mo.recv_t("invite").await["code"]
        .as_str()
        .unwrap()
        .to_owned();

    // Timeout: Mia can read, not write, until it is lifted.
    let until = schatter_server::db::now_ms() + 60_000;
    mo.acted(json!({"k": "timeout", "user": mia.id, "until": until, "reason": "cool down"}))
        .await;
    let seen = loop {
        let frame = mia.recv_t("member").await;
        if frame["member"]["id"] == mia.id.as_str() {
            break frame;
        }
    };
    assert_eq!(seen["member"]["muted_until"], until);
    mia.say(&text, "mutedmutedmutedm", "let me speak").await;
    assert_eq!(mia.recv_t("error").await["code"], "timed_out");
    mia.send(json!({"t": "history", "channel": text})).await;
    assert_eq!(mia.recv_t("history").await["t"], "history");
    assert_eq!(
        mo.refused(json!({"k": "timeout", "user": mia.id, "until": until + 40 * 86_400_000i64}))
            .await,
        "bad_request"
    );
    mo.acted(json!({"k": "timeout", "user": mia.id, "until": null}))
        .await;
    mia.say(&text, "freefreefreefree", "thanks").await;
    assert_eq!(mia.recv_t("message").await["m"]["content"], "thanks");

    // Deleting: one's own message, and a moderator someone else's. Not a
    // member someone else's, and not with a signature for another message.
    max.say(&text, "maxmaxmaxmaxmaxm", "mine").await;
    max.recv_t("message").await;
    mia.delete(&text, "maxmaxmaxmaxmaxm").await;
    assert_eq!(mia.recv_t("error").await["code"], "forbidden");
    let wrong = mo.sign(&auth::delete_payload(
        &mo.server_id,
        &text,
        "freefreefreefree",
        5,
    ));
    mo.send(
        json!({"t": "delete", "channel": text, "id": "maxmaxmaxmaxmaxm", "ts": 5, "sig": wrong}),
    )
    .await;
    assert_eq!(mo.recv_t("error").await["code"], "bad_signature");
    mo.delete(&text, "maxmaxmaxmaxmaxm").await;
    let deleted = owner.recv_t("deleted").await;
    assert_eq!(deleted["id"], "maxmaxmaxmaxmaxm");
    assert_eq!(deleted["by"], mo.id.as_str());
    assert!(auth::verify(
        &mo.id,
        &auth::delete_payload(&mo.server_id, &text, "maxmaxmaxmaxmaxm", 1_700_000_000_001),
        deleted["sig"].as_str().unwrap(),
    ));
    mia.delete(&text, "freefreefreefree").await;
    assert_eq!(owner.recv_t("deleted").await["by"], mia.id.as_str());
    // Deleted messages are gone from history, and their ids stay taken.
    owner.send(json!({"t": "history", "channel": text})).await;
    let history = owner.recv_t("history").await;
    assert!(history["messages"].as_array().unwrap().is_empty());
    max.say(&text, "maxmaxmaxmaxmaxm", "mine").await;
    assert_eq!(max.recv_t("error").await["code"], "bad_request");

    // Kick: told why, disconnected, gone from the list; needs an invite.
    mo.acted(json!({"k": "kick", "user": max.id, "reason": "spam"}))
        .await;
    assert_eq!(max.closed_with().await, "kicked");
    let (_, verdict) = Client::connect(
        &server,
        max.key.clone(),
        Join {
            name: "Max",
            ..Default::default()
        },
    )
    .await;
    assert_eq!(verdict["code"], "invite_required");
    let (mut max, verdict) = Client::connect(
        &server,
        max.key.clone(),
        Join {
            name: "Max",
            invite: Some(&code),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(verdict["t"], "ready");

    // Ban with purge: their messages go, they go, an invite does not help.
    max.say(&text, "spamspamspamspam", "buy now").await;
    owner.recv_t("message").await;
    mo.acted(json!({"k": "ban", "user": max.id, "reason": "spam again", "purge": 3600}))
        .await;
    let purged = owner.recv_t("purged").await;
    assert_eq!(purged["user"], max.id.as_str());
    assert_eq!(max.closed_with().await, "banned");
    owner.send(json!({"t": "history", "channel": text})).await;
    assert!(
        owner.recv_t("history").await["messages"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let (_, verdict) = Client::connect(
        &server,
        max.key.clone(),
        Join {
            name: "Max",
            invite: Some(&code),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(verdict["code"], "banned");
    assert!(verdict["message"].as_str().unwrap().contains("spam again"));

    // What moderators can look up, and members cannot.
    mia.send(json!({"t": "bans_get"})).await;
    assert_eq!(mia.recv_t("error").await["code"], "forbidden");
    mo.send(json!({"t": "bans_get"})).await;
    let bans = mo.recv_t("bans").await;
    assert_eq!(bans["bans"][0]["user"], max.id.as_str());
    assert_eq!(bans["bans"][0]["name"], "Max");
    mo.send(json!({"t": "member_info", "user": mia.id})).await;
    let info = mo.recv_t("member_info").await;
    assert_eq!(info["info"]["invited_by"], owner.id.as_str());
    mo.send(json!({"t": "audit_get"})).await;
    let audit = mo.recv_t("audit").await;
    let entries = audit["entries"].as_array().unwrap();
    // Newest first; every signed entry verifies against its actor.
    assert!(entries[0]["act"].as_str().unwrap().contains("\"ban\""));
    assert!(
        entries
            .iter()
            .any(|e| e["act"].as_str().unwrap().contains("message_delete"))
    );
    for e in entries.iter().filter(|e| !e["sig"].is_null()) {
        assert!(auth::verify(
            e["actor"].as_str().unwrap(),
            &auth::act_payload(
                &mo.server_id,
                e["id"].as_str().unwrap(),
                e["ts"].as_i64().unwrap(),
                e["act"].as_str().unwrap()
            ),
            e["sig"].as_str().unwrap(),
        ));
    }

    // Unban: no longer banned, still needs an invite. Revoked invites end.
    mo.acted(json!({"k": "unban", "user": max.id})).await;
    mo.send(json!({"t": "invite_list"})).await;
    let invites = mo.recv_t("invites").await;
    assert!(
        invites["invites"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["code"] == code.as_str())
    );
    mo.acted(json!({"k": "invite_revoke", "code": code})).await;
    let (_, verdict) = Client::connect(
        &server,
        max.key.clone(),
        Join {
            name: "Max",
            invite: Some(&code),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(verdict["code"], "invite_required");

    // The owner hands the server over and becomes an admin.
    owner
        .acted(json!({"k": "role", "user": mo.id, "role": "owner"}))
        .await;
    assert_eq!(
        owner
            .refused(json!({"k": "server_update", "name": "Mine"}))
            .await,
        "forbidden"
    );
    mo.acted(json!({"k": "server_update", "invites_by": "member"}))
        .await;
    mia.act(json!({"k": "invite_create"})).await;
    assert!(mia.recv_t("invite").await["code"].is_string());
}

#[tokio::test]
async fn a_lost_owner_key_is_replaced_with_the_data_directory() {
    let server = start(&[]).await;
    let (mut old, _) = Client::connect(
        &server,
        new_key(),
        Join {
            name: "Olivia",
            claim: Some(&server.claim),
            ..Default::default()
        },
    )
    .await;
    // The first link is used up.
    let (_, verdict) = Client::connect(
        &server,
        new_key(),
        Join {
            name: "Eve",
            claim: Some(&server.claim),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(verdict["code"], "forbidden");

    let cfg = Config::parse_from([
        "schatter".to_owned(),
        format!("--data-dir={}", server.dir.display()),
    ]);
    let token = schatter_server::reset_owner(&cfg).unwrap();
    let (_, ready) = Client::connect(
        &server,
        new_key(),
        Join {
            name: "Nora",
            claim: Some(&token),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(ready["me"]["role"], "owner");
    // The previous owner is an admin now: no more owner-only actions.
    assert_eq!(
        old.refused(json!({"k": "server_update", "name": "Mine"}))
            .await,
        "forbidden"
    );
    old.acted(json!({"k": "channel_create", "name": "still-admin", "kind": "text"}))
        .await;
}

/// Letting someone in is one turn, from the look at the claim link to the
/// row that makes them the owner. Were it not, whoever comes second would
/// be refused as the owner after they were written down as a member, and
/// stay one whom nobody invited.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn many_who_present_the_claim_link_at_once_leave_one_owner_and_no_member() {
    let server = start(&["--max-connects-per-minute=0"]).await;
    let cfg = Config::parse_from([
        "schatter".to_owned(),
        format!("--data-dir={}", server.dir.display()),
    ]);
    let host = server.addr.to_string();
    let mut token = server.claim.clone();
    for round in 0..5 {
        // Everyone gets as far as the challenge, then all answer together.
        let mut ready_to_claim = Vec::new();
        for n in 0..12 {
            let (ws, _) = tokio_tungstenite::connect_async(format!("ws://{}/ws", server.addr))
                .await
                .unwrap();
            let key = new_key();
            let mut client = Client {
                ws,
                id: hex::encode(key.verifying_key().to_bytes()),
                key,
                server_id: String::new(),
            };
            let nonce = auth::random_hex::<32>();
            client.send(json!({"t": "hello", "nonce": nonce})).await;
            let challenge = client.recv().await;
            let server_id = challenge["server"]["id"].as_str().unwrap();
            let server_nonce = challenge["nonce"].as_str().unwrap();
            let sig = client.sign(&auth::auth_payload(server_id, &host, server_nonce));
            let claim = json!({
                "t": "auth", "user": client.id, "sig": sig, "name": format!("Eve {n}"),
                "host": host, "claim": token,
            });
            ready_to_claim.push((client, claim));
        }
        let together = std::sync::Arc::new(tokio::sync::Barrier::new(ready_to_claim.len()));
        let claims = ready_to_claim.into_iter().map(|(mut client, claim)| {
            let together = together.clone();
            tokio::spawn(async move {
                together.wait().await;
                client.send(claim).await;
                let verdict = client.recv().await;
                (client, verdict)
            })
        });
        let answered: Vec<(Client, Value)> = futures_util::future::join_all(claims)
            .await
            .into_iter()
            .map(Result::unwrap)
            .collect();

        let owners = answered.iter().filter(|(_, v)| v["t"] == "ready").count();
        assert_eq!(owners, 1, "round {round}");
        for (client, verdict) in answered {
            if verdict["t"] == "ready" {
                assert_eq!(verdict["me"]["role"], "owner", "round {round}");
                continue;
            }
            assert_eq!(verdict["code"], "forbidden", "round {round}: {verdict}");
            let join = Join {
                name: "Eve",
                ..Default::default()
            };
            let (_, verdict) = Client::connect(&server, client.key.clone(), join).await;
            assert_eq!(verdict["code"], "invite_required", "round {round}");
        }

        token = schatter_server::reset_owner(&cfg).unwrap();
    }
}

#[tokio::test]
async fn open_servers_take_in_new_people_slowly() {
    let server = start(&["--open"]).await;
    for name in ["A", "B", "C"] {
        let (_, verdict) = Client::connect(
            &server,
            new_key(),
            Join {
                name,
                ..Default::default()
            },
        )
        .await;
        assert_eq!(verdict["t"], "ready");
    }
    // The fourth new identity from one address within the hour waits.
    let (_, verdict) = Client::connect(
        &server,
        new_key(),
        Join {
            name: "D",
            ..Default::default()
        },
    )
    .await;
    assert_eq!(verdict["code"], "rate_limited");
}

#[tokio::test]
async fn a_ban_can_also_refuse_the_address_for_a_while() {
    let (server, mut owner, _, mut others) = server_with(&["Max"]).await;
    let mut max = others.pop().unwrap();
    owner
        .acted(json!({"k": "ban", "user": max.id, "block_addr": true}))
        .await;
    assert_eq!(max.closed_with().await, "banned");
    // A fresh key from the same address does not get as far as an invite.
    let (ws, _) = tokio_tungstenite::connect_async(format!("ws://{}/ws", server.addr))
        .await
        .unwrap();
    let key = new_key();
    let mut fresh = Client {
        ws,
        id: hex::encode(key.verifying_key().to_bytes()),
        key,
        server_id: String::new(),
    };
    let nonce = auth::random_hex::<32>();
    fresh.send(json!({"t": "hello", "nonce": nonce})).await;
    let challenge = fresh.recv().await;
    let host = server.addr.to_string();
    let sig = fresh.sign(&auth::auth_payload(
        challenge["server"]["id"].as_str().unwrap(),
        &host,
        challenge["nonce"].as_str().unwrap(),
    ));
    fresh
        .send(json!({"t": "auth", "user": fresh.id, "sig": sig, "name": "New", "host": host}))
        .await;
    assert_eq!(fresh.recv().await["code"], "banned");
}

#[tokio::test]
async fn edits_replies_and_reactions() {
    let (_server, mut owner, ready, mut others) = server_with(&["Mia"]).await;
    let text = channel_id(&ready, "text");
    let mut mia = others.pop().unwrap();
    let sid = owner.server_id.clone();

    owner.say(&text, "originaloriginal", "frist").await;
    mia.recv_t("message").await;

    // Edit: by the author, signed over the new text; nobody else.
    let edit = |c: &Client, id: &str, ts: i64, content: &str| {
        let sig = c.sign(&auth::edit_payload(&sid, &text, id, ts, "", content));
        json!({"t": "edit", "channel": text, "id": id, "ts": ts, "content": content, "sig": sig})
    };
    mia.send(edit(&mia, "originaloriginal", 10, "hacked")).await;
    assert_eq!(mia.recv_t("error").await["code"], "forbidden");
    owner
        .send(edit(&owner, "originaloriginal", 10, "first"))
        .await;
    let edited = mia.recv_t("edited").await;
    assert_eq!(edited["content"], "first");
    assert!(auth::verify(
        &owner.id,
        &auth::edit_payload(&sid, &text, "originaloriginal", 10, "", "first"),
        edited["edit"]["sig"].as_str().unwrap(),
    ));
    // An older edit does not replace a newer one.
    owner
        .send(edit(&owner, "originaloriginal", 9, "frist"))
        .await;
    assert_eq!(owner.recv_t("error").await["code"], "bad_request");

    // Reply: points at a message of this channel that exists.
    let reply = |c: &Client, id: &str, re: &str| {
        let meta = json!({"re": re}).to_string();
        let sig = c.sign(&auth::message_payload_v2(
            &sid, &text, id, 20, &meta, "indeed",
        ));
        json!({"t": "send", "channel": text, "id": id, "ts": 20, "content": "indeed",
               "meta": meta, "sig": sig})
    };
    mia.send(reply(&mia, "replyreplyreplyr", "nosuchmessageid0"))
        .await;
    assert_eq!(mia.recv_t("error").await["code"], "not_found");
    mia.send(reply(&mia, "replyreplyreplyr", "originaloriginal"))
        .await;
    let got = owner.recv_t("message").await;
    assert!(
        got["m"]["meta"]
            .as_str()
            .unwrap()
            .contains("originaloriginal")
    );
    // An edit of the reply cannot drop or change what it replies to.
    mia.send(edit(&mia, "replyreplyreplyr", 30, "never said that"))
        .await;
    assert_eq!(mia.recv_t("error").await["code"], "bad_request");

    // Reactions: emoji only, signed, counted per reader.
    let react = |c: &Client, emoji: &str, on: bool, ts: i64| {
        let sig = c.sign(&auth::react_payload(
            &sid,
            &text,
            "originaloriginal",
            ts,
            on,
            emoji,
        ));
        json!({"t": "react", "channel": text, "id": "originaloriginal", "emoji": emoji,
               "on": on, "ts": ts, "sig": sig})
    };
    mia.send(react(&mia, "lol", true, 40)).await;
    assert_eq!(mia.recv_t("error").await["code"], "bad_request");
    mia.send(react(&mia, "👍", true, 40)).await;
    let live = owner.recv_t("reaction").await;
    assert_eq!(
        (live["emoji"].as_str(), live["on"].as_bool()),
        (Some("👍"), Some(true))
    );
    owner.send(react(&owner, "👍", true, 41)).await;
    owner.recv_t("reaction").await;
    owner.send(react(&owner, "🎉", true, 42)).await;
    owner.recv_t("reaction").await;
    owner.send(react(&owner, "🎉", false, 43)).await;
    assert_eq!(owner.recv_t("reaction").await["on"], false);

    // History shows the edited text, the edit signature and the summary.
    mia.send(json!({"t": "history", "channel": text})).await;
    let history = mia.recv_t("history").await;
    let first = &history["messages"][0];
    assert_eq!(first["content"], "first");
    assert_eq!(first["edit"]["ts"], 10);
    assert_eq!(first["reactions"], json!([{"e": "👍", "n": 2, "me": true}]));
    // The signed detail verifies.
    mia.send(json!({"t": "reactions_get", "id": "originaloriginal"}))
        .await;
    let detail = mia.recv_t("reactions").await;
    let items = detail["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    for r in items {
        assert!(auth::verify(
            r["user"].as_str().unwrap(),
            &auth::react_payload(
                &sid,
                &text,
                "originaloriginal",
                r["ts"].as_i64().unwrap(),
                true,
                "👍"
            ),
            r["sig"].as_str().unwrap(),
        ));
    }

    // Single messages by id; around a message; deleted ones are reported gone.
    owner.delete(&text, "originaloriginal").await;
    mia.recv_t("deleted").await;
    mia.send(json!({"t": "messages_get", "channel": text,
                    "ids": ["originaloriginal", "replyreplyreplyr"]}))
        .await;
    let got = mia.recv_t("messages").await;
    assert_eq!(got["gone"], json!(["originaloriginal"]));
    assert_eq!(got["messages"][0]["id"], "replyreplyreplyr");
    mia.send(json!({"t": "history", "channel": text, "around": "replyreplyreplyr", "limit": 2}))
        .await;
    let around = mia.recv_t("history").await;
    assert_eq!(around["messages"].as_array().unwrap().len(), 1);
    assert!(around.get("more_after").is_none());
}

#[tokio::test]
async fn read_state_mentions_and_notification_settings() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia"]).await;
    let text = channel_id(&ready, "text");
    let mut mia = others.pop().unwrap();
    let sid = owner.server_id.clone();
    assert!(ready["channels"][0]["read_seq"].is_null());

    let send = |c: &Client, id: &str, content: &str, meta: Value| {
        let meta = meta.to_string();
        let sig = c.sign(&auth::message_payload_v2(
            &sid, &text, id, 1, &meta, content,
        ));
        json!({"t": "send", "channel": text, "id": id, "ts": 1, "content": content,
               "meta": meta, "sig": sig})
    };
    // Only members can be pinged, and everyone only by a moderator.
    let stranger = "ab".repeat(32);
    mia.send(send(
        &mia,
        "pingpingpingpin1",
        "hi",
        json!({"at": [stranger]}),
    ))
    .await;
    assert_eq!(mia.recv_t("error").await["code"], "bad_request");
    mia.send(send(
        &mia,
        "pingpingpingpin2",
        "hi all",
        json!({"all": true}),
    ))
    .await;
    assert_eq!(mia.recv_t("error").await["code"], "forbidden");

    owner.say(&text, "plainplainplain1", "nothing").await;
    owner
        .send(send(
            &owner,
            "pingpingpingpin3",
            "hi mia",
            json!({"at": [mia.id]}),
        ))
        .await;
    owner
        .send(send(
            &owner,
            "pingpingpingpin4",
            "hi all",
            json!({"all": true}),
        ))
        .await;
    for _ in 0..3 {
        mia.recv_t("message").await;
    }

    // A second device of Mia's sees two unread pings, and which messages.
    let (mut phone, ready) = Client::connect(
        &server,
        mia.key.clone(),
        Join {
            name: "Mia",
            ..Default::default()
        },
    )
    .await;
    let channel = &ready["channels"][0];
    assert_eq!(channel["mentions"], 2);
    phone.send(json!({"t": "history", "channel": text})).await;
    let history = phone.recv_t("history").await;
    let pings: Vec<bool> = history["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["ping"].as_bool().unwrap_or(false))
        .collect();
    assert_eq!(pings, [false, true, true]);

    // Reading on one device is known on the other, and survives reconnecting.
    let last = channel["last_seq"].as_i64().unwrap();
    phone
        .send(json!({"t": "read", "channel": text, "seq": last}))
        .await;
    assert_eq!(mia.recv_t("read").await["seq"], last);
    phone
        .send(json!({"t": "notify_set", "scope": text, "level": "all"}))
        .await;
    assert_eq!(mia.recv_t("notify").await["level"], "all");
    phone
        .send(json!({"t": "notify_set", "scope": "server", "level": "loud"}))
        .await;
    assert_eq!(phone.recv_t("error").await["code"], "bad_request");
    let (_, ready) = Client::connect(
        &server,
        mia.key.clone(),
        Join {
            name: "Mia",
            ..Default::default()
        },
    )
    .await;
    assert_eq!(ready["channels"][0]["read_seq"], last);
    assert_eq!(ready["channels"][0]["mentions"], 0);
    assert_eq!(ready["prefs"][&text], "all");
    // The owner's own read state is their own.
    let (_, ready) = Client::connect(
        &server,
        owner.key.clone(),
        Join {
            name: "Olivia",
            ..Default::default()
        },
    )
    .await;
    assert!(ready["channels"][0]["read_seq"].is_null());
}

fn channel_named<'a>(ready: &'a Value, name: &str) -> Option<&'a Value> {
    ready["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
}

impl Client {
    /// The next `ready` that satisfies `test`: the state after a change.
    async fn resynced(&mut self, test: impl Fn(&Value) -> bool) -> Value {
        loop {
            let frame = self.recv_t("ready").await;
            if test(&frame) {
                return frame;
            }
        }
    }

    /// Fails if a frame of type `t` arrives within a short while, or
    /// before the answer to a request this connection sends after that
    /// while (a frame no server takes, answered with a `bad_request`).
    /// Whatever the server did before it read that request has been sent by
    /// then, and on a loaded machine the wait grows with the load.
    async fn expect_no(&mut self, t: &str) {
        let wait = tokio::time::timeout(Duration::from_millis(300), self.recv_t(t)).await;
        assert!(wait.is_err(), "unexpected {t}: {:?}", wait.ok());
        self.send(json!({"t": "expect_no_fence"})).await;
        loop {
            let frame = self.recv().await;
            // The server does not repeat what a client sent in its error
            // (fix-04, R21-1): the fence is the frame no server knows.
            let fence = frame["t"] == "error"
                && frame["message"].as_str().is_some_and(|m| {
                    m.starts_with("Malformed message: not a frame of this protocol")
                });
            if fence {
                return;
            }
            assert_ne!(frame["t"], t, "unexpected {t}: {frame}");
        }
    }
}

#[tokio::test]
async fn private_channels_are_seen_only_by_their_audience() {
    let (server, mut owner, _, mut others) = server_with(&["Mia", "Max"]).await;
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();

    // Members cannot make groups or lists.
    assert_eq!(
        mia.refused(json!({"k": "group_create", "name": "mine"}))
            .await,
        "forbidden"
    );

    owner
        .acted(json!({"k": "group_create", "name": "raid", "color": "#aa3355"}))
        .await;
    let ready = owner
        .resynced(|r| !r["groups"].as_array().unwrap().is_empty())
        .await;
    let group = ready["groups"][0]["id"].as_str().unwrap().to_owned();
    owner
        .acted(json!({"k": "group_member", "group": group, "user": mia.id, "on": true}))
        .await;
    owner
        .acted(json!({"k": "channel_create", "name": "raid-plans", "kind": "text"}))
        .await;
    let ready = owner
        .resynced(|r| channel_named(r, "raid-plans").is_some())
        .await;
    let secret = channel_named(&ready, "raid-plans").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        owner
            .refused(
                json!({"k": "acl_set", "channel": secret, "perm": "view", "subjects": ["g:nope"]})
            )
            .await,
        "bad_request"
    );
    owner
        .acted(json!({"k": "acl_set", "channel": secret, "perm": "view",
                      "subjects": [format!("g:{group}")]}))
        .await;

    // Mia is in the group and sees it, marked as restricted; Max is told
    // nothing about it anymore.
    let seen = mia
        .resynced(|r| channel_named(r, "raid-plans").is_some_and(|c| c["restricted"] == true))
        .await;
    assert_eq!(seen["me"]["groups"], json!([group]));
    max.resynced(|r| channel_named(r, "raid-plans").is_none())
        .await;

    owner.say(&secret, "secretsecretsec1", "the plan").await;
    assert_eq!(mia.recv_t("message").await["m"]["content"], "the plan");
    max.expect_no("message").await;
    // Every way in looks like the channel does not exist.
    max.send(json!({"t": "history", "channel": secret})).await;
    assert_eq!(max.recv_t("error").await["code"], "not_found");
    max.say(&secret, "intruderintruder", "hello?").await;
    assert_eq!(max.recv_t("error").await["code"], "not_found");
    let sig = max.sign(&auth::react_payload(
        &max.server_id,
        &secret,
        "secretsecretsec1",
        1,
        true,
        "👀",
    ));
    max.send(
        json!({"t": "react", "channel": secret, "id": "secretsecretsec1", "emoji": "👀",
                    "on": true, "ts": 1, "sig": sig}),
    )
    .await;
    assert_eq!(max.recv_t("error").await["code"], "not_found");
    max.send(json!({"t": "messages_get", "channel": secret, "ids": ["secretsecretsec1"]}))
        .await;
    assert_eq!(max.recv_t("error").await["code"], "not_found");
    max.send(json!({"t": "reactions_get", "id": "secretsecretsec1"}))
        .await;
    assert_eq!(max.recv_t("error").await["code"], "not_found");
    max.delete(&secret, "secretsecretsec1").await;
    assert_eq!(max.recv_t("error").await["code"], "not_found");
    max.send(json!({"t": "acl_get", "channel": secret})).await;
    assert_eq!(max.recv_t("error").await["code"], "forbidden");
    // Someone who cannot see a channel cannot be pinged into knowing of it.
    let meta = json!({"at": [max.id]}).to_string();
    let sig = mia.sign(&auth::message_payload_v2(
        &mia.server_id,
        &secret,
        "pingmaxpingmax01",
        1,
        &meta,
        "max!",
    ));
    mia.send(
        json!({"t": "send", "channel": secret, "id": "pingmaxpingmax01", "ts": 1,
                    "content": "max!", "meta": meta, "sig": sig}),
    )
    .await;
    assert_eq!(mia.recv_t("error").await["code"], "bad_request");
    // A fresh connection gets the same view.
    let (_, ready) = Client::connect(
        &server,
        max.key.clone(),
        Join {
            name: "Max",
            ..Default::default()
        },
    )
    .await;
    assert!(channel_named(&ready, "raid-plans").is_none());

    // Announcements: everyone reads, only moderators write.
    let general = channel_id(&ready, "text");
    owner
        .acted(json!({"k": "acl_set", "channel": general, "perm": "send", "subjects": ["r:mod"]}))
        .await;
    let ready = mia
        .resynced(|r| {
            channel_named(r, "general")
                .is_some_and(|c| !c["can"].as_array().unwrap().contains(&json!("send")))
        })
        .await;
    assert!(
        channel_named(&ready, "general").unwrap()["can"]
            .as_array()
            .unwrap()
            .contains(&json!("react"))
    );
    mia.say(&general, "notallowednotall", "me too").await;
    assert_eq!(mia.recv_t("error").await["code"], "not_found");
    owner.say(&general, "announceannounce", "news").await;
    assert_eq!(mia.recv_t("message").await["m"]["content"], "news");
    // Lists can be read back by admins, and removed.
    owner
        .send(json!({"t": "acl_get", "channel": general}))
        .await;
    assert_eq!(owner.recv_t("acl").await["lists"]["send"], json!(["r:mod"]));
    owner
        .acted(json!({"k": "acl_set", "channel": general, "perm": "send", "subjects": null}))
        .await;
    mia.resynced(|r| {
        channel_named(r, "general")
            .is_some_and(|c| c["can"].as_array().unwrap().contains(&json!("send")))
    })
    .await;

    // Out of the group, out of the channel.
    owner
        .acted(json!({"k": "group_member", "group": group, "user": mia.id, "on": false}))
        .await;
    mia.resynced(|r| channel_named(r, "raid-plans").is_none())
        .await;
    owner.say(&secret, "secretsecretsec2", "without mia").await;
    mia.expect_no("message").await;

    // A group that guards a channel cannot be deleted from under it: the
    // emptied list would open the channel to everyone.
    assert_eq!(
        owner
            .refused(json!({"k": "group_delete", "id": group}))
            .await,
        "bad_request"
    );
    owner
        .acted(json!({"k": "channel_update", "id": secret, "name": "raids", "topic": "Thursdays"}))
        .await;
    let ready = owner
        .resynced(|r| channel_named(r, "raids").is_some())
        .await;
    assert_eq!(
        channel_named(&ready, "raids").unwrap()["topic"],
        "Thursdays"
    );
}

/// Who may view a channel is decided in two places: `App::allowed` answers
/// for one member at each request, and what is said in a channel goes to a
/// list of people that is read in one go. This holds the two to each other,
/// for every kind of entry a list can have.
#[tokio::test]
async fn what_is_said_in_a_channel_goes_to_exactly_those_who_may_view_it() {
    use schatter_server::app::Perm;

    // Started here and not with `start`: this test looks into the server.
    let dir = std::env::temp_dir().join(format!("schatter-test-{}", auth::random_hex::<8>()));
    let bound = Server::bind(Config::parse_from([
        "schatter".to_owned(),
        "--listen=127.0.0.1:0".to_owned(),
        "--guest-mode=off".to_owned(),
        "--voice-port=0".to_owned(),
        "--voice-ip=127.0.0.1".to_owned(),
        format!("--data-dir={}", dir.display()),
    ]))
    .await
    .unwrap();
    let app = bound.app.clone();
    let server = TestServer {
        addr: bound.addr,
        claim: bound.claim_token.clone().unwrap(),
        dir: dir.clone(),
    };
    serving(bound, &dir);

    let (mut owner, ready) = Client::connect(
        &server,
        new_key(),
        Join {
            name: "Olivia",
            claim: Some(&server.claim),
            ..Default::default()
        },
    )
    .await;
    let open = ready["channels"].as_array().unwrap().len();
    owner.act(json!({"k": "invite_create"})).await;
    let code = owner.recv_t("invite").await["code"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut people = Vec::new();
    for name in ["Mia", "Max", "Mo", "Ada", "Ben"] {
        let join = Join {
            name,
            invite: Some(&code),
            ..Default::default()
        };
        let (client, verdict) = Client::connect(&server, new_key(), join).await;
        assert_eq!(verdict["t"], "ready");
        people.push(client);
    }
    let [mia, max, mo, ada, _ben] = &mut people[..] else {
        unreachable!()
    };

    // One of every rank, one in a group, one named, one who is none of it.
    owner
        .acted(json!({"k": "role", "user": mo.id, "role": "mod"}))
        .await;
    owner
        .acted(json!({"k": "role", "user": ada.id, "role": "admin"}))
        .await;
    owner
        .acted(json!({"k": "group_create", "name": "raid"}))
        .await;
    let group = app.db.groups().unwrap()[0].id.clone();
    owner
        .acted(json!({"k": "group_member", "group": group, "user": mia.id, "on": true}))
        .await;
    for (name, view) in [
        ("by-group", format!("g:{group}")),
        ("by-user", format!("u:{}", max.id)),
        ("by-rank", "r:mod".to_owned()),
        ("by-admin", "r:admin".to_owned()),
    ] {
        owner
            .acted(json!({"k": "channel_create", "name": name, "kind": "text", "view": [view]}))
            .await;
    }
    mia.send(json!({"t": "dm_open", "user": max.id})).await;
    let dm = mia.recv_t("dm").await["dm"]["channel"]
        .as_str()
        .unwrap()
        .to_owned();

    // How many members are sent what is said in a channel and how many are
    // not, over all channels; each of them asked both ways.
    let olivia = owner.id.clone();
    let compare = || {
        let members = app.db.users().unwrap();
        assert_eq!(members.len(), 6);
        let mut channels: Vec<String> = app
            .db
            .channels(&olivia, 0)
            .unwrap()
            .into_iter()
            .map(|c| c.id)
            .collect();
        assert_eq!(channels.len(), open + 4);
        channels.push(dm.clone());
        let (mut sent, mut kept) = (0, 0);
        for channel in &channels {
            let audience = app.audience(channel);
            for member in &members {
                let told = audience.as_ref().is_none_or(|a| a.contains(&member.id));
                assert_eq!(
                    told,
                    app.allowed(member, Perm::View, channel),
                    "{} and channel {channel}",
                    member.name
                );
                if told {
                    sent += 1;
                } else {
                    kept += 1;
                }
            }
        }
        (sent, kept)
    };

    // Every list lets in whom it names and the two who run the server; the
    // conversation is its two members', whatever anyone's rank.
    assert_eq!(compare(), (6 * open + 3 + 3 + 3 + 2 + 2, 3 + 3 + 3 + 4 + 4));

    // With a list for the whole server, a channel without one of its own
    // is no longer everyone's.
    owner
        .acted(json!({"k": "acl_set", "channel": "", "perm": "view", "subjects": ["r:mod"]}))
        .await;
    assert_eq!(
        compare(),
        (3 * open + 3 + 3 + 3 + 2 + 2, 3 * open + 3 + 3 + 3 + 4 + 4)
    );

    // The one place where they differ, and are meant to: of a channel that
    // is not there nobody is told, while `allowed` is only ever asked about
    // channels a request has found.
    assert!(app.audience("nosuchchannel").is_some_and(|a| a.is_empty()));
}

#[tokio::test]
async fn direct_message_peer_who_left_is_still_named() {
    let (server, _owner, _, mut others) = server_with(&["Mia", "Max"]).await;
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    mia.send(json!({"t": "dm_open", "user": max.id})).await;
    let dm = mia.recv_t("dm").await["dm"]["channel"]
        .as_str()
        .unwrap()
        .to_owned();
    mia.say(&dm, "privateprivate01", "hi").await;
    max.act(json!({"k": "leave"})).await;

    // Mia comes back later: the name must not depend on having been online
    // when Max left.
    let (mut mia, ready) = Client::connect(
        &server,
        mia.key.clone(),
        Join {
            name: "Mia",
            ..Default::default()
        },
    )
    .await;
    assert_eq!(ready["dms"][0]["peer"], max.id.as_str());
    let named = mia.recv_t("members").await;
    assert_eq!(named["members"][0]["id"], max.id.as_str());
    assert_eq!(named["members"][0]["name"], "Max");
    assert_eq!(named["members"][0]["gone"], true);
}

#[tokio::test]
async fn direct_messages_belong_to_two_people() {
    let (server, mut owner, _, mut others) = server_with(&["Mia", "Max"]).await;
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();

    // Mia opens a conversation with Max and writes.
    mia.send(json!({"t": "dm_open", "user": max.id})).await;
    let dm = mia.recv_t("dm").await["dm"]["channel"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(dm, auth::dm_channel_id(&mia.server_id, &mia.id, &max.id));
    mia.say(&dm, "privateprivate01", "just between us").await;
    mia.recv_t("message").await;
    // Max learns of the conversation with its first message.
    let told = max.recv_t("dm").await;
    assert_eq!(told["dm"]["peer"], mia.id.as_str());
    assert_eq!(
        max.recv_t("message").await["m"]["content"],
        "just between us"
    );
    max.say(&dm, "privateprivate02", "understood").await;
    assert_eq!(mia.recv_t("message").await["m"]["content"], "understood");

    // The owner gets none of it, by any way in, and cannot manage it.
    owner.expect_no("message").await;
    owner.send(json!({"t": "history", "channel": dm})).await;
    assert_eq!(owner.recv_t("error").await["code"], "not_found");
    owner.say(&dm, "intrudeintrude01", "hello").await;
    assert_eq!(owner.recv_t("error").await["code"], "not_found");
    owner.delete(&dm, "privateprivate01").await;
    assert_eq!(owner.recv_t("error").await["code"], "not_found");
    for act in [
        json!({"k": "channel_delete", "id": dm}),
        json!({"k": "channel_update", "id": dm, "name": "mine"}),
        json!({"k": "acl_set", "channel": dm, "perm": "view", "subjects": ["r:admin"]}),
    ] {
        assert_eq!(owner.refused(act).await, "not_found");
    }
    owner.send(json!({"t": "acl_get", "channel": dm})).await;
    assert_eq!(owner.recv_t("error").await["code"], "not_found");
    // It is not a channel in anyone's list; it is in the two members' own.
    let (_, ready) = Client::connect(
        &server,
        owner.key.clone(),
        Join {
            name: "O",
            ..Default::default()
        },
    )
    .await;
    assert!(
        ready["channels"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["id"] != dm.as_str())
    );
    assert!(ready["dms"].as_array().unwrap().is_empty());
    let (_, ready) = Client::connect(
        &server,
        max.key.clone(),
        Join {
            name: "Max",
            ..Default::default()
        },
    )
    .await;
    assert_eq!(ready["dms"][0]["channel"], dm.as_str());
    assert_eq!(ready["dms"][0]["last_seq"], 2);

    // Max cannot delete what Mia wrote; each their own.
    max.delete(&dm, "privateprivate01").await;
    assert_eq!(max.recv_t("error").await["code"], "forbidden");
    mia.delete(&dm, "privateprivate01").await;
    assert_eq!(max.recv_t("deleted").await["id"], "privateprivate01");

    // Blocked: it cannot be delivered, and the reason is not given.
    max.send(json!({"t": "block", "user": mia.id, "on": true}))
        .await;
    assert_eq!(max.recv_t("dm_settings").await["blocked"], json!([mia.id]));
    mia.say(&dm, "privateprivate03", "hello?").await;
    let refused = mia.recv_t("error").await;
    assert_eq!(refused["code"], "blocked");
    assert!(
        !refused["message"]
            .as_str()
            .unwrap()
            .to_lowercase()
            .contains("block")
    );
    max.send(json!({"t": "block", "user": mia.id, "on": false}))
        .await;
    max.recv_t("dm_settings").await;

    // Closed to new conversations: the owner cannot start one, the
    // existing one goes on.
    max.send(json!({"t": "dm_policy", "allow": "nobody"})).await;
    assert_eq!(max.recv_t("dm_settings").await["dm_open"], false);
    owner.send(json!({"t": "dm_open", "user": max.id})).await;
    assert_eq!(owner.recv_t("error").await["code"], "blocked");
    mia.say(&dm, "privateprivate04", "still here").await;
    assert_eq!(max.recv_t("message").await["m"]["content"], "still here");

    // A ban with purge removes what Mia wrote in channels, not here; and
    // Max is told why nothing more can be sent.
    owner
        .acted(json!({"k": "ban", "user": mia.id, "purge": 3600}))
        .await;
    assert_eq!(mia.closed_with().await, "banned");
    max.send(json!({"t": "history", "channel": dm})).await;
    let history = max.recv_t("history").await;
    assert_eq!(history["messages"].as_array().unwrap().len(), 2);
    max.say(&dm, "privateprivate05", "anyone?").await;
    assert_eq!(max.recv_t("error").await["code"], "blocked");
}

/// `GET path` over plain HTTP: the response head and the body.
impl Client {
    /// Fails if a `dm` frame arrives before the answer to a request sent
    /// now, which a member is refused: whatever was asked before has been
    /// dealt with by then.
    async fn told_no_dm(&mut self) {
        self.send(json!({"t": "bans_get"})).await;
        loop {
            let frame = self.recv().await;
            assert_ne!(frame["t"], "dm", "{frame}");
            if frame["t"] == "error" {
                assert_eq!(frame["code"], "forbidden", "{frame}");
                return;
            }
        }
    }
}

#[tokio::test]
async fn a_conversation_is_put_away_by_one_of_the_two_until_more_is_written() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia", "Max"]).await;
    let general = channel_id(&ready, "text");
    let features = ready["server"]["features"].as_array().unwrap();
    assert!(features.contains(&json!("archive")));
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let archive =
        |channel: &str, on: bool| json!({"t": "dm_archive", "channel": channel, "on": on});

    mia.send(json!({"t": "dm_open", "user": max.id})).await;
    let dm = mia.recv_t("dm").await["dm"]["channel"]
        .as_str()
        .unwrap()
        .to_owned();
    mia.say(&dm, "putawayputaway01", "hi").await;
    let first = mia.recv_t("message").await["m"]["seq"].as_i64().unwrap();
    assert!(max.recv_t("dm").await["dm"].get("archived").is_none());
    // Mia is here twice.
    let (mut phone, _) = again(&server, &mia.key, "Mia").await;

    // She puts the conversation away: both her connections are told, with
    // the newest message as the mark, and Max is not.
    mia.send(archive(&dm, true)).await;
    for device in [&mut mia, &mut phone] {
        let told = device.recv_t("dm").await;
        assert_eq!(told["dm"]["channel"], dm.as_str());
        assert_eq!(told["dm"]["last_seq"], first);
        assert_eq!(told["dm"]["archived"], first);
    }
    max.expect_no("dm").await;

    // Asking for what already holds tells nobody.
    phone.send(archive(&dm, true)).await;
    phone.told_no_dm().await;
    mia.told_no_dm().await;

    // It is kept, for her and not for him.
    let (_, ready) = again(&server, &mia.key, "Mia").await;
    assert_eq!(ready["dms"][0]["archived"], first);
    let (_, ready) = again(&server, &max.key, "Max").await;
    assert_eq!(ready["dms"][0]["channel"], dm.as_str());
    assert!(ready["dms"][0].get("archived").is_none());

    // What is written afterwards is newer than the mark, which is how a
    // client tells that the conversation is back. The mark itself stays.
    max.say(&dm, "putawayputaway02", "still there?").await;
    let second = mia.recv_t("message").await["m"]["seq"].as_i64().unwrap();
    phone.recv_t("message").await;
    assert!(second > first);
    let (_, ready) = again(&server, &mia.key, "Mia").await;
    assert_eq!(ready["dms"][0]["last_seq"], second);
    assert_eq!(ready["dms"][0]["archived"], first);

    // Put away once more, the mark moves up. A deleted message counts for
    // it: a client that saw the message must not find the mark behind it.
    mia.say(&dm, "putawayputaway03", "never mind").await;
    let third = mia.recv_t("message").await["m"]["seq"].as_i64().unwrap();
    mia.delete(&dm, "putawayputaway03").await;
    mia.recv_t("deleted").await;
    phone.send(archive(&dm, true)).await;
    for device in [&mut mia, &mut phone] {
        let told = device.recv_t("dm").await;
        assert_eq!(told["dm"]["last_seq"], second);
        assert_eq!(told["dm"]["archived"], third);
    }

    // Put away up to what a client had when it asked: a message that
    // arrived meanwhile is past the mark, and the conversation is back at
    // once. A number from nowhere ends at the newest message there is.
    for (seq, mark) in [
        (json!(first), first),
        (json!(-5), 0),
        (json!(i64::MAX), third),
        (json!(second), second),
    ] {
        mia.send(json!({"t": "dm_archive", "channel": dm, "on": true, "seq": seq}))
            .await;
        for device in [&mut mia, &mut phone] {
            let told = device.recv_t("dm").await;
            assert_eq!(told["dm"]["last_seq"], second);
            assert_eq!(told["dm"]["archived"], mark, "{seq}");
        }
    }
    mia.send(json!({"t": "dm_archive", "channel": dm, "on": true, "seq": second}))
        .await;
    mia.told_no_dm().await;

    // Taken out again, once.
    mia.send(archive(&dm, false)).await;
    for device in [&mut mia, &mut phone] {
        assert!(device.recv_t("dm").await["dm"].get("archived").is_none());
    }
    mia.send(archive(&dm, false)).await;
    mia.told_no_dm().await;
    phone.told_no_dm().await;

    // Only one's own conversation: to the owner it is not there, and
    // neither is a channel, or an id that is none.
    owner.send(archive(&dm, true)).await;
    assert_eq!(owner.recv_t("error").await["code"], "not_found");
    let long = "a".repeat(100_000);
    for channel in [general.as_str(), "", &dm.to_uppercase(), &dm[1..], &long] {
        mia.send(archive(channel, true)).await;
        let refused = mia.recv_t("error").await;
        assert_eq!(refused["code"], "not_found", "{refused}");
        assert!(refused["message"].as_str().unwrap().len() < 200);
    }
    for frame in [
        json!({"t": "dm_archive", "channel": dm, "on": "yes"}),
        json!({"t": "dm_archive", "channel": dm}),
        json!({"t": "dm_archive", "channel": dm, "on": true, "seq": "1"}),
        json!({"t": "dm_archive", "channel": dm, "on": true, "seq": 1.5}),
        json!({"t": "dm_archive", "channel": dm, "on": true, "seq": 1e30}),
        json!({"t": "dm_archive", "channel": [dm], "on": true}),
        json!({"t": "dm_archive", "on": true}),
    ] {
        mia.send(frame).await;
        assert_eq!(mia.recv_t("error").await["code"], "bad_request");
    }
    mia.told_no_dm().await;
    max.expect_no("dm").await;
    let (_, ready) = again(&server, &mia.key, "Mia").await;
    assert!(ready["dms"][0].get("archived").is_none());

    // It is on the budget for settings, which her connections share.
    for n in 0..25 {
        mia.send(archive(&dm, n % 2 == 0)).await;
    }
    for n in 0..25 {
        phone.send(archive(&dm, n % 2 == 1)).await;
    }
    phone.send(json!({"t": "bans_get"})).await;
    let mut refused = 0;
    loop {
        let frame = phone.recv().await;
        if frame["t"] == "error" && frame["code"] == "rate_limited" {
            refused += 1;
        } else if frame["t"] == "error" {
            break;
        }
    }
    assert!(refused >= 10, "only {refused} of 25 were refused");
}

async fn http_get(server: &TestServer, path: &str) -> (String, Vec<u8>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut tcp = tokio::net::TcpStream::connect(server.addr).await.unwrap();
    let request = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    tcp.write_all(request.as_bytes()).await.unwrap();
    let mut response = Vec::new();
    tcp.read_to_end(&mut response).await.unwrap();
    let split = response
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("a response head");
    let head = String::from_utf8_lossy(&response[..split]).to_lowercase();
    (head, response[split + 4..].to_vec())
}

/// A file that starts like a PNG of this size. Nothing here decodes it.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut file = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    file.extend(width.to_be_bytes());
    file.extend(height.to_be_bytes());
    file.extend(b"the rest of the picture");
    file
}

#[tokio::test]
async fn pictures_and_who_is_connected_how() {
    use base64::Engine as _;
    let b64 = |file: &[u8]| base64::engine::general_purpose::STANDARD.encode(file);
    let (server, mut owner, _, mut others) = server_with(&["Mia"]).await;
    let mut mia = others.pop().unwrap();

    // Mia gives herself a picture; everyone learns its name and can fetch it.
    let file = png(64, 64);
    mia.send(json!({"t": "set_avatar", "data": b64(&file)}))
        .await;
    // (Earlier `member` frames say who joined.)
    let mut hashes = Vec::new();
    for client in [&mut owner, &mut mia] {
        hashes.push(loop {
            if let Some(hash) = client.recv_t("member").await["member"]["avatar"].as_str() {
                break hash.to_owned();
            }
        });
    }
    let hash = hashes.pop().unwrap();
    assert_eq!(hashes, std::slice::from_ref(&hash));
    let (head, body) = http_get(&server, &format!("/api/avatar/{hash}")).await;
    assert!(head.starts_with("http/1.1 200"), "{head}");
    assert!(head.contains("content-type: image/png"), "{head}");
    assert!(head.contains("x-content-type-options: nosniff"), "{head}");
    assert!(head.contains("immutable"), "{head}");
    assert_eq!(body, file);

    // What is not a small PNG, JPEG or GIF is refused.
    let huge = png(20_000, 20_000);
    let too_long = vec![0u8; 256 * 1024 + 1];
    let svg: &[u8] = b"<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>";
    // (Changing the profile is rate limited, so the two share the attempts.)
    for bad in [svg, &huge] {
        owner
            .send(json!({"t": "set_avatar", "data": b64(bad)}))
            .await;
        assert_eq!(owner.recv_t("error").await["code"], "bad_request");
    }
    mia.send(json!({"t": "set_avatar", "data": b64(&too_long)}))
        .await;
    assert_eq!(mia.recv_t("error").await["code"], "bad_request");

    // The server's picture is the owner's to set.
    let icon = png(128, 128);
    mia.send(json!({"t": "set_icon", "data": b64(&icon)})).await;
    assert_eq!(mia.recv_t("error").await["code"], "forbidden");
    owner
        .send(json!({"t": "set_icon", "data": b64(&icon)}))
        .await;
    let icon_hash = mia.recv_t("server").await["server"]["icon"]
        .as_str()
        .expect("an icon")
        .to_owned();
    let (head, body) = http_get(&server, &format!("/api/avatar/{icon_hash}")).await;
    assert!(head.starts_with("http/1.1 200"), "{head}");
    assert_eq!(body, icon);
    let (info, _) = http_get(&server, "/api/info").await;
    assert!(info.starts_with("http/1.1 200"));

    // Taking the picture away removes the file too; the icon stays.
    mia.send(json!({"t": "set_avatar"})).await;
    assert!(owner.recv_t("member").await["member"]["avatar"].is_null());
    let (head, _) = http_get(&server, &format!("/api/avatar/{hash}")).await;
    assert!(head.starts_with("http/1.1 404"), "{head}");
    let (head, _) = http_get(&server, &format!("/api/avatar/{icon_hash}")).await;
    assert!(head.starts_with("http/1.1 200"), "{head}");
    let (head, _) = http_get(&server, "/api/avatar/..%2Fschatter.db").await;
    assert!(head.starts_with("http/1.1 404"), "{head}");

    // Anyone may ask how a member is connected. No address is among the answers.
    mia.send(json!({"t": "presence_get", "user": owner.id}))
        .await;
    let p = mia.recv_t("presence").await["presence"].clone();
    assert_eq!(p["user"], owner.id.as_str());
    assert_eq!(p["devices"], 1);
    let since = p["online_since"].as_i64().expect("online");
    assert!(p["joined_at"].as_i64().unwrap() <= since);
    assert!(p["voice"].is_null());
    assert!(!p.to_string().contains("127.0.0.1"));

    // Doing something moves "last active", to the minute (fix-05,
    // R07-8); reading along does not.
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    owner.send(json!({"t": "active"})).await;
    mia.send(json!({"t": "presence_get", "user": owner.id}))
        .await;
    let later = mia.recv_t("presence").await["presence"].clone();
    assert!(later["active_at"].as_i64().unwrap() >= p["active_at"].as_i64().unwrap());
    assert_eq!(later["online_since"], since);

    mia.send(json!({"t": "presence_get", "user": "ab".repeat(32)}))
        .await;
    assert_eq!(mia.recv_t("error").await["code"], "not_found");
}

/// Whoever connects is told about themselves what everyone else is told
/// about them: `me` in `ready`, their entry among its members and the
/// `member` frame that announces them all come from the database. That
/// holds for the picture too, which a connection that ends keeps and
/// leaving the server gives up.
#[tokio::test]
async fn who_comes_back_is_shown_to_themselves_as_to_everyone() {
    use base64::Engine as _;
    let (server, mut owner, _, mut others) = server_with(&["Mia"]).await;
    let mut mia = others.pop().unwrap();
    let key = mia.key.clone();
    let id = mia.id.clone();
    // The next `member` frame about Mia in which `online` is this.
    let told = async |owner: &mut Client, online: bool| loop {
        let frame = owner.recv_t("member").await["member"].clone();
        if frame["id"] == id.as_str() && frame["online"] == online {
            return frame;
        }
    };
    let listed = |ready: &Value| {
        let members = ready["members"].as_array().unwrap();
        members.iter().find(|m| m["id"] == id.as_str()).cloned()
    };

    let file = png(64, 64);
    let data = base64::engine::general_purpose::STANDARD.encode(&file);
    mia.send(json!({"t": "set_avatar", "data": data})).await;
    let hash = loop {
        if let Some(hash) = mia.recv_t("member").await["member"]["avatar"].as_str() {
            break hash.to_owned();
        }
    };

    // Her connection ends and she connects again: the picture is hers still.
    drop(mia);
    told(&mut owner, false).await;
    let (mut mia, ready) = again(&server, &key, "Mia").await;
    assert_eq!(ready["me"]["avatar"], hash.as_str());
    assert_eq!(listed(&ready).unwrap(), ready["me"]);
    assert_eq!(told(&mut owner, true).await, ready["me"]);

    // She leaves the server. Her picture goes with her, the file too.
    mia.act(json!({"k": "leave"})).await;
    mia.closed_with().await;
    let gone = told(&mut owner, false).await;
    assert_eq!(gone["gone"], true);
    assert!(gone["avatar"].is_null(), "{gone}");
    let (head, _) = http_get(&server, &format!("/api/avatar/{hash}")).await;
    assert!(head.starts_with("http/1.1 404"), "{head}");

    // Back with an invite, she reads of herself what the others read.
    let code = owner.invite().await;
    let join = Join {
        name: "Mia",
        invite: Some(&code),
        ..Default::default()
    };
    let (_mia, ready) = Client::connect(&server, key.clone(), join).await;
    assert_eq!(ready["t"], "ready", "{ready}");
    assert_eq!(listed(&ready).expect("she is a member again"), ready["me"]);
    assert!(ready["me"]["avatar"].is_null(), "{ready}");
    assert_eq!(told(&mut owner, true).await, ready["me"]);
}

#[tokio::test]
async fn the_soundboard_gives_each_role_its_sounds() {
    use base64::Engine as _;
    let b64 = |file: &[u8]| base64::engine::general_purpose::STANDARD.encode(file);
    let (server, mut owner, ready, mut others) = server_with(&["Mia"]).await;
    let mut mia = others.pop().unwrap();
    assert_eq!(
        ready["soundboard"],
        json!({"slots": {"member": 4, "mod": 8, "admin": 16}, "sounds": []})
    );

    // Admins fill the server's board; a member cannot.
    let horn = b"OggS a horn";
    let add = |name: &str, role: &str, file: &[u8]| json!({"t": "sound_add", "name": name, "color": "#aa3355", "role": role, "data": b64(file)});
    mia.send(add("Horn", "member", horn)).await;
    assert_eq!(mia.recv_t("error").await["code"], "forbidden");
    owner.send(add("Horn", "member", horn)).await;
    let board = mia
        .resynced(|r| r["soundboard"]["sounds"][0].is_object())
        .await["soundboard"]
        .clone();
    let sound = &board["sounds"][0];
    assert_eq!(sound["name"], "Horn");
    assert_eq!(sound["color"], "#aa3355");
    let (head, body) = http_get(
        &server,
        &format!("/api/file/{}", sound["file"].as_str().unwrap()),
    )
    .await;
    assert!(head.contains("content-type: audio/ogg"), "{head}");
    assert_eq!(body, horn);

    // A sound for moderators is not even named to a member.
    owner.send(add("Gavel", "mod", b"ID3 a gavel")).await;
    let seen = owner
        .resynced(|r| r["soundboard"]["sounds"].as_array().unwrap().len() == 2)
        .await;
    let gavel = seen["soundboard"]["sounds"][1]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let for_mia = mia.resynced(|_| true).await;
    assert_eq!(for_mia["soundboard"]["sounds"].as_array().unwrap().len(), 1);

    // What is not a sound is refused, and so is a role nobody can pick.
    owner
        .send(add("Script", "member", b"<script>alert(1)</script>"))
        .await;
    assert_eq!(owner.recv_t("error").await["code"], "bad_request");
    owner.send(add("Mine", "owner", horn)).await;
    assert_eq!(owner.recv_t("error").await["code"], "bad_request");

    // Opening it to members shows it to them; deleting takes the file along.
    owner
        .send(json!({"t": "sound_update", "id": gavel, "name": "Gavel", "role": "member"}))
        .await;
    let for_mia = mia
        .resynced(|r| r["soundboard"]["sounds"].as_array().unwrap().len() == 2)
        .await;
    let file = for_mia["soundboard"]["sounds"][1]["file"]
        .as_str()
        .unwrap()
        .to_owned();
    owner.send(json!({"t": "sound_delete", "id": gavel})).await;
    mia.resynced(|r| r["soundboard"]["sounds"].as_array().unwrap().len() == 1)
        .await;
    let (head, _) = http_get(&server, &format!("/api/file/{file}")).await;
    assert!(head.starts_with("http/1.1 404"), "{head}");

    // How many sounds of their own a role may keep is the owner's to say.
    mia.send(json!({"t": "sound_slots", "member": 60, "mod": 60, "admin": 60}))
        .await;
    assert_eq!(mia.recv_t("error").await["code"], "forbidden");
    owner
        .send(json!({"t": "sound_slots", "member": 2, "mod": 6, "admin": 20}))
        .await;
    let slots = mia
        .resynced(|r| r["soundboard"]["slots"]["member"] == 2)
        .await;
    assert_eq!(
        slots["soundboard"]["slots"],
        json!({"member": 2, "mod": 6, "admin": 20})
    );
    owner
        .send(json!({"t": "sound_slots", "member": 2, "mod": 6, "admin": 2000}))
        .await;
    assert_eq!(owner.recv_t("error").await["code"], "bad_request");
}

/// One request; returns status, lower-cased head and body. The server may
/// answer and hang up before it has read a body it refuses, so a failed
/// write is not an error here.
async fn http(
    server: &TestServer,
    method: &str,
    path: &str,
    body: &[u8],
) -> (u16, String, Vec<u8>) {
    http_with(server, method, path, "", body).await
}

/// `extra`: header lines, each ending in `\r\n`.
async fn http_with(
    server: &TestServer,
    method: &str,
    path: &str,
    extra: &str,
    body: &[u8],
) -> (u16, String, Vec<u8>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut tcp = tokio::net::TcpStream::connect(server.addr).await.unwrap();
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n{extra}\
         Content-Length: {}\r\n\r\n",
        body.len()
    );
    let _ = tcp.write_all(head.as_bytes()).await;
    let _ = tcp.write_all(body).await;
    let mut response = Vec::new();
    let _ = tcp.read_to_end(&mut response).await;
    let split = response
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("a response head");
    let head = String::from_utf8_lossy(&response[..split]).to_lowercase();
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    (status, head, response[split + 4..].to_vec())
}

const CHUNK: usize = 512 * 1024;

fn sha256(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    hex::encode(sha2::Sha256::digest(bytes))
}

/// Bytes that are not a known picture type and differ along their length.
fn blob(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i * 7 % 251) as u8).collect()
}

impl Client {
    /// Asks to upload; returns the `file_ticket` or the `error`.
    async fn begin(&mut self, channel: &str, size: u64, sha256: &str) -> Value {
        self.begin_as("fileidfileidfile1", channel, size, sha256)
            .await
    }

    /// `begin` with the id the request goes by.
    async fn begin_as(&mut self, id: &str, channel: &str, size: u64, sha256: &str) -> Value {
        self.send(json!({
            "t": "file_begin", "id": id, "channel": channel,
            "size": size, "sha256": sha256,
        }))
        .await;
        loop {
            let frame = self.recv().await;
            if frame["t"] == "file_ticket" || frame["t"] == "error" {
                return frame;
            }
        }
    }

    async fn begin_with(&mut self, channel: &str, bytes: &[u8]) -> Value {
        self.begin(channel, bytes.len() as u64, &sha256(bytes))
            .await
    }

    /// Uploads `bytes` in pieces; returns the hash.
    async fn upload(&mut self, server: &TestServer, channel: &str, bytes: &[u8]) -> String {
        let ticket = self.begin_with(channel, bytes).await;
        assert_eq!(ticket["t"], "file_ticket", "{ticket}");
        let url = ticket["url"].as_str().unwrap();
        let mut at = 0;
        for piece in bytes.chunks(CHUNK) {
            let (status, _, _) = http(server, "PUT", &format!("{url}?at={at}"), piece).await;
            at += piece.len();
            assert_eq!(status, if at == bytes.len() { 201 } else { 204 });
        }
        sha256(bytes)
    }
}

fn put_url(ticket: &Value, at: usize) -> String {
    format!("{}?at={at}", ticket["url"].as_str().unwrap())
}

#[tokio::test]
async fn files_are_uploaded_in_pieces() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia", "Max", "Tim"]).await;
    let mut tim = others.pop().unwrap();
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let text = channel_id(&ready, "text");
    assert_eq!(ready["server"]["limits"]["upload"], 25_000_000);
    assert_eq!(ready["server"]["limits"]["upload_chunk"], CHUNK);

    // Three pieces; a wrong offset is told where the server is.
    let file = blob(1_200_000);
    let ticket = mia.begin_with(&text, &file).await;
    assert_eq!(ticket["t"], "file_ticket", "{ticket}");
    assert_eq!(ticket["id"], "fileidfileidfile1");
    assert!(ticket["url"].as_str().unwrap().starts_with("/api/upload/"));
    let (s, _, _) = http(&server, "PUT", &put_url(&ticket, 0), &file[..CHUNK]).await;
    assert_eq!(s, 204);
    let (s, _, body) = http(
        &server,
        "PUT",
        &put_url(&ticket, 0),
        &file[CHUNK..2 * CHUNK],
    )
    .await;
    assert_eq!((s, body), (409, br#"{"at":524288}"#.to_vec()));
    let (s, _, _) = http(
        &server,
        "PUT",
        &put_url(&ticket, CHUNK),
        &file[CHUNK..2 * CHUNK],
    )
    .await;
    assert_eq!(s, 204);
    let (s, _, _) = http(
        &server,
        "PUT",
        &put_url(&ticket, 2 * CHUNK),
        &file[2 * CHUNK..],
    )
    .await;
    assert_eq!(s, 201);
    // Done: the ticket is gone. The server never says it already has a file.
    let (s, _, _) = http(&server, "PUT", &put_url(&ticket, 2 * CHUNK), b"x").await;
    assert_eq!(s, 404);
    let stored = server
        .dir
        .join("files")
        .join(&sha256(&file)[..2])
        .join(sha256(&file));
    assert_eq!(std::fs::read(stored).unwrap(), file);
    let again = mia.begin_with(&text, &file).await;
    assert_eq!(again["t"], "file_ticket", "{again}");

    let short = blob(300_000);
    assert_eq!(owner.upload(&server, &text, &short).await, sha256(&short));

    // A wrong hash is found out with the last piece and the upload dropped.
    let small = blob(10);
    let ticket = mia.begin(&text, 10, &sha256(b"something else")).await;
    let (s, _, _) = http(&server, "PUT", &put_url(&ticket, 0), &small).await;
    assert_eq!(s, 422);
    let (s, _, _) = http(&server, "PUT", &put_url(&ticket, 0), &small).await;
    assert_eq!(s, 404);

    // A piece over the limit is refused (413 by the body limit, before the
    // ticket sees it) and not stored: the ticket still takes the right piece.
    let ticket = mia.begin(&text, 2_000_000, &sha256(b"never")).await;
    let (s, _, _) = http(&server, "PUT", &put_url(&ticket, 0), &blob(CHUNK + 1)).await;
    assert_eq!(s, 413);
    let (s, _, _) = http(&server, "PUT", &put_url(&ticket, 0), &blob(CHUNK)).await;
    assert_eq!(s, 204, "the oversized piece left nothing behind");
    let (s, _, _) = http(&server, "PUT", &put_url(&ticket, CHUNK), &blob(CHUNK)).await;
    assert_eq!(s, 204);

    // The same piece twice at once: one is taken, the other told where we are.
    let file = blob(CHUNK + 100);
    let ticket = mia.begin_with(&text, &file).await;
    let url = put_url(&ticket, 0);
    let (one, two) = tokio::join!(
        http(&server, "PUT", &url, &file[..CHUNK]),
        http(&server, "PUT", &url, &file[..CHUNK]),
    );
    let mut statuses = [one.0, two.0];
    statuses.sort();
    assert_eq!(statuses, [204, 409]);
    let (s, _, _) = http(&server, "PUT", &put_url(&ticket, CHUNK), &file[CHUNK..]).await;
    assert_eq!(s, 201);
    let stored = server
        .dir
        .join("files")
        .join(&sha256(&file)[..2])
        .join(sha256(&file));
    assert_eq!(std::fs::read(stored).unwrap(), file);

    // Sizes.
    for size in [0, 25_000_001] {
        let err = mia.begin(&text, size, &sha256(b"x")).await;
        assert_eq!(err["code"], "too_large", "{err}");
        assert_eq!(err["ref"], "fileidfileidfile1");
    }
    // A hash that is not a hash never reaches the disk.
    let err = mia.begin(&text, 5, "../../etc/passwd").await;
    assert_eq!(err["code"], "bad_request");

    // Not in a conversation between two.
    mia.send(json!({"t": "dm_open", "user": max.id})).await;
    let dm = mia.recv_t("dm").await["dm"]["channel"]
        .as_str()
        .unwrap()
        .to_owned();
    let err = mia.begin_with(&dm, b"hello").await;
    assert_eq!(err["code"], "no_files_in_dm", "{err}");

    // Nor while timed out.
    let until = schatter_server::db::now_ms() + 60_000;
    owner
        .acted(json!({"k": "timeout", "user": tim.id, "until": until}))
        .await;
    let err = tim.begin_with(&text, b"hello").await;
    assert_eq!(err["code"], "timed_out", "{err}");

    // At most four open tickets.
    for _ in 0..4 {
        let ticket = max.begin_with(&text, b"hello").await;
        assert_eq!(ticket["t"], "file_ticket", "{ticket}");
    }
    let err = max.begin_with(&text, b"hello").await;
    assert_eq!(err["code"], "rate_limited", "{err}");

    // Two members send the same bytes at once, piece by piece.
    let file = blob(CHUNK + 100);
    let a = owner.begin_with(&text, &file).await;
    let b = mia.begin_with(&text, &file).await;
    let (url_a, url_b) = (put_url(&a, 0), put_url(&b, 0));
    let first = |url: &str| url.to_owned();
    assert_eq!(
        http(&server, "PUT", &first(&url_a), &file[..CHUNK]).await.0,
        204
    );
    assert_eq!(
        http(&server, "PUT", &first(&url_b), &file[..CHUNK]).await.0,
        204
    );
    assert_eq!(
        http(&server, "PUT", &put_url(&a, CHUNK), &file[CHUNK..])
            .await
            .0,
        201
    );
    assert_eq!(
        http(&server, "PUT", &put_url(&b, CHUNK), &file[CHUNK..])
            .await
            .0,
        201
    );

    // A browser at another address may PUT.
    let (s, head, _) = http(&server, "OPTIONS", "/api/upload/x", b"").await;
    assert_eq!(s, 204);
    assert!(head.contains("access-control-allow-origin: *"), "{head}");
    let allow = head
        .lines()
        .find(|l| l.starts_with("access-control-allow-methods"))
        .expect("allowed methods");
    assert!(allow.contains("put"), "{head}");
    let (s, head, _) = http(&server, "PUT", "/api/upload/nosuchticket?at=0", b"x").await;
    assert_eq!(s, 404);
    assert!(head.contains("access-control-allow-origin: *"), "{head}");
}

#[tokio::test]
async fn tickets_end_with_a_cancel_a_disconnect_or_a_kick() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia", "Max"]).await;
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let text = channel_id(&ready, "text");
    let file = blob(CHUNK + 100);
    let hash = sha256(&file);
    let tmp = |ticket: &Value| {
        let url = ticket["url"].as_str().unwrap();
        server
            .dir
            .join("files/tmp")
            .join(url.rsplit('/').next().unwrap())
    };

    // Four open, the first one half sent.
    let mut first = Value::Null;
    for i in 0..4 {
        let id = format!("cancelcancel{i:05}");
        let ticket = mia.begin_as(&id, &text, file.len() as u64, &hash).await;
        assert_eq!(ticket["t"], "file_ticket", "{ticket}");
        if i == 0 {
            first = ticket;
        }
    }
    let (s, _, _) = http(&server, "PUT", &put_url(&first, 0), &file[..CHUNK]).await;
    assert_eq!(s, 204);
    assert!(tmp(&first).exists());
    assert_eq!(mia.begin_with(&text, &file).await["code"], "rate_limited");

    // An unknown id, or someone else's, changes nothing. (Max's round trip
    // makes sure his cancel was handled before Mia asks again.)
    mia.send(json!({"t": "file_cancel", "id": "nosuchbeginid0001"}))
        .await;
    max.send(json!({"t": "file_cancel", "id": "cancelcancel00000"}))
        .await;
    assert_eq!(max.begin_with(&text, b"x").await["t"], "file_ticket");
    assert_eq!(mia.begin_with(&text, &file).await["code"], "rate_limited");

    // Mia's own cancel ends the ticket and frees its place.
    mia.send(json!({"t": "file_cancel", "id": "cancelcancel00000"}))
        .await;
    assert_eq!(mia.begin_with(&text, &file).await["t"], "file_ticket");
    assert!(!tmp(&first).exists());
    let (s, _, _) = http(&server, "PUT", &put_url(&first, CHUNK), &file[CHUNK..]).await;
    assert_eq!(s, 404);

    // Gone offline: nobody is left to finish them.
    let key = mia.key.clone();
    let mia_id = mia.id.clone();
    drop(mia);
    loop {
        let update = owner.recv_t("member").await;
        if update["member"]["id"] == mia_id.as_str() && update["member"]["online"] == false {
            break;
        }
    }
    let (mut mia, _) = again(&server, &key, "Mia").await;
    for i in 0..4 {
        let id = format!("againagain{i:07}");
        let ticket = mia.begin_as(&id, &text, file.len() as u64, &hash).await;
        assert_eq!(ticket["t"], "file_ticket", "{ticket}");
    }

    // A kicked member's ticket stops working at once.
    let ticket = max.begin_with(&text, &file).await;
    owner
        .acted(json!({"k": "kick", "user": max.id, "reason": "test"}))
        .await;
    let (s, _, _) = http(&server, "PUT", &put_url(&ticket, 0), &file[..CHUNK]).await;
    assert_eq!(s, 404);
}

#[tokio::test]
async fn the_day_counts_from_file_begin() {
    let (_server, _owner, ready, mut others) = server_with_args(
        &["--max-upload-mb", "1", "--upload-daily-mb", "2"],
        &["Mia"],
    )
    .await;
    let mut mia = others.pop().unwrap();
    let text = channel_id(&ready, "text");
    let file = blob(1_000_000);
    for _ in 0..2 {
        assert_eq!(mia.begin_with(&text, &file).await["t"], "file_ticket");
    }
    let err = mia.begin_with(&text, &file).await;
    assert_eq!(err["code"], "daily_limit", "{err}");
}

#[tokio::test]
async fn a_refused_ticket_does_not_use_up_the_day() {
    let (server, _owner, ready, mut others) = server_with_args(
        &["--max-upload-mb", "1", "--upload-daily-mb", "1"],
        &["Mia"],
    )
    .await;
    let mut mia = others.pop().unwrap();
    let text = channel_id(&ready, "text");
    let small = blob(100_000);
    let first = mia.begin_with(&text, &small).await;
    for _ in 0..3 {
        assert_eq!(mia.begin_with(&text, &small).await["t"], "file_ticket");
    }
    let big = blob(500_000);
    assert_eq!(mia.begin_with(&text, &big).await["code"], "rate_limited");
    // Finish one upload to free a slot. Had the refused 500 kB counted, the
    // day (1 MB) would be spent by now.
    let (s, _, _) = http(&server, "PUT", &put_url(&first, 0), &small).await;
    assert_eq!(s, 201);
    assert_eq!(mia.begin_with(&text, &big).await["t"], "file_ticket");
}

#[tokio::test]
async fn no_uploads_switches_files_off() {
    let (_server, _owner, ready, mut others) = server_with_args(&["--no-uploads"], &["Mia"]).await;
    let mut mia = others.pop().unwrap();
    assert_eq!(ready["server"]["limits"]["upload"], 0);
    let err = mia.begin_with(&channel_id(&ready, "text"), b"hello").await;
    assert_eq!(err["code"], "uploads_off", "{err}");
}

const FILE_TS: i64 = 1_700_000_000_000;

impl Client {
    /// Sends a message with `meta` and returns the first reply that is a
    /// `message` or an `error`.
    async fn send_meta(&mut self, channel: &str, id: &str, content: &str, meta: &Value) -> Value {
        let meta = meta.to_string();
        let sig = self.sign(&auth::message_payload_v2(
            &self.server_id,
            channel,
            id,
            FILE_TS,
            &meta,
            content,
        ));
        self.send(json!({
            "t": "send", "channel": channel, "id": id, "ts": FILE_TS,
            "content": content, "meta": meta, "sig": sig,
        }))
        .await;
        loop {
            let frame = self.recv().await;
            if frame["t"] == "message" || frame["t"] == "error" {
                return frame;
            }
        }
    }
}

fn file_meta(hash: &str, size: usize) -> Value {
    json!({"files": [{"h": hash, "n": "a.bin", "s": size, "m": "application/octet-stream"}]})
}

#[tokio::test]
async fn a_message_carries_files() {
    let (server, _owner, ready, mut others) = server_with(&["Mia", "Max"]).await;
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let text = channel_id(&ready, "text");

    // Empty text is fine with a file; everyone sees it, history too.
    let file = blob(1000);
    let hash = mia.upload(&server, &text, &file).await;
    let got = mia
        .send_meta(&text, "fileonlyfileonly01", "", &file_meta(&hash, 1000))
        .await;
    assert_eq!(got["t"], "message", "{got}");
    let files = got["m"]["files"].as_array().unwrap().clone();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0]["h"], hash.as_str());
    assert_eq!(files[0]["n"], "a.bin");
    let id = files[0]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        max.recv_t("message").await["m"]["files"][0]["id"],
        id.as_str()
    );
    max.send(json!({"t": "history", "channel": text})).await;
    let history = max.recv_t("history").await;
    assert_eq!(
        history["messages"][0]["files"],
        json!([{"id": id, "h": hash, "n": "a.bin"}])
    );
    assert!(history["messages"][0]["meta"].is_string());

    // Not a file somebody else uploaded, nor one nobody did.
    let theirs = max.upload(&server, &text, &blob(2000)).await;
    let err = mia
        .send_meta(&text, "stolenstolenstol01", "x", &file_meta(&theirs, 2000))
        .await;
    assert_eq!(err["t"], "error", "{err}");
    let nobody = sha256(b"never uploaded");
    let err = mia
        .send_meta(&text, "nobodynobodynob01", "x", &file_meta(&nobody, 14))
        .await;
    assert_eq!(err["t"], "error", "{err}");
    // The size must be the real one.
    let mine = mia.upload(&server, &text, &blob(3000)).await;
    let err = mia
        .send_meta(&text, "wrongsizewrongsi01", "x", &file_meta(&mine, 3001))
        .await;
    assert_eq!(err["t"], "error", "{err}");
    // Every client shows the type, so it must be there.
    let mut meta = file_meta(&mine, 3000);
    meta["files"][0].as_object_mut().unwrap().remove("m");
    let err = mia.send_meta(&text, "nomimenomimenomi01", "x", &meta).await;
    assert_eq!(err["code"], "bad_request", "{err}");
    // A thumbnail of 100 KB is too big, and one that is no picture is none.
    let big = png(400, 400);
    assert!(big.len() < 64 * 1024);
    let mut pic = big.clone();
    pic.resize(100 * 1024, 0);
    let pic_hash = mia.upload(&server, &text, &pic).await;
    let meta = json!({"files": [{"h": mine, "n": "a", "s": 3000, "m": "x/y", "t": pic_hash}]});
    let err = mia.send_meta(&text, "bigthumbbigthumb01", "x", &meta).await;
    assert_eq!(err["t"], "error", "{err}");
    let not_pic = mia.upload(&server, &text, &blob(500)).await;
    let meta = json!({"files": [{"h": mine, "n": "a", "s": 3000, "m": "x/y", "t": not_pic}]});
    let err = mia.send_meta(&text, "notpicnotpicnotp01", "x", &meta).await;
    let refusal =
        "A thumbnail is a PNG, JPEG, GIF or WebP of at most 64 KB and 1024 pixels a side.";
    assert_eq!(err["message"], refusal, "{err}");
    // Neither refusal used up the upload.
    let small = png(8, 8);
    let thumb = mia.upload(&server, &text, &small).await;
    let meta = json!({"files": [{"h": mine, "n": "a", "s": 3000, "t": thumb, "m": "x/y"}]});
    let ok = mia.send_meta(&text, "thumbokthumbokth01", "x", &meta).await;
    assert_eq!(ok["t"], "message", "{ok}");
    // The upload went with the message: it cannot be attached again.
    let err = mia
        .send_meta(&text, "again0again0again1", "x", &file_meta(&mine, 3000))
        .await;
    assert_eq!(err["t"], "error", "{err}");
}

/// Everyone who sees a message is shown its thumbnail unasked, and 64 kB
/// can say they unpack into a picture of any size. A thumbnail is held to
/// the size it states, and one that states none is no thumbnail.
#[tokio::test]
async fn a_thumbnail_is_small_in_pixels_too() {
    let (server, _owner, ready, mut others) = server_with(&["Mia"]).await;
    let text = channel_id(&ready, "text");
    let mut mia = others.pop().unwrap();
    let refusal =
        "A thumbnail is a PNG, JPEG, GIF or WebP of at most 64 KB and 1024 pixels a side.";
    let mut unsized_webp = b"RIFF\x40\0\0\0WEBPVP8 \x34\0\0\0".to_vec();
    unsized_webp.resize(72, 0);
    let file = blob(3000);
    let mine = mia.upload(&server, &text, &file).await;
    for (n, thumb) in [png(20_000, 20_000), png(1025, 8), unsized_webp]
        .iter()
        .enumerate()
    {
        let t = mia.upload(&server, &text, thumb).await;
        let meta = json!({"files": [{"h": mine, "n": "a", "s": 3000, "m": "x/y", "t": t}]});
        let err = mia
            .send_meta(&text, &format!("toolargethumbnai{n:02}"), "x", &meta)
            .await;
        assert_eq!(err["message"], refusal, "{err}");
    }
    // One of the largest size there may be is taken.
    let t = mia.upload(&server, &text, &png(1024, 1024)).await;
    let meta = json!({"files": [{"h": mine, "n": "a", "s": 3000, "m": "x/y", "t": t}]});
    let ok = mia.send_meta(&text, "largestthumbnail01", "x", &meta).await;
    assert_eq!(ok["t"], "message", "{ok}");
}

#[tokio::test]
async fn attaching_needs_the_permission_and_folders_need_manage_messages() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia", "Max"]).await;
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let text = channel_id(&ready, "text");
    let twice = mia.upload(&server, &text, &blob(4000)).await;

    let first = mia
        .send_meta(&text, "dupedupedupedupe01", "x", &file_meta(&twice, 4000))
        .await;
    assert_eq!(first["t"], "message", "{first}");

    // An edit keeps the files as they were.
    let edit = |mia: &Client, meta: &Value, content: &str| {
        let meta = meta.to_string();
        let sig = mia.sign(&auth::edit_payload(
            &mia.server_id,
            &text,
            "dupedupedupedupe01",
            FILE_TS + 1,
            &meta,
            content,
        ));
        json!({"t": "edit", "channel": text, "id": "dupedupedupedupe01", "ts": FILE_TS + 1,
               "content": content, "meta": meta, "sig": sig})
    };
    let frame = edit(&mia, &file_meta(&twice, 3999), "");
    mia.send(frame).await;
    assert_eq!(mia.recv_t("error").await["code"], "bad_request");
    let frame = edit(&mia, &file_meta(&twice, 4000), "caption");
    mia.send(frame).await;
    assert_eq!(mia.recv_t("edited").await["content"], "caption");

    let twice = mia.upload(&server, &text, &blob(4100)).await;
    // One upload cannot back two attachments of the same message.
    let meta = json!({"files": [
        {"h": twice, "n": "a", "s": 4100, "m": "x/y"}, {"h": twice, "n": "b", "s": 4100, "m": "x/y"}]});
    let err = mia.send_meta(&text, "twice0twice0twice1", "x", &meta).await;
    assert_eq!(err["t"], "error", "{err}");
    // `attach` limited to moderators: the member may not even begin.
    assert!(
        ready["channels"][0]["can"]
            .as_array()
            .unwrap()
            .contains(&json!("attach"))
    );
    owner
        .acted(json!({"k": "acl_set", "channel": text, "perm": "attach", "subjects": ["r:mod"]}))
        .await;
    let err = mia.begin_with(&text, b"hello").await;
    assert_eq!(err["code"], "forbidden", "{err}");
    let (_, again) = Client::connect(
        &server,
        mia.key.clone(),
        Join {
            name: "Mia",
            ..Default::default()
        },
    )
    .await;
    let can = channel_named(&again, "general").unwrap()["can"].clone();
    assert!(!can.as_array().unwrap().contains(&json!("attach")), "{can}");
    // A file uploaded before is not attachable either.
    let err = mia
        .send_meta(&text, "lateattachlateat01", "x", &file_meta(&twice, 4100))
        .await;
    assert_eq!(err["code"], "forbidden", "{err}");
    owner
        .acted(json!({"k": "acl_set", "channel": text, "perm": "attach", "subjects": null}))
        .await;

    // Folders other than the root need `manage_messages`.
    let tree = |h: &str, dir: &str| json!({"dir": dir, "files": [{"h": h, "n": "m.png", "s": 4100, "m": "image/png"}]});
    let err = mia
        .send_meta(&text, "plaindirplaindir01", "x", &tree(&twice, "/maps"))
        .await;
    assert_eq!(err["code"], "forbidden", "{err}");
    owner
        .act(json!({"k": "role", "user": max.id, "role": "mod"}))
        .await;
    max.recv_t("member").await;
    let hash = max.upload(&server, &text, &blob(5000)).await;
    let ok = max
        .send_meta(
            &text,
            "moddirmoddirmoddir1",
            "x",
            &json!({"dir": "/maps",
            "files": [{"h": hash, "n": "m.png", "s": 5000, "m": "image/png"}]}),
        )
        .await;
    assert_eq!(ok["t"], "message", "{ok}");

    // Not in a direct message.
    mia.send(json!({"t": "dm_open", "user": max.id})).await;
    let dm = mia.recv_t("dm").await["dm"]["channel"]
        .as_str()
        .unwrap()
        .to_owned();
    let err = mia
        .send_meta(&dm, "dmfilesdmfilesdm01", "x", &file_meta(&twice, 4100))
        .await;
    assert_eq!(err["code"], "no_files_in_dm", "{err}");
    let err = mia.begin_with(&dm, b"hello").await;
    assert_eq!(err["code"], "no_files_in_dm", "{err}");
}

/// Connects again with the same identity; returns the client and its `ready`.
async fn again(server: &TestServer, key: &SigningKey, name: &str) -> (Client, Value) {
    let (client, ready) = Client::connect(
        server,
        key.clone(),
        Join {
            name,
            ..Default::default()
        },
    )
    .await;
    assert_eq!(ready["t"], "ready", "{ready}");
    (client, ready)
}

fn get_file(hash: &str, name: &str, key: &str) -> String {
    format!("/f/{hash}/{name}?k={key}")
}

#[tokio::test]
async fn files_are_served_to_those_who_may_see_them() {
    let (server, mut owner, _, mut others) = server_with(&["Mia", "Max", "Tim"]).await;
    let tim = others.pop().unwrap();
    let max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();

    owner
        .acted(json!({"k": "channel_create", "name": "secret", "kind": "text"}))
        .await;
    let ready = owner
        .resynced(|r| {
            r["channels"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["name"] == "secret")
        })
        .await;
    let secret = ready["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "secret")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    owner
        .acted(json!({"k": "acl_set", "channel": secret, "perm": "view",
                      "subjects": [format!("u:{}", mia.id), format!("u:{}", max.id)]}))
        .await;

    // The keys come with `ready`; another connection gets the same one.
    let (_mia2, r) = again(&server, &mia.key, "Mia").await;
    let mia_key = r["file_key"].as_str().unwrap().to_owned();
    assert_eq!(mia_key.len(), 32);
    let (max2, r) = again(&server, &max.key, "Max").await;
    let max_key = r["file_key"].as_str().unwrap().to_owned();
    let (tim2, r) = again(&server, &tim.key, "Tim").await;
    let tim_key = r["file_key"].as_str().unwrap().to_owned();
    assert_ne!(mia_key, max_key);

    // A picture with a thumbnail, and a page that must never be shown.
    let picture = png(300, 300);
    let thumb_bytes = png(8, 8);
    let h = mia.upload(&server, &secret, &picture).await;
    let t = mia.upload(&server, &secret, &thumb_bytes).await;
    let meta =
        json!({"files": [{"h": h, "n": "p.png", "s": picture.len(), "m": "image/png", "t": t}]});
    let sent = mia.send_meta(&secret, "picturepicture01", "", &meta).await;
    assert_eq!(sent["t"], "message", "{sent}");
    let mut page = b"<html><script>alert(1)</script>".to_vec();
    page.resize(500, b' ');
    let ph = mia.upload(&server, &secret, &page).await;
    let sent = mia
        .send_meta(
            &secret,
            "pagepagepagepage1",
            "",
            &file_meta(&ph, page.len()),
        )
        .await;
    assert_eq!(sent["t"], "message", "{sent}");

    let (s, head, body) = http(&server, "GET", &get_file(&h, "p.png", &max_key), b"").await;
    assert_eq!(s, 200, "{head}");
    assert_eq!(body, picture);
    for want in [
        "content-type: image/png",
        "content-disposition: inline; filename*=utf-8''p.png",
        "content-security-policy: default-src 'none'; sandbox",
        "x-content-type-options: nosniff",
        "cache-control: private, max-age=600\r\n",
        "cross-origin-resource-policy: cross-origin",
        "access-control-allow-origin: *",
    ] {
        assert!(head.contains(want), "{want} missing in {head}");
    }
    let (s, head, body) = http(&server, "GET", &get_file(&ph, "x.html", &max_key), b"").await;
    assert_eq!(s, 200);
    assert_eq!(body, page);
    assert!(
        head.contains("content-type: application/octet-stream"),
        "{head}"
    );
    assert!(head.contains("content-disposition: attachment;"), "{head}");
    assert!(head.contains("x-content-type-options: nosniff"));
    // The thumbnail follows the same rules.
    let (s, _, body) = http(&server, "GET", &get_file(&t, "t", &max_key), b"").await;
    assert_eq!((s, body), (200, thumb_bytes.clone()));
    let (s, _, _) = http(&server, "GET", &get_file(&t, "t", &tim_key), b"").await;
    assert_eq!(s, 404);

    // Refusals say nothing: no key, a made-up key, a short hash, a member who
    // may not view the channel, a hash nobody attached.
    let (s, head, body) = http(&server, "GET", &format!("/f/{h}/p.png"), b"").await;
    assert_eq!((s, body.len()), (404, 0), "{head}");
    // Readable from another page's address, so a client can tell it from a network error.
    assert!(head.contains("access-control-allow-origin: *"), "{head}");
    for path in [
        get_file(&h, "p.png", &"0".repeat(32)),
        get_file(&h[1..], "p.png", &max_key),
        get_file(&h, "p.png", &tim_key),
        get_file(&sha256(b"nothing"), "p.png", &max_key),
    ] {
        let (s, _, _) = http(&server, "GET", &path, b"").await;
        assert_eq!(s, 404, "{path}");
    }

    // One range.
    let range = |r: &str| format!("Range: bytes={r}\r\n");
    let (s, head, body) = http_with(
        &server,
        "GET",
        &get_file(&ph, "x.html", &max_key),
        &range("10-19"),
        b"",
    )
    .await;
    assert_eq!(s, 206, "{head}");
    assert_eq!(body, page[10..20]);
    assert!(
        head.contains(&format!("content-range: bytes 10-19/{}", page.len())),
        "{head}"
    );
    assert!(head.contains("content-security-policy"));
    let (_, head, body) = http_with(
        &server,
        "GET",
        &get_file(&ph, "x", &max_key),
        &range("-5"),
        b"",
    )
    .await;
    assert_eq!(body, page[page.len() - 5..], "{head}");
    let (_, _, body) = http_with(
        &server,
        "GET",
        &get_file(&ph, "x", &max_key),
        &range("490-"),
        b"",
    )
    .await;
    assert_eq!(body, page[490..]);
    // More than one range, or nonsense: the whole file.
    let (s, _, body) = http_with(
        &server,
        "GET",
        &get_file(&ph, "x", &max_key),
        &range("1-2,5-6"),
        b"",
    )
    .await;
    assert_eq!((s, body.len()), (200, page.len()));

    // The name in the address is not the one given: whatever it says
    // (here, what would inject a header), the file is saved under the name
    // it was attached as. How a name is written is `web.rs`'s unit test.
    for name in [
        "a%22b%0D%0AX-Evil%3A%201.txt",
        "gr%C3%B6%C3%9Fe.txt",
        "x.exe",
    ] {
        let (s, head, _) = http(&server, "GET", &get_file(&ph, name, &max_key), b"").await;
        assert_eq!(s, 200);
        assert!(!head.contains("x-evil"), "{head}");
        assert!(
            head.contains("content-disposition: attachment; filename*=utf-8''a.bin\r\n"),
            "{head}"
        );
    }

    // The author loses the right to view: their next request fails.
    let (s, _, _) = http(&server, "GET", &get_file(&h, "p.png", &mia_key), b"").await;
    assert_eq!(s, 200);
    owner
        .acted(json!({"k": "acl_set", "channel": secret, "perm": "view",
                      "subjects": [format!("u:{}", max.id)]}))
        .await;
    let (s, _, _) = http(&server, "GET", &get_file(&h, "p.png", &mia_key), b"").await;
    assert_eq!(s, 404);
    // A kicked member's key stops working at once.
    let (s, _, _) = http(&server, "GET", &get_file(&h, "p.png", &max_key), b"").await;
    assert_eq!(s, 200);
    owner
        .acted(json!({"k": "kick", "user": max.id, "reason": "test"}))
        .await;
    let (s, _, _) = http(&server, "GET", &get_file(&h, "p.png", &max_key), b"").await;
    assert_eq!(s, 404);
    drop(max2);

    // After every connection closed, a reconnect has the same key.
    let tim_signing = tim.key.clone();
    drop(tim);
    drop(tim2);
    let (_back, r) = again(&server, &tim_signing, "Tim").await;
    assert_eq!(r["file_key"], tim_key.as_str());
}

/// What a canvas writes: the frame header comes after two tables, past the
/// first 64 bytes. `fill` makes each one different.
fn jpeg(fill: u8) -> Vec<u8> {
    let mut file = vec![0xff, 0xd8, 0xff, 0xe0, 0, 16];
    file.extend(b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
    for table in [0, 1] {
        file.extend([0xff, 0xdb, 0, 67, table]);
        file.extend([fill; 64]);
    }
    file.extend([0xff, 0xc0, 0, 17, 8, 0, 30, 0, 40, 3]);
    file.extend([fill; 200]);
    file.extend([0xff, 0xd9]);
    file
}

#[tokio::test]
async fn a_jpeg_is_a_picture_and_a_thumbnail() {
    let (server, _owner, ready, mut others) = server_with(&["Mia", "Max"]).await;
    let max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let text = channel_id(&ready, "text");
    let (_max2, r) = again(&server, &max.key, "Max").await;
    let key = r["file_key"].as_str().unwrap().to_owned();

    let (photo, thumb) = (jpeg(1), jpeg(2));
    let h = mia.upload(&server, &text, &photo).await;
    let t = mia.upload(&server, &text, &thumb).await;
    let meta = json!({"files": [{"h": h, "n": "photo.jpg", "s": photo.len(),
                                 "m": "image/jpeg", "w": 40, "ht": 30, "t": t}]});
    let sent = mia.send_meta(&text, "jpegjpegjpegjpeg1", "", &meta).await;
    assert_eq!(sent["t"], "message", "{sent}");
    let (s, head, body) = http(&server, "GET", &get_file(&h, "photo.jpg", &key), b"").await;
    assert_eq!((s, body), (200, photo));
    assert!(head.contains("content-type: image/jpeg"), "{head}");
    assert!(head.contains("content-disposition: inline;"), "{head}");
}

fn on_disk(server: &TestServer, hash: &str) -> bool {
    server
        .dir
        .join("files")
        .join(&hash[..2])
        .join(hash)
        .exists()
}

#[tokio::test]
async fn files_go_when_their_message_goes() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia", "Max"]).await;
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let text = channel_id(&ready, "text");
    let (_max2, r) = again(&server, &max.key, "Max").await;
    let key = r["file_key"].as_str().unwrap().to_owned();
    let status = async |hash: &str| {
        http(&server, "GET", &get_file(hash, "a.bin", &key), b"")
            .await
            .0
    };

    // A deleted message takes its file along, from the disk too.
    let one = blob(1000);
    let h = mia.upload(&server, &text, &one).await;
    let sent = mia
        .send_meta(&text, "gonewithmessage01", "", &file_meta(&h, 1000))
        .await;
    assert_eq!(sent["t"], "message", "{sent}");
    assert_eq!(status(&h).await, 200);
    mia.delete(&text, "gonewithmessage01").await;
    mia.recv_t("deleted").await;
    assert_eq!(status(&h).await, 404);
    assert!(!on_disk(&server, &h));

    // The same bytes in two messages: the file stays until both are gone.
    let two = blob(1100);
    for id in ["samebytesfirst001", "samebytessecond01"] {
        let h = mia.upload(&server, &text, &two).await;
        let sent = mia.send_meta(&text, id, "", &file_meta(&h, 1100)).await;
        assert_eq!(sent["t"], "message", "{sent}");
    }
    let h = sha256(&two);
    mia.delete(&text, "samebytesfirst001").await;
    mia.recv_t("deleted").await;
    assert_eq!(status(&h).await, 200);
    assert!(on_disk(&server, &h));
    mia.delete(&text, "samebytessecond01").await;
    mia.recv_t("deleted").await;
    assert_eq!(status(&h).await, 404);
    assert!(!on_disk(&server, &h));

    // An edit may drop files, never add or change one.
    let (x, y, z) = (blob(1200), blob(1300), blob(1400));
    let (hx, hy, hz) = (
        mia.upload(&server, &text, &x).await,
        mia.upload(&server, &text, &y).await,
        mia.upload(&server, &text, &z).await,
    );
    let entry = |h: &str, n: usize| json!({"h": h, "n": "a.bin", "s": n, "m": "x/y"});
    let both = json!({"files": [entry(&hx, 1200), entry(&hy, 1300)]});
    let sent = mia.send_meta(&text, "editdropsfile0001", "x", &both).await;
    assert_eq!(sent["t"], "message", "{sent}");
    let edit = |mia: &Client, meta: &Value, content: &str| {
        let meta = meta.to_string();
        let sig = mia.sign(&auth::edit_payload(
            &mia.server_id,
            &text,
            "editdropsfile0001",
            FILE_TS + 1,
            &meta,
            content,
        ));
        json!({"t": "edit", "channel": text, "id": "editdropsfile0001", "ts": FILE_TS + 1,
               "content": content, "meta": meta, "sig": sig})
    };
    // Edits count as messages for the rate limit.
    tokio::time::sleep(Duration::from_secs(2)).await;
    for (meta, content) in [
        (json!({"files": [entry(&hx, 1200), entry(&hz, 1400)]}), "x"),
        (json!({"files": [entry(&hy, 1300), entry(&hx, 1200)]}), "x"),
        (
            json!({"files": [entry(&hx, 1200), entry(&hy, 1300), entry(&hz, 1400)]}),
            "x",
        ),
        (json!({}), ""),
    ] {
        let frame = edit(&mia, &meta, content);
        mia.send(frame).await;
        assert_eq!(mia.recv_t("error").await["code"], "bad_request", "{meta}");
    }
    assert_eq!(status(&hy).await, 200);
    let frame = edit(&mia, &json!({"files": [entry(&hx, 1200)]}), "x");
    mia.send(frame).await;
    mia.recv_t("edited").await;
    let changed = max.recv_t("file_changed").await;
    assert_eq!(changed["channel"], text.as_str());
    assert_eq!(changed["msg"], "editdropsfile0001");
    assert_eq!(changed["files"].as_array().unwrap().len(), 1, "{changed}");
    assert_eq!(changed["files"][0]["h"], hx.as_str());
    assert_eq!(status(&hy).await, 404);
    assert!(!on_disk(&server, &hy));
    assert_eq!(status(&hx).await, 200);

    // A ban with purge takes the banned member's files.
    owner
        .acted(json!({"k": "ban", "user": mia.id, "purge": 3600}))
        .await;
    assert_eq!(status(&hx).await, 404);
    assert!(!on_disk(&server, &hx));

    // So does deleting the channel.
    owner
        .acted(json!({"k": "channel_create", "name": "doomed", "kind": "text"}))
        .await;
    let ready = owner
        .resynced(|r| {
            r["channels"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["name"] == "doomed")
        })
        .await;
    let doomed = ready["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "doomed")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let h = max.upload(&server, &doomed, &blob(1500)).await;
    let sent = max
        .send_meta(&doomed, "doomedfile0000001", "", &file_meta(&h, 1500))
        .await;
    assert_eq!(sent["t"], "message", "{sent}");
    assert!(on_disk(&server, &h));
    owner
        .acted(json!({"k": "channel_delete", "id": doomed}))
        .await;
    assert!(!on_disk(&server, &h));
}

#[tokio::test]
async fn moderators_keep_the_files_in_order() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia", "Mo", "Max"]).await;
    let mut max = others.pop().unwrap();
    let mut mo = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let text = channel_id(&ready, "text");
    owner
        .acted(json!({"k": "role", "user": mo.id, "role": "mod"}))
        .await;
    let (_max2, r) = again(&server, &max.key, "Max").await;
    let key = r["file_key"].as_str().unwrap().to_owned();
    let status = async |hash: &str, name: &str| {
        http(&server, "GET", &get_file(hash, name, &key), b"")
            .await
            .0
    };

    // Three members each attach a file; Mia a second one with text.
    let sizes = [1000, 1100, 1200, 1500];
    let mut hashes = Vec::new();
    for (who, id, n, content) in [
        (0, "mod0filemia000001", sizes[0], ""),
        (1, "mod0filemo0000001", sizes[1], ""),
        (2, "mod0fileowner0001", sizes[2], ""),
        (0, "mod0filemia000002", sizes[3], "keep me"),
    ] {
        let who = match who {
            0 => &mut mia,
            1 => &mut mo,
            _ => &mut owner,
        };
        let h = who.upload(&server, &text, &blob(n)).await;
        let sent = who.send_meta(&text, id, content, &file_meta(&h, n)).await;
        assert_eq!(sent["t"], "message", "{sent}");
        hashes.push(h);
    }
    let _ = max.recv_t("message").await;

    // Only whoever manages messages lists a channel's files; never a DM.
    mia.send(json!({"t": "files_list", "channel": text})).await;
    assert_eq!(mia.recv_t("error").await["code"], "forbidden");
    mia.send(json!({"t": "dm_open", "user": max.id})).await;
    let dm = mia.recv_t("dm").await["dm"]["channel"]
        .as_str()
        .unwrap()
        .to_owned();
    mia.send(json!({"t": "files_list", "channel": dm})).await;
    assert_eq!(mia.recv_t("error").await["code"], "forbidden");
    mo.send(json!({"t": "files_list", "channel": dm})).await;
    assert_eq!(mo.recv_t("error").await["code"], "forbidden");
    mo.send(json!({"t": "files_list", "channel": text})).await;
    let list = mo.recv_t("files").await;
    assert_eq!(list["channel"], text.as_str());
    let entries = list["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 4);
    assert_eq!(entries[0]["hash"], hashes[3].as_str());
    assert_eq!(entries[0]["msg"], "mod0filemia000002");
    assert_eq!(entries[0]["uploader"], mia.id.as_str());
    assert_eq!(entries[0]["size"], 1500);
    assert_eq!(entries[0]["name"], "a.bin");
    assert_eq!(entries[0]["folder"], "/");
    assert!(entries[0]["mime"].is_string() && entries[0]["ts"].is_i64());
    let id = |i: usize| entries[3 - i]["id"].as_str().unwrap().to_owned();
    let (mia_file, mo_file, owner_file, mia_second) = (id(0), id(1), id(2), id(3));

    // The owner sees how much is stored; a member does not.
    let (_o, r) = again(&server, &owner.key, "Olivia").await;
    assert_eq!(r["storage"]["used"], sizes.iter().sum::<usize>());
    assert!(r["storage"]["quota"].as_i64().unwrap() > 0);
    let (_m, r) = again(&server, &max.key, "Max").await;
    assert!(r["storage"].is_null());

    // Moving: refused for bad targets, unknown files and a stale `from`.
    let mv = |file: &str, from: &str, folder: &str, name: &str| json!({"k": "file_move", "file": file, "from": from, "folder": folder, "name": name});
    assert_eq!(
        mo.refused(mv(&mia_file, "/a.bin", "maps", "a.bin")).await,
        "bad_request"
    );
    assert_eq!(
        mo.refused(mv(&mia_file, "/a.bin", "/", "b/c")).await,
        "bad_request"
    );
    assert_eq!(
        mo.refused(mv("nosuchfile", "/a.bin", "/", "b")).await,
        "not_found"
    );
    assert_eq!(
        mo.refused(mv(&mia_file, "/old.bin", "/", "b")).await,
        "bad_request"
    );
    // Nothing to change.
    assert_eq!(
        mo.refused(mv(&mia_file, "/a.bin", "/", "a.bin")).await,
        "bad_request"
    );
    // Not above one's own rank, nor outside the permission.
    assert_eq!(
        mo.refused(mv(&owner_file, "/a.bin", "/", "b")).await,
        "forbidden"
    );
    assert_eq!(
        mia.refused(mv(&mia_file, "/a.bin", "/", "b")).await,
        "forbidden"
    );

    // A member's file and one's own can be moved and renamed.
    mo.acted(mv(&mia_file, "/a.bin", "/maps", "dust.zip")).await;
    let changed = max.recv_t("file_changed").await;
    assert_eq!(changed["msg"], "mod0filemia000001");
    assert_eq!(
        changed["files"],
        json!([{"id": mia_file, "h": hashes[0], "n": "dust.zip"}])
    );
    mo.acted(mv(&mo_file, "/a.bin", "/", "mine.bin")).await;
    mo.send(json!({"t": "files_list", "channel": text})).await;
    let list = mo.recv_t("files").await;
    let moved = list["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == mia_file.as_str())
        .unwrap();
    assert_eq!(
        (moved["folder"].as_str(), moved["name"].as_str()),
        (Some("/maps"), Some("dust.zip"))
    );
    assert_eq!(status(&hashes[0], "dust.zip").await, 200);

    // Deleting follows the same rules.
    let rm = |file: &str, name: &str| json!({"k": "file_delete", "file": file, "name": name});
    assert_eq!(mo.refused(rm(&mia_file, "/a.bin")).await, "bad_request");
    assert_eq!(mo.refused(rm(&owner_file, "/a.bin")).await, "forbidden");
    mo.acted(rm(&mia_second, "/a.bin")).await;
    assert_eq!(max.recv_t("file_changed").await["msg"], "mod0filemo0000001");
    let changed = max.recv_t("file_changed").await;
    assert_eq!(changed["msg"], "mod0filemia000002");
    assert_eq!(changed["files"], json!([]));
    assert_eq!(status(&hashes[3], "a.bin").await, 404);
    assert!(!on_disk(&server, &hashes[3]));
    assert_eq!(status(&hashes[2], "a.bin").await, 200);
    max.send(json!({"t": "history", "channel": text})).await;
    let history = max.recv_t("history").await;
    let msg = history["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "mod0filemia000002")
        .unwrap();
    assert_eq!(msg["content"], "keep me");
    assert!(msg["files"].is_null());

    // The author editing the text does not bring the file back.
    tokio::time::sleep(Duration::from_secs(2)).await;
    let meta = file_meta(&hashes[3], 1500).to_string();
    let sig = mia.sign(&auth::edit_payload(
        &mia.server_id,
        &text,
        "mod0filemia000002",
        FILE_TS + 1,
        &meta,
        "still here",
    ));
    mia.send(
        json!({"t": "edit", "channel": text, "id": "mod0filemia000002",
        "ts": FILE_TS + 1, "content": "still here", "meta": meta, "sig": sig}),
    )
    .await;
    mia.recv_t("edited").await;
    assert_eq!(status(&hashes[3], "a.bin").await, 404);
    mo.send(json!({"t": "files_list", "channel": text})).await;
    assert_eq!(
        mo.recv_t("files").await["entries"]
            .as_array()
            .unwrap()
            .len(),
        3
    );

    // The owner may act on anyone's, and the log lists both acts, signed.
    owner.acted(rm(&mo_file, "/mine.bin")).await;
    mo.send(json!({"t": "audit_get"})).await;
    let audit = mo.recv_t("audit").await;
    let acts = |k: &str| {
        audit["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["act"].as_str().unwrap().contains(k) && !e["sig"].is_null())
            .count()
    };
    assert_eq!((acts("file_move"), acts("file_delete")), (2, 2));
}

/// The files of all channels in one list are for owner and admins, whoever
/// else manages files somewhere, and it holds no conversation and nothing
/// of a channel that is gone.
#[tokio::test]
async fn only_admins_list_the_files_of_all_channels() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia", "Mo", "Ada"]).await;
    let mut ada = others.pop().unwrap();
    let mut mo = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let text = channel_id(&ready, "text");
    let voice = channel_id(&ready, "voice");
    owner
        .acted(json!({"k": "role", "user": mo.id, "role": "mod"}))
        .await;
    owner
        .acted(json!({"k": "role", "user": ada.id, "role": "admin"}))
        .await;
    owner
        .acted(json!({"k": "channel_create", "name": "doomed", "kind": "text"}))
        .await;
    let (_o, r) = again(&server, &owner.key, "Olivia").await;
    let doomed = r["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "doomed")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for (channel, id, size) in [
        (&text, "allfiles000000001", 1000),
        (&doomed, "allfiles000000002", 1100),
        (&voice, "allfiles000000003", 1200),
    ] {
        let h = mia.upload(&server, channel, &blob(size)).await;
        let sent = mia.send_meta(channel, id, "", &file_meta(&h, size)).await;
        assert_eq!(sent["t"], "message", "{sent}");
    }

    let all = json!({"t": "files_list", "channel": ""});
    // Not a member, and not a moderator, who manages the files of each of
    // these channels; whatever else the frame says.
    for who in [&mut mia, &mut mo] {
        for frame in [
            all.clone(),
            json!({"t": "files_list", "channel": "", "role": "owner", "all": true}),
        ] {
            who.send(frame).await;
            assert_eq!(who.recv_t("error").await["code"], "forbidden");
        }
    }
    // What is no channel is not taken for all of them.
    for odd in [json!(" "), json!("*"), json!("\u{0}")] {
        ada.send(json!({"t": "files_list", "channel": odd})).await;
        assert_eq!(ada.recv_t("error").await["code"], "forbidden");
    }
    for odd in [json!(null), json!([]), json!(0)] {
        ada.send(json!({"t": "files_list", "channel": odd})).await;
        assert_eq!(ada.recv_t("error").await["code"], "bad_request");
    }

    ada.send(all.clone()).await;
    let list = ada.recv_t("files").await;
    assert_eq!(list["channel"], "");
    assert!(list["more"].is_null(), "{list}");
    let placed = |list: &Value| -> Vec<(String, i64)> {
        let entries = list["entries"].as_array().unwrap().iter();
        entries
            .map(|e| {
                let channel = e["channel"].as_str().unwrap().to_owned();
                (channel, e["size"].as_i64().unwrap())
            })
            .collect()
    };
    // The newest first, each with where it is.
    assert_eq!(
        placed(&list),
        [
            (voice.clone(), 1200),
            (doomed.clone(), 1100),
            (text.clone(), 1000)
        ]
    );
    // The list of one channel is what it was.
    ada.send(json!({"t": "files_list", "channel": text})).await;
    let one = ada.recv_t("files").await;
    assert_eq!(one["entries"].as_array().unwrap().len(), 1);
    assert!(one["entries"][0]["channel"].is_null() && one["more"].is_null());

    // Gone with its channel.
    owner
        .acted(json!({"k": "channel_delete", "id": doomed}))
        .await;
    ada.send(all.clone()).await;
    let list = ada.recv_t("files").await;
    assert_eq!(placed(&list), [(voice.clone(), 1200), (text.clone(), 1000)]);

    // An admin no longer: on the same connection, from the next request.
    owner
        .acted(json!({"k": "role", "user": ada.id, "role": "mod"}))
        .await;
    ada.send(all).await;
    assert_eq!(ada.recv_t("error").await["code"], "forbidden");
}

const PACKAGE: &str = "Schatter-0.1.0.AppImage";

async fn server_with_package() -> TestServer {
    let dir = std::env::temp_dir().join(format!("schatter-test-{}", auth::random_hex::<8>()));
    std::fs::create_dir_all(dir.join("desktop")).unwrap();
    std::fs::write(dir.join("desktop").join(PACKAGE), b"abc").unwrap();
    start_in(dir, &[]).await
}

#[tokio::test]
async fn info_lists_desktop_package() {
    let server = server_with_package().await;
    let (_, body) = http_get(&server, "/api/info").await;
    let info: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(info["desktop"]["version"], "0.1.0");
    assert_eq!(
        info["desktop"]["linux"],
        json!({"url": format!("/desktop/{PACKAGE}"), "size": 3,
               "sha256": "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"})
    );
    assert!(info["desktop"].get("windows").is_none());
    assert!(
        info["features"]
            .as_array()
            .unwrap()
            .contains(&json!("desktop"))
    );
}

#[tokio::test]
async fn desktop_download_serves_only_listed() {
    let server = server_with_package().await;
    let (head, body) = http_get(&server, &format!("/desktop/{PACKAGE}")).await;
    assert!(head.starts_with("http/1.1 200"), "{head}");
    assert!(
        head.contains("content-type: application/octet-stream"),
        "{head}"
    );
    assert!(head.contains("content-disposition: attachment"), "{head}");
    assert!(head.contains("content-length: 3"), "{head}");
    assert_eq!(body, b"abc");
    for path in [
        "/desktop/..%2Fschatter.db",
        "/desktop/other.AppImage",
        "/desktop/",
        "/desktop/a/b",
    ] {
        let (head, _) = http_get(&server, path).await;
        assert!(head.starts_with("http/1.1 404"), "{path}: {head}");
    }
}

/// The native client's packages are listed beside the desktop app's, in a
/// field of their own; a name that is not a release (`-rc.1`) is neither
/// listed nor served, whoever asks for it.
#[tokio::test]
async fn info_lists_the_native_client_apart_and_serves_only_releases() {
    let dir = std::env::temp_dir().join(format!("schatter-test-{}", auth::random_hex::<8>()));
    std::fs::create_dir_all(dir.join("desktop")).unwrap();
    let native = "schatter-native-0.2.0-windows-x86_64-setup.exe";
    let candidate = "schatter-native-0.3.0-rc.1-x86_64.AppImage";
    std::fs::write(dir.join("desktop").join(native), b"abc").unwrap();
    std::fs::write(dir.join("desktop").join(candidate), b"abc").unwrap();
    let server = start_in(dir, &[]).await;
    let (_, body) = http_get(&server, "/api/info").await;
    let info: Value = serde_json::from_slice(&body).unwrap();
    assert!(info.get("desktop").is_none());
    assert_eq!(info["native"]["version"], "0.2.0");
    assert_eq!(
        info["native"]["windows"]["url"],
        json!(format!("/desktop/{native}"))
    );
    assert!(info["native"].get("linux").is_none());
    let features = info["features"].as_array().unwrap();
    assert!(features.contains(&json!("native")) && !features.contains(&json!("desktop")));
    let (head, body) = http_get(&server, &format!("/desktop/{native}")).await;
    assert!(head.starts_with("http/1.1 200"), "{head}");
    assert_eq!(body, b"abc");
    let (head, _) = http_get(&server, &format!("/desktop/{candidate}")).await;
    assert!(head.starts_with("http/1.1 404"), "{head}");
}

#[tokio::test]
async fn info_without_packages_has_no_desktop() {
    let server = start(&[]).await;
    let (_, body) = http_get(&server, "/api/info").await;
    let info: Value = serde_json::from_slice(&body).unwrap();
    assert!(info.get("desktop").is_none());
    assert!(
        !info["features"]
            .as_array()
            .unwrap()
            .contains(&json!("desktop"))
    );
}

#[tokio::test]
async fn a_server_told_to_list_fewer_features_says_less_and_does_the_same() {
    // The list is the same wherever the server describes itself, in the
    // server's own order whatever order the option named.
    let (server, mut owner, ready, mut others) =
        server_with_args(&["--only-features=edit,act"], &["Mo"]).await;
    let mut mo = others.pop().unwrap();
    let listed = json!(["act", "edit"]);
    assert_eq!(ready["server"]["features"], listed);
    let (_, body) = http_get(&server, "/api/info").await;
    let info: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(info["features"], listed);
    let (ws, _) = tokio_tungstenite::connect_async(format!("ws://{}/ws", server.addr))
        .await
        .unwrap();
    let mut knocking = Client {
        ws,
        key: new_key(),
        id: String::new(),
        server_id: String::new(),
    };
    knocking
        .send(json!({"t": "hello", "nonce": auth::random_hex::<32>()}))
        .await;
    assert_eq!(knocking.recv().await["server"]["features"], listed);
    owner
        .acted(json!({"k": "server_update", "name": "Older"}))
        .await;
    assert_eq!(mo.recv_t("server").await["server"]["features"], listed);

    // A client that does not keep to the list finds the server it would
    // find without the option. What is not listed is still answered:
    mo.send(json!({"t": "presence_get", "user": owner.id}))
        .await;
    assert_eq!(mo.recv_t("presence").await["presence"]["devices"], 1);
    // and still under the rules that hold for it. Leaving a feature out of
    // the list gives nobody anything.
    mo.send(json!({"t": "acl_get", "channel": ""})).await;
    assert_eq!(mo.recv_t("error").await["code"], "forbidden");
    assert_eq!(
        mo.refused(json!({"k": "channel_create", "name": "mine", "kind": "text"}))
            .await,
        "forbidden"
    );
    // Nor does a server that lists nothing take what servers took before
    // there were signed actions.
    let (_bare, mut alone, ready, _) = server_with_args(&["--only-features=none"], &[]).await;
    assert_eq!(ready["server"]["features"], json!([]));
    alone.send(json!({"t": "invite_create"})).await;
    assert_eq!(alone.recv_t("error").await["code"], "unsupported");

    // A name the server does not know is refused before anything is made:
    // the test that named it would otherwise test nothing.
    let dir = std::env::temp_dir().join(format!("schatter-test-{}", auth::random_hex::<8>()));
    let refused = Server::bind(Config::parse_from([
        "schatter".to_owned(),
        "--listen=127.0.0.1:0".to_owned(),
        format!("--data-dir={}", dir.display()),
        "--only-features=act,polls".to_owned(),
    ]))
    .await;
    match refused {
        Ok(_) => panic!("a server started with a feature it does not have"),
        Err(e) => assert!(e.to_string().contains("polls"), "{e}"),
    }
    assert!(!dir.exists());
}

#[cfg(unix)]
#[tokio::test]
async fn desktop_download_refuses_a_replaced_file() {
    let server = server_with_package().await;
    let path = server.dir.join("desktop").join(PACKAGE);
    let other = server.dir.join("other");
    std::fs::write(&other, b"abc").unwrap();
    std::fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(&other, &path).unwrap();
    let (head, _) = http_get(&server, &format!("/desktop/{PACKAGE}")).await;
    assert!(head.starts_with("http/1.1 404"), "{head}");
}

// Clients are not trusted.
//
// Anyone can write a client. What follows is what a client that does not
// behave gets from the server.

impl Client {
    /// Sends a message signed over `ts` and returns the server's answer:
    /// the `message` it became, or the `error`.
    async fn say_at(&mut self, channel: &str, id: &str, ts: i64) -> Value {
        let sig = self.sign(&auth::message_payload(
            &self.server_id,
            channel,
            id,
            ts,
            "hi",
        ));
        self.send(json!({
            "t": "send", "channel": channel, "id": id, "ts": ts, "content": "hi", "sig": sig,
        }))
        .await;
        loop {
            let frame = self.recv().await;
            if frame["t"] == "error" || (frame["t"] == "message" && frame["m"]["id"] == id) {
                return frame;
            }
        }
    }
}

fn database(server: &TestServer) -> rusqlite::Connection {
    let conn = rusqlite::Connection::open(server.dir.join("schatter.db")).unwrap();
    conn.busy_timeout(Duration::from_secs(5)).unwrap();
    conn
}

#[tokio::test]
async fn budgets_belong_to_the_member_not_to_the_connection() {
    let (server, _owner, ready, mut others) = server_with(&["Mo"]).await;
    let general = channel_id(&ready, "text");
    let mut first = others.remove(0);
    let key = first.key.clone();

    // The burst a member has, used up on one connection.
    for n in 0..8 {
        first.say(&general, &format!("burst{n:011}"), "hi").await;
    }
    for _ in 0..8 {
        assert_eq!(first.recv_t("message").await["m"]["author"], first.id);
    }

    // A second connection of theirs draws on what is left of it, which is
    // next to nothing ...
    let (mut second, verdict) = again(&server, &key, "Mo").await;
    assert_eq!(verdict["t"], "ready");
    let mut refused = 0;
    for n in 0..8 {
        second.say(&general, &format!("second{n:010}"), "hi").await;
    }
    second.send(json!({"t": "bans_get"})).await;
    loop {
        let frame = second.recv().await;
        if frame["t"] == "error" && frame["code"] == "rate_limited" {
            refused += 1;
        } else if frame["t"] == "error" {
            // The answer to `bans_get`, which a member may not ask for:
            // everything before it has been answered.
            break;
        }
    }
    assert!(refused >= 5, "only {refused} of 8 were refused");

    // ... and so does one opened after both are closed.
    drop(first);
    drop(second);
    let (mut third, verdict) = again(&server, &key, "Mo").await;
    assert_eq!(verdict["t"], "ready");
    let mut refused = 0;
    for n in 0..8 {
        third.say(&general, &format!("third{n:011}"), "hi").await;
    }
    third.send(json!({"t": "bans_get"})).await;
    loop {
        let frame = third.recv().await;
        if frame["t"] == "error" && frame["code"] == "rate_limited" {
            refused += 1;
        } else if frame["t"] == "error" {
            break;
        }
    }
    assert!(refused >= 5, "only {refused} of 8 were refused");
}

#[tokio::test]
async fn a_member_can_only_connect_so_often() {
    let (server, _owner, _ready, mut others) = server_with(&["Mo"]).await;
    let key = others.remove(0).key.clone();

    let mut admitted = 0;
    let mut refused = None;
    let started = std::time::Instant::now();
    for _ in 0..60 {
        let join = Join {
            name: "Mo",
            ..Default::default()
        };
        let (mut client, verdict) = Client::connect(&server, key.clone(), join).await;
        let _ = client.ws.close(None).await;
        if verdict["t"] == "ready" {
            admitted += 1;
            continue;
        }
        assert_eq!(verdict["code"], "rate_limited", "{verdict}");
        let message = verdict["message"].as_str().unwrap();
        // The server may not have noticed yet that the earlier ones closed.
        if message.contains("too many places") {
            tokio::time::sleep(Duration::from_millis(20)).await;
            continue;
        }
        refused = Some(message.to_owned());
        break;
    }
    assert!(
        refused.is_some(),
        "{admitted} connections and never refused"
    );
    // The invite's connection was the first; twenty are had at once, and
    // one more every two seconds that the loop took (fix-14: a slow
    // machine is let in more often, not refused sooner).
    let refilled = (started.elapsed().as_secs_f64() / 2.0).ceil() as usize;
    assert!((15..=25 + refilled).contains(&admitted), "{admitted}");
}

#[tokio::test]
async fn times_are_dates_every_client_can_read() {
    let (_server, mut owner, ready, _) = server_with(&[]).await;
    let general = channel_id(&ready, "text");
    const LAST: i64 = 8_640_000_000_000_000;

    for (n, ts) in [-1, i64::MIN, LAST + 1, (1 << 53) + 1, i64::MAX]
        .into_iter()
        .enumerate()
    {
        let answer = owner.say_at(&general, &format!("badtime{n:09}"), ts).await;
        assert_eq!(answer["code"], "bad_request", "{ts}: {answer}");
    }
    for (n, ts) in [0, 1_700_000_000_000, LAST].into_iter().enumerate() {
        let answer = owner.say_at(&general, &format!("goodtime{n:08}"), ts).await;
        assert_eq!(answer["m"]["ts"], ts, "{answer}");
    }

    // The same for an action, a deletion and a reaction.
    let act = json!({"k": "invite_create"}).to_string();
    let id = auth::random_hex::<10>();
    let sig = owner.sign(&auth::act_payload(&owner.server_id, &id, -5, &act));
    owner
        .send(json!({"t": "act", "id": id, "ts": -5, "act": act, "sig": sig}))
        .await;
    assert_eq!(owner.recv_t("error").await["code"], "bad_request");

    let target = "goodtime00000000";
    let sig = owner.sign(&auth::delete_payload(
        &owner.server_id,
        &general,
        target,
        LAST + 1,
    ));
    owner
        .send(json!({"t": "delete", "channel": general, "id": target, "ts": LAST + 1, "sig": sig}))
        .await;
    assert_eq!(owner.recv_t("error").await["code"], "bad_request");

    let sig = owner.sign(&auth::react_payload(
        &owner.server_id,
        &general,
        target,
        -1,
        true,
        "👍",
    ));
    owner
        .send(json!({
            "t": "react", "channel": general, "id": target, "emoji": "👍", "on": true,
            "ts": -1, "sig": sig,
        }))
        .await;
    assert_eq!(owner.recv_t("error").await["code"], "bad_request");

    // Times that say when something ends.
    let nobody = hex::encode(new_key().verifying_key().to_bytes());
    assert_eq!(
        owner
            .refused(json!({"k": "ban", "user": nobody, "until": LAST + 1}))
            .await,
        "bad_request"
    );
    assert_eq!(
        owner
            .refused(json!({"k": "invite_create", "expires_in": i64::MAX}))
            .await,
        "bad_request"
    );
    owner
        .acted(json!({"k": "ban", "user": nobody, "until": LAST}))
        .await;
}

#[tokio::test]
async fn saying_the_same_again_in_voice_is_not_passed_on() {
    let (_server, mut owner, ready, mut others) = server_with(&["Mo"]).await;
    let lounge = channel_id(&ready, "voice");
    let mo = &mut others[0];
    let offer = include_str!("fixtures/chrome_offer.sdp");

    owner
        .send(json!({"t": "voice_join", "channel": lounge, "sdp": offer}))
        .await;
    owner.recv_t("voice_answer").await;
    assert_eq!(mo.recv_t("voice_state").await["state"]["user"], owner.id);

    owner
        .send(json!({"t": "voice_state", "muted": true, "deafened": false}))
        .await;
    assert_eq!(mo.recv_t("voice_state").await["state"]["muted"], true);

    // Muted is muted; stopping a share that is not running stops nothing.
    for _ in 0..5 {
        owner
            .send(json!({"t": "voice_state", "muted": true, "deafened": false}))
            .await;
        owner.send(json!({"t": "screen_stop"})).await;
    }
    mo.expect_no("voice_state").await;

    // Flipping it for real has a budget of its own.
    let mut refused = false;
    for n in 0..40 {
        owner
            .send(json!({"t": "voice_state", "muted": n % 2 == 0, "deafened": false}))
            .await;
    }
    owner.send(json!({"t": "invite_list"})).await;
    loop {
        let frame = owner.recv().await;
        if frame["t"] == "error" {
            assert_eq!(frame["code"], "rate_limited", "{frame}");
            refused = true;
        } else if frame["t"] == "invites" {
            break;
        }
    }
    assert!(refused);
}

#[tokio::test]
async fn lists_a_member_fills_have_an_end() {
    let (server, mut owner, _ready, mut others) = server_with(&["Mo"]).await;
    let mo = &mut others[0];
    let db = database(&server);
    let someone = || hex::encode(new_key().verifying_key().to_bytes());

    // The block list.
    let known = someone();
    for n in 0..1000 {
        let blocked = if n == 0 { known.clone() } else { someone() };
        db.execute(
            "INSERT INTO blocks (user, blocked) VALUES (?1, ?2)",
            [&mo.id, &blocked],
        )
        .unwrap();
    }
    mo.send(json!({"t": "block", "user": someone(), "on": true}))
        .await;
    assert_eq!(mo.recv_t("error").await["code"], "bad_request");
    // Blocking someone who is on it already is no error, and changes
    // nothing (so it tells nothing); taking someone off works.
    mo.send(json!({"t": "block", "user": known, "on": true}))
        .await;
    mo.expect_none(&["dm_settings", "error"]).await;
    mo.send(json!({"t": "block", "user": known, "on": false}))
        .await;
    let settings = mo.recv_t("dm_settings").await;
    assert_eq!(settings["blocked"].as_array().unwrap().len(), 999);

    // Invites: where members may make them, fifty that work are the most.
    owner
        .acted(json!({"k": "server_update", "invites_by": "member"}))
        .await;
    let now = 1_700_000_000_000i64;
    for n in 0..49 {
        // The one revoked below has the form of a code the server makes.
        let code = match n {
            0 => "abcdefghjkmn".to_owned(),
            n => format!("live{n}"),
        };
        db.execute(
            "INSERT INTO invites (code, created_by, created_at) VALUES (?1, ?2, ?3)",
            rusqlite::params![code, mo.id, now],
        )
        .unwrap();
    }
    // Two that ran out, one of them after someone came in with it.
    for (code, uses) in [("deadunused", 0), ("deadused", 1)] {
        db.execute(
            "INSERT INTO invites (code, created_by, created_at, uses, expires_at)
             VALUES (?1, ?2, ?3, ?4, 1)",
            rusqlite::params![code, mo.id, now, uses],
        )
        .unwrap();
    }
    mo.act(json!({"k": "invite_create"})).await;
    mo.recv_t("invite").await;
    assert_eq!(
        mo.refused(json!({"k": "invite_create"})).await,
        "bad_request"
    );
    // Revoking one makes room for one.
    owner
        .acted(json!({"k": "invite_revoke", "code": "abcdefghjkmn"}))
        .await;
    mo.act(json!({"k": "invite_create"})).await;
    mo.recv_t("invite").await;

    owner.send(json!({"t": "invite_list"})).await;
    let invites = owner.recv_t("invites").await["invites"].clone();
    let codes: Vec<&str> = invites
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["code"].as_str().unwrap())
        .collect();
    assert!(
        !codes.contains(&"deadunused"),
        "forgotten when the next was made"
    );
    assert!(
        codes.contains(&"deadused"),
        "kept: it says how someone got in"
    );

    // The lists a moderator asks for are one frame each and stay one.
    for n in 0..1500 {
        db.execute(
            "INSERT INTO bans (user, banned_by, at) VALUES (?1, ?2, ?3)",
            rusqlite::params![format!("{n:064x}"), owner.id, now + n],
        )
        .unwrap();
        db.execute(
            "INSERT INTO invites (code, created_by, created_at) VALUES (?1, ?2, ?3)",
            rusqlite::params![format!("many{n}"), owner.id, now + n],
        )
        .unwrap();
    }
    owner.send(json!({"t": "bans_get"})).await;
    let bans = owner.recv_t("bans").await["bans"].clone();
    assert_eq!(bans.as_array().unwrap().len(), 1000);
    assert_eq!(bans[0]["user"], format!("{:064x}", 1499), "newest first");
    owner.send(json!({"t": "invite_list"})).await;
    let invites = owner.recv_t("invites").await["invites"].clone();
    assert_eq!(invites.as_array().unwrap().len(), 1000);
}

#[tokio::test]
async fn what_names_nothing_changes_nothing() {
    let (_server, mut owner, _ready, mut others) = server_with(&["Mo"]).await;
    let mo = &mut others[0];
    assert_eq!(
        owner
            .refused(json!({"k": "group_update", "id": "nosuchgroup", "name": "x"}))
            .await,
        "not_found"
    );
    assert_eq!(
        owner
            .refused(json!({"k": "group_delete", "id": "nosuchgroup"}))
            .await,
        "not_found"
    );
    // Nobody was told everything again for it, and nothing was logged.
    mo.expect_no("ready").await;
    owner.send(json!({"t": "audit_get"})).await;
    let log = owner.recv_t("audit").await["entries"].clone();
    assert!(
        log.as_array()
            .unwrap()
            .iter()
            .all(|e| !e["act"].as_str().unwrap().contains("nosuchgroup")),
        "{log}"
    );
}

#[tokio::test]
async fn errors_do_not_echo_at_length() {
    let (_server, mut owner, ready, _) = server_with(&[]).await;
    let general = channel_id(&ready, "text");

    // A frame of a kind that does not exist, with a very long name.
    owner.send(json!({"t": "x".repeat(50_000)})).await;
    let error = owner.recv_t("error").await;
    assert_eq!(error["code"], "bad_request");
    assert!(error["message"].as_str().unwrap().len() < 400, "{error}");

    // An id far longer than any id.
    let id = "a".repeat(50_000);
    owner
        .send(json!({
            "t": "send", "channel": general, "id": id, "ts": 1, "content": "hi", "sig": "",
        }))
        .await;
    let error = owner.recv_t("error").await;
    assert_eq!(error["code"], "bad_request");
    assert_eq!(error["ref"], Value::Null, "the id is not sent back");

    // One of valid length is, so the client knows what failed.
    owner
        .send(json!({
            "t": "send", "channel": general, "id": "short", "ts": 1, "content": "hi", "sig": "",
        }))
        .await;
    assert_eq!(owner.recv_t("error").await["ref"], "short");
}

#[tokio::test]
async fn frames_that_say_nothing_still_count() {
    let (_server, mut owner, _ready, _) = server_with(&[]).await;
    // Sixty are had at once, thirty more each second: a hundred and fifty
    // pings and binary frames hold up what comes after them for seconds.
    let started = std::time::Instant::now();
    for n in 0..150 {
        let frame = if n % 2 == 0 {
            Message::Ping(vec![0; 16].into())
        } else {
            Message::Binary(vec![0; 16].into())
        };
        owner.ws.send(frame).await.unwrap();
    }
    owner.send(json!({"t": "invite_list"})).await;
    owner.recv_t("invites").await;
    let waited = started.elapsed();
    assert!(waited >= Duration::from_millis(1500), "{waited:?}");
}

// What whoever runs the server sets, and no client can change.

impl Client {
    /// Sends `content` as message `id` and returns the server's answer.
    async fn write(&mut self, channel: &str, id: &str, content: &str) -> Value {
        self.say(channel, id, content).await;
        loop {
            let frame = self.recv().await;
            if frame["t"] == "error" || (frame["t"] == "message" && frame["m"]["id"] == id) {
                return frame;
            }
        }
    }
}

#[tokio::test]
async fn a_member_writes_only_so_much_text_a_day() {
    let (server, mut owner, ready, mut others) =
        server_with_args(&["--text-daily-kb=2"], &["Mo"]).await;
    let general = channel_id(&ready, "text");
    let mo = &mut others[0];
    let long = "x".repeat(600);

    // Two thousand bytes a day, and a message counts as its text and 250
    // for the row it takes: two of 600 fit, a third does not.
    for id in ["firstfirstfirst01", "secondsecondsec02"] {
        assert_eq!(mo.write(&general, id, &long).await["t"], "message");
    }
    let third = mo.write(&general, "thirdthirdthird03", &long).await;
    assert_eq!(third["code"], "daily_limit", "{third}");
    assert_eq!(third["ref"], "thirdthirdthird03");

    // A message sent again, because its answer got lost, uses up nothing ...
    let resent = mo.write(&general, "firstfirstfirst01", &long).await;
    assert_eq!(resent["code"], "bad_request", "{resent}");
    // ... and neither does one that is refused for another reason.
    let unsigned = json!({
        "t": "send", "channel": general, "id": "unsignedunsigned1", "ts": 1,
        "content": "y".repeat(40), "sig": "",
    });
    mo.send(unsigned).await;
    assert_eq!(mo.recv_t("error").await["code"], "bad_signature");
    // 1700 of 2000 are used: forty letters and their row still fit.
    let small = mo
        .write(&general, "smallsmallsmall04", &"y".repeat(40))
        .await;
    assert_eq!(small["t"], "message", "{small}");

    // An edit is text written too: it cannot be the way around.
    let edit = |c: &Client, content: &str| {
        let id = "smallsmallsmall04";
        let sig = c.sign(&auth::edit_payload(
            &c.server_id,
            &general,
            id,
            1_700_000_000_001,
            "",
            content,
        ));
        json!({"t": "edit", "channel": general, "id": id, "ts": 1_700_000_000_001i64,
               "content": content, "sig": sig})
    };
    let frame = edit(mo, &"z".repeat(100));
    mo.send(frame).await;
    assert_eq!(mo.recv_t("error").await["code"], "daily_limit");
    let frame = edit(mo, &"z".repeat(10));
    mo.send(frame).await;
    assert_eq!(mo.recv_t("edited").await["content"], "z".repeat(10));

    // Everyone has their own day, the owner like anyone else ...
    assert_eq!(
        owner.write(&general, "ownerownerowner01", &long).await["t"],
        "message"
    );
    // ... and the count is the member's, not the connection's. (A pause:
    // by now Mo has also used up how many messages may be sent at once.)
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let key = mo.key.clone();
    let (mut back, _) = again(&server, &key, "Mo").await;
    let refused = back.write(&general, "backbackbackback1", "hello").await;
    assert_eq!(refused["code"], "daily_limit", "{refused}");

    // A new day starts from nothing.
    database(&server)
        .execute("UPDATE users SET text_day = text_day - 1", [])
        .unwrap();
    let fresh = back.write(&general, "freshfreshfresh01", &long).await;
    assert_eq!(fresh["t"], "message", "{fresh}");
}

#[tokio::test]
async fn text_can_be_left_unlimited() {
    let (_server, mut owner, ready, _) = server_with_args(&["--text-daily-kb=0"], &[]).await;
    let general = channel_id(&ready, "text");
    let answer = owner
        .write(&general, "nolimitnolimit001", &"x".repeat(4000))
        .await;
    assert_eq!(answer["t"], "message", "{answer}");
}

#[tokio::test]
async fn the_ban_list_has_an_end() {
    let (server, mut owner, _ready, _) = server_with_args(&["--max-bans=2"], &[]).await;
    let someone = || hex::encode(new_key().verifying_key().to_bytes());
    let (first, second, third) = (someone(), someone(), someone());

    owner.acted(json!({"k": "ban", "user": first})).await;
    owner.acted(json!({"k": "ban", "user": second})).await;
    assert_eq!(
        owner.refused(json!({"k": "ban", "user": third})).await,
        "bad_request"
    );
    // Changing a ban that exists adds none.
    owner
        .acted(json!({"k": "ban", "user": first, "reason": "spam"}))
        .await;
    // Lifting one makes room for one.
    owner.acted(json!({"k": "unban", "user": second})).await;
    owner.acted(json!({"k": "ban", "user": third})).await;

    // One that has run out does not count, and goes when the next is made.
    let db = database(&server);
    db.execute("UPDATE bans SET until = 1 WHERE user = ?1", [&first])
        .unwrap();
    owner.acted(json!({"k": "ban", "user": second})).await;
    let left: i64 = db
        .query_row("SELECT COUNT(*) FROM bans", [], |r| r.get(0))
        .unwrap();
    assert_eq!(left, 2);
    assert_eq!(
        owner.refused(json!({"k": "ban", "user": someone()})).await,
        "bad_request"
    );
}

/// The start of the answer to a plain request on a new connection; empty
/// if the server closed it without one.
async fn knock(server: &TestServer) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut tcp = tokio::net::TcpStream::connect(server.addr).await.unwrap();
    let request = "GET /api/info HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";
    // Refused connections are closed at once: writing may already fail.
    let _ = tcp.write_all(request.as_bytes()).await;
    let mut response = Vec::new();
    let _ = tcp.read_to_end(&mut response).await;
    String::from_utf8_lossy(&response[..response.len().min(12)]).into_owned()
}

#[tokio::test]
async fn an_address_connects_only_so_often() {
    let server = start(&["--max-connects-per-minute=5"]).await;
    for n in 0..5 {
        assert_eq!(knock(&server).await, "HTTP/1.1 200", "connection {n}");
    }
    // None of the five is open anymore; the sixth is refused all the same.
    assert_eq!(knock(&server).await, "");
    assert_eq!(knock(&server).await, "");

    // With no limit set, there is none.
    let server = start(&["--max-connects-per-minute=0"]).await;
    for n in 0..200 {
        assert_eq!(knock(&server).await, "HTTP/1.1 200", "connection {n}");
    }
}

// A crowd of clients that send whatever comes to mind.

/// Small deterministic generator: a failing run can be run again.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
    fn pick<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.below(of.len())]
    }
}

/// What the crowd knows about the server it is let loose on.
struct Known {
    server_id: String,
    text: String,
    voice: String,
    users: Vec<String>,
    messages: Vec<String>,
    group: String,
    invite: String,
    /// A table the crowd may sit at (tables are on).
    table: String,
}

/// A value no honest client would put there.
fn hostile(rng: &mut Rng, known: &Known) -> Value {
    match rng.below(30) {
        0 => Value::Null,
        1 => json!(true),
        2 => json!(-1),
        3 => json!(0),
        4 => json!(i64::MAX),
        5 => json!(i64::MIN),
        6 => json!(u64::MAX),
        7 => json!(1.5),
        8 => json!(1e300),
        9 => json!(""),
        10 => json!(" "),
        11 => json!("x".repeat(1 + rng.below(70_000))),
        12 => json!("\u{0}"),
        13 => json!("a\nb\r\nc"),
        14 => json!("\u{202E}\u{200B}\u{FEFF}"),
        15 => json!("🙂".repeat(1 + rng.below(3000))),
        16 => json!("' OR 1=1 --"),
        17 => json!("../../../../etc/passwd"),
        18 => json!([]),
        19 => json!({}),
        20 => json!(vec!["x"; 1 + rng.below(3000)]),
        21 => json!({"k": "leave", "t": "send", "id": {"id": [null]}}),
        // Something real, in a place it does not belong.
        22 => json!(known.text),
        23 => json!(known.voice),
        24 => json!(rng.pick(&known.users)),
        25 => json!(rng.pick(&known.messages)),
        26 => json!(known.group),
        27 => json!(known.server_id),
        28 => json!("f".repeat(64)),
        _ => json!(8_640_000_000_000_001i64),
    }
}

/// Replaces, drops or adds something in `value`, at any depth.
fn spoil(value: &mut Value, rng: &mut Rng, known: &Known) {
    let Value::Object(map) = value else {
        *value = hostile(rng, known);
        return;
    };
    let keys: Vec<String> = map.keys().filter(|k| *k != "t").cloned().collect();
    if keys.is_empty() || rng.chance(10) {
        map.insert(
            (*rng.pick(&["x", "id", "user", "ts", "k"])).into(),
            hostile(rng, known),
        );
        return;
    }
    let key = rng.pick(&keys).clone();
    match rng.below(10) {
        0 => {
            map.remove(&key);
        }
        1..=2 if map[&key].is_object() || map[&key].is_array() => {
            let inner = map.get_mut(&key).unwrap();
            match inner {
                Value::Array(items) if !items.is_empty() => {
                    let at = rng.below(items.len());
                    spoil(&mut items[at], rng, known);
                }
                other => spoil(other, rng, known),
            }
        }
        _ => {
            map.insert(key, hostile(rng, known));
        }
    }
}

/// A statement of the kind `act` frames carry, as an honest client makes it.
fn some_action(rng: &mut Rng, known: &Known) -> Value {
    let user = rng.pick(&known.users).clone();
    let far = 1_900_000_000_000i64;
    match rng.below(40) {
        // Those that take someone or something away come up seldom, so the
        // crowd keeps something to work on.
        0 => json!({"k": "leave"}),
        1 => json!({"k": "kick", "user": user, "reason": "fuzz"}),
        2 => json!({"k": "ban", "user": user, "until": far, "reason": "fuzz", "purge": 60,
                    "block_addr": false}),
        3 => json!({"k": "channel_delete", "id": known.text}),
        4 => json!({"k": "role", "user": user, "role": "owner"}),
        5 | 6 => json!({"k": "role", "user": user, "role": rng.pick(&["member", "mod", "admin"])}),
        7 | 8 => json!({"k": "timeout", "user": user, "until": db_now() + 60_000, "reason": "r"}),
        9 => json!({"k": "timeout", "user": user, "until": null}),
        10 => json!({"k": "unban", "user": user}),
        11 | 12 => json!({"k": "voice_mute", "user": user, "on": rng.chance(50)}),
        13 => json!({"k": "voice_kick", "user": user}),
        14 => json!({"k": "invite_revoke", "code": known.invite}),
        15 | 16 => json!({"k": "invite_create", "max_uses": 3, "expires_in": 3600}),
        17 | 18 => {
            json!({"k": "channel_create", "name": "fuzz", "kind": rng.pick(&["text", "voice"])})
        }
        19 | 20 => json!({"k": "channel_update", "id": known.text, "name": "general",
                          "topic": "about", "position": rng.below(5)}),
        21..=23 => {
            json!({"k": "acl_set", "channel": rng.pick(&[known.text.as_str(), known.voice.as_str(), ""]),
                          "perm": rng.pick(&["view", "send", "react", "speak", "share", "attach",
                                             "mention_everyone", "manage_messages"]),
                          "subjects": [format!("u:{user}"), format!("g:{}", known.group), "r:mod"]})
        }
        24 => json!({"k": "acl_set", "channel": known.text, "perm": "view", "subjects": null}),
        25 | 26 => json!({"k": "group_create", "name": "crowd", "color": "#a1b2c3"}),
        27 | 28 => {
            json!({"k": "group_update", "id": known.group, "name": "crowd", "color": "#000000"})
        }
        29 => json!({"k": "group_delete", "id": known.group}),
        30..=32 => {
            json!({"k": "group_member", "group": known.group, "user": user, "on": rng.chance(70)})
        }
        33 | 34 => {
            json!({"k": "server_update", "name": "Crowded", "invites_by": rng.pick(&["mod", "member"])})
        }
        35 | 36 => {
            json!({"k": "file_move", "file": "f".repeat(32), "from": "/a.txt", "folder": "/b", "name": "c.txt"})
        }
        _ => {
            let (on, n) = (rng.chance(50), rng.below(12));
            rng.pick(&[
                json!({"k": "file_delete", "file": "f".repeat(32), "name": "/a.txt"}),
                json!({"k": "cases", "on": on}),
                json!({"k": "cases", "group": known.group}),
                json!({"k": "case_gift", "user": user, "n": n}),
                json!({"k": "bot", "user": user, "on": on}),
                json!({"k": "guests", "on": on}),
                json!({"k": "guests", "on": true, "promote": n < 6, "lobby": "Lobby"}),
            ])
            .clone()
        }
    }
}

/// Characters of a poke's text, as the server holds it.
const MAX_POKE: usize = 100;

fn db_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

/// One frame from `who`: honest about a third of the time, spoiled the
/// rest. What is signed is signed after it was spoiled where it still can
/// be, so that the checks behind the signature are reached too.
fn some_frame(rng: &mut Rng, known: &Known, who: &Client) -> String {
    use base64::Engine as _;
    let b64 = |file: &[u8]| base64::engine::general_purpose::STANDARD.encode(file);
    let user = rng.pick(&known.users).clone();
    let message = rng.pick(&known.messages).clone();
    let channel = if rng.chance(85) {
        &known.text
    } else {
        &known.voice
    }
    .clone();
    let id = auth::random_hex::<10>();
    let ts = 1_700_000_000_000i64 + rng.below(1_000_000) as i64;
    let honest = rng.chance(35);
    let spoiled = |value: &mut Value, rng: &mut Rng| {
        if !honest {
            for _ in 0..1 + rng.below(2) {
                spoil(value, rng, known);
            }
        }
    };
    let text = |v: &Value, key: &str| v[key].as_str().map(str::to_owned);
    let sid = &known.server_id;

    let mut frame = match rng.below(68) {
        0..=7 => {
            let mut f =
                json!({"t": "send", "channel": channel, "id": id, "ts": ts, "content": "hello"});
            if rng.chance(50) {
                let mut meta =
                    json!({"re": message, "at": [user], "all": false, "here": rng.chance(10)});
                if rng.chance(30) {
                    meta["files"] = json!([{"h": "ab".repeat(32), "n": "a.png", "s": 10, "m": "image/png",
                                            "w": 4, "ht": 4, "t": "cd".repeat(32)}]);
                    meta["dir"] = json!("/maps");
                }
                spoiled(&mut meta, rng);
                f["meta"] = json!(meta.to_string());
            }
            spoiled(&mut f, rng);
            if let (Some(c), Some(i), Some(t), Some(body)) = (
                text(&f, "channel"),
                text(&f, "id"),
                f["ts"].as_i64(),
                text(&f, "content"),
            ) {
                let payload = match text(&f, "meta") {
                    Some(meta) => auth::message_payload_v2(sid, &c, &i, t, &meta, &body),
                    None => auth::message_payload(sid, &c, &i, t, &body),
                };
                f["sig"] = json!(who.sign(&payload));
            }
            f
        }
        8..=11 => {
            let mut f = json!({"t": "edit", "channel": channel, "id": message, "ts": ts, "content": "edited"});
            if rng.chance(30) {
                f["meta"] = json!(json!({"at": [user]}).to_string());
            }
            spoiled(&mut f, rng);
            if let (Some(c), Some(i), Some(t), Some(body)) = (
                text(&f, "channel"),
                text(&f, "id"),
                f["ts"].as_i64(),
                text(&f, "content"),
            ) {
                let meta = text(&f, "meta").unwrap_or_default();
                f["sig"] = json!(who.sign(&auth::edit_payload(sid, &c, &i, t, &meta, &body)));
            }
            f
        }
        12..=13 => {
            let mut f = json!({"t": "delete", "channel": channel, "id": message, "ts": ts});
            spoiled(&mut f, rng);
            if let (Some(c), Some(i), Some(t)) =
                (text(&f, "channel"), text(&f, "id"), f["ts"].as_i64())
            {
                f["sig"] = json!(who.sign(&auth::delete_payload(sid, &c, &i, t)));
            }
            f
        }
        14..=18 => {
            let mut f = json!({"t": "react", "channel": channel, "id": message,
                               "emoji": rng.pick(&["👍", "🎉", "❤️", "1️⃣"]), "on": rng.chance(70), "ts": ts});
            spoiled(&mut f, rng);
            if let (Some(c), Some(i), Some(e), Some(on), Some(t)) = (
                text(&f, "channel"),
                text(&f, "id"),
                text(&f, "emoji"),
                f["on"].as_bool(),
                f["ts"].as_i64(),
            ) {
                f["sig"] = json!(who.sign(&auth::react_payload(sid, &c, &i, t, on, &e)));
            }
            f
        }
        19..=30 => {
            let mut act = some_action(rng, known);
            spoiled(&mut act, rng);
            let mut f = json!({"t": "act", "id": id, "ts": ts, "act": act.to_string()});
            if rng.chance(15) {
                spoiled(&mut f, rng);
            }
            if let (Some(i), Some(t), Some(a)) = (text(&f, "id"), f["ts"].as_i64(), text(&f, "act"))
            {
                f["sig"] = json!(who.sign(&auth::act_payload(sid, &i, t, &a)));
            }
            f
        }
        // fix-14 (R08-6): ephemeral messages and their pieces, and tables.
        // Each member sends its ephemeral messages under one id of its own,
        // so that pieces and cancels often name a live transfer.
        62 | 63 => {
            let sizes = [1, 1 + rng.below(1000), 300_000 + rng.below(1000)];
            let file = *rng.pick(&sizes);
            let meta = json!({"files": [{"n": "a.bin", "s": file, "h": "ab".repeat(32),
                                          "m": "application/octet-stream"}]})
            .to_string();
            let eph = format!("eph{}", &who.id[..16]);
            let mut f = json!({"t": "eph", "channel": channel, "id": eph, "ts": db_now(),
                               "ttl": rng.pick(&[0, 10, 60, 600, 86_400]), "content": "psst"});
            if rng.chance(60) {
                f["meta"] = json!(meta);
            }
            spoiled(&mut f, rng);
            if let (Some(c), Some(i), Some(t), Some(ttl), Some(body)) = (
                text(&f, "channel"),
                text(&f, "id"),
                f["ts"].as_i64(),
                f["ttl"].as_u64().and_then(|t| u32::try_from(t).ok()),
                text(&f, "content"),
            ) {
                let meta = text(&f, "meta").unwrap_or_default();
                f["sig"] =
                    json!(who.sign(&auth::ephemeral_payload(sid, &c, &i, t, ttl, &meta, &body)));
            }
            f
        }
        64 => {
            let eph = format!("eph{}", &who.id[..16]);
            let data = match rng.below(5) {
                0 => json!(b64(&vec![7u8; 1 + rng.below(4000)])),
                1 => json!("AAA"),
                2 => json!("AB=="),
                3 => json!("!!!!"),
                _ => json!(b64(b"p")),
            };
            let at = *rng.pick(&[0u64, 0, 0, 1, 4000, u32::MAX as u64, u64::MAX]);
            let file = *rng.pick(&[0u64, 0, 0, 1, u32::MAX as u64]);
            let mut f = if rng.chance(80) {
                json!({"t": "eph_piece", "id": eph, "file": file, "at": at, "data": data})
            } else {
                json!({"t": "eph_cancel", "id": eph})
            };
            spoiled(&mut f, rng);
            f
        }
        65..=67 => {
            let data = match rng.below(4) {
                0 => json!(b64(&vec![1u8; 1 + rng.below(9000)])),
                1 => json!("AB=="),
                2 => json!("not base64"),
                _ => json!(b64(b"move")),
            };
            let mut f = rng
                .pick(&[
                    json!({"t": "table_join", "id": known.table, "channel": channel}),
                    json!({"t": "table_join", "id": id, "channel": channel}),
                    json!({"t": "table_leave", "id": known.table}),
                    json!({"t": "table_send", "id": known.table, "data": data}),
                    json!({"t": "table_send", "id": known.table, "data": data}),
                ])
                .clone();
            spoiled(&mut f, rng);
            f
        }
        59 => {
            let mut f = json!({"t": "poke", "to": user, "id": id, "ts": ts,
                               "text": rng.pick(&["", "over here", "\u{202e}x"])});
            spoiled(&mut f, rng);
            if let (Some(to), Some(i), Some(t), Some(body)) = (
                text(&f, "to"),
                text(&f, "id"),
                f["ts"].as_i64(),
                text(&f, "text"),
            ) {
                f["sig"] = json!(who.sign(&auth::poke_payload(sid, &to, &i, t, &body)));
            }
            f
        }
        other => {
            let mut f = match other {
                31 => json!({"t": "invite_list"}),
                32 => json!({"t": "bans_get"}),
                33 => json!({"t": "audit_get", "before": 100, "limit": 50}),
                34 => json!({"t": "member_info", "user": user}),
                35 => json!({"t": "presence_get", "user": user}),
                36 => json!({"t": "active"}),
                37 => json!({"t": "set_avatar", "data": b64(&png(64, 64))}),
                38 => {
                    json!({"t": "sound_add", "name": "horn", "color": "#ff0000", "role": "member",
                             "data": b64(b"RIFF\0\0\0\0WAVEfmt and so on")})
                }
                39 => {
                    json!({"t": "sound_update", "id": "0".repeat(16), "name": "horn", "role": "mod"})
                }
                40 => json!({"t": "sound_slots", "member": 4, "mod": 8, "admin": 16}),
                41 => json!({"t": "set_icon", "data": b64(&png(32, 32))}),
                42 => json!({"t": "members_get", "ids": [user, "f".repeat(64)]}),
                43 => json!({"t": "history", "channel": channel, "before": 50, "limit": 20}),
                44 => json!({"t": "history", "channel": channel, "around": message, "after": 1}),
                45 => json!({"t": "messages_get", "channel": channel, "ids": [message, id]}),
                46 if rng.chance(60) => json!({"t": "dm_open", "user": user}),
                46 => json!({"t": "dm_archive", "on": rng.chance(50), "seq": rng.below(50),
                             "channel": auth::dm_channel_id(sid, &who.id, &user)}),
                47 => json!({"t": "block", "user": user, "on": rng.chance(50)}),
                48 => json!({"t": "dm_policy", "allow": rng.pick(&["everyone", "nobody"])}),
                49 => json!({"t": "acl_get", "channel": channel}),
                50 => json!({"t": "read", "channel": channel, "seq": rng.below(50)}),
                51 => json!({"t": "notify_set", "scope": rng.pick(&["server", channel.as_str()]),
                             "level": rng.pick(&["all", "mentions", "none"])}),
                52 => json!({"t": "file_begin", "id": id, "channel": channel, "size": 1000,
                             "sha256": "ab".repeat(32)}),
                53 => json!({"t": "files_list", "channel": channel}),
                54 => json!({"t": "reactions_get", "id": message}),
                55 if rng.chance(50) => json!({"t": "dm_key", "enc": 1, "ts": ts,
                    "sig": who.sign(&auth::dm_key_payload(sid, 1, ts))}),
                55 => json!({"t": "set_name", "name": "Crowd"}),
                56 => json!({"t": "voice_join", "channel": known.voice,
                             "sdp": include_str!("fixtures/chrome_offer.sdp")}),
                57 => rng
                    .pick(&[
                        json!({"t": "voice_state", "muted": true, "deafened": false}),
                        json!({"t": "voice_leave"}),
                        json!({"t": "screen_start", "audio": true}),
                        json!({"t": "screen_start", "audio": true, "title": "Crowd"}),
                        json!({"t": "screen_title", "title": "Crowds"}),
                        json!({"t": "screen_title", "title": ""}),
                        json!({"t": "screen_stop"}),
                        json!({"t": "screen_watch", "user": user, "watch": true}),
                        json!({"t": "camera_start"}),
                        json!({"t": "camera_snap", "data": b64(&still(320, 180, 900))}),
                        json!({"t": "camera_stop"}),
                        json!({"t": "watch", "user": user, "kind": "camera", "on": true}),
                        json!({"t": "camera_start", "layers": ["l", "m", "h"]}),
                        json!({"t": "screen_start", "audio": true, "layers": ["l", "h"]}),
                        json!({"t": "watch", "user": user, "kind": "screen", "on": true, "layer": "l"}),
                        json!({"t": "voice_sdp", "sdp": "v=0\r\n"}),
                    ])
                    .clone(),
                58 => rng
                    .pick(&[
                        json!({"t": "channel_create", "name": "old", "kind": "text"}),
                        json!({"t": "server_rename", "name": "Old"}),
                        json!({"t": "invite_create", "max_uses": 1, "expires_in": 60}),
                        json!({"t": "set_role", "user": user, "role": "mod"}),
                        json!({"t": "sound_delete", "id": "0".repeat(16)}),
                        json!({"t": "file_cancel", "id": id}),
                        json!({"t": "set_card", "data": b64(&png(300, 100))}),
                        json!({"t": "case_open"}),
                        json!({"t": "case_wear", "id": "0".repeat(16)}),
                        json!({"t": "case_drop", "id": "0".repeat(16)}),
                        json!({"t": "case_craft", "ids": vec!["0".repeat(16); 10]}),
                    ])
                    .clone(),
                _ => rng
                    .pick(&[
                        json!({"t": "hello", "nonce": "0".repeat(64)}),
                        json!({"t": "auth", "user": user, "sig": "0".repeat(128), "name": "x",
                               "host": "localhost"}),
                    ])
                    .clone(),
            };
            spoiled(&mut f, rng);
            f
        }
    };
    if !honest && rng.chance(8) {
        frame["t"] = hostile(rng, known);
    }
    let mut out = frame.to_string();
    // And now and then what is not even a frame.
    if !honest && rng.chance(4) {
        out = match rng.below(6) {
            0 => out.chars().take(out.chars().count() / 2).collect(),
            1 => "[".repeat(1 + rng.below(20_000)),
            2 => format!("{{\"t\":{}", "{\"a\":".repeat(500)),
            3 => String::new(),
            4 => "null".into(),
            _ => out.replace(':', ","),
        };
    }
    out
}

/// The server runs inside the test process, so a panic in it is one the
/// tests can see: this collects every panic that did not happen in a test.
fn server_panics() -> &'static std::sync::Mutex<Vec<String>> {
    static PANICS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    static WATCHING: std::sync::Once = std::sync::Once::new();
    WATCHING.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let at = info
                .location()
                .map(|l| format!("{}:{}", l.file(), l.line()));
            let at = at.unwrap_or_default();
            if !at.contains("tests/") {
                PANICS.lock().unwrap().push(format!("{at}: {info}"));
            }
            before(info);
        }));
    });
    &PANICS
}

fn fuzz_seed() -> u64 {
    std::env::var("SCHATTER_FUZZ_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0x5eed_cafe_f00d_u64)
}

/// Fifty identities of every rank send three thousand frames, most of them
/// wrong somewhere. Not one may get the server to say "internal error",
/// let alone to panic, and afterwards it serves as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_crowd_of_broken_clients_breaks_nothing() {
    let panics = server_panics();

    let seed = fuzz_seed();
    let names: Vec<String> = (0..48).map(|n| format!("Crowd {n}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let (server, mut owner, ready, mut crowd) =
        server_with_args(&["--max-connects-per-minute=0"], &names).await;

    // Something to work on: messages, a group, an invite, people of rank.
    let text = channel_id(&ready, "text");
    let mut messages = Vec::new();
    for n in 0..6 {
        let id = format!("crowdmessage{n:04}");
        owner.say(&text, &id, "something to reply to").await;
        owner.recv_t("message").await;
        messages.push(id);
    }
    owner
        .acted(json!({"k": "group_create", "name": "crowd"}))
        .await;
    owner.act(json!({"k": "invite_create"})).await;
    let invite = owner.recv_t("invite").await["code"]
        .as_str()
        .unwrap()
        .to_owned();
    for (n, member) in crowd.iter().enumerate().take(16) {
        let role = if n < 8 { "admin" } else { "mod" };
        owner
            .acted(json!({"k": "role", "user": member.id, "role": role}))
            .await;
    }
    owner.acted(json!({"k": "tables", "on": true})).await;
    owner.send(json!({"t": "invite_list"})).await;
    owner.recv_t("invites").await;
    let group = {
        let db = database(&server);
        db.query_row("SELECT id FROM groups", [], |r| r.get::<_, String>(0))
            .unwrap()
    };
    let mut users: Vec<String> = crowd.iter().map(|c| c.id.clone()).collect();
    users.push(owner.id.clone());
    let known = std::sync::Arc::new(Known {
        server_id: owner.server_id.clone(),
        text,
        voice: channel_id(&ready, "voice"),
        users,
        messages,
        group,
        invite,
        table: "crowdtable000001".into(),
    });

    crowd.push(owner);
    let internal = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    // What came back, by kind: shown with `--nocapture`, to see how far in
    // the crowd gets.
    let tally = std::sync::Arc::new(std::sync::Mutex::new(std::collections::BTreeMap::<
        String,
        usize,
    >::new()));
    let mut tasks = Vec::new();
    for (n, mut client) in crowd.into_iter().enumerate() {
        let known = known.clone();
        let internal = internal.clone();
        let tally = tally.clone();
        tasks.push(tokio::spawn(async move {
            let mut rng = Rng(seed ^ (n as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
            let mut sent = Vec::new();
            let mut answers = Vec::new();
            for _ in 0..60 {
                let frame = some_frame(&mut rng, &known, &client);
                let message = if rng.chance(3) {
                    Message::Binary(frame.clone().into_bytes().into())
                } else {
                    Message::Text(frame.clone().into())
                };
                sent.push(frame);
                // Kicked, banned, gone: the server may have closed this one.
                if client.ws.send(message).await.is_err() {
                    break;
                }
                // Read what has come so far, so that nothing piles up.
                while let Ok(Some(Ok(answer))) =
                    tokio::time::timeout(Duration::from_millis(2), client.ws.next()).await
                {
                    answers.push(answer);
                }
            }
            // Whatever is still to come.
            while let Ok(Some(Ok(answer))) =
                tokio::time::timeout(Duration::from_millis(1500), client.ws.next()).await
            {
                answers.push(answer);
            }
            for answer in answers {
                let Message::Text(answer) = answer else {
                    continue;
                };
                let Ok(answer) = serde_json::from_str::<Value>(answer.as_str()) else {
                    continue;
                };
                let kind = match answer["code"].as_str() {
                    Some(code) => format!("error {code}"),
                    None => answer["t"].as_str().unwrap_or("?").to_owned(),
                };
                if kind == "error internal" {
                    let last: Vec<&String> = sent.iter().rev().take(4).collect();
                    internal
                        .lock()
                        .unwrap()
                        .push(format!("{answer}\nafter {last:#?}"));
                }
                *tally.lock().unwrap().entry(kind).or_insert(0) += 1;
            }
        }));
    }
    for task in tasks {
        task.await.unwrap();
    }

    println!("seed {seed}: {:#?}", tally.lock().unwrap());
    let internal = internal.lock().unwrap().join("\n\n");
    assert!(
        internal.is_empty(),
        "seed {seed}: the server answered with an internal error:\n{internal}"
    );
    let panics = panics.lock().unwrap().clone();
    assert!(
        panics.is_empty(),
        "seed {seed}: the server panicked:\n{panics:#?}"
    );

    // It still answers, and still lets someone begin a handshake.
    let (head, _) = http_get(&server, "/api/info").await;
    assert!(head.starts_with("http/1.1 200"), "{head}");
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{}/ws", server.addr))
        .await
        .unwrap();
    let hello = json!({"t": "hello", "nonce": auth::random_hex::<32>()});
    ws.send(Message::Text(hello.to_string().into()))
        .await
        .unwrap();
    let answer = ws.next().await.unwrap().unwrap();
    assert!(
        answer.to_text().unwrap().contains("\"challenge\""),
        "{answer}"
    );
}

// What a second reading of the server found.

impl Client {
    async fn react_to(&mut self, channel: &str, id: &str, emoji: &str, on: bool, ts: i64) {
        let sig = self.sign(&auth::react_payload(
            &self.server_id,
            channel,
            id,
            ts,
            on,
            emoji,
        ));
        self.send(json!({
            "t": "react", "channel": channel, "id": id, "emoji": emoji, "on": on,
            "ts": ts, "sig": sig,
        }))
        .await;
    }

    async fn edit_to(&mut self, channel: &str, id: &str, content: &str, ts: i64) {
        let sig = self.sign(&auth::edit_payload(
            &self.server_id,
            channel,
            id,
            ts,
            "",
            content,
        ));
        self.send(json!({
            "t": "edit", "channel": channel, "id": id, "ts": ts, "content": content, "sig": sig,
        }))
        .await;
    }

    /// Creates an invite and returns its code.
    async fn invite(&mut self) -> String {
        self.act(json!({"k": "invite_create"})).await;
        self.recv_t("invite").await["code"]
            .as_str()
            .unwrap()
            .to_owned()
    }
}

#[tokio::test]
async fn a_timeout_takes_authority_away_and_leaving_does_not_end_it() {
    let (server, mut owner, ready, mut others) = server_with(&["Ada", "Mo"]).await;
    let general = channel_id(&ready, "text");
    let mut mo = others.pop().unwrap();
    let mut ada = others.pop().unwrap();
    owner
        .acted(json!({"k": "role", "user": ada.id, "role": "admin"}))
        .await;
    mo.say(&general, "momomomomomomomo1", "hi").await;
    mo.recv_t("message").await;

    let until = db_now() + 3_600_000;
    owner
        .acted(json!({"k": "timeout", "user": ada.id, "until": until}))
        .await;

    // An admin in a timeout decides nothing for others: not by a signed
    // action, not by deleting.
    assert_eq!(
        ada.refused(json!({"k": "kick", "user": mo.id})).await,
        "timed_out"
    );
    assert_eq!(
        ada.refused(json!({"k": "channel_delete", "id": general}))
            .await,
        "timed_out"
    );
    ada.delete(&general, "momomomomomomomo1").await;
    assert_eq!(ada.recv_t("error").await["code"], "timed_out");
    // Nor do they show everyone a new name, or touch the soundboard.
    ada.send(json!({"t": "set_name", "name": "Queen"})).await;
    assert_eq!(ada.recv_t("error").await["code"], "timed_out");
    ada.send(json!({"t": "sound_delete", "id": "0000000000000000"}))
        .await;
    assert_eq!(ada.recv_t("error").await["code"], "timed_out");

    // Leaving is theirs to do. Coming back does not end the timeout.
    let code = owner.invite().await;
    ada.act(json!({"k": "leave"})).await;
    ada.closed_with().await;
    let join = Join {
        name: "Ada",
        invite: Some(&code),
        ..Default::default()
    };
    let (mut ada, verdict) = Client::connect(&server, ada.key.clone(), join).await;
    assert_eq!(verdict["t"], "ready", "{verdict}");
    assert_eq!(verdict["me"]["muted_until"], until);
    let answer = ada.write(&general, "adaadaadaadaadaa1", "back").await;
    assert_eq!(answer["code"], "timed_out", "{answer}");
}

#[tokio::test]
async fn who_is_removed_is_off_the_lists_and_their_invites_end() {
    let (server, mut owner, _ready, mut others) = server_with(&["Mo", "Mia"]).await;
    let mia = others.pop().unwrap();
    let mut mo = others.pop().unwrap();
    owner
        .acted(json!({"k": "server_update", "invites_by": "member"}))
        .await;
    let mos_invite = mo.invite().await;
    let owners_invite = owner.invite().await;

    // A channel for Mo alone (and the admins).
    owner
        .acted(json!({"k": "channel_create", "name": "private", "kind": "text"}))
        .await;
    let ready = owner
        .resynced(|r| channel_named(r, "private").is_some())
        .await;
    let private = channel_named(&ready, "private").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    owner
        .acted(json!({"k": "acl_set", "channel": private, "perm": "view",
                      "subjects": [format!("u:{}", mo.id)]}))
        .await;

    owner.acted(json!({"k": "kick", "user": mo.id})).await;
    mo.closed_with().await;

    // Mo gets in again, as anyone with an invite does, and is not back in
    // the private channel.
    let join = Join {
        name: "Mo",
        invite: Some(&owners_invite),
        ..Default::default()
    };
    let (_mo, ready) = Client::connect(&server, mo.key.clone(), join).await;
    assert_eq!(ready["t"], "ready", "{ready}");
    assert!(channel_named(&ready, "private").is_none(), "{ready}");
    // Nor did the channel open to everyone when its list lost its one name.
    let (_mia, ready) = again(&server, &mia.key, "Mia").await;
    assert!(channel_named(&ready, "private").is_none(), "{ready}");
    owner
        .send(json!({"t": "acl_get", "channel": private}))
        .await;
    assert_eq!(
        owner.recv_t("acl").await["lists"]["view"],
        json!(["r:admin"])
    );

    // The invite Mo made before being removed lets nobody in.
    let join = Join {
        name: "Mo again",
        invite: Some(&mos_invite),
        ..Default::default()
    };
    let (_, verdict) = Client::connect(&server, new_key(), join).await;
    assert_eq!(verdict["code"], "invite_required", "{verdict}");
}

#[tokio::test]
async fn what_changes_the_server_is_signed() {
    let (server, mut owner, _ready, mut others) = server_with(&["Mo"]).await;
    let mo = &mut others[0];
    // The frames clients sent before there were signed actions are known
    // and refused, from the owner as from anyone: who holds a connection
    // holds no authority by that.
    for old in [
        json!({"t": "channel_create", "name": "old", "kind": "text"}),
        json!({"t": "channel_delete", "id": "whatever"}),
        json!({"t": "server_rename", "name": "Old"}),
        json!({"t": "invite_create", "max_uses": 1, "expires_in": 60}),
        json!({"t": "set_role", "user": mo.id, "role": "admin"}),
    ] {
        owner.send(old.clone()).await;
        let answer = owner.recv_t("error").await;
        assert_eq!(answer["code"], "unsupported", "{old}: {answer}");
    }
    mo.expect_no("channel").await;
    let db = database(&server);
    let count = |sql: &str| -> i64 { db.query_row(sql, [], |r| r.get(0)).unwrap() };
    assert_eq!(count("SELECT COUNT(*) FROM channels WHERE name = 'old'"), 0);
    assert_eq!(count("SELECT COUNT(*) FROM users WHERE role = 'admin'"), 0);
    // Every entry of the log that states an action carries its signature.
    owner
        .acted(json!({"k": "channel_create", "name": "new", "kind": "text"}))
        .await;
    assert_eq!(count("SELECT COUNT(*) FROM audit_log WHERE sig IS NULL"), 0);
}

#[tokio::test]
async fn the_log_and_presence_keep_what_access_lists_keep() {
    let (_server, mut owner, _ready, mut others) = server_with(&["Mo", "Mia"]).await;
    let mut mia = others.pop().unwrap();
    let mut mo = others.pop().unwrap();
    owner
        .acted(json!({"k": "role", "user": mo.id, "role": "mod"}))
        .await;

    // A text and a voice channel only admins see.
    let mut hidden = Vec::new();
    for (name, kind) in [("secret", "text"), ("backroom", "voice")] {
        owner
            .acted(json!({"k": "channel_create", "name": name, "kind": kind}))
            .await;
        let ready = owner.resynced(|r| channel_named(r, name).is_some()).await;
        let id = channel_named(&ready, name).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        owner
            .acted(json!({"k": "acl_set", "channel": id, "perm": "view", "subjects": ["r:admin"]}))
            .await;
        hidden.push(id);
    }
    owner
        .acted(json!({"k": "channel_update", "id": hidden[0], "topic": "the plan"}))
        .await;
    owner
        .acted(json!({"k": "timeout", "user": mia.id, "until": db_now() + 60_000}))
        .await;

    // The moderator reads of the timeout, and nothing of the channel made
    // before it was closed to them or of what was done to it since.
    mo.send(json!({"t": "audit_get"})).await;
    let log = mo.recv_t("audit").await["entries"].to_string();
    assert!(log.contains("timeout"), "{log}");
    for kept in ["the plan", "secret", "backroom", "acl_set"] {
        assert!(!log.contains(kept), "{kept} in {log}");
    }
    owner.send(json!({"t": "audit_get"})).await;
    let log = owner.recv_t("audit").await["entries"].to_string();
    assert!(log.contains("the plan") && log.contains("acl_set"), "{log}");

    // The owner sits in the hidden voice channel. Who cannot see it is not
    // told so by asking how the owner is connected.
    let offer = include_str!("fixtures/chrome_offer.sdp");
    owner
        .send(json!({"t": "voice_join", "channel": hidden[1], "sdp": offer}))
        .await;
    owner.recv_t("voice_answer").await;
    mia.send(json!({"t": "presence_get", "user": owner.id}))
        .await;
    let presence = mia.recv_t("presence").await["presence"].clone();
    assert_eq!(presence["voice"], Value::Null, "{presence}");
    assert_eq!(presence["devices"], 1);
    owner
        .send(json!({"t": "presence_get", "user": owner.id}))
        .await;
    let presence = owner.recv_t("presence").await["presence"].clone();
    assert!(presence["voice"]["since"].is_number(), "{presence}");
}

#[tokio::test]
async fn a_block_holds_for_edits_and_reactions_too() {
    let (_server, _owner, _, mut others) = server_with(&["Mia", "Max"]).await;
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    mia.send(json!({"t": "dm_open", "user": max.id})).await;
    let dm = mia.recv_t("dm").await["dm"]["channel"]
        .as_str()
        .unwrap()
        .to_owned();
    mia.say(&dm, "privateprivate01", "hello").await;
    mia.recv_t("message").await;
    max.recv_t("message").await;

    max.send(json!({"t": "block", "user": mia.id, "on": true}))
        .await;
    max.recv_t("dm_settings").await;

    // A new message was refused before; an old one rewritten, or a
    // reaction, reaches Max just the same and is refused just the same.
    mia.edit_to(
        &dm,
        "privateprivate01",
        "you will read this",
        1_700_000_000_005,
    )
    .await;
    assert_eq!(mia.recv_t("error").await["code"], "blocked");
    mia.react_to(&dm, "privateprivate01", "👍", true, 1_700_000_000_006)
        .await;
    assert_eq!(mia.recv_t("error").await["code"], "blocked");
    max.expect_no("edited").await;
}

impl Client {
    /// Pokes `to`, signing for `signed_for`; returns the poke's id.
    async fn poke_as(&mut self, to: &str, signed_for: &str, text: &str) -> String {
        let id = auth::random_hex::<10>();
        let ts = 1_700_000_000_000i64;
        let sig = self.sign(&auth::poke_payload(
            &self.server_id,
            signed_for,
            &id,
            ts,
            text,
        ));
        self.send(json!({"t": "poke", "to": to, "id": id, "ts": ts, "text": text, "sig": sig}))
            .await;
        id
    }

    async fn poke(&mut self, to: &str, text: &str) -> String {
        self.poke_as(to, to, text).await
    }

    /// The error that refers to `id`.
    async fn refusal(&mut self, id: &str) -> String {
        let error = self.recv_t("error").await;
        assert_eq!(error["ref"], id, "{error}");
        error["code"].as_str().unwrap().to_owned()
    }
}

#[tokio::test]
async fn a_poke_reaches_one_person_and_is_held_to_its_form() {
    let (server, mut owner, _, mut others) = server_with(&["Mia", "Max", "Mo", "Ann"]).await;
    let ann = others.pop().unwrap();
    let mut mo = others.pop().unwrap();
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let (mut max_too, _) = again(&server, &max.key, "Max").await;

    // It reaches every device of the one it names, signed, and nobody else.
    let id = mia.poke(&max.id, "over here").await;
    assert_eq!(mia.recv_t("poked").await["id"], id.as_str());
    for device in [&mut max, &mut max_too] {
        let poke = device.recv_t("poke").await;
        assert_eq!(poke["from"], mia.id.as_str());
        assert_eq!(poke["id"], id.as_str());
        assert_eq!(poke["text"], "over here");
        let payload = auth::poke_payload(
            &device.server_id,
            &device.id,
            &id,
            poke["ts"].as_i64().unwrap(),
            "over here",
        );
        assert!(auth::verify(
            &mia.id,
            &payload,
            poke["sig"].as_str().unwrap()
        ));
    }
    mo.expect_no("poke").await;
    owner.expect_no("poke").await;

    // Text is not needed.
    let id = mia.poke(&max.id, "").await;
    assert_eq!(mia.recv_t("poked").await["id"], id.as_str());
    assert_eq!(max.recv_t("poke").await["text"], "");

    // What is not signed by the sender, or signed for someone else, is not
    // passed on as theirs.
    let id = mia.poke_as(&max.id, &mo.id, "hi").await;
    assert_eq!(mia.refusal(&id).await, "bad_signature");
    mia.send(
        json!({"t": "poke", "to": max.id, "id": "pokepokepoke0001", "ts": 1_700_000_000_000i64,
                    "text": "hi", "sig": "0".repeat(128)}),
    )
    .await;
    assert_eq!(mia.refusal("pokepokepoke0001").await, "bad_signature");

    // Nobody, oneself and what is no id are all no member.
    for to in [
        "f".repeat(64),
        mia.id.clone(),
        "MAX".to_owned(),
        "a".repeat(10_000),
    ] {
        let id = mia.poke(&to, "hi").await;
        assert_eq!(mia.refusal(&id).await, "not_found");
    }

    // One line, of an end, that reads as it is.
    for text in [
        "x".repeat(MAX_POKE + 1),
        "two\nlines".to_owned(),
        "\u{202e}gnp.exe".to_owned(),
        "one\u{2028}two".to_owned(),
        "nul\0".to_owned(),
    ] {
        let id = mia.poke(&max.id, &text).await;
        assert_eq!(mia.refusal(&id).await, "bad_request", "{text:?}");
    }
    // What belongs to writing stays: a family of emoji, a Persian word.
    let id = mia
        .poke(
            &max.id,
            &format!(
                "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} می\u{200C}خواهم {}",
                "ä".repeat(MAX_POKE - 15)
            ),
        )
        .await;
    assert_eq!(mia.recv_t("poked").await["id"], id.as_str());
    max.recv_t("poke").await;

    // Ids and times have the form they have everywhere.
    let sig = mia.sign(&auth::poke_payload(&mia.server_id, &max.id, "short", 1, ""));
    mia.send(json!({"t": "poke", "to": max.id, "id": "short", "ts": 1, "sig": sig}))
        .await;
    assert_eq!(mia.refusal("short").await, "bad_request");
    let ts = 9_000_000_000_000_000i64;
    let sig = mia.sign(&auth::poke_payload(
        &mia.server_id,
        &max.id,
        "pokepokepoke0002",
        ts,
        "",
    ));
    mia.send(json!({"t": "poke", "to": max.id, "id": "pokepokepoke0002", "ts": ts, "sig": sig}))
        .await;
    assert_eq!(mia.refusal("pokepokepoke0002").await, "bad_request");

    // Three were delivered; what was refused for its form cost nothing
    // but the request. The budget is the member's, on every connection.
    let (mut mia_too, _) = again(&server, &mia.key, "Mia").await;
    let id = mia_too.poke(&max.id, "").await;
    assert_eq!(mia_too.refusal(&id).await, "rate_limited");
    max.expect_no("poke").await;

    // Someone who is not online is told so; someone who blocked the sender
    // is not reached.
    let ann_id = ann.id.clone();
    drop(ann);
    loop {
        let member = mo.recv_t("member").await;
        if member["member"]["id"] == ann_id.as_str() && member["member"]["online"] == false {
            break;
        }
    }
    let id = mo.poke(&ann_id, "").await;
    assert_eq!(mo.refusal(&id).await, "offline");
    max.send(json!({"t": "block", "user": mo.id, "on": true}))
        .await;
    max.recv_t("dm_settings").await;
    let id = mo.poke(&max.id, "hello?").await;
    assert_eq!(mo.refusal(&id).await, "blocked");
    max.expect_no("poke").await;

    // Someone who is timed out does not take part.
    let until = db_now() + 60_000;
    owner
        .acted(json!({"k": "timeout", "user": mo.id, "until": until}))
        .await;
    let id = mo.poke(&mia.id, "").await;
    assert_eq!(mo.refusal(&id).await, "timed_out");
    mia.expect_no("poke").await;

    // Whoever takes no new conversations takes pokes only from those they
    // already talk to.
    max.send(json!({"t": "dm_open", "user": mia.id})).await;
    max.recv_t("dm").await;
    mia.send(json!({"t": "dm_policy", "allow": "nobody"})).await;
    mia.recv_t("dm_settings").await;
    let id = owner.poke(&mia.id, "").await;
    assert_eq!(owner.refusal(&id).await, "blocked");
    mia.expect_no("poke").await;
    let id = max.poke(&mia.id, "").await;
    assert_eq!(max.recv_t("poked").await["id"], id.as_str());
    mia.recv_t("poke").await;

    // Nothing of it is kept: not in the audit log.
    owner.send(json!({"t": "audit_get"})).await;
    let audit = owner.recv_t("audit").await;
    assert!(!audit.to_string().contains("poke"), "{audit}");
}

#[tokio::test]
async fn an_action_id_stands_for_one_action() {
    let (server, mut owner, _ready, _) = server_with(&[]).await;
    let id = auth::random_hex::<10>();
    let ts = 1_700_000_000_000i64;
    let state = async |owner: &mut Client, act: Value| {
        let act = act.to_string();
        let sig = owner.sign(&auth::act_payload(&owner.server_id, &id, ts, &act));
        owner
            .send(json!({"t": "act", "id": id, "ts": ts, "act": act, "sig": sig}))
            .await;
        loop {
            let frame = owner.recv().await;
            if frame["t"] == "acted" || frame["t"] == "error" {
                return frame;
            }
        }
    };
    let first = json!({"k": "group_create", "name": "one"});
    assert_eq!(state(&mut owner, first.clone()).await["t"], "acted");
    // Sent again, because the answer got lost: confirmed, done once.
    assert_eq!(state(&mut owner, first).await["t"], "acted");
    // The same id for something else was not done, and is not confirmed.
    let other = state(&mut owner, json!({"k": "group_create", "name": "two"})).await;
    assert_eq!(other["code"], "bad_request", "{other}");
    let groups: i64 = database(&server)
        .query_row("SELECT COUNT(*) FROM groups", [], |r| r.get(0))
        .unwrap();
    assert_eq!(groups, 1);
}

impl Client {
    /// States `act` under the action id `id` and returns the server's
    /// answer to it: `acted` or `error`.
    async fn stated(&mut self, id: &str, act: &Value) -> Value {
        let ts = 1_700_000_000_000i64;
        let act = act.to_string();
        let sig = self.sign(&auth::act_payload(&self.server_id, id, ts, &act));
        self.send(json!({"t": "act", "id": id, "ts": ts, "act": act, "sig": sig}))
            .await;
        loop {
            let frame = self.recv().await;
            if frame["t"] == "acted" || frame["t"] == "error" {
                return frame;
            }
        }
    }

    /// States `act` twice under one id, as after a lost answer: confirmed
    /// both times. Returns the id.
    async fn stated_twice(&mut self, act: &Value) -> String {
        let id = auth::random_hex::<10>();
        for _ in 0..2 {
            let answer = self.stated(&id, act).await;
            assert_eq!(answer["t"], "acted", "{act}: {answer}");
        }
        id
    }
}

/// An answer that got lost makes a client say the same again. What the
/// action did the first time (the member gone, the ban lifted, the channel
/// deleted) must not be why the second one is refused.
#[tokio::test]
async fn an_action_said_again_is_confirmed_though_it_cannot_be_done_again() {
    let (server, mut owner, ready, mut others) = server_with(&["Mo", "Mia", "Max"]).await;
    let lounge = channel_id(&ready, "voice");
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let mo = others.pop().unwrap();
    let logged = |id: &str| -> i64 {
        database(&server)
            .query_row("SELECT COUNT(*) FROM audit_log WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .unwrap()
    };

    let kick = json!({"k": "kick", "user": mo.id});
    let id = owner.stated_twice(&kick).await;
    assert_eq!(logged(&id), 1);
    // Everyone was told once that Mo is gone, not twice.
    loop {
        let told = mia.recv_t("member").await;
        if told["member"]["id"] == mo.id.as_str() && told["member"]["gone"] == true {
            break;
        }
    }
    mia.expect_no("member").await;
    // Asked anew it is what it is: there is nobody to remove.
    assert_eq!(owner.refused(kick).await, "not_found");

    owner.acted(json!({"k": "ban", "user": mo.id})).await;
    let unban = json!({"k": "unban", "user": mo.id});
    let id = owner.stated_twice(&unban).await;
    assert_eq!(logged(&id), 1);
    assert_eq!(owner.refused(unban).await, "not_found");

    let code = owner.invite().await;
    let revoke = json!({"k": "invite_revoke", "code": code});
    let id = owner.stated_twice(&revoke).await;
    assert_eq!(logged(&id), 1);
    assert_eq!(owner.refused(revoke).await, "not_found");

    // Deleting a voice channel throws out who is in it. An id that stands
    // for another action is refused before that happens, not after.
    let offer = include_str!("fixtures/chrome_offer.sdp");
    mia.send(json!({"t": "voice_join", "channel": lounge, "sdp": offer}))
        .await;
    mia.recv_t("voice_answer").await;
    let delete = json!({"k": "channel_delete", "id": lounge});
    let used = owner.stated(&id, &delete).await;
    assert_eq!(used["code"], "bad_request", "{used}");
    mia.expect_no("voice_closed").await;
    let id = owner.stated_twice(&delete).await;
    assert_eq!(logged(&id), 1);
    assert_eq!(
        mia.recv_t("voice_closed").await["reason"],
        "channel_deleted"
    );
    assert_eq!(owner.refused(delete).await, "not_found");

    // Leaving ends the connection, so the retry comes after coming back.
    // It is the statement that was already carried out: confirmed, and Max
    // stays.
    let id = auth::random_hex::<10>();
    let leave = json!({"k": "leave"});
    assert_eq!(max.stated(&id, &leave).await["t"], "acted");
    max.closed_with().await;
    let code = owner.invite().await;
    let join = Join {
        name: "Max",
        invite: Some(&code),
        ..Default::default()
    };
    let (mut max, verdict) = Client::connect(&server, max.key.clone(), join).await;
    assert_eq!(verdict["t"], "ready", "{verdict}");
    assert_eq!(max.stated(&id, &leave).await["t"], "acted");
    assert_eq!(logged(&id), 1);
    assert_eq!(
        max.refused(json!({"k": "kick", "user": owner.id})).await,
        "forbidden"
    );
    let status: String = database(&server)
        .query_row("SELECT status FROM users WHERE id = ?1", [&max.id], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(status, "member");
}

/// A refusal names what is wrong with a name. One that holds a character
/// nobody can see (the joiner inside many emoji is one) is told so, and
/// not sent looking at its length, which is fine.
#[tokio::test]
async fn a_name_refused_for_what_cannot_be_seen_is_told_so() {
    let (server, mut owner, _ready, mut others) = server_with(&["Mo"]).await;
    let mo = &mut others[0];
    // A woman and a laptop, made one emoji by U+200D between them.
    let joined = "Ada \u{1F469}\u{200D}\u{1F4BB}";
    let long = "x".repeat(49);
    let unseen = |refusal: &Value| {
        assert_eq!(refusal["code"], "bad_request", "{refusal}");
        let message = refusal["message"].as_str().unwrap();
        assert!(message.contains("invisible"), "{message}");
        assert!(!message.contains("characters."), "{message}");
        // Nothing of what was sent is said back.
        assert!(!message.contains('\u{200D}'), "{message}");
    };
    let too_long = |refusal: &Value, most: &str| {
        assert_eq!(refusal["code"], "bad_request", "{refusal}");
        let message = refusal["message"].as_str().unwrap();
        assert!(message.contains(most), "{message}");
        assert!(!message.contains("invisible"), "{message}");
    };

    // Joining.
    let code = owner.invite().await;
    for (name, invisible) in [(joined, true), (long.as_str(), false)] {
        let join = Join {
            name,
            invite: Some(&code),
            ..Default::default()
        };
        let (_, verdict) = Client::connect(&server, new_key(), join).await;
        if invisible {
            unseen(&verdict);
        } else {
            too_long(&verdict, "1–32");
        }
    }

    // Taking another name.
    mo.send(json!({"t": "set_name", "name": joined})).await;
    unseen(&mo.recv_t("error").await);
    mo.send(json!({"t": "set_name", "name": long})).await;
    too_long(&mo.recv_t("error").await, "1–32");

    // Channels, groups and the server itself.
    for act in [
        json!({"k": "channel_create", "name": joined, "kind": "text"}),
        json!({"k": "group_create", "name": joined}),
        json!({"k": "server_update", "name": joined}),
    ] {
        owner.act(act).await;
        unseen(&owner.recv_t("error").await);
    }
    owner
        .act(json!({"k": "channel_create", "name": long, "kind": "text"}))
        .await;
    too_long(&owner.recv_t("error").await, "1–48");
}

/// "4 weeks" is the longest timeout there is, and its end is a time on the
/// moderator's clock. One that runs a little ahead of the server's must not
/// turn the longest timeout into one that is too long.
#[tokio::test]
async fn the_longest_timeout_allows_for_a_clock_that_runs_ahead() {
    let (_server, mut owner, _ready, others) = server_with(&["Mo"]).await;
    let mo = &others[0];
    let four_weeks = 28 * 24 * 3_600_000i64;
    let timeout = |until: i64| json!({"k": "timeout", "user": mo.id, "until": until});

    // Two hours is no clock that runs ahead, and the past is no end.
    let refused = owner
        .refused(timeout(db_now() + four_weeks + 7_200_000))
        .await;
    assert_eq!(refused, "bad_request");
    assert_eq!(owner.refused(timeout(db_now() - 1)).await, "bad_request");

    // Half an hour ahead: taken as it was said.
    let until = db_now() + four_weeks + 1_800_000;
    owner.acted(timeout(until)).await;
    assert_eq!(owner.recv_t("member").await["member"]["muted_until"], until);
}

/// What `limits` says about the server's name, topics and reasons is what
/// the server holds everyone to: that many characters are taken, one more
/// is refused.
#[tokio::test]
async fn the_lengths_a_server_names_are_the_ones_it_enforces() {
    let (_server, mut owner, ready, others) = server_with(&["Mo"]).await;
    let mo = &others[0];
    let text = channel_id(&ready, "text");
    let limits = &ready["server"]["limits"];
    let most = |key: &str| limits[key].as_u64().expect(key) as usize;
    assert_eq!(most("server_name"), 48);
    assert_eq!(most("topic"), 200);
    assert_eq!(most("reason"), 200);
    // Characters, not bytes: each of these is two.
    let of = |len: usize| "ü".repeat(len);

    let name = |len| json!({"k": "server_update", "name": of(len)});
    assert_eq!(
        owner.refused(name(most("server_name") + 1)).await,
        "bad_request"
    );
    owner.acted(name(most("server_name"))).await;

    let topic = |len| json!({"k": "channel_update", "id": text, "topic": of(len)});
    assert_eq!(owner.refused(topic(most("topic") + 1)).await, "bad_request");
    owner.acted(topic(most("topic"))).await;

    let kick = |len| json!({"k": "kick", "user": mo.id, "reason": of(len)});
    assert_eq!(owner.refused(kick(most("reason") + 1)).await, "bad_request");
    owner.acted(kick(most("reason"))).await;
}

#[tokio::test]
async fn more_things_have_an_end() {
    let (server, mut owner, ready, mut others) =
        server_with_args(&["--text-daily-kb=3"], &["Mo"]).await;
    let general = channel_id(&ready, "text");
    let mo = &mut others[0];
    let db = database(&server);
    let now = 1_700_000_000_000i64;

    // An invite can be revoked however many were made after it.
    let old = owner.invite().await;
    for n in 0..1100 {
        db.execute(
            "INSERT INTO invites (code, created_by, created_at) VALUES (?1, ?2, ?3)",
            rusqlite::params![format!("newer{n}"), owner.id, db_now() + 1000 + n],
        )
        .unwrap();
    }
    owner
        .acted(json!({"k": "invite_revoke", "code": old}))
        .await;

    // How far one has read is counted in the channel, not in the server.
    owner
        .acted(json!({"k": "channel_create", "name": "quiet", "kind": "text"}))
        .await;
    let ready = owner
        .resynced(|r| channel_named(r, "quiet").is_some())
        .await;
    let quiet = channel_named(&ready, "quiet").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    owner.say(&general, "elsewhere0000001", "hi").await;
    owner.recv_t("message").await;
    mo.send(json!({"t": "read", "channel": quiet, "seq": i64::MAX}))
        .await;
    assert_eq!(mo.recv_t("read").await["seq"], 0);

    // A reaction is a row like a short message is, and counted like one:
    // with three thousand bytes a day, twelve of them.
    let emoji = [
        "👍", "🎉", "🔥", "😀", "😎", "🙈", "🚀", "🌈", "🍕", "🎈", "🎁", "🎵", "🌍",
    ];
    for (n, e) in emoji.iter().enumerate() {
        mo.react_to(&general, "elsewhere0000001", e, true, now + n as i64)
            .await;
    }
    mo.send(json!({"t": "members_get", "ids": []})).await;
    let mut refused = 0;
    loop {
        let frame = mo.recv().await;
        if frame["t"] == "error" {
            assert_eq!(frame["code"], "daily_limit", "{frame}");
            refused += 1;
        } else if frame["t"] == "members" {
            break;
        }
    }
    assert_eq!(refused, 1, "thirteen were added, twelve fit");

    // Channels and groups.
    for n in 0..500 {
        db.execute(
            "INSERT INTO channels (id, name, kind, position, created_at)
             VALUES (?1, 'many', 'text', 0, 0)",
            [format!("many{n:020}")],
        )
        .unwrap();
        if n < 250 {
            db.execute(
                "INSERT INTO groups (id, name) VALUES (?1, 'many')",
                [format!("many{n:012}")],
            )
            .unwrap();
        }
    }
    assert_eq!(
        owner
            .refused(json!({"k": "channel_create", "name": "one more", "kind": "text"}))
            .await,
        "bad_request"
    );
    assert_eq!(
        owner
            .refused(json!({"k": "group_create", "name": "one more"}))
            .await,
        "bad_request"
    );
}

#[tokio::test]
async fn a_piece_for_no_ticket_is_refused_before_it_is_read() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let server = start(&[]).await;
    let mut tcp = tokio::net::TcpStream::connect(server.addr).await.unwrap();
    // Half a megabyte is announced and never sent. The answer does not wait
    // for it, and so no memory is held for it.
    let request = "PUT /api/upload/nosuchticket?at=0 HTTP/1.1\r\nHost: localhost\r\n\
                   Content-Length: 524288\r\n\r\n";
    tcp.write_all(request.as_bytes()).await.unwrap();
    let mut head = [0u8; 12];
    tokio::time::timeout(Duration::from_secs(3), tcp.read_exact(&mut head))
        .await
        .expect("an answer without the body")
        .unwrap();
    assert_eq!(&head, b"HTTP/1.1 404");
}

/// Sends `request` as it is on a new connection and returns what came back
/// within a short while; nothing, if the server just closed or waits for
/// more.
async fn raw(server: &TestServer, request: &[u8]) -> Vec<u8> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let Ok(mut tcp) = tokio::net::TcpStream::connect(server.addr).await else {
        return Vec::new();
    };
    let _ = tcp.write_all(request).await;
    let mut response = Vec::new();
    let _ = tokio::time::timeout(Duration::from_millis(400), tcp.read_to_end(&mut response)).await;
    response
}

/// Two thousand requests no browser would send, at every address the
/// server has. None may get it to panic or to answer with a server error,
/// and none may bring out a file its sender may not see.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn requests_no_browser_would_send() {
    let panics = server_panics();
    let seed = fuzz_seed();
    let (server, mut owner, _ready, mut others) =
        server_with_args(&["--max-connects-per-minute=0"], &["Mo"]).await;

    // A file in a channel Mo may not see, and a ticket of Mo's own.
    owner
        .acted(json!({"k": "channel_create", "name": "vault", "kind": "text"}))
        .await;
    let ready = owner
        .resynced(|r| channel_named(r, "vault").is_some())
        .await;
    let vault = channel_named(&ready, "vault").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    owner
        .acted(json!({"k": "acl_set", "channel": vault, "perm": "view", "subjects": ["r:admin"]}))
        .await;
    let secret = b"the-secret-of-the-vault-0123456789".repeat(40);
    let hash = owner.upload(&server, &vault, &secret).await;
    let sent = owner
        .send_meta(
            &vault,
            "vaultvaultvault01",
            "",
            &file_meta(&hash, secret.len()),
        )
        .await;
    assert_eq!(sent["t"], "message", "{sent}");
    let (mut mo, ready) = again(&server, &others.remove(0).key, "Mo").await;
    let mo_key = ready["file_key"].as_str().unwrap().to_owned();
    let general = channel_id(&ready, "text");
    let ticket = mo.begin(&general, 2000, &"ab".repeat(32)).await;
    let ticket = ticket["url"].as_str().unwrap().to_owned();

    let server = std::sync::Arc::new(server);
    let seen = std::sync::Arc::new(std::sync::Mutex::new(std::collections::BTreeMap::<
        String,
        usize,
    >::new()));
    let bad = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let mut tasks = Vec::new();
    for worker in 0..8u64 {
        let (server, seen, bad) = (server.clone(), seen.clone(), bad.clone());
        let (hash, mo_key, ticket, secret) =
            (hash.clone(), mo_key.clone(), ticket.clone(), secret.clone());
        tasks.push(tokio::spawn(async move {
            let mut rng = Rng(seed ^ (worker + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
            for _ in 0..250 {
                let odd = [
                    "..", "%2e%2e", "%00", "%", "%zz", "//", "\\", "?", "#", "%0d%0a", ";", "*",
                    "\u{202E}", "🙂", " ", "\t",
                ];
                let part = |rng: &mut Rng, honest: &str| -> String {
                    match rng.below(9) {
                        0 => (*rng.pick(&odd)).to_owned(),
                        1 => "a".repeat(1 + rng.below(9000)),
                        2 => format!("{honest}{}", rng.pick(&odd)),
                        3 => honest.to_uppercase(),
                        4 => honest[..honest.len() / 2].to_owned(),
                        5 => String::new(),
                        _ => honest.to_owned(),
                    }
                };
                let key = match rng.below(4) {
                    0 => "0".repeat(32),
                    1 => part(&mut rng, &mo_key),
                    _ => mo_key.clone(),
                };
                let path = match rng.below(14) {
                    0 | 1 => format!("/f/{}/{}?k={key}", part(&mut rng, &hash), part(&mut rng, "a.bin")),
                    2 => format!("/f/{hash}/a.bin?k={key}&k={key}&x=1"),
                    3 => format!("/f/{hash}/a.bin"),
                    4 => format!("/api/avatar/{}", part(&mut rng, &hash)),
                    5 => format!("/api/file/{}", part(&mut rng, &hash)),
                    6 | 7 => format!(
                        "{}?at={}",
                        part(&mut rng, &ticket),
                        rng.pick(&["0", "-1", "1", "18446744073709551616", "x", "", "0&at=5"])
                    ),
                    8 => format!("/desktop/{}", part(&mut rng, "Schatter-0.1.0.AppImage")),
                    9 => format!("/ws{}", part(&mut rng, "")),
                    10 => format!("/api/info{}", part(&mut rng, "")),
                    11 => format!("/{}/{}/etc/passwd", part(&mut rng, ".."), part(&mut rng, "..")),
                    12 => format!("/assets/{}", part(&mut rng, "index.js")),
                    _ => part(&mut rng, "/index.html"),
                };
                let method = *rng.pick(&[
                    "GET", "GET", "GET", "PUT", "PUT", "POST", "HEAD", "OPTIONS", "DELETE",
                    "PATCH", "TRACE", "CONNECT", "get", "G\u{e9}T", "",
                ]);
                let range = [
                    "bytes=0-0", "bytes=-1", "bytes=5-", "bytes=9-3", "bytes=-0", "bytes=0-0,2-3",
                    "bytes=18446744073709551615-", "bytes=-18446744073709551616", "bytes=a-b",
                    "items=0-1", "bytes=", "bytes=--1",
                ];
                let mut head = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\n");
                if rng.chance(40) {
                    head += &format!("Range: {}\r\n", rng.pick(&range));
                }
                if rng.chance(15) {
                    head += "X-Forwarded-For: 1.2.3.4, not-an-address, ::1\r\n";
                }
                if rng.chance(10) {
                    head += "Upgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\n\
                             Sec-WebSocket-Key: AAAAAAAAAAAAAAAAAAAAAA==\r\n";
                }
                if rng.chance(8) {
                    head += &format!("X-Long: {}\r\n", "h".repeat(1 + rng.below(70_000)));
                }
                let body = vec![b'x'; rng.below(3000)];
                match rng.below(10) {
                    // A body other than the one announced, or none announced.
                    0 => head += &format!("Content-Length: {}\r\n", body.len() + 1 + rng.below(9)),
                    1 => head += "Content-Length: -1\r\n",
                    2 => head += "Content-Length: 99999999999999999999\r\n",
                    3 => head += "Transfer-Encoding: chunked\r\n",
                    4 => {}
                    _ => head += &format!("Content-Length: {}\r\n", body.len()),
                }
                head += "Connection: close\r\n\r\n";
                let mut request = head.into_bytes();
                request.extend(&body);
                if rng.chance(5) {
                    request.truncate(rng.below(request.len().max(1)));
                }
                let response = raw(&server, &request).await;
                let status = String::from_utf8_lossy(&response[..response.len().min(12)])
                    .trim_start_matches("HTTP/1.1 ")
                    .to_owned();
                *seen.lock().unwrap().entry(status.clone()).or_insert(0) += 1;
                let leaked = response
                    .windows(20)
                    .any(|w| w == &secret[..20]);
                if status.starts_with('5') || leaked {
                    let shown = String::from_utf8_lossy(&request[..request.len().min(300)]).into_owned();
                    bad.lock().unwrap().push(format!("{status} leaked={leaked}: {shown}"));
                }
            }
        }));
    }
    for task in tasks {
        task.await.unwrap();
    }

    println!("seed {seed}: {:#?}", seen.lock().unwrap());
    let bad = bad.lock().unwrap().join("\n\n");
    assert!(bad.is_empty(), "seed {seed}:\n{bad}");
    let panics = panics.lock().unwrap().clone();
    assert!(
        panics.is_empty(),
        "seed {seed}: the server panicked:\n{panics:#?}"
    );

    // Afterwards it serves as before: the file to who may have it, and not
    // to Mo.
    let owner_key = owner.resynced_now().await;
    let (status, _, body) = http(&server, "GET", &get_file(&hash, "a.bin", &owner_key), b"").await;
    assert_eq!(status, 200);
    assert_eq!(body, secret);
    let (status, _, _) = http(&server, "GET", &get_file(&hash, "a.bin", &mo_key), b"").await;
    assert_eq!(status, 404);
}

impl Client {
    /// The download key of this member, from a new connection's `ready`.
    async fn resynced_now(&mut self) -> String {
        // An action that tells its maker everything again.
        self.acted(json!({"k": "group_create", "name": "again"}))
            .await;
        // `acted` read past the `ready`; make another and take it.
        self.act(json!({"k": "group_create", "name": "once more"}))
            .await;
        self.recv_t("ready").await["file_key"]
            .as_str()
            .unwrap()
            .to_owned()
    }
}

/// Twenty thousand datagrams at the voice port from someone who is in no
/// call: noise, and what looks like STUN, DTLS and RTP. None is answered
/// (the port must not reflect traffic), none breaks the engine, and voice
/// works afterwards.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_voice_port_answers_no_stranger() {
    let panics = server_panics();
    let seed = fuzz_seed();
    // A port that is free now; the server is told to take it.
    let port = std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let dir = std::env::temp_dir().join(format!("schatter-test-{}", auth::random_hex::<8>()));
    let server = {
        let args = [
            "schatter".to_owned(),
            "--listen=127.0.0.1:0".to_owned(),
            "--guest-mode=off".to_owned(),
            format!("--voice-port={port}"),
            "--voice-ip=127.0.0.1".to_owned(),
            format!("--data-dir={}", dir.display()),
        ];
        let server = Server::bind(Config::parse_from(args)).await.unwrap();
        let addr = server.addr;
        let claim = server.claim_token.clone().unwrap();
        serving(server, dir.as_ref());
        TestServer { addr, claim, dir }
    };
    let join = Join {
        name: "Olivia",
        claim: Some(&server.claim),
        ..Default::default()
    };
    let (mut owner, ready) = Client::connect(&server, new_key(), join).await;
    let lounge = channel_id(&ready, "voice");
    let offer = include_str!("fixtures/chrome_offer.sdp");
    // Someone is in a call, so the engine has a connection to confuse.
    owner
        .send(json!({"t": "voice_join", "channel": lounge, "sdp": offer}))
        .await;
    let answer = owner.recv_t("voice_answer").await["sdp"]
        .as_str()
        .unwrap()
        .to_owned();
    // What the server calls itself in ICE, for STUN that almost fits.
    let ufrag = answer
        .lines()
        .find_map(|l| l.strip_prefix("a=ice-ufrag:"))
        .unwrap_or("none")
        .trim()
        .to_owned();

    let socket = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let target = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut rng = Rng(seed);
    for n in 0..20_000u32 {
        let len = match rng.below(6) {
            0 => rng.below(4),
            1 => 1200 + rng.below(800),
            _ => 12 + rng.below(200),
        };
        let mut packet: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
        match rng.below(6) {
            // STUN binding request: type, length, magic cookie, and a
            // USERNAME that names the server's side.
            0 if packet.len() >= 20 => {
                packet[0] = 0x00;
                packet[1] = 0x01;
                let body = (packet.len() - 20) as u16;
                packet[2..4].copy_from_slice(&body.to_be_bytes());
                packet[4..8].copy_from_slice(&[0x21, 0x12, 0xa4, 0x42]);
                let name = format!("{ufrag}:other");
                if packet.len() >= 24 + name.len() && rng.chance(70) {
                    packet[20..22].copy_from_slice(&[0x00, 0x06]);
                    packet[22..24].copy_from_slice(&(name.len() as u16).to_be_bytes());
                    packet[24..24 + name.len()].copy_from_slice(name.as_bytes());
                }
            }
            // DTLS: handshake record, version 1.2.
            1 if packet.len() >= 13 => {
                packet[0] = *rng.pick(&[20u8, 21, 22, 23]);
                packet[1] = 0xfe;
                packet[2] = 0xfd;
            }
            // RTP and RTCP: version 2, a payload type of either.
            2 if packet.len() >= 12 => {
                packet[0] = 0x80 | (rng.next() as u8 & 0x3f);
                packet[1] = *rng.pick(&[111u8, 96, 200, 201, 205, 206, 0x80 | 111]);
            }
            _ => {}
        }
        let _ = socket.send_to(&packet, target).await;
        if n % 500 == 0 {
            tokio::task::yield_now().await;
        }
    }

    // Nothing came back for any of it.
    let mut buf = [0u8; 2000];
    let reply = tokio::time::timeout(Duration::from_millis(500), socket.recv_from(&mut buf)).await;
    assert!(
        reply.is_err(),
        "the voice port answered a stranger: {reply:?}"
    );
    let panics = panics.lock().unwrap().clone();
    assert!(
        panics.is_empty(),
        "seed {seed}: the server panicked:\n{panics:#?}"
    );

    // The engine is still there: leaving and joining works as before.
    owner.send(json!({"t": "voice_leave"})).await;
    owner
        .send(json!({"t": "voice_join", "channel": lounge, "sdp": offer}))
        .await;
    owner.recv_t("voice_answer").await;
}

// What a third reading found.

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_was_checked_still_holds_when_it_is_done() {
    let (server, mut owner, _ready, mut others) =
        server_with_args(&["--max-connects-per-minute=0"], &["Mo", "Mia"]).await;
    let mut mia = others.pop().unwrap();
    let mut mo = others.pop().unwrap();
    let code = owner.invite().await;

    // A message sent into a private channel in the instant it is deleted
    // either got there first or finds no channel. It must not land in a
    // channel that is gone, and be told to everyone for want of a list of
    // who may see it.
    let mut channels = Vec::new();
    for round in 0..6 {
        let name = format!("private{round}");
        owner
            .acted(json!({"k": "channel_create", "name": name, "kind": "text"}))
            .await;
        let ready = owner.resynced(|r| channel_named(r, &name).is_some()).await;
        let id = channel_named(&ready, &name).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        owner
            .acted(json!({"k": "acl_set", "channel": id, "perm": "view",
                          "subjects": [format!("u:{}", mo.id)]}))
            .await;
        let message = format!("racingracing{round:04}");
        let delete = json!({"k": "channel_delete", "id": id});
        // At once, from two connections; who is first changes with the round.
        if round % 2 == 0 {
            tokio::join!(mo.say(&id, &message, "for this channel only"), async {
                owner.act(delete).await;
            });
        } else {
            tokio::join!(
                async {
                    owner.act(delete).await;
                },
                mo.say(&id, &message, "for this channel only")
            );
        }
        channels.push(id);
    }

    // Someone banned in the instant they join is banned, not a member.
    let mut joined = Vec::new();
    let mut bans = Vec::new();
    for _ in 0..6 {
        let key = new_key();
        let id = hex::encode(key.verifying_key().to_bytes());
        let join = Join {
            name: "Racer",
            invite: Some(&code),
            ..Default::default()
        };
        let ban = json!({"k": "ban", "user": id});
        let ((client, verdict), act) =
            tokio::join!(Client::connect(&server, key, join), owner.act(ban));
        joined.push((client, verdict));
        bans.push(act);
    }
    // Every ban has been answered, whichever way (fix-14: not a fixed
    // wait, after which the bans may not have been done yet).
    while !bans.is_empty() {
        let frame = owner.recv().await;
        let id = match frame["t"].as_str() {
            Some("acted") => &frame["id"],
            Some("error") => &frame["ref"],
            _ => continue,
        };
        bans.retain(|b| b != id);
    }

    // Mia saw none of the private channels, and none of what was written
    // into them.
    mia.send(json!({"t": "members_get", "ids": []})).await;
    loop {
        let frame = mia.recv().await;
        if frame["t"] == "members" {
            break;
        }
        if frame["t"] == "message" {
            let channel = frame["m"]["channel"].as_str().unwrap();
            assert!(!channels.iter().any(|c| c == channel), "{frame}");
        }
    }
    let db = database(&server);
    let count = |sql: &str| -> i64 { db.query_row(sql, [], |r| r.get(0)).unwrap() };
    assert_eq!(
        count("SELECT COUNT(*) FROM messages WHERE channel_id NOT IN (SELECT id FROM channels)"),
        0,
        "messages in channels that are gone"
    );
    assert_eq!(
        count(
            "SELECT COUNT(*) FROM users u JOIN bans b ON b.user = u.id WHERE u.status = 'member'"
        ),
        0,
        "banned and a member at once"
    );
    assert_eq!(
        count("SELECT COUNT(*) FROM users WHERE role = 'owner' AND status = 'member'"),
        1
    );
}

#[tokio::test]
async fn an_action_counts_as_what_it_writes_and_a_retry_is_confirmed() {
    let (_server, mut owner, _ready, mut others) =
        server_with_args(&["--text-daily-kb=2"], &["Mo"]).await;
    let mo = &mut others[0];

    // What an action says besides what the server reads of it is stored
    // too, for good: it counts against the day like a message does.
    let act = json!({"k": "invite_create", "pad": "x".repeat(1500)});
    owner
        .acted(json!({"k": "server_update", "invites_by": "member"}))
        .await;
    mo.act(act.clone()).await;
    mo.recv_t("invite").await;
    assert_eq!(mo.refused(act).await, "daily_limit");

    // The same statement again, because its answer got lost, is confirmed
    // again, even where doing it again would be refused.
    let id = auth::random_hex::<10>();
    let ts = 1_700_000_000_000i64;
    let role = json!({"k": "role", "user": mo.id, "role": "mod"}).to_string();
    let sig = owner.sign(&auth::act_payload(&owner.server_id, &id, ts, &role));
    let frame = json!({"t": "act", "id": id, "ts": ts, "act": role, "sig": sig});
    for _ in 0..2 {
        owner.send(frame.clone()).await;
        loop {
            let answer = owner.recv().await;
            assert_ne!(answer["t"], "error", "{answer}");
            if answer["t"] == "acted" {
                break;
            }
        }
    }
    // Asked anew, it is what it is: nothing to change.
    assert_eq!(
        owner
            .refused(json!({"k": "role", "user": mo.id, "role": "mod"}))
            .await,
        "bad_request"
    );
}

#[tokio::test]
async fn a_moderator_does_not_reach_into_a_voice_channel_they_cannot_see() {
    let (_server, mut owner, _ready, mut others) = server_with(&["Mo", "Mia"]).await;
    let mut mia = others.pop().unwrap();
    let mut mo = others.pop().unwrap();
    owner
        .acted(json!({"k": "role", "user": mo.id, "role": "mod"}))
        .await;
    owner
        .acted(json!({"k": "channel_create", "name": "backroom", "kind": "voice"}))
        .await;
    let ready = owner
        .resynced(|r| channel_named(r, "backroom").is_some())
        .await;
    let backroom = channel_named(&ready, "backroom").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    owner
        .acted(json!({"k": "acl_set", "channel": backroom, "perm": "view",
                      "subjects": [format!("u:{}", mia.id)]}))
        .await;
    let offer = include_str!("fixtures/chrome_offer.sdp");
    mia.send(json!({"t": "voice_join", "channel": backroom, "sdp": offer}))
        .await;
    mia.recv_t("voice_answer").await;

    // To the moderator, Mia is in no voice channel: the same answer as for
    // someone who is in none, and nothing happens to her.
    assert_eq!(
        mo.refused(json!({"k": "voice_kick", "user": mia.id})).await,
        "not_found"
    );
    assert_eq!(
        mo.refused(json!({"k": "voice_kick", "user": owner.id}))
            .await,
        "forbidden"
    );
    mia.expect_no("voice_closed").await;
    // An admin sees the channel, and reaches her.
    owner
        .acted(json!({"k": "voice_kick", "user": mia.id}))
        .await;
    assert_eq!(mia.recv_t("voice_closed").await["reason"], "kicked");
}

#[tokio::test]
async fn a_claim_link_works_for_a_day() {
    let server = start(&[]).await;
    database(&server)
        .execute(
            "UPDATE meta SET value = ?1 WHERE key = 'claim_token_at'",
            [(db_now() - 25 * 3_600_000).to_string()],
        )
        .unwrap();
    let join = Join {
        name: "Late",
        claim: Some(&server.claim),
        ..Default::default()
    };
    let (_, verdict) = Client::connect(&server, new_key(), join).await;
    assert_eq!(verdict["code"], "forbidden", "{verdict}");

    // In time, it works, once.
    let server = start(&[]).await;
    for expected in ["ready", "error"] {
        let join = Join {
            name: "Olivia",
            claim: Some(&server.claim),
            ..Default::default()
        };
        let (_, verdict) = Client::connect(&server, new_key(), join).await;
        assert_eq!(verdict["t"], expected, "{verdict}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_voice_channel_and_a_member_s_groups_have_a_most() {
    let names: Vec<String> = (0..50).map(|n| format!("Voice {n}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let (server, mut owner, ready, mut crowd) =
        server_with_args(&["--max-connects-per-minute=0"], &names).await;
    let lounge = channel_id(&ready, "voice");
    let offer = include_str!("fixtures/chrome_offer.sdp");

    // Fifty are in; the fifty-first is told the channel is full. (Nobody
    // waits for the engine here: who is in a channel is known at once.)
    for member in crowd.iter_mut() {
        member
            .send(json!({"t": "voice_join", "channel": lounge, "sdp": offer}))
            .await;
        member.send(json!({"t": "members_get", "ids": []})).await;
        member.recv_t("members").await;
    }
    owner
        .send(json!({"t": "voice_join", "channel": lounge, "sdp": offer}))
        .await;
    assert_eq!(owner.recv_t("error").await["code"], "full");
    // One leaves, and there is room for one.
    crowd[0].send(json!({"t": "voice_leave"})).await;
    crowd[0].send(json!({"t": "members_get", "ids": []})).await;
    crowd[0].recv_t("members").await;
    owner
        .send(json!({"t": "voice_join", "channel": lounge, "sdp": offer}))
        .await;
    loop {
        let frame = owner.recv().await;
        assert_ne!(frame["t"], "error", "{frame}");
        if frame["t"] == "voice_state" && frame["state"]["user"] == owner.id.as_str() {
            assert_eq!(frame["state"]["channel"], lounge.as_str());
            break;
        }
    }

    // Groups: fifty for one member.
    let db = database(&server);
    let member = crowd[1].id.clone();
    for n in 0..51 {
        let id = format!("group{n:011}");
        db.execute("INSERT INTO groups (id, name) VALUES (?1, 'g')", [&id])
            .unwrap();
        if n < 50 {
            db.execute(
                "INSERT INTO group_members (grp, user) VALUES (?1, ?2)",
                [&id, &member],
            )
            .unwrap();
        }
    }
    assert_eq!(
        owner
            .refused(json!({"k": "group_member", "group": "group00000000050",
                            "user": member, "on": true}))
            .await,
        "bad_request"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn what_lies_next_to_the_database_is_private_too() {
    use std::os::unix::fs::PermissionsExt;
    // A data directory someone made beforehand, open to everyone, as a
    // mounted volume or a directory under /var/lib usually is.
    let dir = std::env::temp_dir().join(format!("schatter-test-{}", auth::random_hex::<8>()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let server = start_in(dir.clone(), &[]).await;
    let (_owner, verdict) = Client::connect(
        &server,
        new_key(),
        Join {
            name: "Olivia",
            claim: Some(&server.claim),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(verdict["t"], "ready");
    // The journal holds what the database holds: the server's key.
    for name in ["schatter.db", "schatter.db-wal", "schatter.db-shm"] {
        let path = dir.join(name);
        if path.exists() {
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "{name}");
        }
    }
    assert!(dir.join("schatter.db-wal").exists(), "the journal is there");
}

// What a fourth reading found.

#[tokio::test]
async fn those_who_run_the_server_can_always_act_and_anyone_can_leave() {
    let (_server, mut owner, ready, mut others) =
        server_with_args(&["--text-daily-kb=1"], &["Mo", "Mia"]).await;
    let general = channel_id(&ready, "text");
    let mut mia = others.pop().unwrap();
    let mut mo = others.pop().unwrap();
    owner
        .acted(json!({"k": "role", "user": mo.id, "role": "mod"}))
        .await;

    // Both have written all they may today.
    for client in [&mut mo, &mut mia] {
        let text = "x".repeat(700);
        let first = client
            .write(&general, &format!("full{}", &client.id[..16]), &text)
            .await;
        assert_eq!(first["t"], "message", "{first}");
        let second = client
            .write(&general, &format!("over{}", &client.id[..16]), &text)
            .await;
        assert_eq!(second["code"], "daily_limit", "{second}");
    }

    // Having talked a lot is no reason a moderator cannot remove someone ...
    mo.acted(json!({"k": "timeout", "user": mia.id, "until": db_now() + 60_000}))
        .await;
    // ... and leaving is the one thing a timeout and a used-up day leave.
    mia.acted_or_closed(json!({"k": "leave"})).await;
}

impl Client {
    /// Sends an action after which the server may end the connection.
    async fn acted_or_closed(&mut self, act: Value) {
        self.act(act).await;
        loop {
            let next = tokio::time::timeout(Duration::from_secs(5), self.ws.next())
                .await
                .expect("an answer or the end");
            match next {
                Some(Ok(Message::Text(text))) => {
                    let frame: Value = serde_json::from_str(text.as_str()).unwrap();
                    assert_ne!(frame["t"], "error", "{frame}");
                    if frame["t"] == "acted" {
                        return;
                    }
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                Some(Ok(_)) => {}
            }
        }
    }
}

#[tokio::test]
async fn settings_of_one_s_own_can_be_changed_in_a_row() {
    let (_server, mut owner, ready, _) = server_with(&[]).await;
    let general = channel_id(&ready, "text");
    // Going through the notification settings, the block list and back:
    // nobody else is told any of it, and none of it is refused.
    for n in 0..12 {
        let level = ["all", "mentions", "none"][n % 3];
        owner
            .send(json!({"t": "notify_set", "scope": general, "level": level}))
            .await;
        let answer = owner.recv().await;
        assert_eq!(answer["t"], "notify", "{answer}");
    }
    let someone = hex::encode(new_key().verifying_key().to_bytes());
    for on in [true, false, true, false] {
        owner
            .send(json!({"t": "block", "user": someone, "on": on}))
            .await;
        assert_eq!(owner.recv().await["t"], "dm_settings");
    }
}

#[tokio::test]
async fn a_refusal_in_voice_says_what_was_refused() {
    let (_server, mut owner, ready, mut others) = server_with(&["Mo"]).await;
    let lounge = channel_id(&ready, "voice");
    let mo = &mut others[0];
    owner
        .acted(json!({"k": "timeout", "user": mo.id, "until": db_now() + 60_000}))
        .await;
    let offer = include_str!("fixtures/chrome_offer.sdp");
    // A client waits for a connection after asking for one; it has to be
    // able to tell that this answer is the answer to that.
    mo.send(json!({"t": "voice_join", "channel": lounge, "sdp": offer}))
        .await;
    let refused = mo.recv_t("error").await;
    assert_eq!(refused["code"], "timed_out");
    assert_eq!(refused["ref"], "voice_join");
    mo.send(json!({"t": "screen_start", "audio": false})).await;
    let refused = mo.recv_t("error").await;
    assert_eq!(refused["ref"], "screen_start");
}

impl Client {
    /// The next voice state of `user` that this client is told.
    async fn voice_state_of(&mut self, user: &str) -> Value {
        loop {
            let frame = self.recv_t("voice_state").await;
            if frame["state"]["user"] == user {
                return frame["state"].clone();
            }
        }
    }

    /// Asks to share a screen and returns the refusal.
    async fn share_refused(&mut self) -> Value {
        self.send(json!({"t": "screen_start", "audio": false}))
            .await;
        let refused = self.recv_t("error").await;
        assert_eq!(refused["ref"], "screen_start", "{refused}");
        refused
    }
}

/// How often `kind` stands in the audit log.
async fn audited(reader: &mut Client, kind: &str) -> usize {
    reader.send(json!({"t": "audit_get"})).await;
    reader.recv_t("audit").await["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["act"].as_str().unwrap().contains(kind))
        .count()
}

#[tokio::test]
async fn listen_only_and_a_moderator_s_mute_are_told_apart() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia", "Max"]).await;
    let lounge = channel_id(&ready, "voice");
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let offer = include_str!("fixtures/chrome_offer.sdp");
    let speak = |subjects: Value| json!({"k": "acl_set", "channel": lounge, "perm": "speak", "subjects": subjects});

    // Only Max may speak in the lounge. Mia may still join, and everyone is
    // told why she is not heard: the channel, not a moderator.
    owner.acted(speak(json!([format!("u:{}", max.id)]))).await;
    mia.send(json!({"t": "voice_join", "channel": lounge, "sdp": offer}))
        .await;
    let state = max.voice_state_of(&mia.id).await;
    assert_eq!(state["channel"], lounge.as_str());
    assert_eq!(state["listen_only"], true, "{state}");
    assert_eq!(state["gagged"], Value::Null, "{state}");

    // Her client offers no share. One that asks anyway is refused, instead
    // of announced to everyone and then shown to nobody.
    assert_eq!(mia.share_refused().await["code"], "forbidden");
    max.expect_no("voice_state").await;

    // There is no mute to lift: lifting it changes nothing, so it is
    // refused, told to nobody and not logged.
    let unmute = json!({"k": "voice_mute", "user": mia.id, "on": false});
    assert_eq!(owner.refused(unmute.clone()).await, "bad_request");
    max.expect_no("voice_state").await;
    assert_eq!(audited(&mut owner, "voice_mute").await, 0);

    // A moderator's mute comes on top, and is told as that.
    let mute = json!({"k": "voice_mute", "user": mia.id, "on": true});
    owner.acted(mute.clone()).await;
    let state = max.voice_state_of(&mia.id).await;
    assert_eq!(state["gagged"], true, "{state}");
    assert_eq!(state["listen_only"], true, "{state}");
    // Whoever arrives now is told both as well.
    let (_late, ready) = again(&server, &max.key, "Max").await;
    let listed = ready["voice"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["user"] == mia.id.as_str())
        .unwrap();
    assert_eq!(listed["gagged"], true, "{listed}");
    assert_eq!(listed["listen_only"], true, "{listed}");
    // Muting the muted is nothing either.
    assert_eq!(owner.refused(mute).await, "bad_request");
    max.expect_no("voice_state").await;
    assert_eq!(audited(&mut owner, "voice_mute").await, 1);

    // The channel lets her speak again; the moderator's mute stands, and
    // with it the refusal to share.
    owner.acted(speak(Value::Null)).await;
    let state = max.voice_state_of(&mia.id).await;
    assert_eq!(state["gagged"], true, "{state}");
    assert_eq!(state["listen_only"], Value::Null, "{state}");
    assert_eq!(mia.share_refused().await["code"], "forbidden");

    // Lifted, she is as everyone else, and her share is announced.
    owner.acted(unmute.clone()).await;
    let state = max.voice_state_of(&mia.id).await;
    assert_eq!(state["gagged"], Value::Null, "{state}");
    assert_eq!(state["listen_only"], Value::Null, "{state}");
    mia.send(json!({"t": "screen_start", "audio": false})).await;
    assert_eq!(max.voice_state_of(&mia.id).await["screen"], true);
    assert_eq!(owner.refused(unmute).await, "bad_request");
    assert_eq!(audited(&mut owner, "voice_mute").await, 2);
}

#[tokio::test]
async fn a_share_ends_when_its_owner_is_silenced() {
    let (_server, mut owner, ready, mut others) = server_with(&["Mia", "Max"]).await;
    let lounge = channel_id(&ready, "voice");
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let offer = include_str!("fixtures/chrome_offer.sdp");
    for member in [&mut max, &mut mia] {
        member
            .send(json!({"t": "voice_join", "channel": lounge, "sdp": offer}))
            .await;
        member.recv_t("voice_answer").await;
    }
    assert_eq!(max.voice_state_of(&mia.id).await["screen"], false);
    let watched = async |mia: &mut Client, max: &mut Client| {
        mia.send(json!({"t": "screen_start", "audio": false})).await;
        assert_eq!(max.voice_state_of(&mia.id).await["screen"], true);
        max.send(json!({"t": "screen_watch", "user": mia.id, "watch": true}))
            .await;
        let state = max.voice_state_of(&mia.id).await;
        assert_eq!(state["viewers"], json!([max.id]), "{state}");
    };

    // Muted by a moderator while sharing: the engine would drop the picture
    // like the voice. The share ends where everyone sees it, in the one
    // frame that tells of the mute, and has no viewers left.
    watched(&mut mia, &mut max).await;
    owner
        .acted(json!({"k": "voice_mute", "user": mia.id, "on": true}))
        .await;
    let state = max.voice_state_of(&mia.id).await;
    assert_eq!(state["screen"], false, "{state}");
    assert_eq!(state["gagged"], true, "{state}");
    assert_eq!(state["viewers"], Value::Null, "{state}");
    max.expect_no("voice_state").await;
    // A client that goes on as if nothing had happened is refused.
    assert_eq!(mia.share_refused().await["code"], "forbidden");
    owner
        .acted(json!({"k": "voice_mute", "user": mia.id, "on": false}))
        .await;
    assert_eq!(max.voice_state_of(&mia.id).await["gagged"], Value::Null);

    // The same when the channel stops letting her speak, though she may
    // still share by its list.
    watched(&mut mia, &mut max).await;
    owner
        .acted(json!({"k": "acl_set", "channel": lounge, "perm": "speak",
                      "subjects": [format!("u:{}", max.id)]}))
        .await;
    let state = max.voice_state_of(&mia.id).await;
    assert_eq!(state["screen"], false, "{state}");
    assert_eq!(state["listen_only"], true, "{state}");
    assert_eq!(state["viewers"], Value::Null, "{state}");
    max.expect_no("voice_state").await;
    assert_eq!(mia.share_refused().await["code"], "forbidden");
    // Max, who may speak, shares as before.
    max.send(json!({"t": "screen_start", "audio": false})).await;
    assert_eq!(mia.voice_state_of(&max.id).await["screen"], true);
}

#[tokio::test]
async fn a_ticket_is_good_for_one_piece_at_a_time() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (server, mut owner, ready, _) = server_with(&[]).await;
    let general = channel_id(&ready, "text");
    let ticket = owner.begin(&general, 400_000, &"ab".repeat(32)).await;
    let path = put_url(&ticket, 0);

    // A piece is announced and trickles in: memory is held for it.
    let mut slow = tokio::net::TcpStream::connect(server.addr).await.unwrap();
    let head = format!("PUT {path} HTTP/1.1\r\nHost: localhost\r\nContent-Length: 400000\r\n\r\n");
    slow.write_all(head.as_bytes()).await.unwrap();
    slow.write_all(&[0u8; 1000]).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;

    // Another piece for the same ticket meanwhile is refused before any of
    // it is read: one ticket does not hold memory on every connection.
    let mut second = tokio::net::TcpStream::connect(server.addr).await.unwrap();
    second.write_all(head.as_bytes()).await.unwrap();
    let mut answer = [0u8; 12];
    tokio::time::timeout(Duration::from_secs(3), second.read_exact(&mut answer))
        .await
        .expect("an answer without the body")
        .unwrap();
    assert_eq!(&answer, b"HTTP/1.1 409");

    // The first gave up; the ticket is free for a piece again.
    drop(slow);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (status, _, _) = http(&server, "PUT", &path, &[1u8; 1000]).await;
    assert_eq!(status, 204);
}

#[tokio::test]
async fn a_claim_link_nobody_used_is_not_made_anew_while_there_is_an_owner() {
    let dir = std::env::temp_dir().join(format!("schatter-test-{}", auth::random_hex::<8>()));
    let server = start_in(dir.clone(), &[]).await;
    let join = Join {
        name: "Olivia",
        claim: Some(&server.claim),
        ..Default::default()
    };
    let (_owner, verdict) = Client::connect(&server, new_key(), join).await;
    assert_eq!(verdict["t"], "ready");

    // `--reset-owner` was run and the link forgotten for more than a day.
    let args = |dir: &std::path::Path| {
        Config::parse_from([
            "schatter".to_owned(),
            "--listen=127.0.0.1:0".to_owned(),
            "--voice-port=0".to_owned(),
            "--voice-ip=127.0.0.1".to_owned(),
            format!("--data-dir={}", dir.display()),
        ])
    };
    schatter_server::reset_owner(&args(&dir)).unwrap();
    database(&server)
        .execute(
            "UPDATE meta SET value = ?1 WHERE key = 'claim_token_at'",
            [(db_now() - 25 * 3_600_000).to_string()],
        )
        .unwrap();

    // The next start offers the server to nobody.
    stop(&dir).await;
    let again = Server::bind(args(&dir)).await.unwrap();
    assert_eq!(again.claim_token, None);
    let left: i64 = database(&server)
        .query_row(
            "SELECT COUNT(*) FROM meta WHERE key = 'claim_token'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn a_channel_can_be_made_closed() {
    let (_server, mut owner, _ready, mut others) = server_with(&["Mo", "Mia"]).await;
    let mut mia = others.pop().unwrap();
    let mut mo = others.pop().unwrap();
    // Made for Mo (and the admins) from the start: there is no moment in
    // which Mia is told of it, as there is when it is made and then closed.
    owner
        .acted(
            json!({"k": "channel_create", "name": "from the start", "kind": "text",
                      "view": [format!("u:{}", mo.id)]}),
        )
        .await;
    let ready = mo
        .resynced(|r| channel_named(r, "from the start").is_some())
        .await;
    assert_eq!(
        channel_named(&ready, "from the start").unwrap()["restricted"],
        true
    );
    // Everything Mia was sent because of it: nothing that names it.
    mia.send(json!({"t": "members_get", "ids": []})).await;
    loop {
        let frame = mia.recv().await;
        assert!(!frame.to_string().contains("from the start"), "{frame}");
        if frame["t"] == "members" {
            break;
        }
    }
    // A list that names nobody who exists is refused, and nothing is made.
    assert_eq!(
        owner
            .refused(
                json!({"k": "channel_create", "name": "nobody's", "kind": "text",
                            "view": ["u:nobody"]})
            )
            .await,
        "bad_request"
    );
}

#[tokio::test]
async fn a_connection_that_says_nothing_is_closed_soon() {
    use tokio::io::AsyncReadExt;
    let server = start(&[]).await;
    let mut tcp = tokio::net::TcpStream::connect(server.addr).await.unwrap();
    let started = std::time::Instant::now();
    let mut byte = [0u8; 1];
    // Not a byte was sent. The server ends it after ten seconds, not after
    // the minute a connection may otherwise be quiet for.
    let ended = tokio::time::timeout(Duration::from_secs(40), tcp.read(&mut byte)).await;
    assert!(matches!(ended, Ok(Ok(0)) | Ok(Err(_))), "{ended:?}");
    let after = started.elapsed();
    // Well short of the minute, with room for a loaded machine (fix-14).
    assert!(
        (Duration::from_secs(8)..Duration::from_secs(30)).contains(&after),
        "{after:?}"
    );
}

// ---- ephemeral messages ----

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

/// `meta` of an ephemeral message that carries these files.
fn eph_meta(files: &[&[u8]]) -> String {
    let files: Vec<Value> = files
        .iter()
        .enumerate()
        .map(|(i, f)| {
            json!({"n": format!("f{i}.bin"), "s": f.len(), "h": sha256(f),
                   "m": "application/octet-stream"})
        })
        .collect();
    json!({ "files": files }).to_string()
}

const PIECE: usize = 192 * 1024;

impl Client {
    /// Sends an ephemeral message signed as it should be; returns its id.
    async fn eph(&mut self, channel: &str, content: &str, meta: Option<&str>) -> String {
        let id = format!("eph{}", auth::random_hex::<8>());
        let ts = now_ms();
        let sig = self.sign(&auth::ephemeral_payload(
            &self.server_id,
            channel,
            &id,
            ts,
            60,
            meta.unwrap_or(""),
            content,
        ));
        self.eph_raw(channel, &id, ts, 60, content, meta, &sig)
            .await;
        id
    }

    #[allow(clippy::too_many_arguments)]
    async fn eph_raw(
        &mut self,
        channel: &str,
        id: &str,
        ts: i64,
        ttl: i64,
        content: &str,
        meta: Option<&str>,
        sig: &str,
    ) {
        let mut frame = json!({"t": "eph", "channel": channel, "id": id, "ts": ts, "ttl": ttl,
                               "content": content, "sig": sig});
        if let Some(meta) = meta {
            frame["meta"] = json!(meta);
        }
        self.send(frame).await;
    }

    async fn piece(&mut self, id: &str, file: u32, at: usize, bytes: &[u8]) {
        use base64::Engine as _;
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        self.send(json!({"t": "eph_piece", "id": id, "file": file, "at": at, "data": data}))
            .await;
    }

    /// Waits until the server confirms the piece, failing on an error.
    async fn acked(&mut self, id: &str) {
        loop {
            let frame = self.recv().await;
            assert_ne!(frame["t"], "error", "{frame}");
            assert_ne!(frame["t"], "eph_end", "{frame}");
            if frame["t"] == "eph_ack" && frame["id"] == id {
                return;
            }
        }
    }

    async fn error_code(&mut self) -> String {
        self.recv_t("error").await["code"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    async fn went_offline(&mut self, user: &str) {
        loop {
            let update = self.recv_t("member").await;
            if update["member"]["id"] == user && update["member"]["online"] == false {
                return;
            }
        }
    }
}

#[tokio::test]
async fn ephemeral_messages_reach_who_is_here_and_are_kept_nowhere() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia", "Max"]).await;
    let text = channel_id(&ready, "text");
    let max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let (max_key, max_id) = (max.key.clone(), max.id.clone());
    drop(max);
    owner.went_offline(&max_id).await;

    let id = owner.eph(&text, "the door code is 4711", None).await;
    let sent = owner.recv_t("eph_sent").await;
    assert_eq!(sent["id"], id.as_str());
    assert_eq!(sent["to"], 1);
    assert_eq!(sent["relay"], false);
    let e = mia.recv_t("eph").await["e"].clone();
    assert_eq!(e["author"], owner.id.as_str());
    assert_eq!(e["content"], "the door code is 4711");
    assert_eq!(e["ttl"], 60);
    assert!(e.get("meta").is_none());
    assert!(auth::verify(
        &owner.id,
        &auth::ephemeral_payload(
            &owner.server_id,
            &text,
            &id,
            e["ts"].as_i64().unwrap(),
            60,
            "",
            "the door code is 4711",
        ),
        e["sig"].as_str().unwrap(),
    ));
    // The sending connection is answered, not sent its own message.
    owner.expect_no("eph").await;

    // Nothing of it is kept: not in history, not in the database, and
    // whoever comes later is not told.
    mia.send(json!({"t": "history", "channel": text})).await;
    let history = mia.recv_t("history").await;
    assert!(
        !history.to_string().contains("4711"),
        "an ephemeral message in the history: {history}"
    );
    let db = database(&server);
    let stored: i64 = db
        .query_row(
            "SELECT count(*) FROM messages WHERE content LIKE '%4711%' OR id = ?1",
            [&id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, 0);
    let (mut max, _) = again(&server, &max_key, "Max").await;
    max.expect_no("eph").await;

    // Sent again with the same id, it is passed on again: it is nowhere to
    // be a duplicate of.
    let ts = now_ms();
    let sig = owner.sign(&auth::ephemeral_payload(
        &owner.server_id,
        &text,
        &id,
        ts,
        60,
        "",
        "again",
    ));
    owner.eph_raw(&text, &id, ts, 60, "again", None, &sig).await;
    assert_eq!(owner.recv_t("eph_sent").await["to"], 2);
    assert_eq!(max.recv_t("eph").await["e"]["content"], "again");
}

#[tokio::test]
async fn ephemeral_files_pass_through_in_pieces() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia"]).await;
    let text = channel_id(&ready, "text");
    let mut mia = others.pop().unwrap();

    let big = blob(PIECE + 1000);
    let small = b"secret.key".to_vec();
    let meta = eph_meta(&[&big, &small]);
    let id = owner.eph(&text, "", Some(&meta)).await;
    let sent = owner.recv_t("eph_sent").await;
    assert_eq!(sent["relay"], true);
    assert_eq!(mia.recv_t("eph").await["e"]["meta"], meta.as_str());

    owner.piece(&id, 0, 0, &big[..PIECE]).await;
    owner.acked(&id).await;
    owner.piece(&id, 0, PIECE, &big[PIECE..]).await;
    owner.acked(&id).await;
    owner.piece(&id, 1, 0, &small).await;
    owner.acked(&id).await;

    // Mia gets the pieces in order and has the files the owner signed.
    let mut got = vec![Vec::new(), Vec::new()];
    for _ in 0..3 {
        use base64::Engine as _;
        let p = mia.recv_t("eph_piece").await;
        assert_eq!(p["id"], id.as_str());
        let file = p["file"].as_u64().unwrap() as usize;
        assert_eq!(p["at"].as_u64().unwrap() as usize, got[file].len());
        got[file].extend(
            base64::engine::general_purpose::STANDARD
                .decode(p["data"].as_str().unwrap())
                .unwrap(),
        );
    }
    assert_eq!(got, vec![big.clone(), small]);

    // The transfer is over, and nothing of it lies on disk.
    owner.piece(&id, 1, 0, b"x").await;
    assert_eq!(owner.error_code().await, "not_found");
    assert!(!on_disk(&server, &sha256(&big)));
    let tmp = std::fs::read_dir(server.dir.join("files").join("tmp"))
        .unwrap()
        .count();
    assert_eq!(tmp, 0);
}

/// What goes out for a file was paid for by the size it was said to have.
/// In pieces of a byte each, a small file would be a frame to everyone for
/// every byte: a piece is whole unless it ends its file.
#[tokio::test]
async fn a_file_does_not_go_out_a_byte_at_a_time() {
    let (_server, mut owner, ready, mut others) = server_with(&["Mia"]).await;
    let text = channel_id(&ready, "text");
    let mut mia = others.pop().unwrap();
    let big = blob(PIECE + 1000);
    let id = owner.eph(&text, "", Some(&eph_meta(&[&big]))).await;
    owner.recv_t("eph_sent").await;
    mia.recv_t("eph").await;

    for short in [1, 2, PIECE - 1] {
        owner.piece(&id, 0, 0, &big[..short]).await;
        assert_eq!(owner.error_code().await, "bad_request");
    }
    mia.expect_no("eph_piece").await;
    // Refused, not counted: the file is where it was, and goes on whole.
    owner.piece(&id, 0, 0, &big[..PIECE]).await;
    owner.acked(&id).await;
    owner.piece(&id, 0, PIECE, &big[PIECE..PIECE + 1]).await;
    assert_eq!(owner.error_code().await, "bad_request");
    owner.piece(&id, 0, PIECE, &big[PIECE..]).await;
    owner.acked(&id).await;
    assert_eq!(mia.recv_t("eph_piece").await["at"], 0);
    assert_eq!(mia.recv_t("eph_piece").await["at"], PIECE);
}

#[tokio::test]
async fn ephemeral_messages_refuse_what_is_wrong() {
    let (_server, mut owner, ready, mut others) = server_with(&["Mia"]).await;
    let text = channel_id(&ready, "text");
    let mut mia = others.pop().unwrap();
    let file = blob(1000);
    let good = eph_meta(&[&file]);
    let sign = |c: &Client, id: &str, ts: i64, ttl: u32, meta: &str, content: &str| {
        c.sign(&auth::ephemeral_payload(
            &c.server_id,
            &text,
            id,
            ts,
            ttl,
            meta,
            content,
        ))
    };

    // A signature over something else.
    let sig = sign(&owner, "ephbadsig0000001", now_ms(), 60, "", "other");
    owner
        .eph_raw(&text, "ephbadsig0000001", now_ms(), 60, "this", None, &sig)
        .await;
    let error = owner.recv_t("error").await;
    assert_eq!(error["code"], "bad_signature");
    assert_eq!(error["ref"], "ephbadsig0000001");
    // Shown for too short, too long, or not a number of seconds.
    for ttl in [-1, 0, 9, 86_401, 1 << 40] {
        let sig = sign(&owner, "ephttl0000000001", now_ms(), 60, "", "hi");
        owner
            .eph_raw(&text, "ephttl0000000001", now_ms(), ttl, "hi", None, &sig)
            .await;
        assert_eq!(owner.error_code().await, "bad_request", "ttl {ttl}");
    }
    // Signed with a clock far off, or at a time no browser shows.
    for ts in [now_ms() - 11 * 60_000, now_ms() + 11 * 60_000, -1] {
        let sig = sign(&owner, "ephclock00000001", ts, 60, "", "hi");
        owner
            .eph_raw(&text, "ephclock00000001", ts, 60, "hi", None, &sig)
            .await;
        assert_eq!(owner.error_code().await, "bad_request", "ts {ts}");
    }
    // Nothing to say, an id that is not one, a channel that is not there.
    let sig = sign(&owner, "ephempty00000001", now_ms(), 60, "", " ");
    owner
        .eph_raw(&text, "ephempty00000001", now_ms(), 60, " ", None, &sig)
        .await;
    assert_eq!(owner.error_code().await, "bad_request");
    let sig = sign(&owner, "eph-1", now_ms(), 60, "", "hi");
    owner
        .eph_raw(&text, "eph-1", now_ms(), 60, "hi", None, &sig)
        .await;
    assert_eq!(owner.error_code().await, "bad_request");
    owner
        .eph_raw(
            "00112233445566778899aabb",
            "ephnochan0000001",
            now_ms(),
            60,
            "hi",
            None,
            &sig,
        )
        .await;
    assert_eq!(owner.error_code().await, "not_found");

    // `meta` lists files and nothing else, each with what it must have.
    let h = sha256(&file);
    let too_big = json!({"files": [{"n": "a", "s": 5_000_000, "h": h, "m": "x"},
                                   {"n": "b", "s": 5_000_000, "h": h, "m": "x"}]});
    for meta in [
        json!({"files": [{"n": "a", "s": 1000, "h": h, "m": "x"}], "re": "ephreply00000001"}),
        json!({"files": []}),
        json!({"files": [{"n": "a", "s": 1000, "h": h, "m": "x", "t": h}]}),
        json!({"files": [{"n": "a", "s": 0, "h": h, "m": "x"}]}),
        json!({"files": [{"n": "../a", "s": 1000, "h": h, "m": "x"}]}),
        json!({"files": [{"n": "a\u{202e}gpj.exe", "s": 1000, "h": h, "m": "x"}]}),
        json!({"files": [{"n": "a", "s": 1000, "h": "AB", "m": "x"}]}),
        json!({"files": [{"n": "a", "s": 1000, "h": h}]}),
        json!({"files": [{"n": "a", "s": 1000, "h": h, "m": "x", "sp": false}]}),
        json!({"files": [{"n": "a", "s": u64::MAX, "h": h, "m": "x"},
                         {"n": "b", "s": u64::MAX, "h": h, "m": "x"}]}),
        too_big,
        json!({"files": [{"n": "a", "s": 1000, "h": h, "m": "x"},
                         {"n": "b", "s": 1000, "h": h, "m": "x"}]}),
        json!([1]),
    ] {
        let meta = meta.to_string();
        let sig = sign(&owner, "ephmeta000000001", now_ms(), 60, &meta, "");
        owner
            .eph_raw(
                &text,
                "ephmeta000000001",
                now_ms(),
                60,
                "",
                Some(&meta),
                &sig,
            )
            .await;
        assert_eq!(owner.error_code().await, "bad_request", "{meta}");
    }
    owner.expect_no("eph_sent").await;
    mia.expect_no("eph").await;

    // A transfer is only its sender's to feed, in order, with what fits.
    let id = owner.eph(&text, "", Some(&good)).await;
    assert_eq!(owner.recv_t("eph_sent").await["relay"], true);
    mia.piece(&id, 0, 0, &file).await;
    assert_eq!(mia.error_code().await, "not_found");
    mia.send(json!({"t": "eph_cancel", "id": id})).await;
    owner.piece(&id, 0, 10, &file[..10]).await;
    assert_eq!(owner.error_code().await, "bad_request");
    owner.piece(&id, 1, 0, &file).await;
    assert_eq!(owner.error_code().await, "bad_request");
    owner
        .send(json!({"t": "eph_piece", "id": id, "file": 0, "at": 0, "data": "*not base64*"}))
        .await;
    assert_eq!(owner.error_code().await, "bad_request");
    owner
        .send(json!({"t": "eph_piece", "id": id, "file": 0, "at": 0, "data": ""}))
        .await;
    assert_eq!(owner.error_code().await, "bad_request");
    owner.piece(&id, 0, 0, &blob(PIECE + 1)).await;
    assert_eq!(owner.error_code().await, "bad_request");
    owner
        .send(json!({"t": "eph_piece", "id": id, "file": -1, "at": 0, "data": "AA=="}))
        .await;
    assert_eq!(owner.error_code().await, "bad_request");
    // Mia's cancel did nothing; the transfer is still there, and bytes
    // other than the signed ones end it for everyone.
    let mut other = file.clone();
    other[999] ^= 1;
    owner.piece(&id, 0, 0, &other).await;
    let end = mia.recv_t("eph_end").await;
    assert_eq!(end["id"], id.as_str());
    assert_eq!(end["reason"], "damaged");
    assert_eq!(owner.recv_t("eph_end").await["reason"], "damaged");
    owner.piece(&id, 0, 0, &file).await;
    assert_eq!(owner.error_code().await, "not_found");

    // A member has two transfers going at most.
    let a = owner.eph(&text, "", Some(&good)).await;
    owner.recv_t("eph_sent").await;
    owner.eph(&text, "", Some(&good)).await;
    owner.recv_t("eph_sent").await;
    owner.eph(&text, "", Some(&good)).await;
    assert_eq!(owner.error_code().await, "bad_request");
    // A cancel frees a place, and tells those who wait.
    owner.send(json!({"t": "eph_cancel", "id": a})).await;
    let end = mia.recv_t("eph_end").await;
    assert_eq!(
        (end["id"].as_str(), end["reason"].as_str()),
        (Some(a.as_str()), Some("gone"))
    );
    owner.eph(&text, "", Some(&good)).await;
    assert_eq!(owner.recv_t("eph_sent").await["relay"], true);
}

#[tokio::test]
async fn ephemeral_transfers_end_with_whoever_leaves() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia"]).await;
    let text = channel_id(&ready, "text");
    let mut mia = others.pop().unwrap();
    let file = blob(PIECE + 10);
    let meta = eph_meta(&[&file]);

    // The sender goes: those who wait are told.
    let id = owner.eph(&text, "", Some(&meta)).await;
    owner.recv_t("eph_sent").await;
    owner.piece(&id, 0, 0, &file[..PIECE]).await;
    owner.acked(&id).await;
    let owner_key = owner.key.clone();
    drop(owner);
    let end = mia.recv_t("eph_end").await;
    assert_eq!(
        (end["id"].as_str(), end["reason"].as_str()),
        (Some(id.as_str()), Some("gone"))
    );

    // The only one it goes to leaves: the sender is told nobody is left.
    let (mut owner, _) = again(&server, &owner_key, "Olivia").await;
    let id = mia.eph(&text, "", Some(&meta)).await;
    assert_eq!(mia.recv_t("eph_sent").await["to"], 1);
    owner.recv_t("eph").await;
    drop(owner);
    let end = mia.recv_t("eph_end").await;
    assert_eq!(
        (end["id"].as_str(), end["reason"].as_str()),
        (Some(id.as_str()), Some("nobody"))
    );
    mia.piece(&id, 0, 0, &file[..PIECE]).await;
    assert_eq!(mia.error_code().await, "not_found");

    // Nobody there: the message goes to nobody and no transfer starts.
    // (Mia was told that the owner went before she was told `nobody`.)
    mia.eph(&text, "", Some(&meta)).await;
    let sent = mia.recv_t("eph_sent").await;
    assert_eq!(
        (sent["to"].as_u64(), sent["relay"].as_bool()),
        (Some(0), Some(false))
    );
}

#[tokio::test]
async fn ephemeral_messages_keep_to_blocks_and_conversations() {
    let (_server, mut owner, ready, mut others) = server_with(&["Mia", "Max"]).await;
    let text = channel_id(&ready, "text");
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();

    // Whoever blocked the author is sent nothing; the author is not told
    // so (fix-05, R07-3): `to` counts them all the same.
    mia.send(json!({"t": "block", "user": owner.id, "on": true}))
        .await;
    mia.recv_t("dm_settings").await;
    owner.eph(&text, "hello all", None).await;
    assert_eq!(owner.recv_t("eph_sent").await["to"], 2);
    assert_eq!(max.recv_t("eph").await["e"]["content"], "hello all");
    mia.expect_no("eph").await;

    // In a conversation, files go through, which are refused there when
    // they would be stored; nobody else gets anything.
    mia.send(json!({"t": "dm_open", "user": max.id})).await;
    let dm = mia.recv_t("dm").await["dm"]["channel"]
        .as_str()
        .unwrap()
        .to_owned();
    let file = blob(100);
    let id = mia.eph(&dm, "the key", Some(&eph_meta(&[&file]))).await;
    let sent = mia.recv_t("eph_sent").await;
    assert_eq!(
        (sent["to"].as_u64(), sent["relay"].as_bool()),
        (Some(1), Some(true))
    );
    assert_eq!(max.recv_t("eph").await["e"]["channel"], dm.as_str());
    mia.piece(&id, 0, 0, &file).await;
    mia.acked(&id).await;
    assert_eq!(max.recv_t("eph_piece").await["id"], id.as_str());
    owner.expect_no("eph").await;
    owner.eph(&dm, "let me in", None).await;
    assert_eq!(owner.error_code().await, "not_found");

    // Blocked in a conversation, it is not delivered.
    max.send(json!({"t": "block", "user": mia.id, "on": true}))
        .await;
    max.recv_t("dm_settings").await;
    mia.eph(&dm, "still there?", None).await;
    assert_eq!(mia.error_code().await, "blocked");
    max.expect_no("eph").await;
}

#[tokio::test]
async fn ephemeral_files_stop_for_whoever_may_no_longer_see() {
    let (_server, mut owner, _, mut others) = server_with(&["Mia"]).await;
    let mut mia = others.pop().unwrap();
    owner
        .acted(json!({"k": "channel_create", "name": "temp", "kind": "text"}))
        .await;
    let ready = owner.resynced(|r| channel_named(r, "temp").is_some()).await;
    let temp = channel_named(&ready, "temp").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let file = blob(PIECE + 10);
    let id = owner.eph(&temp, "", Some(&eph_meta(&[&file]))).await;
    owner.recv_t("eph_sent").await;
    mia.recv_t("eph").await;

    owner
        .acted(json!({"k": "acl_set", "channel": temp, "perm": "view", "subjects": ["r:admin"]}))
        .await;
    owner.piece(&id, 0, 0, &file[..PIECE]).await;
    let end = mia.recv_t("eph_end").await;
    assert_eq!(
        (end["id"].as_str(), end["reason"].as_str()),
        (Some(id.as_str()), Some("access"))
    );
    assert_eq!(owner.recv_t("eph_end").await["reason"], "nobody");
    mia.expect_no("eph_piece").await;
}

#[tokio::test]
async fn what_ephemeral_messages_send_out_is_paid_for() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia"]).await;
    let text = channel_id(&ready, "text");
    let mia = others.pop().unwrap();
    // Mia is here eight times over, so each message goes out eight times.
    let mut tabs = vec![mia];
    for _ in 0..7 {
        tabs.push(again(&server, &tabs[0].key.clone(), "Mia").await.0);
    }
    let meta = json!({"files": [{"n": "a", "s": 8 * 1024 * 1024, "h": sha256(b""), "m": "x"}]})
        .to_string();
    // 8 MB to eight connections is about 90 MB as it goes out (base64 in
    // frames); the budget holds 640 MB at once.
    for _ in 0..7 {
        let id = owner.eph(&text, "", Some(&meta)).await;
        let sent = owner.recv_t("eph_sent").await;
        assert_eq!(
            (sent["to"].as_u64(), sent["relay"].as_bool()),
            (Some(1), Some(true))
        );
        owner.send(json!({"t": "eph_cancel", "id": id})).await;
    }
    owner.eph(&text, "", Some(&meta)).await;
    assert_eq!(owner.error_code().await, "rate_limited");
    // Text to the same people is still cheap enough (once the budget for
    // messages, eight at once, has a place again).
    tokio::time::sleep(Duration::from_millis(600)).await;
    owner.eph(&text, "but this", None).await;
    assert_eq!(owner.recv_t("eph_sent").await["to"], 1);
    for tab in &mut tabs {
        while tab.recv_t("eph").await["e"]["content"] != "but this" {}
    }
}

// ------------------------------------------------------------------ tables

/// Ids of tables, as a client would choose them.
const T1: &str = "table000000000001";
const T2: &str = "table000000000002";

fn b64(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn unb64(text: &Value) -> Vec<u8> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(text.as_str().unwrap())
        .unwrap()
}

fn lists(info: &Value, feature: &str) -> bool {
    info["features"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f == feature)
}

impl Client {
    async fn table_join(&mut self, id: &str, channel: &str) {
        self.send(json!({"t": "table_join", "id": id, "channel": channel}))
            .await;
    }

    async fn table_leave(&mut self, id: &str) {
        self.send(json!({"t": "table_leave", "id": id})).await;
    }

    async fn table_send(&mut self, id: &str, bytes: &[u8]) {
        self.send(json!({"t": "table_send", "id": id, "data": b64(bytes)}))
            .await;
    }

    /// Who sits at `id`, from the next `table` frame about it.
    async fn table(&mut self, id: &str) -> Vec<String> {
        loop {
            let frame = self.recv_t("table").await;
            if frame["id"] == id {
                return frame["users"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|u| u.as_str().unwrap().to_owned())
                    .collect();
            }
        }
    }

    /// Waits until this connection is told that exactly `users` sit at
    /// `id` (none: the table is over for it).
    async fn seated(&mut self, id: &str, users: &[&str]) {
        while self.table(id).await != users {}
    }

    /// The next `table_data` of `id`: who sent it, and what.
    async fn table_data(&mut self, id: &str) -> (String, Vec<u8>) {
        loop {
            let frame = self.recv_t("table_data").await;
            if frame["id"] == id {
                return (
                    frame["from"].as_str().unwrap().to_owned(),
                    unb64(&frame["data"]),
                );
            }
        }
    }

    /// The next `table_data` of `id` from `from`.
    async fn table_data_from(&mut self, id: &str, from: &str) -> Vec<u8> {
        loop {
            let (sender, data) = self.table_data(id).await;
            if sender == from {
                return data;
            }
        }
    }

    /// The next error: code and message.
    async fn error(&mut self) -> (String, String) {
        let e = self.recv_t("error").await;
        (
            e["code"].as_str().unwrap().to_owned(),
            e["message"].as_str().unwrap().to_owned(),
        )
    }
}

/// A server with tables switched on by its owner, and `names` let in, who
/// have all been told.
async fn server_with_tables(names: &[&str]) -> (TestServer, Client, Value, Vec<Client>) {
    let (server, mut owner, ready, mut others) = server_with(names).await;
    owner.acted(json!({"k": "tables", "on": true})).await;
    for client in &mut others {
        assert!(lists(&client.recv_t("server").await["server"], "table"));
    }
    (server, owner, ready, others)
}

#[tokio::test]
async fn tables_are_off_until_an_admin_switches_them_on_by_a_signed_action() {
    let (server, mut owner, ready, mut others) = server_with(&["Ada", "Mo", "Mia"]).await;
    let text = channel_id(&ready, "text");
    let mut mia = others.pop().unwrap();
    let mut mo = others.pop().unwrap();
    let mut ada = others.pop().unwrap();

    // A new server has them off, and says it can switch them.
    assert!(!lists(&ready["server"], "table"));
    assert!(lists(&ready["server"], "table_switch"));
    mo.table_join(T1, &text).await;
    let refused = mo.recv_t("error").await;
    assert_eq!(
        (refused["code"].clone(), refused["ref"].clone()),
        (json!("tables_off"), json!(T1))
    );
    mo.table_send(T1, b"hi").await;
    assert_eq!(mo.error().await.0, "tables_off");

    // A member cannot switch them on, nor a moderator: nothing changes,
    // nobody is told, nothing is logged.
    assert_eq!(
        mo.refused(json!({"k": "tables", "on": true})).await,
        "forbidden"
    );
    owner
        .acted(json!({"k": "role", "user": mia.id, "role": "mod"}))
        .await;
    assert_eq!(
        mia.refused(json!({"k": "tables", "on": true})).await,
        "forbidden"
    );
    ada.expect_no("server").await;
    let (_, body) = http_get(&server, "/api/info").await;
    let info: Value = serde_json::from_slice(&body).unwrap();
    assert!(!lists(&info, "table"));
    assert_eq!(audited(&mut owner, "\"tables\"").await, 0);
    // Signed by someone else than who sends it, it is no action at all.
    let act = json!({"k": "tables", "on": true}).to_string();
    let id = auth::random_hex::<10>();
    let ts = 1_700_000_000_000i64;
    let sig = owner.sign(&auth::act_payload(&mo.server_id, &id, ts, &act));
    mo.send(json!({"t": "act", "id": id, "ts": ts, "act": act, "sig": sig}))
        .await;
    assert_eq!(mo.error().await.0, "bad_signature");

    // The owner switches them on: everyone is told at once, and the
    // server's description says so.
    owner.acted(json!({"k": "tables", "on": true})).await;
    for client in [&mut ada, &mut mo, &mut mia] {
        let told = client.recv_t("server").await;
        assert!(lists(&told["server"], "table"), "{told}");
    }
    let (_, body) = http_get(&server, "/api/info").await;
    let info: Value = serde_json::from_slice(&body).unwrap();
    assert!(lists(&info, "table"));
    assert_eq!(audited(&mut owner, "\"tables\"").await, 1);
    mo.table_join(T1, &text).await;
    mo.seated(T1, &[&mo.id.clone()]).await;

    // Saying it again changes nothing: refused in a few words, nobody
    // told, not logged again.
    owner.act(json!({"k": "tables", "on": true})).await;
    assert_eq!(
        owner.error().await,
        ("bad_request".into(), "Tables are on already.".into())
    );
    mo.expect_no("server").await;
    assert_eq!(audited(&mut owner, "\"tables\"").await, 1);

    // An admin may switch them as well as the owner.
    owner
        .acted(json!({"k": "role", "user": ada.id, "role": "admin"}))
        .await;
    ada.acted(json!({"k": "tables", "on": false})).await;
    assert!(!lists(&mo.recv_t("server").await["server"], "table"));
    assert_eq!(audited(&mut owner, "\"tables\"").await, 2);
    // A timed-out admin decides nothing.
    let until = db_now() + 3_600_000;
    owner
        .acted(json!({"k": "timeout", "user": ada.id, "until": until}))
        .await;
    assert_eq!(
        ada.refused(json!({"k": "tables", "on": true})).await,
        "timed_out"
    );
    // Authority is read at every request: no longer an admin, Ada switches
    // nothing.
    owner
        .acted(json!({"k": "timeout", "user": ada.id, "until": null}))
        .await;
    owner
        .acted(json!({"k": "role", "user": ada.id, "role": "member"}))
        .await;
    assert_eq!(
        ada.refused(json!({"k": "tables", "on": true})).await,
        "forbidden"
    );
    // An action that does not read is not taken.
    assert_eq!(
        owner.refused(json!({"k": "tables", "on": "yes"})).await,
        "unsupported"
    );
    assert_eq!(owner.refused(json!({"k": "tables"})).await, "unsupported");
    assert_eq!(audited(&mut owner, "\"tables\"").await, 2);
}

#[tokio::test]
async fn switching_tables_off_ends_every_table_at_once() {
    let (_server, mut owner, ready, mut others) = server_with_tables(&["Mo", "Mia", "Max"]).await;
    let text = channel_id(&ready, "text");
    let voice = channel_id(&ready, "voice");
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let mut mo = others.pop().unwrap();
    let (o, m) = (owner.id.clone(), mo.id.clone());

    // Two games under way.
    owner.table_join(T1, &text).await;
    owner.seated(T1, &[&o]).await;
    mo.table_join(T1, &text).await;
    owner.seated(T1, &[&o, &m]).await;
    mo.seated(T1, &[&o, &m]).await;
    let (ia, ax) = (mia.id.clone(), max.id.clone());
    mia.table_join(T2, &voice).await;
    mia.seated(T2, &[&ia]).await;
    max.table_join(T2, &voice).await;
    mia.seated(T2, &[&ia, &ax]).await;
    max.seated(T2, &[&ia, &ax]).await;
    owner.table_send(T1, b"shot 1").await;
    assert_eq!(mo.table_data(T1).await.1, b"shot 1");

    // Mid-game, off: everyone at every table is told the table is over,
    // then that the server has no tables.
    owner.acted(json!({"k": "tables", "on": false})).await;
    owner.seated(T1, &[]).await;
    for (client, id) in [(&mut mo, T1), (&mut mia, T2), (&mut max, T2)] {
        client.seated(id, &[]).await;
        assert!(!lists(&client.recv_t("server").await["server"], "table"));
    }
    // Nothing more is passed on, and nothing can be started.
    owner.table_send(T1, b"shot 2").await;
    assert_eq!(owner.error().await.0, "tables_off");
    mo.expect_no("table_data").await;
    mo.table_join(T1, &text).await;
    assert_eq!(
        mo.error().await,
        ("tables_off".into(), "Tables are off on this server.".into())
    );
    // Getting up is no error: there is nothing to get up from, and nobody
    // is told.
    mia.table_leave(T2).await;
    max.expect_no("table").await;
    mia.expect_no("error").await;

    // Off again: changes nothing, tells nobody.
    owner.act(json!({"k": "tables", "on": false})).await;
    assert_eq!(owner.error().await.0, "bad_request");
    for client in [&mut mo, &mut mia, &mut max] {
        client.expect_no("server").await;
    }
    assert_eq!(audited(&mut owner, "\"tables\"").await, 2);

    // On again, from no tables: the old one is not there to send to.
    owner.acted(json!({"k": "tables", "on": true})).await;
    assert!(lists(&mo.recv_t("server").await["server"], "table"));
    mo.table_send(T1, b"still here?").await;
    assert_eq!(mo.error().await.0, "not_found");
    mo.table_join(T1, &text).await;
    mo.seated(T1, &[&m]).await;
}

/// Starts a server in `dir` that is already there, as after a restart.
async fn restart_in(dir: &std::path::Path, extra_args: &[&str]) -> TestServer {
    let mut args = vec![
        "schatter".to_owned(),
        "--listen=127.0.0.1:0".to_owned(),
        "--voice-port=0".to_owned(),
        "--voice-ip=127.0.0.1".to_owned(),
        format!("--data-dir={}", dir.display()),
    ];
    args.extend(extra_args.iter().map(|s| (*s).to_owned()));
    stop(dir).await;
    let server = Server::bind(Config::parse_from(args)).await.unwrap();
    let addr = server.addr;
    serving(server, dir);
    TestServer {
        addr,
        claim: String::new(),
        dir: dir.to_owned(),
    }
}

#[tokio::test]
async fn the_setting_survives_a_restart_and_the_operator_s_flag_wins() {
    let dir = std::env::temp_dir().join(format!("schatter-test-{}", auth::random_hex::<8>()));
    let server = start_in(dir.clone(), &[]).await;
    let key = new_key();
    let join = Join {
        name: "Olivia",
        claim: Some(&server.claim),
        ..Default::default()
    };
    let (mut owner, ready) = Client::connect(&server, key.clone(), join).await;
    let text = channel_id(&ready, "text");
    owner.acted(json!({"k": "tables", "on": true})).await;
    owner.table_join(T1, &text).await;
    owner.table(T1).await;

    // The next start has them on, and no tables.
    let again = restart_in(&dir, &[]).await;
    let (mut owner, ready) = Client::connect(&again, key.clone(), Join::default()).await;
    assert!(lists(&ready["server"], "table"), "{}", ready["server"]);
    owner.table_send(T1, b"x").await;
    assert_eq!(owner.error().await.0, "not_found");

    // With --no-tables they are off whatever the setting says, the server
    // does not offer to switch them, and nothing in the protocol does.
    let kept_off = restart_in(&dir, &["--no-tables"]).await;
    let (mut owner, ready) = Client::connect(&kept_off, key.clone(), Join::default()).await;
    assert!(!lists(&ready["server"], "table"));
    assert!(!lists(&ready["server"], "table_switch"));
    owner.table_join(T1, &text).await;
    assert_eq!(owner.error().await.0, "tables_off");
    assert_eq!(
        owner.refused(json!({"k": "tables", "on": true})).await,
        "tables_off"
    );
    assert_eq!(
        owner.refused(json!({"k": "tables", "on": false})).await,
        "tables_off"
    );
    owner.table_join(T1, &text).await;
    assert_eq!(owner.error().await.0, "tables_off");
    // The setting itself is as the owner left it, for when the flag goes.
    let setting: String = database(&kept_off)
        .query_row("SELECT value FROM meta WHERE key = 'tables'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(setting, "on");
}

#[tokio::test]
async fn a_table_passes_bytes_on_to_everyone_at_it_and_nobody_else() {
    let (_server, mut owner, ready, mut others) = server_with_tables(&["Mo", "Mia"]).await;
    let text = channel_id(&ready, "text");
    let mut mia = others.pop().unwrap();
    let mut mo = others.pop().unwrap();
    let (o, m) = (owner.id.clone(), mo.id.clone());

    owner.table_join(T1, &text).await;
    owner.seated(T1, &[&o]).await;
    mo.table_join(T1, &text).await;
    owner.seated(T1, &[&o, &m]).await;
    mo.seated(T1, &[&o, &m]).await;
    // Joining again from the same connection changes nothing and tells
    // nobody.
    mo.table_join(T1, &text).await;
    owner.expect_no("table").await;
    mo.expect_no("table").await;

    // What is sent reaches everyone at the table, the sender too, in one
    // order; `from` is the server's word, whatever the client wrote.
    owner
        .send(json!({"t": "table_send", "id": T1, "data": b64(b"one"), "from": mia.id}))
        .await;
    mo.table_send(T1, b"two").await;
    for client in [&mut owner, &mut mo] {
        assert_eq!(client.table_data(T1).await, (o.clone(), b"one".to_vec()));
        assert_eq!(client.table_data(T1).await, (m.clone(), b"two".to_vec()));
    }
    // Not to Mia, who does not sit there; and she cannot send to it, in
    // the same words as to a table there is not.
    mia.expect_no("table_data").await;
    mia.table_send(T1, b"let me in").await;
    let not_there = mia.error().await;
    assert_eq!(not_there.0, "not_found");
    mia.table_send("table000000000099", b"x").await;
    assert_eq!(mia.error().await, not_there);
    owner.expect_no("table_data").await;
    // Base64 is taken in its one spelling only, so that every client
    // reads the same bytes from it: no stray bits, no missing padding.
    for spelling in ["dGhyZWV=", "dGhyZWU"] {
        mo.send(json!({"t": "table_send", "id": T1, "data": spelling}))
            .await;
        assert_eq!(mo.error().await.0, "bad_request");
    }
    owner.expect_no("table_data").await;

    // Getting up from a table one is not at tells nobody.
    mia.table_leave(T1).await;
    owner.expect_no("table").await;
    // Getting up: the one who leaves is told it is over for them, the
    // others who is left. The last one out ends the table.
    mo.table_leave(T1).await;
    mo.seated(T1, &[]).await;
    owner.seated(T1, &[&o]).await;
    owner.table_leave(T1).await;
    owner.seated(T1, &[]).await;
    // A table made again with the same id may be bound elsewhere now.
    let voice = channel_id(&ready, "voice");
    mia.table_join(T1, &voice).await;
    mia.seated(T1, &[&mia.id.clone()]).await;
}

#[tokio::test]
async fn what_a_table_takes_is_checked() {
    let (_server, mut owner, ready, mut others) = server_with_tables(&["Mo"]).await;
    let text = channel_id(&ready, "text");
    let mut mo = others.pop().unwrap();
    let (o, m) = (owner.id.clone(), mo.id.clone());
    owner.table_join(T1, &text).await;
    owner.seated(T1, &[&o]).await;

    // An id that is no id; a channel that is not there.
    for id in [
        "",
        "short",
        &"x".repeat(41),
        "table-00000000001",
        "table\n0000000001",
    ] {
        mo.table_join(id, &text).await;
        assert_eq!(mo.error().await.0, "bad_request", "{id:?}");
    }
    mo.table_join(T2, "000000000000000000000000").await;
    let nowhere = mo.error().await;
    assert_eq!(nowhere.0, "not_found");
    // The same id in another channel is another table (fix-05, R14-1);
    // while Mo sits there, T1 at #text is refused in the same words as a
    // table that is not there.
    let voice = channel_id(&ready, "voice");
    mo.table_join(T1, &voice).await;
    mo.seated(T1, &[&m]).await;
    owner.expect_no("table").await;
    mo.table_join(T1, &text).await;
    assert_eq!(mo.error().await, nowhere);
    mo.table_leave(T1).await;
    mo.seated(T1, &[]).await;
    // A field of the wrong type is a frame that does not read.
    mo.send(json!({"t": "table_join", "id": 5, "channel": text}))
        .await;
    assert_eq!(mo.error().await.0, "bad_request");

    mo.table_join(T1, &text).await;
    mo.seated(T1, &[&o, &m]).await;
    // Data: empty, not base64, decoding to more than 4096 bytes, far too
    // long to be decoded at all.
    for data in [
        String::new(),
        "!!!!".to_owned(),
        "a b=".to_owned(),
        b64(&[7u8; 4097]),
        "A".repeat(300_000),
    ] {
        mo.send(json!({"t": "table_send", "id": T1, "data": data}))
            .await;
        let refused = mo.recv_t("error").await;
        assert_eq!(refused["code"], "bad_request");
        assert_eq!(refused["ref"], T1);
        assert!(refused["message"].as_str().unwrap().len() < 100);
    }
    mo.send(json!({"t": "table_send", "id": T1})).await;
    assert_eq!(mo.error().await.0, "bad_request");
    owner.expect_no("table_data").await;
    // Exactly 4096 bytes is fine.
    mo.table_send(T1, &[7u8; 4096]).await;
    assert_eq!(owner.table_data(T1).await.1.len(), 4096);
}

#[tokio::test]
async fn refusals_about_tables_say_little_and_alike() {
    let (_server, mut owner, _ready, mut others) = server_with_tables(&["Mo"]).await;
    let mut mo = others.pop().unwrap();
    // A channel Mo may not see, with a table at it.
    owner
        .acted(json!({"k": "channel_create", "name": "staff", "kind": "text", "view": ["r:mod"]}))
        .await;
    let staff = owner
        .resynced(|r| channel_named(r, "staff").is_some())
        .await;
    let staff = channel_named(&staff, "staff").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    owner.table_join(T1, &staff).await;
    owner.table(T1).await;

    mo.table_join(T1, &staff).await;
    let hidden = mo.error().await;
    mo.table_join(T2, "000000000000000000000000").await;
    let absent = mo.error().await;
    // The same id in a channel Mo sees is another table: see
    // `a_table_id_in_use_where_one_cannot_see_makes_no_difference` (fix-05).
    assert_eq!(hidden, absent);
    assert_eq!(
        hidden,
        ("not_found".to_owned(), "Table not found.".to_owned())
    );
    mo.table_send(T1, b"x").await;
    assert_eq!(mo.error().await, hidden);
    owner.expect_no("table").await;
}

#[tokio::test]
async fn a_table_has_sixteen_seats_and_a_member_four_tables() {
    let names: Vec<String> = (0..16).map(|n| format!("P{n}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let (_server, mut owner, ready, mut others) = server_with_tables(&names).await;
    let text = channel_id(&ready, "text");
    owner.table_join(T1, &text).await;
    owner.table(T1).await;
    for client in others.iter_mut().take(15) {
        client.table_join(T1, &text).await;
        client.table(T1).await;
    }
    // The seventeenth.
    let late = others.last_mut().unwrap();
    late.table_join(T1, &text).await;
    let refused = late.recv_t("error").await;
    assert_eq!(
        (refused["code"].clone(), refused["ref"].clone()),
        (json!("full"), json!(T1))
    );

    // A fifth table.
    let ids: Vec<String> = (1..=5).map(|n| format!("table00000000010{n}")).collect();
    for id in &ids[..4] {
        late.table_join(id, &text).await;
        late.table(id).await;
    }
    late.table_join(&ids[4], &text).await;
    assert_eq!(late.error().await.0, "full");
    // Getting up from one makes room.
    late.table_leave(&ids[0]).await;
    late.seated(&ids[0], &[]).await;
    late.table_join(&ids[4], &text).await;
    assert_eq!(late.table(&ids[4]).await.len(), 1);
}

/// How many of the next `n` answers to table frames `client` sent went
/// through, and how many were refused for the budget.
async fn passed_and_limited(client: &mut Client, n: usize) -> (usize, usize) {
    let (mut passed, mut limited) = (0, 0);
    while passed + limited < n {
        let frame = client.recv().await;
        match frame["t"].as_str() {
            Some("table_data") if frame["from"] == client.id.as_str() => passed += 1,
            Some("error") => {
                assert_eq!(frame["code"], "rate_limited", "{frame}");
                limited += 1;
            }
            _ => {}
        }
    }
    (passed, limited)
}

#[tokio::test]
async fn a_member_s_table_budget_is_theirs_across_connections() {
    let (server, mut owner, ready, mut others) = server_with_tables(&["Mo", "Mia"]).await;
    let text = channel_id(&ready, "text");
    let mut mia = others.pop().unwrap();
    let mut mo = others.pop().unwrap();
    owner.table_join(T1, &text).await;
    owner.table(T1).await;
    for client in [&mut mo, &mut mia] {
        client.table_join(T1, &text).await;
        client.table(T1).await;
    }

    // Frames: twenty at once (the join was one of them), then ten a second.
    for n in 0..30u8 {
        mo.table_send(T1, &[n]).await;
    }
    let (passed, _) = passed_and_limited(&mut mo, 30).await;
    assert!((19..=21).contains(&passed), "{passed} passed");

    // Bytes: 32 kB at once, then 8 kB a second.
    for _ in 0..9 {
        mia.table_send(T1, &[1u8; 4096]).await;
    }
    assert_eq!(passed_and_limited(&mut mia, 9).await, (8, 1));
    // Another connection of hers starts with what the first one left.
    let (mut again, _) = Client::connect(&server, mia.key.clone(), Join::default()).await;
    again.table_join(T1, &text).await;
    assert_eq!(again.table(T1).await.len(), 3);
    again.table_send(T1, &[1u8; 4096]).await;
    assert_eq!(again.error().await.0, "rate_limited");
}

#[tokio::test]
async fn a_seat_follows_the_member_to_their_newest_connection() {
    let (server, mut owner, ready, mut others) = server_with_tables(&["Mo"]).await;
    let text = channel_id(&ready, "text");
    let mut mo = others.pop().unwrap();
    let (o, m) = (owner.id.clone(), mo.id.clone());
    owner.table_join(T1, &text).await;
    owner.seated(T1, &[&o]).await;
    mo.table_join(T1, &text).await;
    mo.seated(T1, &[&o, &m]).await;
    owner.seated(T1, &[&o, &m]).await;

    let (mut phone, _) = Client::connect(&server, mo.key.clone(), Join::default()).await;
    phone.table_join(T1, &text).await;
    // The new connection sits there; the old one is told it does not; the
    // others are told nothing, since who sits there did not change.
    phone.seated(T1, &[&o, &m]).await;
    mo.seated(T1, &[]).await;
    owner.expect_no("table").await;
    owner.table_send(T1, b"to the phone").await;
    assert_eq!(phone.table_data(T1).await.1, b"to the phone");
    mo.expect_no("table_data").await;
    // The old connection still speaks for the member: the seat and the
    // budget are theirs, not a connection's.
    mo.table_send(T1, b"from the laptop").await;
    assert_eq!(owner.table_data_from(T1, &m).await, b"from the laptop");
    // Closing the old connection takes nobody off; closing the one that
    // sits there does.
    drop(mo);
    owner.expect_no("table").await;
    drop(phone);
    owner.seated(T1, &[&o]).await;
}

#[tokio::test]
async fn who_may_no_longer_see_the_channel_is_taken_off_its_tables() {
    let (_server, mut owner, ready, mut others) = server_with_tables(&["Mo", "Mia", "Max"]).await;
    let text = channel_id(&ready, "text");
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let mut mo = others.pop().unwrap();
    let (o, m, ia) = (owner.id.clone(), mo.id.clone(), mia.id.clone());
    owner
        .acted(json!({"k": "channel_create", "name": "games", "kind": "text"}))
        .await;
    let games = owner
        .resynced(|r| channel_named(r, "games").is_some())
        .await;
    let games = channel_named(&games, "games").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    owner.table_join(T1, &games).await;
    owner.seated(T1, &[&o]).await;
    mo.table_join(T1, &games).await;
    mo.seated(T1, &[&o, &m]).await;
    mia.table_join(T1, &games).await;
    for client in [&mut owner, &mut mo, &mut mia] {
        client.seated(T1, &[&o, &m, &ia]).await;
    }
    max.table_join(T2, &text).await;
    max.table(T2).await;

    // The channel's list changes: Mo, a member, may no longer see it. He
    // is taken off and told so; the others are told who is left.
    owner
        .acted(json!({"k": "acl_set", "channel": games, "perm": "view", "subjects": [format!("u:{ia}")]}))
        .await;
    mo.seated(T1, &[]).await;
    owner.seated(T1, &[&o, &ia]).await;
    mia.seated(T1, &[&o, &ia]).await;
    mo.table_send(T1, b"x").await;
    assert_eq!(mo.error().await.0, "not_found");
    mo.table_join(T1, &games).await;
    assert_eq!(mo.error().await.0, "not_found");
    // A table elsewhere is untouched.
    max.expect_no("table").await;

    // Someone who is timed out is taken off and told (fix-05, R19-2),
    // and may sit down again once the timeout is lifted.
    let until = db_now() + 3_600_000;
    owner
        .acted(json!({"k": "timeout", "user": ia, "until": until}))
        .await;
    mia.seated(T1, &[]).await;
    owner.seated(T1, &[&o]).await;
    mia.table_send(T1, b"x").await;
    assert_eq!(mia.error().await.0, "timed_out");
    owner
        .acted(json!({"k": "timeout", "user": ia, "until": null}))
        .await;
    mia.table_join(T1, &games).await;
    owner.seated(T1, &[&o, &ia]).await;
    mia.table_send(T1, b"back").await;
    assert_eq!(owner.table_data_from(T1, &ia).await, b"back");

    // Removed from the server: off every table at once.
    owner.acted(json!({"k": "kick", "user": ia})).await;
    owner.seated(T1, &[&o]).await;

    // The channel is deleted: its tables are gone.
    owner
        .acted(json!({"k": "channel_delete", "id": games}))
        .await;
    owner.seated(T1, &[]).await;
    owner.table_send(T1, b"x").await;
    assert_eq!(owner.error().await.0, "not_found");
}

#[tokio::test]
async fn a_connection_that_does_not_read_misses_table_data_and_stays() {
    use schatter_server::app::{Out, Outbox};
    use schatter_server::proto::ServerMsg;

    // A server whose state the test reaches into, for a connection as the
    // server sees one: a queue nobody takes from.
    let dir = std::env::temp_dir().join(format!("schatter-test-{}", auth::random_hex::<8>()));
    let server = Server::bind(Config::parse_from([
        "schatter".to_owned(),
        "--listen=127.0.0.1:0".to_owned(),
        "--guest-mode=off".to_owned(),
        "--voice-port=0".to_owned(),
        "--voice-ip=127.0.0.1".to_owned(),
        format!("--data-dir={}", dir.display()),
    ]))
    .await
    .unwrap();
    let app = server.app.clone();
    let addr = server.addr;
    let claim = server.claim_token.clone().unwrap();
    serving(server, dir.as_ref());
    let server = TestServer { addr, claim, dir };
    let join = Join {
        name: "Olivia",
        claim: Some(&server.claim),
        ..Default::default()
    };
    let (mut owner, ready) = Client::connect(&server, new_key(), join).await;
    let text = channel_id(&ready, "text");
    let code = owner.invite().await;
    let join = Join {
        name: "Mo",
        invite: Some(&code),
        ..Default::default()
    };
    let (mo, _) = Client::connect(&server, new_key(), join).await;
    owner.acted(json!({"k": "tables", "on": true})).await;
    owner.table_join(T1, &text).await;
    owner.table(T1).await;

    // Another connection of Mo's, from a client that takes nothing.
    let (outbox, mut unread) = Outbox::new();
    let (session, _) = app.register(&mo.id, outbox.clone(), None).unwrap();
    app.table_join(T1, &text, &mo.id, session).unwrap();
    // What it is sent, read off its queue: table frames, and bytes.
    let take = |unread: &mut tokio::sync::mpsc::UnboundedReceiver<Out>| {
        let (mut data, mut bytes) = (0, 0);
        while let Ok(Out::Frame(f)) = unread.try_recv() {
            bytes += f.len();
            if f.contains("\"table_data\"") {
                data += 1;
            }
        }
        (data, bytes)
    };
    owner.table_send(T1, b"first").await;
    owner.table_data(T1).await;
    let (data, bytes) = take(&mut unread);
    assert_eq!(data, 1);
    outbox.written(bytes);

    // Past a megabyte waiting for it, nothing of a table is queued for it.
    app.send_to(
        session,
        &ServerMsg::Error {
            code: "filler",
            message: "x".repeat(1_100_000),
            r#ref: None,
            call: None,
        },
    );
    let before = outbox.backlog();
    assert!(before > 1024 * 1024);
    owner.table_send(T1, b"second").await;
    assert_eq!(owner.table_data(T1).await.1, b"second");
    assert_eq!(
        outbox.backlog(),
        before,
        "a table frame was queued past 1 MB"
    );
    // It is not cut off for that: once it has read, it gets frames again,
    // and the game finds a gap in its numbers.
    let (data, bytes) = take(&mut unread);
    assert_eq!(data, 0);
    outbox.written(bytes);
    owner.table_send(T1, b"third").await;
    assert_eq!(owner.table_data(T1).await.1, b"third");
    assert_eq!(take(&mut unread).0, 1);
    drop(mo);
}

impl Client {
    /// Sends what must be refused; returns the code and the words.
    async fn turned_away(&mut self, frame: Value) -> (String, String) {
        self.send(frame).await;
        let e = self.recv_t("error").await;
        let text = |k: &str| e[k].as_str().unwrap().to_owned();
        (text("code"), text("message"))
    }
}

/// Every voice channel is written in like a text channel (feature
/// `voice_text`): by those who may see it and may send there, and by
/// nobody else. To whom it is hidden it stays as if it were not there,
/// and what was written in it goes with the channel.
#[tokio::test]
async fn a_voice_channel_is_written_in_by_those_who_may_and_by_nobody_else() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia", "Max"]).await;
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let lounge = channel_id(&ready, "voice");
    let general = channel_id(&ready, "text");
    assert!(
        ready["server"]["features"]
            .as_array()
            .unwrap()
            .contains(&json!("voice_text"))
    );

    // Said, passed on to who sees the channel, kept, read, reacted to.
    const FIRST: &str = "voicetextvoice01";
    mia.say(&lounge, FIRST, "anyone here?").await;
    let mut seq = 0;
    for c in [&mut mia, &mut max, &mut owner] {
        let told = c.recv_t("message").await;
        assert_eq!(told["m"]["channel"], lounge.as_str(), "{told}");
        assert_eq!(told["m"]["content"], "anyone here?");
        seq = told["m"]["seq"].as_i64().unwrap();
    }
    max.send(json!({"t": "history", "channel": lounge})).await;
    let history = max.recv_t("history").await;
    assert_eq!(history["channel"], lounge.as_str());
    assert_eq!(history["messages"][0]["id"], FIRST);
    max.send(json!({"t": "read", "channel": lounge, "seq": seq}))
        .await;
    let read = max.recv_t("read").await;
    assert_eq!(read["channel"], lounge.as_str());
    assert_eq!(read["seq"], seq);
    max.send(json!({"t": "notify_set", "scope": lounge, "level": "all"}))
        .await;
    assert_eq!(max.recv_t("notify").await["scope"], lounge.as_str());
    let react = |c: &Client, channel: &str, id: &str| {
        let sig = c.sign(&auth::react_payload(
            &c.server_id,
            channel,
            id,
            1,
            true,
            "👍",
        ));
        json!({"t": "react", "channel": channel, "id": id, "emoji": "👍", "on": true,
               "ts": 1, "sig": sig})
    };
    max.send(react(&max, &lounge, FIRST)).await;
    assert_eq!(mia.recv_t("reaction").await["id"], FIRST);

    // A file goes into it and is listed for whoever keeps files in order
    // there, and for nobody else.
    let file = blob(1000);
    let hash = mia.upload(&server, &lounge, &file).await;
    let sent = mia
        .send_meta(&lounge, "voicetextvoice02", "", &file_meta(&hash, 1000))
        .await;
    assert_eq!(sent["t"], "message", "{sent}");
    assert_eq!(max.recv_t("message").await["m"]["id"], "voicetextvoice02");
    assert!(on_disk(&server, &hash));
    owner
        .send(json!({"t": "files_list", "channel": lounge}))
        .await;
    let list = owner.recv_t("files").await;
    assert_eq!(list["entries"].as_array().unwrap().len(), 1, "{list}");
    assert_eq!(
        mia.turned_away(json!({"t": "files_list", "channel": lounge}))
            .await
            .0,
        "forbidden"
    );

    // Writing in it does not make a text channel a room to join.
    let offer = include_str!("fixtures/chrome_offer.sdp");
    assert_eq!(
        mia.turned_away(json!({"t": "voice_join", "channel": general, "sdp": offer}))
            .await
            .0,
        "not_found"
    );

    // Who may write is the channel's list, asked at every message: having
    // written there before counts for nothing. Reading stays.
    owner
        .acted(json!({"k": "acl_set", "channel": lounge, "perm": "send", "subjects": ["r:mod"]}))
        .await;
    mia.say(&lounge, "voicetextvoice03", "still me").await;
    assert_eq!(mia.recv_t("error").await["code"], "not_found");
    max.expect_no("message").await;
    mia.send(json!({"t": "history", "channel": lounge})).await;
    assert_eq!(mia.recv_t("history").await["channel"], lounge.as_str());

    // A voice channel only Max sees. What is written there reaches him
    // and not Mia, and whatever Mia asks of it is answered in the words
    // for a channel that does not exist.
    owner
        .acted(
            json!({"k": "channel_create", "name": "backroom", "kind": "voice",
                      "view": [format!("u:{}", max.id)]}),
        )
        .await;
    let ready = max
        .resynced(|r| channel_named(r, "backroom").is_some())
        .await;
    let hidden = channel_named(&ready, "backroom").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    const SECRET: &str = "voicetextvoice04";
    owner.say(&hidden, SECRET, "between us").await;
    assert_eq!(max.recv_t("message").await["m"]["id"], SECRET);
    mia.expect_no("message").await;
    let nowhere = "0".repeat(24);
    for at in [&hidden, &nowhere] {
        mia.say(at, "voicetextvoice05", "let me in").await;
    }
    let said = [
        mia.recv_t("error").await["message"].clone(),
        mia.recv_t("error").await["message"].clone(),
    ];
    assert_eq!(said[0], said[1]);
    let ask = |n: usize, who: &Client, c: &str| match n {
        0 => json!({"t": "history", "channel": c}),
        1 => json!({"t": "messages_get", "channel": c, "ids": [SECRET]}),
        2 => json!({"t": "read", "channel": c, "seq": 1}),
        3 => json!({"t": "notify_set", "scope": c, "level": "all"}),
        4 => json!({"t": "files_list", "channel": c}),
        5 => json!({"t": "file_begin", "id": "fileidfileidfile9", "channel": c,
                    "size": 10, "sha256": "ab".repeat(32)}),
        _ => react(who, c, SECRET),
    };
    for n in 0..7 {
        let there = mia.turned_away(ask(n, &mia, &hidden)).await;
        let not_there = mia.turned_away(ask(n, &mia, &nowhere)).await;
        assert_eq!(there, not_there, "{}", ask(n, &mia, &hidden));
    }
    // Nor are its reactions hers to read, by the id of a message alone.
    assert_eq!(
        mia.turned_away(json!({"t": "reactions_get", "id": SECRET}))
            .await
            .0,
        "not_found"
    );
    max.expect_no("reaction").await;

    // Deleted, a voice channel takes along what was written in it: the
    // messages, and the file from the disk.
    owner
        .acted(json!({"k": "channel_delete", "id": lounge}))
        .await;
    assert_eq!(mia.recv_t("channel_deleted").await["id"], lounge.as_str());
    assert_eq!(
        mia.turned_away(json!({"t": "history", "channel": lounge}))
            .await
            .0,
        "not_found"
    );
    assert!(!on_disk(&server, &hash));
    let kept: i64 = database(&server)
        .query_row(
            "SELECT COUNT(*) FROM messages WHERE channel_id = ?1",
            [&lounge],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(kept, 0);
}

// Cases and the pictures behind a card (features `card`, `cases`,
// `cases_switch`, `case_craft`). What a client that does not behave gets of
// them.

/// A PNG as wide as a card's picture wants it.
fn band(width: u32, height: u32) -> Vec<u8> {
    png(width, height)
}

impl Client {
    /// Sets or removes the picture behind the own card.
    async fn set_card(&mut self, file: Option<&[u8]>) {
        self.send(json!({"t": "set_card", "data": file.map(b64)}))
            .await;
    }

    /// The next `member` frame about `id`.
    async fn member(&mut self, id: &str) -> Value {
        loop {
            let frame = self.recv_t("member").await["member"].clone();
            if frame["id"] == id {
                return frame;
            }
        }
    }

    /// Asks to open a case: what was in it, or the refusal.
    async fn open_case(&mut self, request: Value) -> Value {
        self.send(request).await;
        loop {
            let frame = self.recv().await;
            if frame["t"] == "case_opened" || frame["t"] == "error" {
                return frame;
            }
        }
    }

    /// The owner switches cases on, which a new server has off.
    async fn cases_on(&mut self) {
        self.acted(json!({"k": "cases", "on": true})).await;
    }

    /// The owner gives `user` `n` cases.
    async fn give(&mut self, user: &str, n: u32) {
        self.acted(json!({"k": "case_gift", "user": user, "n": n}))
            .await;
    }

    /// Waits until this client has been told that `user` left voice.
    async fn sees_leave(&mut self, user: &str) {
        loop {
            let state = self.recv_t("voice_state").await["state"].clone();
            if state["user"] == user && state["channel"].is_null() {
                return;
            }
        }
    }

    /// Joins the voice channel and waits for the server's answer.
    async fn in_voice(&mut self, channel: &str) {
        let offer = include_str!("fixtures/chrome_offer.sdp");
        self.send(json!({"t": "voice_join", "channel": channel, "sdp": offer}))
            .await;
        self.recv_t("voice_answer").await;
    }
}

/// The most cases and items a member holds, as the server has them.
const MAX_CASES: u32 = schatter_server::cases::MAX_CASES;
const MAX_ITEMS: usize = schatter_server::cases::MAX_ITEMS;

/// Gives `user` `n` items without opening anything, with ids from `from`
/// counted up: what filling a shelf through the protocol takes hours for.
fn stock(server: &TestServer, user: &str, from: usize, n: usize) {
    let mut db = database(server);
    let tx = db.transaction().unwrap();
    for at in from..from + n {
        tx.execute(
            "INSERT INTO items (id, user, tier, seed, heat, at) VALUES (?1, ?2, ?3, ?4, 5, ?4)",
            rusqlite::params![format!("{at:016x}"), user, (at % 5) as i64, at as i64],
        )
        .unwrap();
    }
    tx.commit().unwrap();
}

/// Whether a `cases` frame says what changed and nothing else: never the
/// items the member holds, and no more than a few hundred bytes.
fn is_change(frame: &Value) -> bool {
    frame["t"] == "cases" && frame["cases"]["items"].is_null() && frame.to_string().len() < 400
}

/// Whether `item` is what an item can be.
fn is_item(item: &Value) -> bool {
    let id = item["id"].as_str().unwrap_or_default();
    id.len() == 16
        && id.chars().all(|c| c.is_ascii_hexdigit())
        && item["tier"].as_u64().is_some_and(|t| t <= 4)
        && item["seed"]
            .as_u64()
            .is_some_and(|s| s <= u64::from(u32::MAX))
        && item["heat"].as_u64().is_some_and(|h| h <= 1000)
}

/// The picture behind a card is taken like an avatar, by its own limits,
/// told to everyone when it changes and only then, and goes with whoever
/// leaves.
#[tokio::test]
async fn the_picture_behind_a_card_is_checked_and_told_only_when_it_changes() {
    let (server, mut owner, ready, mut others) =
        server_with(&["Mia", "Mo", "Ada", "Tom", "Uma"]).await;
    let mut uma = others.pop().unwrap();
    let mut tom = others.pop().unwrap();
    let mut ada = others.pop().unwrap();
    let mut mo = others.pop().unwrap();
    let mut mia = others.pop().unwrap();

    // The server says what it takes, and that it has cards and could have
    // cases. Opening one is a game of chance: a new server has them off.
    let limits = &ready["server"]["limits"];
    assert_eq!(limits["card"], 256 * 1024);
    assert_eq!(limits["card_width"], 1536);
    assert_eq!(limits["card_height"], 512);
    for feature in ["card", "cases_switch"] {
        assert!(lists(&ready["server"], feature), "{feature}");
    }
    assert!(!lists(&ready["server"], "cases"));
    assert!(ready["me"]["card"].is_null());

    // Mia sets one: everyone learns its name and can fetch it. Her avatar
    // is another picture and is not touched.
    let file = band(900, 300);
    mia.set_card(Some(&file)).await;
    let told = loop {
        let m = owner.member(&mia.id).await;
        if !m["card"].is_null() {
            break m;
        }
    };
    let hash = told["card"].as_str().unwrap().to_owned();
    assert_eq!(hash, sha256(&file));
    assert!(told["avatar"].is_null());
    let (head, body) = http_get(&server, &format!("/api/avatar/{hash}")).await;
    assert!(head.starts_with("http/1.1 200"), "{head}");
    assert!(head.contains("content-type: image/png"), "{head}");
    assert_eq!(body, file);

    // The same picture again changes nothing, and nobody is told.
    mia.set_card(Some(&file)).await;
    owner.expect_no("member").await;

    // What is not a wide band of acceptable size is refused: a square,
    // one too large, one too narrow a strip, what is no picture, what is
    // not base64. (Changing the profile is rate limited, so three people
    // share the attempts.)
    let svg: &[u8] = b"<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>";
    for bad in [&band(300, 300), &band(3000, 1000), svg] {
        mo.set_card(Some(bad)).await;
        assert_eq!(mo.recv_t("error").await["code"], "bad_request");
    }
    for bad in [band(1500, 100), band(1537, 512), vec![0u8; 256 * 1024 + 1]] {
        tom.set_card(Some(&bad)).await;
        assert_eq!(tom.recv_t("error").await["code"], "bad_request");
    }
    ada.send(json!({"t": "set_card", "data": "not base64 at all!"}))
        .await;
    assert_eq!(ada.recv_t("error").await["code"], "bad_request");
    owner.expect_no("member").await;

    // The largest there is, is taken.
    let largest = band(1536, 512);
    ada.set_card(Some(&largest)).await;
    let ada_hash = sha256(&largest);
    assert_eq!(owner.member(&ada.id).await["card"], ada_hash.as_str());

    // Whoever comes later reads it in `ready`.
    let (_, ready) = again(&server, &mo.key, "Mo").await;
    let listed = ready["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == mia.id.as_str())
        .unwrap();
    assert_eq!(listed["card"], hash.as_str());

    // Someone timed out changes nothing about how they appear.
    owner
        .acted(json!({"k": "timeout", "user": uma.id, "until": db_now() + 600_000}))
        .await;
    owner.member(&uma.id).await;
    uma.set_card(Some(&file)).await;
    assert_eq!(uma.recv_t("error").await["code"], "timed_out");
    owner.expect_no("member").await;
    owner
        .acted(json!({"k": "timeout", "user": uma.id, "until": null}))
        .await;
    owner.member(&uma.id).await;

    // Taking it away removes the file; taking away what is not there
    // tells nobody.
    mia.set_card(None).await;
    assert!(owner.member(&mia.id).await["card"].is_null());
    let (head, _) = http_get(&server, &format!("/api/avatar/{hash}")).await;
    assert!(head.starts_with("http/1.1 404"), "{head}");
    uma.set_card(None).await;
    owner.expect_no("member").await;

    // Whoever leaves takes their picture along.
    ada.act(json!({"k": "leave"})).await;
    let gone = owner.member(&ada.id).await;
    assert_eq!(gone["gone"], true);
    assert!(gone["card"].is_null(), "{gone}");
    let (head, _) = http_get(&server, &format!("/api/avatar/{ada_hash}")).await;
    assert!(head.starts_with("http/1.1 404"), "{head}");
}

/// Only the owner gives cases, a bounded number, to a member, and only as
/// many as fit; the receiver is told and nobody else.
#[tokio::test]
async fn cases_are_given_by_the_owner_alone_and_told_to_the_receiver_alone() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia", "Mo", "Ada"]).await;
    owner.cases_on().await;
    let mut ada = others.pop().unwrap();
    let mut mo = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    assert_eq!(ready["cases"]["n"], 0);
    assert_eq!(ready["cases"]["items"], json!([]));
    assert_eq!(ready["server"]["limits"]["cases"], MAX_CASES);
    assert_eq!(ready["server"]["limits"]["items"], MAX_ITEMS);
    assert_eq!(ready["server"]["limits"]["case_gift"], 10);

    // Not a member, not a moderator, not an admin: authority is the
    // owner's, as the database has it at that moment.
    owner
        .acted(json!({"k": "role", "user": mo.id, "role": "mod"}))
        .await;
    owner
        .acted(json!({"k": "role", "user": ada.id, "role": "admin"}))
        .await;
    for client in [&mut mia, &mut mo, &mut ada] {
        let me = client.id.clone();
        assert_eq!(
            client
                .refused(json!({"k": "case_gift", "user": me, "n": 1}))
                .await,
            "forbidden"
        );
    }
    // An unsigned frame of that name is no request at all.
    mia.send(json!({"t": "case_gift", "user": mia.id, "n": 5}))
        .await;
    assert_eq!(mia.recv_t("error").await["code"], "bad_request");

    // None, too many, a number that is none, someone who is not there.
    for n in [
        json!(0),
        json!(11),
        json!(4_294_967_295u32),
        json!(-1),
        json!("3"),
        json!(1.5),
    ] {
        let code = owner
            .refused(json!({"k": "case_gift", "user": mia.id, "n": n}))
            .await;
        assert!(
            code == "bad_request" || code == "unsupported",
            "{n}: {code}"
        );
    }
    let nobody = hex::encode(new_key().verifying_key().to_bytes());
    for user in [nobody.as_str(), "", "x"] {
        assert_eq!(
            owner
                .refused(json!({"k": "case_gift", "user": user, "n": 1}))
                .await,
            "not_found"
        );
    }
    mia.expect_no("cases").await;

    // Given: she is told how many she has and how many are new, on every
    // device of hers; nobody else is told anything.
    let (mut phone, _) = again(&server, &mia.key, "Mia").await;
    owner.give(&mia.id, 3).await;
    for device in [&mut mia, &mut phone] {
        let told = device.recv_t("cases").await;
        assert_eq!(told["cases"]["n"], 3, "{told}");
        assert_eq!(told["gained"], 3);
        assert_eq!(told["by"], "gift");
        assert!(is_change(&told), "{told}");
        assert!(told["add"].is_null() && told["drop"].is_null(), "{told}");
    }
    for other in [&mut owner, &mut mo, &mut ada] {
        other.expect_no("cases").await;
    }

    // No more than fit: what would pass the most is not given at all.
    // (She is seven short of the most; gifts alone would take twenty.)
    owner.give(&mia.id, 10).await;
    assert_eq!(mia.recv_t("cases").await["cases"]["n"], 13);
    database(&server)
        .execute(
            "UPDATE users SET cases = ?2 WHERE id = ?1",
            rusqlite::params![mia.id, MAX_CASES - 7],
        )
        .unwrap();
    assert_eq!(
        owner
            .refused(json!({"k": "case_gift", "user": mia.id, "n": 8}))
            .await,
        "full"
    );
    mia.expect_no("cases").await;
    owner.give(&mia.id, 7).await;
    assert_eq!(mia.recv_t("cases").await["cases"]["n"], MAX_CASES);
    assert_eq!(
        owner
            .refused(json!({"k": "case_gift", "user": mia.id, "n": 1}))
            .await,
        "full"
    );

    // The same action sent again is confirmed again and gives nothing more.
    let id = auth::random_hex::<10>();
    let act = json!({"k": "case_gift", "user": mo.id, "n": 2}).to_string();
    let sig = owner.sign(&auth::act_payload(&owner.server_id, &id, 5, &act));
    for _ in 0..3 {
        owner
            .send(json!({"t": "act", "id": id, "ts": 5, "act": act, "sig": sig}))
            .await;
        assert_eq!(owner.recv_t("acted").await["id"], id.as_str());
    }
    assert_eq!(mo.recv_t("cases").await["cases"]["n"], 2);
    mo.expect_no("cases").await;

    // Whoever connects reads their own, and only their own.
    let (_, ready) = again(&server, &mia.key, "Mia").await;
    assert_eq!(ready["cases"]["n"], MAX_CASES);
    let (_, ready) = again(&server, &ada.key, "Ada").await;
    assert_eq!(ready["cases"]["n"], 0);
    assert!(!ready["members"].to_string().contains("\"n\":"), "{ready}");
}

/// A case is opened by the server's dice: the request carries nothing the
/// server reads, one without a case changes nothing, and a full shelf
/// keeps the case.
#[tokio::test]
async fn a_case_gives_what_the_server_rolls_and_only_while_there_is_one() {
    let (server, mut owner, _, mut others) = server_with(&["Mia", "Mo"]).await;
    owner.cases_on().await;
    let mut mo = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let open = json!({"t": "case_open"});

    // No case: refused, and she has what she had.
    let refused = mia.open_case(open.clone()).await;
    assert_eq!(refused["code"], "no_case", "{refused}");
    // The refusal names what was refused.
    assert_eq!(refused["ref"], "case_open", "{refused}");
    let (mut phone, ready) = again(&server, &mia.key, "Mia").await;
    assert_eq!(
        ready["cases"],
        json!({"n": 0, "today": 0, "ms": 0, "items": []})
    );

    // Twelve cases, each opened with a request that says what should be in
    // it. None of that is read: the ids are the server's, and not every
    // item is of the tier that comes once in a hundred.
    owner.give(&mia.id, 10).await;
    owner.give(&mia.id, 2).await;
    for _ in 0..2 {
        mia.recv_t("cases").await;
        phone.recv_t("cases").await;
    }
    let wish = json!({
        "t": "case_open", "id": "feedfacefeedface", "tier": 4, "seed": 7,
        "heat": 1000, "n": 5, "item": {"tier": 4, "seed": 7, "heat": 1000},
    });
    let mut items = Vec::new();
    for left in (0..12).rev() {
        let opened = mia.open_case(wish.clone()).await;
        assert_eq!(opened["t"], "case_opened", "{opened}");
        let item = opened["item"].clone();
        assert!(is_item(&item), "{item}");
        // The answer went to the one that asked. All her devices are told
        // the same change: one case fewer, this item more, and not again
        // what she held already.
        for device in [&mut mia, &mut phone] {
            let state = device.recv_t("cases").await;
            assert_eq!(state["cases"]["n"], left);
            assert_eq!(state["add"], item, "{state}");
            assert!(is_change(&state), "{state}");
            assert!(state["gained"].is_null() && state["drop"].is_null());
        }
        items.push(item);
    }
    // Whoever connects now reads them all, oldest first.
    let (_, ready) = again(&server, &mia.key, "Mia").await;
    assert_eq!(ready["cases"]["items"], json!(items));
    phone.expect_no("case_opened").await;
    for other in [&mut owner, &mut mo] {
        other.expect_no("case_opened").await;
        other.expect_no("cases").await;
        other.expect_no("member").await;
    }
    let ids: std::collections::HashSet<&str> =
        items.iter().map(|i| i["id"].as_str().unwrap()).collect();
    assert_eq!(ids.len(), 12);
    assert!(!ids.contains("feedfacefeedface"));
    assert!(items.iter().any(|i| i["tier"] != 4), "{items:?}");
    assert!(
        items.iter().any(|i| i["seed"] != 7) && items.iter().any(|i| i["heat"] != 1000),
        "{items:?}"
    );

    // Used up: the next request changes nothing.
    assert_eq!(mia.open_case(open.clone()).await["code"], "no_case");
    phone.expect_no("cases").await;

    // Someone timed out opens nothing, and keeps the case.
    owner.give(&mo.id, 1).await;
    mo.recv_t("cases").await;
    owner
        .acted(json!({"k": "timeout", "user": mo.id, "until": db_now() + 600_000}))
        .await;
    assert_eq!(mo.open_case(open.clone()).await["code"], "timed_out");
    owner
        .acted(json!({"k": "timeout", "user": mo.id, "until": null}))
        .await;

    // As many items as one holds: the case stays closed and stays hers,
    // until one item is thrown away.
    stock(&server, &mo.id, 0, MAX_ITEMS - 1);
    let first = mo.open_case(open.clone()).await;
    assert_eq!(first["t"], "case_opened", "{first}");
    let state = mo.recv_t("cases").await;
    assert_eq!(
        (&state["cases"]["n"], &state["add"]),
        (&json!(0), &first["item"])
    );
    owner.give(&mo.id, 1).await;
    mo.recv_t("cases").await;
    let full = mo.open_case(open.clone()).await;
    assert_eq!(full["code"], "full", "{full}");
    mo.expect_no("cases").await;
    let (mut mo, ready) = again(&server, &mo.key, "Mo").await;
    assert_eq!(ready["cases"]["n"], 1);
    assert_eq!(ready["cases"]["items"].as_array().unwrap().len(), MAX_ITEMS);
    let oldest = format!("{:016x}", 0);
    mo.send(json!({"t": "case_drop", "id": oldest})).await;
    let state = mo.recv_t("cases").await;
    assert_eq!(state["drop"], oldest.as_str(), "{state}");
    assert!(is_change(&state) && state["add"].is_null(), "{state}");
    assert_eq!(mo.open_case(open).await["t"], "case_opened");
    let (_, ready) = again(&server, &mo.key, "Mo").await;
    assert_eq!(ready["cases"]["n"], 0);
    assert_eq!(ready["cases"]["items"].as_array().unwrap().len(), MAX_ITEMS);
}

/// Someone who holds all the cases and items one can connects like anyone
/// else and is sent every item, in a `ready` far below what either end
/// takes as one frame; and what they then do is told as the change it is,
/// to each of their devices, which end up holding the same.
#[tokio::test]
async fn whoever_holds_all_one_can_connects_and_is_told_changes_only() {
    let (server, mut owner, _, mut others) = server_with(&["Mia", "Mo"]).await;
    owner.cases_on().await;
    let mut mo = others.pop().unwrap();
    let mia = others.pop().unwrap();
    stock(&server, &mia.id, 0, MAX_ITEMS);
    database(&server)
        .execute(
            "UPDATE users SET cases = ?2, worn = ?3 WHERE id = ?1",
            rusqlite::params![mia.id, MAX_CASES, format!("{:016x}", MAX_ITEMS - 1)],
        )
        .unwrap();

    let (mut mia, ready) = again(&server, &mia.key, "Mia").await;
    let (mut phone, on_phone) = again(&server, &mia.key, "Mia").await;
    assert_eq!(ready["cases"], on_phone["cases"]);
    let items = ready["cases"]["items"].as_array().unwrap().clone();
    assert_eq!(items.len(), MAX_ITEMS);
    assert!(items.iter().all(is_item));
    let ids: Vec<&str> = items.iter().map(|i| i["id"].as_str().unwrap()).collect();
    let expected: Vec<String> = (0..MAX_ITEMS).map(|n| format!("{n:016x}")).collect();
    assert_eq!(ids, expected, "every item, oldest first");
    assert_eq!(ready["cases"]["n"], MAX_CASES);
    assert_eq!(ready["cases"]["worn"], expected[MAX_ITEMS - 1].as_str());
    // The whole shelf is a small part of the largest frame a server takes
    // from a client (the tighter of the limits; the core takes 16 MB from
    // a server, and a server queues 8 MB for a connection).
    let shelf = ready["cases"].to_string().len();
    assert!(shelf <= MAX_ITEMS * 70, "{shelf}");
    assert!(shelf * 4 < schatter_server::proto::MAX_FRAME_LEN, "{shelf}");
    assert!(
        shelf * 64 < schatter_server::app::MAX_BACKLOG_BYTES,
        "{shelf}"
    );
    // Nobody else is sent any of it.
    let (_, theirs) = again(&server, &mo.key, "Mo").await;
    assert_eq!(theirs["cases"]["items"], json!([]));
    assert!(!theirs.to_string().contains(expected[0].as_str()));

    // Each device keeps the list as a client does: from `ready`, and from
    // then on from the changes alone.
    let mut held = [items.clone(), items];
    let mut told = async |mia: &mut Client, phone: &mut Client| {
        let mut last = Value::Null;
        for (device, held) in [&mut *mia, &mut *phone].into_iter().zip(&mut held) {
            let frame = device.recv_t("cases").await;
            assert!(is_change(&frame), "{frame}");
            if let Some(id) = frame["drop"].as_str() {
                let before = held.len();
                held.retain(|i| i["id"] != id);
                assert_eq!(held.len(), before - 1, "{frame}");
            }
            if !frame["add"].is_null() {
                assert!(held.iter().all(|i| i["id"] != frame["add"]["id"]));
                held.push(frame["add"].clone());
            }
            assert!(held.len() <= MAX_ITEMS);
            let worn = &frame["cases"]["worn"];
            assert!(worn.is_null() || held.iter().any(|i| &i["id"] == worn));
            last = frame;
        }
        last
    };

    // Full: nothing opens. Wearing another, throwing the worn one away,
    // opening into the room that made, from either device.
    let open = json!({"t": "case_open"});
    assert_eq!(mia.open_case(open.clone()).await["code"], "full");
    phone
        .send(json!({"t": "case_wear", "id": expected[7]}))
        .await;
    let frame = told(&mut mia, &mut phone).await;
    assert_eq!(frame["cases"]["worn"], expected[7].as_str());
    assert!(frame["add"].is_null() && frame["drop"].is_null());
    mia.send(json!({"t": "case_drop", "id": expected[7]})).await;
    let frame = told(&mut mia, &mut phone).await;
    assert_eq!(frame["drop"], expected[7].as_str());
    assert!(frame["cases"]["worn"].is_null(), "{frame}");
    let opened = phone.open_case(open.clone()).await;
    assert_eq!(opened["t"], "case_opened", "{opened}");
    assert!(opened.to_string().len() < 200);
    let frame = told(&mut mia, &mut phone).await;
    assert_eq!(frame["add"], opened["item"]);
    assert_eq!(frame["cases"]["n"], MAX_CASES - 1);
    // Only the device that asked is shown what was in the case.
    mia.expect_no("case_opened").await;
    assert_eq!(mia.open_case(open).await["code"], "full");

    // Both devices hold what a new connection is told; the others heard
    // of the item that left her card, and of nothing else.
    let (_, ready) = again(&server, &mia.key, "Mia").await;
    for held in &held {
        assert_eq!(&json!(held), &ready["cases"]["items"]);
    }
    assert_eq!(held[0].len(), MAX_ITEMS);
    for other in [&mut owner, &mut mo] {
        other.expect_no("cases").await;
        other.expect_no("case_opened").await;
    }
}

/// What a member wears is an item of their own, told to everyone when it
/// changes and only then; an item thrown away is worn no longer.
#[tokio::test]
async fn an_item_is_worn_by_its_owner_alone_and_told_when_it_changes() {
    let (server, mut owner, _, mut others) = server_with(&["Mia", "Mo"]).await;
    owner.cases_on().await;
    let mut mo = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    owner.give(&mia.id, 2).await;
    owner.give(&mo.id, 1).await;
    let open = json!({"t": "case_open"});
    let first = mia.open_case(open.clone()).await["item"].clone();
    let second = mia.open_case(open.clone()).await["item"].clone();
    let theirs = mo.open_case(open).await["item"].clone();
    let skin =
        |item: &Value| json!({"tier": item["tier"], "seed": item["seed"], "heat": item["heat"]});
    let wear = |id: Value| json!({"t": "case_wear", "id": id});
    // Nobody has been told anything about anyone's items so far.
    owner.expect_no("member").await;

    // She puts one on: everyone is told what it is, and not which of her
    // items it is; she is told that too.
    mia.send(wear(first["id"].clone())).await;
    let told = owner.member(&mia.id).await;
    assert_eq!(told["skin"], skin(&first), "{told}");
    assert!(!told.to_string().contains(first["id"].as_str().unwrap()));
    let state = loop {
        let state = mia.recv_t("cases").await["cases"].clone();
        if !state["worn"].is_null() {
            break state;
        }
    };
    assert_eq!(state["worn"], first["id"]);

    // The same again: nothing changes, nobody is told.
    mia.send(wear(first["id"].clone())).await;
    owner.expect_no("member").await;

    // Someone else's item, one that is not there, and what is no id at
    // all: refused alike, and nothing changes.
    let huge = "f".repeat(100_000);
    for id in [
        theirs["id"].clone(),
        json!("0123456789abcdef"),
        json!(""),
        json!("' OR 1=1 --"),
        json!(huge),
    ] {
        mia.send(wear(id)).await;
        let refused = mia.recv_t("error").await;
        assert_eq!(refused["code"], "not_found", "{refused}");
        assert_eq!(refused["message"], "Item not found.");
    }
    mia.send(json!({"t": "case_wear", "id": 5})).await;
    assert_eq!(mia.recv_t("error").await["code"], "bad_request");
    owner.expect_no("member").await;

    // Whoever connects reads what she wears with the rest about her.
    let (_, ready) = again(&server, &mo.key, "Mo").await;
    let listed = ready["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == mia.id.as_str())
        .unwrap();
    assert_eq!(listed["skin"], skin(&first));

    // Another one, then none, then none again (which tells nobody).
    mia.send(wear(second["id"].clone())).await;
    assert_eq!(owner.member(&mia.id).await["skin"], skin(&second));
    mia.send(json!({"t": "case_wear"})).await;
    assert!(owner.member(&mia.id).await["skin"].is_null());
    mia.send(wear(Value::Null)).await;
    owner.expect_no("member").await;

    // Throwing away: not someone else's; an item nobody saw goes quietly;
    // the one she wears goes from her card for everyone.
    mia.send(json!({"t": "case_drop", "id": theirs["id"]}))
        .await;
    assert_eq!(mia.recv_t("error").await["code"], "not_found");
    mia.send(json!({"t": "case_drop", "id": "nonsense"})).await;
    assert_eq!(mia.recv_t("error").await["code"], "not_found");
    mia.send(wear(second["id"].clone())).await;
    owner.member(&mia.id).await;
    let (mut phone, _) = again(&server, &mia.key, "Mia").await;
    mia.send(json!({"t": "case_drop", "id": first["id"]})).await;
    owner.expect_no("member").await;
    // Her devices are told which one went, and that she still wears the
    // other.
    for device in [&mut mia, &mut phone] {
        let told = loop {
            let told = device.recv_t("cases").await;
            if !told["drop"].is_null() {
                break told;
            }
        };
        assert_eq!(told["drop"], first["id"], "{told}");
        assert_eq!(told["cases"]["worn"], second["id"], "{told}");
        assert!(is_change(&told), "{told}");
    }
    mia.send(json!({"t": "case_drop", "id": second["id"]}))
        .await;
    assert!(owner.member(&mia.id).await["skin"].is_null());
    for device in [&mut mia, &mut phone] {
        let told = device.recv_t("cases").await;
        assert_eq!(told["drop"], second["id"], "{told}");
        assert!(told["cases"]["worn"].is_null(), "{told}");
    }
    owner.expect_no("cases").await;
    mia.send(json!({"t": "case_drop", "id": second["id"]}))
        .await;
    assert_eq!(mia.recv_t("error").await["code"], "not_found");
    let (_, ready) = again(&server, &mia.key, "Mia").await;
    assert_eq!(ready["cases"]["items"], json!([]));
    assert!(ready["cases"]["worn"].is_null());
    assert!(ready["me"]["skin"].is_null());

    // What lies in the database and is no item is shown to nobody: not on
    // the card, not on the shelf.
    {
        let db = database(&server);
        db.execute(
            "INSERT INTO items (id, user, tier, seed, heat, at)
             VALUES ('bad0bad0bad0bad0', ?1, 5, -4, 99999, 1)",
            [&mo.id],
        )
        .unwrap();
        db.execute(
            "UPDATE users SET worn = 'bad0bad0bad0bad0' WHERE id = ?1",
            [&mo.id],
        )
        .unwrap();
    }
    let (_, ready) = again(&server, &mo.key, "Mo").await;
    assert!(ready["me"]["skin"].is_null(), "{}", ready["me"]);
    assert!(ready["cases"]["worn"].is_null());
    assert_eq!(ready["cases"]["items"], json!([theirs]));
    // Such a row is not there to wear either, and what a `cases` frame
    // says is worn is never it.
    let (mut mo, _) = again(&server, &mo.key, "Mo").await;
    mo.send(wear(json!("bad0bad0bad0bad0"))).await;
    assert_eq!(mo.recv_t("error").await["code"], "not_found");
    owner.give(&mo.id, 1).await;
    assert!(mo.recv_t("cases").await["cases"]["worn"].is_null());
    // Thrown away, it goes; nobody was shown it, so nobody is told.
    mo.send(json!({"t": "case_drop", "id": "bad0bad0bad0bad0"}))
        .await;
    mo.expect_no("cases").await;
    owner.expect_no("member").await;
    let left: i64 = database(&server)
        .query_row(
            "SELECT COUNT(*) FROM items WHERE id = 'bad0bad0bad0bad0'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(left, 0);
    mo.send(json!({"t": "case_drop", "id": "bad0bad0bad0bad0"}))
        .await;
    assert_eq!(mo.recv_t("error").await["code"], "not_found");
}

impl Client {
    /// Asks to fuse `ids`: what came of it, or the refusal, which names the
    /// request.
    async fn fuse(&mut self, ids: &[String]) -> Value {
        self.send(json!({"t": "case_craft", "ids": ids})).await;
        self.fused().await
    }

    /// The next answer to a request to fuse items.
    async fn fused(&mut self) -> Value {
        loop {
            let frame = self.recv().await;
            if frame["t"] == "case_crafted" {
                return frame;
            }
            if frame["t"] == "error" {
                assert_eq!(frame["ref"], "case_craft", "{frame}");
                return frame;
            }
        }
    }
}

/// How many items it takes to make one of the next tier.
const CRAFT: usize = schatter_server::cases::CRAFT;

/// Puts `n` items of `tier` on the shelf of `user`; their ids, which say
/// whose and which they are (`mark`).
fn stock_of(server: &TestServer, user: &str, mark: u32, tier: u32, n: usize) -> Vec<String> {
    let mut db = database(server);
    let tx = db.transaction().unwrap();
    let ids: Vec<String> = (0..n).map(|at| format!("{mark:08x}{at:08x}")).collect();
    for id in &ids {
        tx.execute(
            "INSERT INTO items (id, user, tier, seed, heat, at) VALUES (?1, ?2, ?3, 7, 5, 1)",
            rusqlite::params![id, user, tier],
        )
        .unwrap();
    }
    tx.commit().unwrap();
    ids
}

/// What a client holds that applies `cases` frames one after another as
/// every client from before `case_craft` does: at most one item gone and
/// one new in a frame, each held against what it has.
fn apply(held: &mut Vec<Value>, frame: &Value) {
    assert!(is_change(frame), "{frame}");
    if let Some(drop) = frame["drop"].as_str() {
        let at = held.iter().position(|i| i["id"] == drop);
        held.remove(at.unwrap_or_else(|| panic!("not held: {frame}")));
    }
    if !frame["add"].is_null() {
        assert!(!held.iter().any(|i| i["id"] == frame["add"]["id"]));
        held.push(frame["add"].clone());
    }
    let worn = &frame["cases"]["worn"];
    assert!(worn.is_null() || held.iter().any(|i| i["id"] == *worn));
}

/// Ten items of a tier make one of the next, thrown by the server: ten
/// that are the member's own, each named once, none of them worn, of one
/// tier that has a tier above it, while cases are on. Whatever else is
/// asked for is refused with the request named, and takes nothing. The
/// one that asked is answered; the member's devices are told in changes
/// that a client from before this can follow; nobody else is told.
#[tokio::test]
async fn ten_items_of_a_tier_make_one_of_the_next_or_nothing_happens() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia", "Mo", "Ada"]).await;
    owner.cases_on().await;
    let dir = server.dir.clone();
    let mut ada = others.pop().unwrap();
    let mut mo = others.pop().unwrap();
    let mia = others.pop().unwrap();
    assert!(lists(&ready["server"], "case_craft"));
    assert_eq!(ready["server"]["limits"]["case_craft"], CRAFT);
    assert_eq!(CRAFT, 10);

    let grey = stock_of(&server, &mia.id, 1, 0, 25);
    let green = stock_of(&server, &mia.id, 2, 1, 3);
    let gold = stock_of(&server, &mia.id, 3, 4, 10);
    let theirs = stock_of(&server, &mo.id, 4, 0, 10);
    let (mut mia, on_shelf) = again(&server, &mia.key, "Mia").await;
    let (mut phone, _) = again(&server, &mia.key, "Mia").await;
    let mut held = on_shelf["cases"]["items"].as_array().unwrap().clone();
    assert_eq!(held.len(), 38);

    // How many, and each once. (Requests about cases are on a budget, so
    // two people share the attempts.)
    let ten = &grey[..CRAFT];
    let mut twice = ten[..9].to_vec();
    twice.push(grey[0].clone());
    for (ids, why) in [
        (Vec::new(), "none"),
        (ten[..9].to_vec(), "one too few"),
        (grey[..11].to_vec(), "one too many"),
        (vec!["f".repeat(16); 5000], "far too many"),
        (twice, "one of them twice"),
        (vec![grey[0].clone(); 10], "ten times the same"),
    ] {
        assert_eq!(ada.fuse(&ids).await["code"], "bad_request", "{why}");
    }
    // Someone else's, one that is not there and what is no id at all:
    // refused alike, also where the nine others would not do either.
    let with = |nine: &[String], last: &str| -> Vec<String> {
        nine.iter().cloned().chain([last.to_owned()]).collect()
    };
    let huge = "f".repeat(50_000);
    for last in [&*theirs[0], "0123456789abcdef", "", "' OR 1=1 --", &huge] {
        let refused = mia.fuse(&with(&grey[..9], last)).await;
        assert_eq!(refused["code"], "not_found");
        assert_eq!(refused["message"], "Item not found.");
    }
    let mixed_and_theirs = [&grey[..8], &green[..1], &theirs[..1]].concat();
    assert_eq!(mia.fuse(&mixed_and_theirs).await["code"], "not_found");
    assert_eq!(mia.fuse(&theirs).await["code"], "not_found");

    // Not of one tier; and of the rarest, above which there is none.
    let refused = mia.fuse(&with(&grey[..9], &green[0])).await;
    assert_eq!(refused["code"], "bad_request", "{refused}");
    assert_eq!(mo.fuse(&gold).await["code"], "not_found");
    let refused = mia.fuse(&gold).await;
    assert_eq!(refused["code"], "bad_request", "{refused}");

    // What is no list of ids is no request, whatever else is in it.
    for ids in [
        json!(null),
        json!("all"),
        json!({"0": grey[0]}),
        json!([1, 2, 3]),
    ] {
        ada.send(json!({"t": "case_craft", "ids": ids})).await;
        assert_eq!(ada.recv_t("error").await["code"], "bad_request");
    }

    // One she wears is refused, not taken off her card.
    phone.send(json!({"t": "case_wear", "id": grey[4]})).await;
    while owner.member(&mia.id).await["skin"].is_null() {}
    apply(&mut held, &phone.recv_t("cases").await);
    mia.recv_t("cases").await;
    assert_eq!(phone.fuse(ten).await["code"], "worn");
    owner.expect_no("member").await;

    // Nothing of all that took anything, and nobody was told anything.
    mia.expect_no("cases").await;
    let (_, now) = again(&server, &mia.key, "Mia").await;
    assert_eq!(now["cases"]["items"], json!(held));

    // Ten that will do, asked for with what the client would like to have
    // back: one new item of the next tier, and it is the server's.
    let ten = grey[5..15].to_vec();
    phone
        .send(json!({
            "t": "case_craft", "ids": ten, "tier": 4, "seed": 7, "heat": 1000,
            "id": "feedfacefeedface", "item": {"tier": 4, "seed": 7, "heat": 1000},
        }))
        .await;
    let made = phone.fused().await;
    assert_eq!(made["t"], "case_crafted", "{made}");
    let item = made["item"].clone();
    assert!(is_item(&item), "{item}");
    assert_eq!(item["tier"], 1);
    assert_ne!(item["id"], "feedfacefeedface");
    assert!(item["seed"] != 7 || item["heat"] != 1000, "{item}");
    // Both her devices are told the same: ten items gone, one to a frame,
    // and with the last of them the new one. A client that knows nothing
    // of fusing holds what the server does afterwards.
    let mut also = held.clone();
    for (device, shelf) in [(&mut phone, &mut held), (&mut mia, &mut also)] {
        for (at, id) in ten.iter().enumerate() {
            let told = device.recv_t("cases").await;
            assert_eq!(told["drop"], id.as_str(), "{told}");
            assert_eq!(told["cases"]["worn"], grey[4].as_str(), "{told}");
            assert_eq!(told["add"].is_null(), at + 1 < CRAFT, "{told}");
            assert!(told["gained"].is_null() && told["by"].is_null());
            apply(shelf, &told);
        }
    }
    assert_eq!(held, also);
    assert_eq!(held.last(), Some(&item));
    assert_eq!(held.len(), 38 - 9);
    let (_, now) = again(&server, &mia.key, "Mia").await;
    assert_eq!(now["cases"]["items"], json!(held));
    assert_eq!(now["cases"]["worn"], grey[4].as_str());
    // The answer went to the device that asked and to nobody else.
    mia.expect_no("case_crafted").await;
    for other in [&mut owner, &mut mo, &mut ada] {
        other.expect_no("case_crafted").await;
        other.expect_no("cases").await;
        other.expect_no("member").await;
    }

    // Asked again: those ten are gone, and there is no second item.
    assert_eq!(phone.fuse(&ten).await["code"], "not_found");
    // As with opening, it is nobody's business but hers: the log of the
    // moderators does not speak of it.
    owner.send(json!({"t": "audit_get"})).await;
    assert!(!owner.recv_t("audit").await.to_string().contains("craft"));

    // Timed out, or with cases off, she keeps what she has.
    let rest = grey[15..].to_vec();
    owner
        .acted(json!({"k": "timeout", "user": mia.id, "until": db_now() + 600_000}))
        .await;
    assert_eq!(mia.fuse(&rest).await["code"], "timed_out");
    owner
        .acted(json!({"k": "timeout", "user": mia.id, "until": null}))
        .await;
    owner.acted(json!({"k": "cases", "on": false})).await;
    let told = mia.recv_t("server").await;
    assert!(!lists(&told["server"], "cases") && lists(&told["server"], "case_craft"));
    assert_eq!(mia.fuse(&rest).await["code"], "cases_off");
    owner.acted(json!({"k": "cases", "on": true})).await;

    // What was made is in the database: a restart keeps it, and the ten
    // stay gone. The rest still makes another one.
    let key = mia.key.clone();
    let server = restart_in(&dir, &[]).await;
    let (mut mia, now) = Client::connect(&server, key, Join::default()).await;
    assert_eq!(now["cases"]["items"], json!(held));
    assert_eq!(mia.fuse(&ten).await["code"], "not_found");
    let made = mia.fuse(&rest).await;
    assert_eq!(made["item"]["tier"], 1, "{made}");
}

/// The same ten asked for at the same moment from two devices, and tens
/// that share an item, make one item and never two; what is told adds up
/// on every device to what the database holds.
#[tokio::test]
async fn the_same_items_are_never_fused_twice() {
    let (server, mut owner, _, mut others) = server_with(&["Mia"]).await;
    owner.cases_on().await;
    let mia = others.pop().unwrap();
    const ROUNDS: usize = 8;
    let ids = stock_of(&server, &mia.id, 1, 2, ROUNDS * 11);
    let (mut one, ready) = again(&server, &mia.key, "Mia").await;
    let (mut two, _) = again(&server, &mia.key, "Mia").await;
    let mut held = ready["cases"]["items"].as_array().unwrap().clone();
    let mut also = held.clone();
    for (round, eleven) in ids.chunks(11).enumerate() {
        // Every other time the second device asks for another ten that
        // has nine of the same.
        let first = eleven[..10].to_vec();
        let second = eleven[round % 2..][..10].to_vec();
        tokio::join!(
            one.send(json!({"t": "case_craft", "ids": first})),
            two.send(json!({"t": "case_craft", "ids": second})),
        );
        // Each reads its answer and the ten changes, in whatever order
        // they come to it.
        let mut made = 0;
        for (device, shelf) in [(&mut one, &mut held), (&mut two, &mut also)] {
            let (mut answered, mut changes) = (false, 0);
            while !answered || changes < CRAFT {
                let frame = device.recv().await;
                match frame["t"].as_str().unwrap_or_default() {
                    "case_crafted" => {
                        assert_eq!(frame["item"]["tier"], 3, "{frame}");
                        made += 1;
                        answered = true;
                    }
                    "error" => {
                        assert_eq!(frame["code"], "not_found", "{frame}");
                        answered = true;
                    }
                    "cases" => {
                        apply(shelf, &frame);
                        changes += 1;
                    }
                    _ => {}
                }
            }
        }
        assert_eq!(made, 1, "round {round}");
    }
    assert_eq!(held, also);
    let (_, now) = again(&server, &mia.key, "Mia").await;
    assert_eq!(now["cases"]["items"], json!(held));
    let made = held.iter().filter(|i| i["tier"] == 3).count();
    assert_eq!((made, held.len()), (ROUNDS, ROUNDS * 2));
}

/// The owner, and nobody else, switches cases off and on and names the
/// group that earns them. Off, nothing is opened or given, and what
/// people have and wear stays.
#[tokio::test]
async fn cases_are_switched_and_their_group_named_by_the_owner_alone() {
    let dir = std::env::temp_dir().join(format!("schatter-test-{}", auth::random_hex::<8>()));
    let server = start_in(dir.clone(), &[]).await;
    let key = new_key();
    let join = Join {
        name: "Olivia",
        claim: Some(&server.claim),
        ..Default::default()
    };
    let (mut owner, ready) = Client::connect(&server, key.clone(), join).await;
    // A new server has no cases until its owner switches them on.
    assert!(!lists(&ready["server"], "cases") && lists(&ready["server"], "cases_switch"));
    assert!(ready["cases_group"].is_null());
    let code = owner.invite().await;
    let join = async |name| {
        let join = Join {
            name,
            invite: Some(&code),
            ..Default::default()
        };
        Client::connect(&server, new_key(), join).await.0
    };
    let mut ada = join("Ada").await;
    let mut mia = join("Mia").await;
    owner
        .acted(json!({"k": "role", "user": ada.id, "role": "admin"}))
        .await;
    owner
        .acted(json!({"k": "group_create", "name": "friends"}))
        .await;
    let group_of = |ready: &Value| {
        let groups = ready["groups"].as_array().unwrap();
        groups
            .iter()
            .find(|g| g["name"] == "friends")
            .map(|g| g["id"].as_str().unwrap().to_owned())
    };
    let friends = group_of(&owner.resynced(|r| group_of(r).is_some()).await).unwrap();
    // Off, as on a new server: nothing is given. On: everyone learns it.
    assert_eq!(
        owner
            .refused(json!({"k": "case_gift", "user": mia.id, "n": 1}))
            .await,
        "cases_off"
    );
    owner.cases_on().await;
    let told = mia.recv_t("server").await["server"].clone();
    assert!(lists(&told, "cases"), "{told}");
    owner.give(&mia.id, 2).await;
    let item = mia.open_case(json!({"t": "case_open"})).await["item"].clone();
    mia.send(json!({"t": "case_wear", "id": item["id"]})).await;
    assert!(!owner.member(&mia.id).await["skin"].is_null());

    // An admin is not the owner. Nothing changes and nobody is told.
    for act in [
        json!({"k": "cases", "on": false}),
        json!({"k": "cases", "group": friends}),
        json!({"k": "cases", "group": ""}),
    ] {
        assert_eq!(ada.refused(act).await, "forbidden");
    }
    mia.expect_no("server").await;

    // A group that is not there, what is no group, and nothing at all.
    for group in [
        json!("0123456789abcdef"),
        json!("x".repeat(3000)),
        json!("g:all"),
    ] {
        assert_eq!(
            owner.refused(json!({"k": "cases", "group": group})).await,
            "not_found"
        );
    }
    for same in [
        json!({"k": "cases"}),
        json!({"k": "cases", "on": true}),
        json!({"k": "cases", "group": ""}),
        json!({"k": "cases", "on": true, "group": ""}),
    ] {
        assert_eq!(owner.refused(same).await, "bad_request");
    }
    mia.expect_no("server").await;
    mia.expect_no("ready").await;

    // The group is named: everyone reads who earns.
    owner.acted(json!({"k": "cases", "group": friends})).await;
    assert_eq!(
        mia.resynced(|r| !r["cases_group"].is_null()).await["cases_group"],
        friends.as_str()
    );
    assert_eq!(
        owner.refused(json!({"k": "cases", "group": friends})).await,
        "bad_request"
    );

    // Off: everyone learns that the server has no cases now, and that it
    // could have. Nothing is opened, nothing given; she keeps her case and
    // her item, and still decides what she wears.
    owner.acted(json!({"k": "cases", "on": false})).await;
    let told = mia.recv_t("server").await["server"].clone();
    assert!(
        !lists(&told, "cases") && lists(&told, "cases_switch"),
        "{told}"
    );
    assert_eq!(
        owner.refused(json!({"k": "cases", "on": false})).await,
        "bad_request"
    );
    let refused = mia.open_case(json!({"t": "case_open"})).await;
    assert_eq!(refused["code"], "cases_off", "{refused}");
    assert_eq!(
        owner
            .refused(json!({"k": "case_gift", "user": mia.id, "n": 1}))
            .await,
        "cases_off"
    );
    mia.send(json!({"t": "case_wear"})).await;
    assert!(owner.member(&mia.id).await["skin"].is_null());
    mia.send(json!({"t": "case_wear", "id": item["id"]})).await;
    assert!(!owner.member(&mia.id).await["skin"].is_null());

    // Both settings are the database's: the next start has them.
    let again = restart_in(&dir, &[]).await;
    let (mut owner, ready) = Client::connect(&again, key.clone(), Join::default()).await;
    assert!(!lists(&ready["server"], "cases"));
    assert!(lists(&ready["server"], "cases_switch"));
    assert_eq!(ready["cases_group"], friends.as_str());
    let (mut mia, ready) = Client::connect(&again, mia.key.clone(), Join::default()).await;
    assert_eq!(ready["cases"]["n"], 1);
    assert_eq!(ready["cases"]["worn"], item["id"]);
    assert!(!ready["me"]["skin"].is_null());

    // On again, and the case opens.
    owner.acted(json!({"k": "cases", "on": true})).await;
    assert!(lists(&mia.recv_t("server").await["server"], "cases"));
    assert_eq!(
        mia.open_case(json!({"t": "case_open"})).await["t"],
        "case_opened"
    );

    // A group that is deleted earns nobody anything: the setting goes
    // with it.
    owner
        .acted(json!({"k": "group_delete", "id": friends}))
        .await;
    assert!(mia.resynced(|r| group_of(r).is_none()).await["cases_group"].is_null());
    let kept: i64 = database(&again)
        .query_row(
            "SELECT COUNT(*) FROM meta WHERE key = 'cases_group'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(kept, 0);
}

/// A server whose inside the test holds, to let time pass for it.
async fn bound_in(
    dir: &std::path::Path,
) -> (TestServer, std::sync::Arc<schatter_server::app::App>) {
    stop(dir).await;
    let bound = Server::bind(Config::parse_from([
        "schatter".to_owned(),
        "--listen=127.0.0.1:0".to_owned(),
        "--guest-mode=off".to_owned(),
        "--voice-port=0".to_owned(),
        "--voice-ip=127.0.0.1".to_owned(),
        format!("--data-dir={}", dir.display()),
    ]))
    .await
    .unwrap();
    let app = bound.app.clone();
    let server = TestServer {
        addr: bound.addr,
        claim: bound.claim_token.clone().unwrap_or_default(),
        dir: dir.to_owned(),
    };
    serving(bound, dir);
    (server, app)
}

/// The server looks who is in voice, `secs` after its last look, at `now`:
/// what it does by itself every twenty seconds, in its turn.
async fn pass(app: &schatter_server::app::App, secs: u64, now: i64) {
    let _turn = app.turn().await;
    app.cases_tick(Duration::from_secs(secs), now);
}

const DAY: i64 = 86_400_000;

/// Cases are earned by time in a voice channel that the server counts:
/// by the members of the group the owner named, in company, half an hour
/// a case and four a day, once per member however they are connected, and
/// kept across a restart. Nothing a client sends counts as time.
#[tokio::test]
async fn time_in_voice_is_counted_by_the_server_for_members_only() {
    let needs_company = schatter_server::cases::NEEDS_COMPANY;
    let dir = std::env::temp_dir().join(format!("schatter-test-{}", auth::random_hex::<8>()));
    let (server, app) = bound_in(&dir).await;
    let join = Join {
        name: "Olivia",
        claim: Some(&server.claim),
        ..Default::default()
    };
    let (mut owner, ready) = Client::connect(&server, new_key(), join).await;
    let lounge = channel_id(&ready, "voice");
    assert_eq!(ready["server"]["limits"]["case_minutes"], 30);
    assert_eq!(ready["server"]["limits"]["cases_daily"], 4);
    owner.cases_on().await;
    let code = owner.invite().await;
    let join = async |name| {
        let join = Join {
            name,
            invite: Some(&code),
            ..Default::default()
        };
        Client::connect(&server, new_key(), join).await.0
    };
    let mut mia = join("Mia").await;
    let mut mo = join("Mo").await;
    owner
        .acted(json!({"k": "group_create", "name": "friends"}))
        .await;
    let group_of = |ready: &Value| {
        let groups = ready["groups"].as_array().unwrap();
        groups
            .iter()
            .find(|g| g["name"] == "friends")
            .map(|g| g["id"].as_str().unwrap().to_owned())
    };
    let friends = group_of(&owner.resynced(|r| group_of(r).is_some()).await).unwrap();
    owner
        .acted(json!({"k": "group_member", "group": friends, "user": mia.id, "on": true}))
        .await;
    let t0 = db_now();

    // Two in the lounge, one of them in the group, muted and deafened
    // (which counts all the same). No group is named yet: nobody earns.
    mia.in_voice(&lounge).await;
    mo.in_voice(&lounge).await;
    mia.send(json!({"t": "voice_state", "muted": true, "deafened": true}))
        .await;
    pass(&app, 0, t0).await;
    pass(&app, 3600, t0).await;
    mia.expect_no("cases").await;

    // Being in a group is nothing: the role "regular" (Mitglied) is what earns.
    owner.acted(json!({"k": "cases", "group": friends})).await;
    pass(&app, 0, t0).await;
    pass(&app, 3600, t0).await;
    mia.expect_no("cases").await;
    owner
        .acted(json!({"k": "role", "user": mia.id, "role": "regular"}))
        .await;
    mia.resynced(|r| r["me"]["role"] == "regular").await;

    // Whatever a client says about time, cases or itself is not read.
    for claim in [
        json!({"t": "cases", "cases": {"n": 20}, "gained": 20}),
        json!({"t": "case_time", "ms": 86_400_000}),
        json!({"t": "case_earn"}),
    ] {
        mia.send(claim).await;
        assert_eq!(mia.recv_t("error").await["code"], "bad_request");
    }
    mia.send(json!({"t": "voice_state", "muted": true, "deafened": true,
                    "since": 0, "ms": 86_400_000, "cases": 4}))
        .await;
    mia.send(json!({"t": "active", "elapsed": 86_400_000}))
        .await;

    // Twenty-nine minutes are no case; the thirtieth makes one. She is
    // told, with what she has now; nobody else is, and whoever is not in
    // the group earned nothing in the same room.
    pass(&app, 0, t0).await;
    pass(&app, 29 * 60, t0).await;
    mia.expect_no("cases").await;
    pass(&app, 60, t0).await;
    let told = mia.recv_t("cases").await;
    assert_eq!(told["gained"], 1, "{told}");
    assert_eq!(told["by"], "time");
    assert_eq!(told["cases"]["n"], 1);
    assert_eq!(told["cases"]["today"], 1);
    mo.expect_no("cases").await;
    owner.expect_no("cases").await;
    let mut today = 1;
    let mut held = 1;

    // A second connection, joining the same room, is the same member:
    // voice moves to it, and half an hour is one case, not two.
    let (mut phone, _) = again(&server, &mia.key, "Mia").await;
    phone.in_voice(&lounge).await;
    assert_eq!(mia.recv_t("voice_closed").await["reason"], "moved");
    pass(&app, 0, t0).await;
    pass(&app, 30 * 60, t0).await;
    today += 1;
    held += 1;
    for device in [&mut mia, &mut phone] {
        let told = device.recv_t("cases").await;
        assert_eq!(told["gained"], 1, "{told}");
        assert_eq!(told["cases"]["n"], held);
    }
    phone.expect_no("cases").await;

    // Whoever was out at one look has nothing for the time up to the
    // next: who counts was there at both.
    phone.send(json!({"t": "voice_leave"})).await;
    owner.sees_leave(&mia.id).await;
    pass(&app, 0, t0).await;
    phone.in_voice(&lounge).await;
    pass(&app, 30 * 60, t0).await;
    phone.expect_no("cases").await;

    // Alone in the room, time stands still (if company is asked for).
    mo.send(json!({"t": "voice_leave"})).await;
    owner.sees_leave(&mo.id).await;
    pass(&app, 0, t0).await;
    pass(&app, 30 * 60, t0).await;
    if needs_company {
        phone.expect_no("cases").await;
    } else {
        today += 1;
        held += 1;
        assert_eq!(phone.recv_t("cases").await["cases"]["n"], held);
    }
    mo.in_voice(&lounge).await;

    // A day gives four, however long it is.
    pass(&app, 0, t0).await;
    pass(&app, 10 * 3600, t0).await;
    let told = phone.recv_t("cases").await;
    assert_eq!(told["gained"], 4 - today, "{told}");
    assert_eq!(told["cases"]["today"], 4);
    held += 4 - today;
    assert_eq!(told["cases"]["n"], held);
    pass(&app, 10 * 3600, t0).await;
    phone.expect_no("cases").await;

    // The next UTC day starts from nothing, with nothing kept over.
    pass(&app, 29 * 60, t0 + DAY).await;
    phone.expect_no("cases").await;
    pass(&app, 60, t0 + DAY).await;
    let told = phone.recv_t("cases").await;
    held += 1;
    assert_eq!(
        (&told["gained"], &told["cases"]["today"]),
        (&json!(1), &json!(1))
    );
    assert_eq!(told["cases"]["n"], held);

    // Made a guest again, she earns no more; with cases off, nobody.
    owner
        .acted(json!({"k": "role", "user": mia.id, "role": "member"}))
        .await;
    pass(&app, 0, t0 + DAY).await;
    pass(&app, 3600, t0 + DAY).await;
    phone.expect_no("cases").await;
    owner
        .acted(json!({"k": "role", "user": mia.id, "role": "regular"}))
        .await;
    owner.acted(json!({"k": "cases", "on": false})).await;
    pass(&app, 0, t0 + DAY).await;
    pass(&app, 3600, t0 + DAY).await;
    phone.expect_no("cases").await;
    owner.acted(json!({"k": "cases", "on": true})).await;

    // Twenty minutes on the day after, and the server starts anew: what
    // was counted is kept, and eleven minutes more are a case.
    pass(&app, 0, t0 + 2 * DAY).await;
    pass(&app, 20 * 60, t0 + 2 * DAY).await;
    phone.expect_no("cases").await;
    let (mia_key, mo_key) = (mia.key.clone(), mo.key.clone());
    drop((mia, phone, mo));
    let (server, app) = bound_in(&dir).await;
    let (mut mia, ready) = Client::connect(&server, mia_key, Join::default()).await;
    assert_eq!(ready["cases"]["n"], held, "{}", ready["cases"]);
    assert_eq!(ready["cases_group"], friends.as_str());
    let counted = ready["cases"]["ms"].as_i64().unwrap();
    assert!((20 * 60_000..21 * 60_000).contains(&counted), "{counted}");
    let (mut mo, _) = Client::connect(&server, mo_key, Join::default()).await;
    mia.in_voice(&lounge).await;
    mo.in_voice(&lounge).await;
    pass(&app, 0, t0 + 2 * DAY).await;
    pass(&app, 11 * 60, t0 + 2 * DAY).await;
    let told = mia.recv_t("cases").await;
    assert_eq!(told["gained"], 1, "{told}");
    assert_eq!(told["cases"]["n"], held + 1);
    assert_eq!(told["cases"]["today"], 1);
    mo.expect_no("cases").await;
}

// fix-01: server admission, budgets, HTTP

/// Makes an invite as `who`; returns its code.
async fn invite_by(who: &mut Client) -> String {
    let id = who.act(json!({"k": "invite_create"})).await;
    loop {
        let frame = who.recv().await;
        assert!(
            !(frame["t"] == "error" && frame["ref"] == id.as_str()),
            "{frame}"
        );
        if frame["t"] == "invite" {
            return frame["code"].as_str().unwrap().to_owned();
        }
    }
}

fn invite_uses(server: &TestServer, code: &str) -> i64 {
    database(server)
        .query_row("SELECT uses FROM invites WHERE code = ?1", [code], |r| {
            r.get(0)
        })
        .unwrap()
}

async fn join_with(server: &TestServer, code: &str) -> Value {
    let join = Join {
        name: "New",
        invite: Some(code),
        ..Default::default()
    };
    Client::connect(server, new_key(), join).await.1
}

#[tokio::test]
async fn an_invite_admits_only_while_its_maker_may_invite() {
    let (server, mut owner, _ready, mut others) = server_with(&["Mia", "Mo"]).await;
    let mut mo = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    owner
        .acted(json!({"k": "server_update", "invites_by": "member"}))
        .await;
    owner
        .acted(json!({"k": "role", "user": mo.id, "role": "mod"}))
        .await;
    let mias = invite_by(&mut mia).await;
    let mos = invite_by(&mut mo).await;

    // The owner takes the right away three ways: only moderators invite,
    // Mia is timed out, Mo is a moderator no more.
    owner
        .acted(json!({"k": "server_update", "invites_by": "mod"}))
        .await;
    let until = schatter_server::db::now_ms() + 60_000;
    owner
        .acted(json!({"k": "timeout", "user": mia.id, "until": until}))
        .await;
    owner
        .acted(json!({"k": "role", "user": mo.id, "role": "member"}))
        .await;
    for code in [&mias, &mos] {
        let verdict = join_with(&server, code).await;
        assert_eq!(verdict["code"], "invite_required", "{verdict}");
        assert_eq!(invite_uses(&server, code), 0);
    }

    // The timeout is over, but members still may not invite.
    owner
        .acted(json!({"k": "timeout", "user": mia.id, "until": null}))
        .await;
    assert_eq!(join_with(&server, &mias).await["code"], "invite_required");
    // Members may again: the invites they made work again.
    owner
        .acted(json!({"k": "server_update", "invites_by": "member"}))
        .await;
    for code in [&mias, &mos] {
        let verdict = join_with(&server, code).await;
        assert_eq!(verdict["t"], "ready", "{verdict}");
        assert_eq!(invite_uses(&server, code), 1);
    }
}

#[tokio::test]
async fn an_invite_is_not_spent_on_nobody() {
    let (server, mut owner, _ready, _) = server_with(&[]).await;
    let code = invite_by(&mut owner).await;
    // Whatever keeps the new member from being written (a full disk).
    database(&server)
        .execute_batch(
            "CREATE TRIGGER nobody BEFORE INSERT ON users
             BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
        )
        .unwrap();
    let verdict = join_with(&server, &code).await;
    assert_eq!(verdict["code"], "internal", "{verdict}");
    assert_eq!(invite_uses(&server, &code), 0);
    database(&server)
        .execute_batch("DROP TRIGGER nobody;")
        .unwrap();
    assert_eq!(join_with(&server, &code).await["t"], "ready");
    assert_eq!(invite_uses(&server, &code), 1);
}

/// A WebSocket to the server that has said nothing yet.
async fn raw_ws(server: &TestServer) -> Ws {
    tokio_tungstenite::connect_async(format!("ws://{}/ws", server.addr))
        .await
        .unwrap()
        .0
}

/// Whether the server ends `ws` within a few seconds.
async fn ended(ws: &mut Ws) -> bool {
    let until = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        match tokio::time::timeout_at(until, ws.next()).await {
            Err(_) => return false,
            Ok(Some(Ok(Message::Close(_))) | None | Some(Err(_))) => return true,
            Ok(Some(Ok(_))) => {}
        }
    }
}

#[tokio::test]
async fn a_connection_that_has_not_logged_in_may_send_little() {
    let server = start(&[]).await;
    // Binary frames before `hello` ...
    let mut ws = raw_ws(&server).await;
    for _ in 0..20 {
        let _ = ws.send(Message::Binary(vec![7; 300_000].into())).await;
    }
    assert!(ended(&mut ws).await, "binary frames before hello");

    // ... pings between `hello` and `auth` ...
    let mut ws = raw_ws(&server).await;
    let hello = json!({"t": "hello", "nonce": auth::random_hex::<32>()}).to_string();
    ws.send(Message::Text(hello.into())).await.unwrap();
    for _ in 0..50 {
        let _ = ws.send(Message::Ping(vec![1; 100].into())).await;
    }
    assert!(ended(&mut ws).await, "pings between hello and auth");

    // ... and a text frame far larger than any `hello`.
    let mut ws = raw_ws(&server).await;
    let big = json!({"t": "hello", "nonce": "a".repeat(300_000)}).to_string();
    let _ = ws.send(Message::Text(big.into())).await;
    assert!(ended(&mut ws).await, "a large hello");

    // An honest login is two small frames, and goes through.
    let (_owner, ready) = Client::connect(
        &server,
        new_key(),
        Join {
            name: "Olivia",
            claim: Some(&server.claim),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(ready["t"], "ready", "{ready}");
}

#[tokio::test]
async fn codes_of_another_form_are_refused_like_unknown_ones() {
    let (server, mut owner, _ready, _) = server_with(&[]).await;
    let code = invite_by(&mut owner).await;
    for bad in [
        format!("{code}a"),
        code.to_uppercase(),
        code[..11].to_owned(),
        "o0o0o0o0o0o0".to_owned(),
        "x".repeat(4000),
    ] {
        let verdict = join_with(&server, &bad).await;
        assert_eq!(verdict["code"], "invite_required", "{bad}: {verdict}");
        let join = Join {
            name: "New",
            claim: Some(&bad),
            ..Default::default()
        };
        let verdict = Client::connect(&server, new_key(), join).await.1;
        assert_eq!(verdict["code"], "forbidden", "{bad}: {verdict}");
    }
    assert_eq!(invite_uses(&server, &code), 0);
    assert_eq!(join_with(&server, &code).await["t"], "ready");
}

#[tokio::test]
async fn ids_of_another_form_are_not_looked_up() {
    let (server, mut owner, _ready, _) = server_with(&[]).await;
    // Someone holds the database for writing: whatever the server would
    // write now fails. An unban of what is no key must not get that far.
    let held = database(&server);
    held.execute_batch("BEGIN IMMEDIATE").unwrap();
    for user in ["x".repeat(3000), "nothex".to_owned(), "A".repeat(64)] {
        let code = owner.refused(json!({"k": "unban", "user": user})).await;
        assert_eq!(code, "not_found", "{user}");
    }
    held.execute_batch("ROLLBACK").unwrap();
    // The reads: refused like what is not there.
    for frame in [
        json!({"t": "member_info", "user": "x".repeat(3000)}),
        json!({"t": "presence_get", "user": "nothex"}),
        json!({"t": "reactions_get", "id": "x".repeat(3000)}),
    ] {
        owner.send(frame.clone()).await;
        assert_eq!(owner.recv_t("error").await["code"], "not_found", "{frame}");
    }
    owner
        .send(json!({"t": "history", "channel": "x", "around": "!".repeat(20)}))
        .await;
    assert_eq!(owner.recv_t("error").await["code"], "not_found");
    let code = owner
        .refused(json!({"k": "invite_revoke", "code": "A".repeat(12)}))
        .await;
    assert_eq!(code, "not_found");
}

#[tokio::test]
async fn a_login_over_the_budget_writes_nothing() {
    let (server, mut owner, _ready, mut others) = server_with(&["Mo"]).await;
    let code = invite_by(&mut owner).await;
    let mut mo = others.pop().unwrap();
    let key = mo.key.clone();
    // Mo connects until the server says it is too often.
    let mut refused = false;
    for _ in 0..60 {
        let join = Join {
            name: "Mo",
            ..Default::default()
        };
        let (mut client, verdict) = Client::connect(&server, key.clone(), join).await;
        let _ = client.ws.close(None).await;
        if verdict["code"] == "rate_limited"
            && verdict["message"]
                .as_str()
                .is_some_and(|m| m.contains("too often"))
        {
            refused = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(refused);
    // Then leaves, and comes back at once with an invite, as anyone new.
    mo.act(json!({"k": "leave"})).await;
    let _ = mo.closed_with().await;
    let join = Join {
        name: "Mo",
        invite: Some(&code),
        ..Default::default()
    };
    let verdict = Client::connect(&server, key, join).await.1;
    assert_eq!(verdict["code"], "rate_limited", "{verdict}");
    assert_eq!(invite_uses(&server, &code), 0);
    let status: String = database(&server)
        .query_row("SELECT status FROM users WHERE id = ?1", [&mo.id], |r| {
            r.get(0)
        })
        .unwrap();
    assert_ne!(status, "member");
}

#[tokio::test]
async fn an_action_that_stores_nothing_uses_up_none_of_the_day() {
    let (_server, mut owner, _ready, mut others) =
        server_with_args(&["--text-daily-kb=1"], &["Mo"]).await;
    owner
        .acted(json!({"k": "server_update", "invites_by": "member"}))
        .await;
    let mo = &mut others[0];
    // An action costs its text and a row: about 280 of the 1000 a day.
    let id = auth::random_hex::<10>();
    let ts = 1_700_000_000_000i64;
    let signed = |c: &Client, act: &str| {
        let sig = c.sign(&auth::act_payload(&c.server_id, &id, ts, act));
        json!({"t": "act", "id": id, "ts": ts, "act": act, "sig": sig})
    };
    let first = json!({"k": "invite_create"}).to_string();
    mo.send(signed(mo, &first)).await;
    mo.recv_t("invite").await;
    // The same id for something else, again and again: refused, unstored.
    for n in 0..6 {
        let other = json!({"k": "invite_create", "max_uses": n + 2}).to_string();
        mo.send(signed(mo, &other)).await;
        assert_eq!(mo.error_code().await, "bad_request", "attempt {n}");
    }
    // What is left of the day is still there.
    invite_by(mo).await;
}

#[tokio::test]
async fn a_reaction_given_twice_counts_once() {
    let (_server, mut owner, ready, mut others) =
        server_with_args(&["--text-daily-kb=1"], &["Mo"]).await;
    let text = channel_id(&ready, "text");
    assert_eq!(
        owner.write(&text, "reactedreacted01", "hi").await["t"],
        "message"
    );
    let mo = &mut others[0];
    let react = |c: &Client, emoji: &str, ts: i64| {
        let sig = c.sign(&auth::react_payload(
            &c.server_id,
            &text,
            "reactedreacted01",
            ts,
            true,
            emoji,
        ));
        json!({"t": "react", "channel": text, "id": "reactedreacted01", "emoji": emoji,
               "on": true, "ts": ts, "sig": sig})
    };
    // A reaction is a row of 250 of the 1000 a day; given six times, it is
    // stored once.
    for n in 0..6 {
        mo.send(react(mo, "👍", 50 + n)).await;
    }
    mo.send(react(mo, "🎉", 60)).await;
    loop {
        let frame = mo.recv().await;
        assert_ne!(frame["t"], "error", "{frame}");
        if frame["t"] == "reaction" && frame["emoji"] == "🎉" {
            break;
        }
    }
}

#[tokio::test]
async fn reads_of_every_kind_draw_on_the_budget_for_reads() {
    let (_server, mut owner, ready, _) = server_with(&[]).await;
    let text = channel_id(&ready, "text");
    let me = owner.id.clone();
    let kinds: [(Value, &str); 5] = [
        (json!({"t": "members_get", "ids": [me]}), "members"),
        (json!({"t": "presence_get", "user": me}), "presence"),
        (json!({"t": "member_info", "user": me}), "member_info"),
        (json!({"t": "acl_get", "channel": ""}), "acl"),
        (json!({"t": "read", "channel": text, "seq": 0}), "read"),
    ];
    // Twenty are had at once: each kind, asked for twenty-five times in a
    // row after the others, is refused.
    for (frame, answer) in kinds {
        for _ in 0..25 {
            owner.send(frame.clone()).await;
        }
        let (mut answered, mut refused) = (0, 0);
        while answered + refused < 25 {
            let got = owner.recv().await;
            if got["t"] == answer {
                answered += 1;
            } else if got["t"] == "error" {
                assert_eq!(got["code"], "rate_limited", "{got}");
                refused += 1;
            }
        }
        assert!(refused > 0, "{answer}: never refused");
    }
    // Asking for one id fifty times is asking for it once.
    tokio::time::sleep(Duration::from_millis(500)).await;
    owner
        .send(json!({"t": "members_get", "ids": vec![me.clone(); 50]}))
        .await;
    let members = owner.recv_t("members").await;
    assert_eq!(members["members"].as_array().unwrap().len(), 1, "{members}");
}

#[tokio::test]
async fn ephemeral_files_are_paid_for_as_they_go_out() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia"]).await;
    let text = channel_id(&ready, "text");
    let mia = others.pop().unwrap();
    let mut tabs = vec![mia];
    for _ in 0..7 {
        tabs.push(again(&server, &tabs[0].key.clone(), "Mia").await.0);
    }
    // 7 MB to eight connections goes out as about 78 MB of base64 in
    // frames: eight fit into the 640 MB the budget holds, not nine. Counted
    // as the file's own size (59 MB), more would.
    let meta = json!({"files": [{"n": "a", "s": 7 * 1024 * 1024, "h": sha256(b""), "m": "x"}]})
        .to_string();
    for n in 0..8 {
        if n == 7 {
            // Eight messages at once is all the budget for messages has.
            tokio::time::sleep(Duration::from_millis(600)).await;
        }
        let id = owner.eph(&text, "", Some(&meta)).await;
        let sent = owner.recv_t("eph_sent").await;
        assert_eq!(sent["relay"], true, "{n}: {sent}");
        owner.send(json!({"t": "eph_cancel", "id": id})).await;
    }
    tokio::time::sleep(Duration::from_millis(600)).await;
    owner.eph(&text, "", Some(&meta)).await;
    let refused = owner.recv_t("error").await;
    assert!(
        refused["message"]
            .as_str()
            .is_some_and(|m| m.contains("this many people")),
        "{refused}"
    );
}

#[tokio::test]
async fn files_sent_only_to_oneself_hold_no_slot() {
    let (server, mut owner, ready, _) = server_with(&[]).await;
    let text = channel_id(&ready, "text");
    let (mut second, _) = again(&server, &owner.key.clone(), "Olivia").await;
    let file = blob(1000);
    let id = owner.eph(&text, "", Some(&eph_meta(&[&file]))).await;
    let sent = owner.recv_t("eph_sent").await;
    assert_eq!(
        (sent["to"].as_u64(), sent["relay"].as_bool()),
        (Some(0), Some(false))
    );
    // The other connection has the message, and is told its files are not
    // coming.
    assert_eq!(second.recv_t("eph").await["e"]["id"], id.as_str());
    let end = second.recv_t("eph_end").await;
    assert_eq!(
        (end["id"].as_str(), end["reason"].as_str()),
        (Some(id.as_str()), Some("nobody"))
    );
}

#[tokio::test]
async fn a_member_fills_only_their_share_of_the_room_for_files() {
    let (server, mut owner, ready, mut others) =
        server_with_args(&["--storage-member-mb=1"], &["Mia"]).await;
    let text = channel_id(&ready, "text");
    let mia = &mut others[0];
    mia.upload(&server, &text, &blob(600_000)).await;
    // Her second file would pass her share: the room is not hers alone ...
    let refused = mia.begin_with(&text, &blob(600_001)).await;
    assert_eq!(refused["code"], "quota", "{refused}");
    // ... and while one is on its way, it counts too.
    let small = mia.begin_with(&text, &blob(300_000)).await;
    assert_eq!(small["t"], "file_ticket", "{small}");
    let more = mia
        .begin_as("fileidfileidfile2", &text, 300_000, &sha256(&blob(300_002)))
        .await;
    assert_eq!(more["code"], "quota", "{more}");
    // Someone else has a share of their own.
    let theirs = owner.begin_with(&text, &blob(600_002)).await;
    assert_eq!(theirs["t"], "file_ticket", "{theirs}");
}

/// Sends `requests` down one connection at once; returns the status of
/// each answer, in order.
async fn pipelined(server: &TestServer, requests: &[String]) -> Vec<u16> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut tcp = tokio::net::TcpStream::connect(server.addr).await.unwrap();
    let mut all = String::new();
    for (n, path) in requests.iter().enumerate() {
        let close = if n + 1 == requests.len() {
            "Connection: close\r\n"
        } else {
            ""
        };
        all.push_str(&format!(
            "GET {path} HTTP/1.1\r\nHost: localhost\r\n{close}\r\n"
        ));
    }
    let (mut read, mut write) = tcp.split();
    let writing = async {
        let _ = write.write_all(all.as_bytes()).await;
    };
    let mut response = Vec::new();
    let reading = tokio::time::timeout(Duration::from_secs(30), read.read_to_end(&mut response));
    let (_, done) = tokio::join!(writing, reading);
    assert!(done.is_ok(), "the answers took too long");
    let text = String::from_utf8_lossy(&response);
    text.match_indices("HTTP/1.1 ")
        .filter_map(|(at, _)| text.get(at + 9..at + 12)?.parse().ok())
        .collect()
}

#[tokio::test]
async fn a_member_downloads_only_so_often() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia"]).await;
    let text = channel_id(&ready, "text");
    let file = blob(1000);
    let h = owner.upload(&server, &text, &file).await;
    let sent = owner
        .send_meta(&text, "downloaddownload1", "", &file_meta(&h, file.len()))
        .await;
    assert_eq!(sent["t"], "message", "{sent}");
    let key_of = |ready: &Value| ready["file_key"].as_str().unwrap().to_owned();
    let (_o, r) = again(&server, &owner.key.clone(), "Olivia").await;
    let owner_key = key_of(&r);
    let mia = others.pop().unwrap();
    let (_m, r) = again(&server, &mia.key, "Mia").await;
    let mia_key = key_of(&r);

    let asks = vec![get_file(&h, "a.bin", &owner_key); 400];
    let answers = pipelined(&server, &asks).await;
    let served = answers.iter().filter(|s| **s == 200).count();
    assert!(served >= 240, "{served} served");
    assert!(answers.contains(&429), "{served} served and none slowed");
    // Someone else's downloads are their own.
    let answers = pipelined(&server, &[get_file(&h, "a.bin", &mia_key)]).await;
    assert_eq!(answers, [200]);
}

#[tokio::test]
async fn http2_is_not_spoken() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let server = start(&[]).await;
    let mut tcp = tokio::net::TcpStream::connect(server.addr).await.unwrap();
    let mut hello = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n".to_vec();
    // An empty SETTINGS frame, as every HTTP/2 client sends next.
    hello.extend([0, 0, 0, 4, 0, 0, 0, 0, 0]);
    tcp.write_all(&hello).await.unwrap();
    let mut answer = Vec::new();
    let read = tokio::time::timeout(Duration::from_secs(5), tcp.read_to_end(&mut answer)).await;
    assert!(read.is_ok(), "the connection was kept open");
    let settings = answer.len() >= 4 && answer[..3] == [0, 0, answer[2]] && answer[3] == 4;
    assert!(
        !settings,
        "answered with HTTP/2: {:?}",
        &answer[..answer.len().min(16)]
    );
    // HTTP/1.1, and the WebSocket over it, still are.
    assert!(knock(&server).await.starts_with("HTTP/1.1 200"));
    let (_owner, ready) = Client::connect(
        &server,
        new_key(),
        Join {
            name: "Olivia",
            claim: Some(&server.claim),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(ready["t"], "ready");
}

// fix-02: requests that change nothing tell nobody and log nothing; what
// changes the server without a signature is logged; who may lift a ban;
// what `here` stores is paid for; empty conversations have an end; an
// action id that is taken costs nothing.

impl Client {
    /// Fails if a frame of any of these types arrives within a short while.
    async fn expect_none(&mut self, kinds: &[&str]) {
        let until = tokio::time::Instant::now() + Duration::from_millis(300);
        loop {
            let next = tokio::time::timeout_at(until, self.ws.next()).await;
            let Ok(Some(Ok(msg))) = next else {
                return;
            };
            if let Message::Text(text) = msg {
                let frame: Value = serde_json::from_str(text.as_str()).unwrap();
                let t = frame["t"].as_str().unwrap_or_default();
                assert!(!kinds.contains(&t), "unexpected {t}: {frame}");
            }
        }
    }
}

/// How many entries the audit log holds for `reader`.
async fn audit_len(reader: &mut Client) -> usize {
    reader.send(json!({"t": "audit_get"})).await;
    reader.recv_t("audit").await["entries"]
        .as_array()
        .unwrap()
        .len()
}

/// R02-3, R03-5, R08-1, R24-2: the name one has, and no picture where
/// there is none, tell nobody; a real change still does.
#[tokio::test]
async fn fix02_the_same_name_or_no_picture_again_tells_nobody() {
    let (_server, mut owner, _, mut others) = server_with(&["Mia"]).await;
    let mut mia = others.pop().unwrap();
    // What Mia's coming in told the two is out of the way first.
    owner.expect_none(&[]).await;
    mia.expect_none(&[]).await;
    // Within the `profile` budget (3 at once): every refusal would show.
    mia.send(json!({"t": "set_name", "name": "Mia"})).await;
    mia.send(json!({"t": "set_avatar", "data": null})).await;
    owner.expect_none(&["member"]).await;
    mia.expect_none(&["member", "error"]).await;
    mia.send(json!({"t": "set_name", "name": "Mia B"})).await;
    assert_eq!(owner.recv_t("member").await["member"]["name"], "Mia B");
}

/// R02-3, R03-5, R08-1: the picture one has, sent again, tells nobody.
#[tokio::test]
async fn fix02_the_same_picture_again_tells_nobody() {
    let (_server, mut owner, _, mut others) = server_with(&["Mia"]).await;
    let mut mia = others.pop().unwrap();
    owner.expect_none(&[]).await;
    mia.expect_none(&[]).await;
    let picture = json!({"t": "set_avatar", "data": b64(&png(64, 64))});
    mia.send(picture.clone()).await;
    assert!(owner.recv_t("member").await["member"]["avatar"].is_string());
    mia.recv_t("member").await;
    mia.send(picture).await;
    owner.expect_none(&["member"]).await;
    mia.expect_none(&["member", "error"]).await;
    mia.send(json!({"t": "set_avatar", "data": null})).await;
    assert!(owner.recv_t("member").await["member"]["avatar"].is_null());
}

/// R02-3, R08-1, R07-1: the server's picture it has already tells nobody
/// and is not logged; a new one is told and logged.
#[tokio::test]
async fn fix02_the_server_picture_it_has_tells_nobody() {
    let (_server, mut owner, _, mut others) = server_with(&["Mia"]).await;
    let mut mia = others.pop().unwrap();
    let before = audit_len(&mut owner).await;
    owner.send(json!({"t": "set_icon", "data": null})).await;
    mia.expect_none(&["server"]).await;
    owner.expect_none(&["error"]).await;
    assert_eq!(audit_len(&mut owner).await, before);

    let icon = json!({"t": "set_icon", "data": b64(&png(128, 128))});
    owner.send(icon.clone()).await;
    assert!(mia.recv_t("server").await["server"]["icon"].is_string());
    assert_eq!(audit_len(&mut owner).await, before + 1);
    owner.send(icon).await;
    mia.expect_none(&["server"]).await;
    owner.expect_none(&["error"]).await;
    assert_eq!(audit_len(&mut owner).await, before + 1);
}

/// R02-3: a sound renamed to what it is called, and slots as they are,
/// tell nobody and are not logged.
#[tokio::test]
async fn fix02_a_sound_as_it_is_tells_nobody() {
    let (_server, mut owner, _, mut others) = server_with(&["Mia"]).await;
    let mut mia = others.pop().unwrap();
    owner
        .send(json!({"t": "sound_add", "name": "Horn", "color": "#aa3355", "role": "member", "data": b64(b"OggS a horn")}))
        .await;
    let board = mia
        .resynced(|r| r["soundboard"]["sounds"][0].is_object())
        .await;
    let id = board["soundboard"]["sounds"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let slots = board["soundboard"]["slots"].clone();
    let before = audit_len(&mut owner).await;
    owner
        .send(json!({"t": "sound_update", "id": id, "name": "Horn", "color": "#aa3355", "role": "member"}))
        .await;
    owner
        .send(json!({"t": "sound_slots", "member": slots["member"], "mod": slots["mod"], "admin": slots["admin"]}))
        .await;
    mia.expect_none(&["ready"]).await;
    owner.expect_none(&["error"]).await;
    assert_eq!(audit_len(&mut owner).await, before);
    // A real change is told.
    owner
        .send(json!({"t": "sound_update", "id": id, "name": "Horn", "role": "member"}))
        .await;
    mia.resynced(|r| r["soundboard"]["sounds"][0]["color"].is_null())
        .await;
}

/// R07-1 / R02-5 (V6's test): the server's picture, the sound slots and
/// the soundboard are changed by frames without a signature; each change
/// is in the audit log, unsigned, under who made it.
#[tokio::test]
async fn verify_r07_1_server_picture_slots_and_soundboard_are_logged() {
    let (_server, mut owner, _, mut others) = server_with(&["Mia"]).await;
    let mut mia = others.pop().unwrap();
    let before = audit_len(&mut owner).await;

    // Owner: the server's picture, by an unsigned frame. Everyone is told.
    owner
        .send(json!({"t": "set_icon", "data": b64(&png(128, 128))}))
        .await;
    assert!(mia.recv_t("server").await["server"]["icon"].is_string());
    // Owner: the sound slots, to nothing. Everyone gets a full `ready`.
    owner
        .send(json!({"t": "sound_slots", "member": 0, "mod": 0, "admin": 0}))
        .await;
    mia.resynced(|r| r["soundboard"]["slots"]["member"] == 0)
        .await;
    // Admin (here the owner): add, rename, delete a sound of the server's.
    owner
        .send(json!({"t": "sound_add", "name": "Horn", "color": "#aa3355", "role": "member", "data": b64(b"OggS a horn")}))
        .await;
    let board = mia
        .resynced(|r| r["soundboard"]["sounds"][0].is_object())
        .await;
    let id = board["soundboard"]["sounds"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    owner
        .send(json!({"t": "sound_update", "id": id, "name": "Gavel", "role": "member"}))
        .await;
    mia.resynced(|r| r["soundboard"]["sounds"][0]["name"] == "Gavel")
        .await;
    owner.send(json!({"t": "sound_delete", "id": id})).await;
    mia.resynced(|r| r["soundboard"]["sounds"].as_array().unwrap().is_empty())
        .await;

    // Five changes to the server that everyone saw; the log has all five.
    owner.send(json!({"t": "audit_get"})).await;
    let entries = owner.recv_t("audit").await["entries"].clone();
    let entries = entries.as_array().unwrap();
    assert_eq!(
        entries.len() - before,
        5,
        "R07-1: {} of 5 server changes were logged",
        entries.len() - before
    );
    for kind in [
        "icon",
        "sound_slots",
        "sound_add",
        "sound_update",
        "sound_delete",
    ] {
        let entry = entries
            .iter()
            .find(|e| {
                serde_json::from_str::<Value>(e["act"].as_str().unwrap()).unwrap()["k"] == kind
            })
            .unwrap_or_else(|| panic!("no {kind} entry"));
        // The server's word: unsigned, under who did it.
        assert!(entry["sig"].is_null(), "{entry}");
        assert_eq!(entry["actor"], owner.id.as_str(), "{entry}");
    }
}

/// R02-2, R07-7: actions that state what holds are refused, tell nobody
/// and are not logged.
#[tokio::test]
async fn fix02_actions_that_state_what_holds_are_not_logged() {
    let (_server, mut owner, ready, mut others) = server_with(&["Mo"]).await;
    let mut mo = others.pop().unwrap();
    let text = channel_id(&ready, "text");
    owner
        .acted(json!({"k": "group_create", "name": "Crew", "color": "#112233"}))
        .await;
    let group = mo.resynced(|r| r["groups"][0].is_object()).await["groups"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    owner
        .acted(json!({"k": "acl_set", "channel": text, "perm": "send", "subjects": ["r:mod", "r:member"]}))
        .await;
    mo.recv_t("ready").await;
    let position = channel_named(&ready, "general")
        .or_else(|| {
            ready["channels"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["id"] == text.as_str())
        })
        .unwrap()["position"]
        .as_i64()
        .unwrap();
    let before = audit_len(&mut owner).await;

    for act in [
        // A group: nothing named, and what it is called and coloured.
        json!({"k": "group_update", "id": group}),
        json!({"k": "group_update", "id": group, "name": "Crew", "color": "#112233"}),
        json!({"k": "group_update", "id": group, "name": "Crew"}),
        // A list as it is, in another order and with a name twice.
        json!({"k": "acl_set", "channel": text, "perm": "send", "subjects": ["r:member", "r:mod"]}),
        json!({"k": "acl_set", "channel": text, "perm": "send", "subjects": ["r:mod", "r:member", "r:mod"]}),
        // No list where there is none, empty or null.
        json!({"k": "acl_set", "channel": text, "perm": "react", "subjects": null}),
        json!({"k": "acl_set", "channel": text, "perm": "react", "subjects": []}),
        json!({"k": "acl_set", "channel": "", "perm": "react", "subjects": null}),
        // A channel where it is.
        json!({"k": "channel_update", "id": text, "position": position}),
    ] {
        // As on main: a group or a list as it is is acknowledged and
        // nothing more; a channel moved to where it is, refused.
        if act["k"] == "channel_update" {
            assert_eq!(owner.refused(act.clone()).await, "bad_request", "{act}");
        } else {
            owner.acted(act.clone()).await;
        }
    }
    mo.expect_none(&["ready"]).await;
    assert_eq!(audit_len(&mut owner).await, before);

    // What does change is still done.
    owner
        .acted(json!({"k": "group_update", "id": group, "color": "#445566"}))
        .await;
    mo.resynced(|r| r["groups"][0]["color"] == "#445566").await;
    owner
        .acted(json!({"k": "acl_set", "channel": text, "perm": "send", "subjects": null}))
        .await;
    mo.recv_t("ready").await;
}

/// R02-6, R03-12, R05-3, R08-11, R24-4: read marks and settings that change
/// nothing are written for nobody and told to no other device; a mark that
/// does not move is answered to the asking connection only.
#[tokio::test]
async fn fix02_settings_that_change_nothing_tell_no_other_device() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia"]).await;
    let text = channel_id(&ready, "text");
    let mut mia = others.pop().unwrap();
    let (mut phone, _) = again(&server, &mia.key, "Mia").await;
    owner.say(&text, "readmarkmessage1", "hello").await;
    let seq = mia.recv_t("message").await["m"]["seq"].as_i64().unwrap();
    phone.recv_t("message").await;

    // The mark moves: every device is told.
    mia.send(json!({"t": "read", "channel": text, "seq": seq}))
        .await;
    assert_eq!(mia.recv_t("read").await["seq"], seq);
    assert_eq!(phone.recv_t("read").await["seq"], seq);
    // It does not move, by the same mark or an older one: only the one
    // that asked hears where it stands.
    for again in [seq, 0] {
        mia.send(json!({"t": "read", "channel": text, "seq": again}))
            .await;
        assert_eq!(mia.recv_t("read").await["seq"], seq);
        phone.expect_none(&["read"]).await;
    }

    mia.send(json!({"t": "notify_set", "scope": text, "level": "all"}))
        .await;
    mia.recv_t("notify").await;
    phone.recv_t("notify").await;
    for frame in [
        // The level it has, and the default where the default holds.
        json!({"t": "notify_set", "scope": text, "level": "all"}),
        json!({"t": "notify_set", "scope": "server", "level": null}),
        // Someone not blocked taken off, and the policy that holds.
        json!({"t": "block", "user": owner.id, "on": false}),
        json!({"t": "dm_policy", "allow": "everyone"}),
    ] {
        mia.send(frame.clone()).await;
        mia.expect_none(&["notify", "dm_settings", "error"]).await;
        phone.expect_none(&["notify", "dm_settings"]).await;
    }
    // A change is still told to every device.
    mia.send(json!({"t": "dm_policy", "allow": "nobody"})).await;
    mia.recv_t("dm_settings").await;
    assert_eq!(phone.recv_t("dm_settings").await["dm_open"], false);
    mia.send(json!({"t": "dm_policy", "allow": "nobody"})).await;
    phone.expect_none(&["dm_settings"]).await;
}

/// R07-7: a ban whose purge finds nothing to delete tells nobody that
/// messages are gone.
#[tokio::test]
async fn fix02_a_purge_that_deletes_nothing_tells_nobody() {
    let (_server, mut owner, _, mut others) = server_with(&["Mia", "Max"]).await;
    let max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    owner
        .acted(json!({"k": "ban", "user": max.id, "purge": 3600}))
        .await;
    mia.expect_none(&["purged"]).await;
}

/// R03-6: a ban is lifted or replaced only by someone at or above the rank
/// of who made it.
#[tokio::test]
async fn fix02_a_moderator_does_not_lift_an_admin_s_ban() {
    let (_server, mut owner, _, mut others) = server_with(&["Ada", "Mo", "Mel"]).await;
    let mut mel = others.pop().unwrap();
    let mut mo = others.pop().unwrap();
    let mut ada = others.pop().unwrap();
    owner
        .acted(json!({"k": "role", "user": ada.id, "role": "admin"}))
        .await;
    owner
        .acted(json!({"k": "role", "user": mo.id, "role": "mod"}))
        .await;
    owner
        .acted(json!({"k": "role", "user": mel.id, "role": "mod"}))
        .await;
    let someone = hex::encode(new_key().verifying_key().to_bytes());
    let other = hex::encode(new_key().verifying_key().to_bytes());
    ada.acted(json!({"k": "ban", "user": someone})).await;

    assert_eq!(
        mo.refused(json!({"k": "unban", "user": someone})).await,
        "forbidden"
    );
    let soon = db_now() + 60_000;
    assert_eq!(
        mo.refused(json!({"k": "ban", "user": someone, "until": soon}))
            .await,
        "forbidden"
    );
    owner.send(json!({"t": "bans_get"})).await;
    let bans = owner.recv_t("bans").await["bans"].clone();
    assert_eq!(bans[0]["by"], ada.id.as_str(), "{bans}");
    assert!(bans[0]["until"].is_null(), "{bans}");

    // Between moderators a ban is shared, and an admin lifts what is below.
    mo.acted(json!({"k": "ban", "user": other})).await;
    mel.acted(json!({"k": "unban", "user": other})).await;
    mo.acted(json!({"k": "ban", "user": other})).await;
    ada.acted(json!({"k": "unban", "user": other})).await;
    ada.acted(json!({"k": "unban", "user": someone})).await;
}

/// R03-3: `here` stores a row for everyone online it pings, and those rows
/// are paid for like every other row.
#[tokio::test]
async fn fix02_here_pays_for_the_rows_it_stores() {
    let names: Vec<String> = (0..24).map(|n| format!("Here {n}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    // 6000 bytes: 21 rows (what was charged before) fit, 25 do not.
    let (server, mut owner, ready, _crowd) = server_with_args(
        &["--max-connects-per-minute=0", "--text-daily-kb=6"],
        &names,
    )
    .await;
    let text = channel_id(&ready, "text");
    let answer = owner
        .send_meta(&text, "herehereherehere", "hi", &json!({"here": true}))
        .await;
    assert_eq!(answer["code"], "daily_limit", "{answer}");
    let rows: i64 = database(&server)
        .query_row("SELECT COUNT(*) FROM mentions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0);
}

/// R02-8: the conversations a member is part of that nothing was written
/// in have an end; the oldest go, the ones with messages stay.
#[tokio::test]
async fn fix02_empty_conversations_have_an_end() {
    let (server, mut owner, _, mut others) = server_with(&["Mia", "Max"]).await;
    let max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    mia.send(json!({"t": "dm_open", "user": owner.id})).await;
    let kept = mia.recv_t("dm").await["dm"]["channel"]
        .as_str()
        .unwrap()
        .to_owned();
    mia.say(&kept, "keptkeptkeptkept", "hello").await;
    mia.recv_t("message").await;
    owner.recv_t("message").await;

    let db = database(&server);
    for n in 0..100 {
        let channel = format!("{n:024x}");
        let peer = hex::encode(new_key().verifying_key().to_bytes());
        db.execute(
            "INSERT INTO channels (id, name, kind, position, created_at) VALUES (?1, '', 'dm', 0, ?2)",
            rusqlite::params![channel, 1 + n],
        )
        .unwrap();
        for user in [&mia.id, &peer] {
            db.execute(
                "INSERT INTO dm_members (channel, user) VALUES (?1, ?2)",
                [&channel, user],
            )
            .unwrap();
        }
    }
    mia.send(json!({"t": "dm_open", "user": max.id})).await;
    let opened = mia.recv_t("dm").await["dm"]["channel"]
        .as_str()
        .unwrap()
        .to_owned();

    let empty: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM dm_members d WHERE d.user = ?1
               AND NOT EXISTS (SELECT 1 FROM messages m WHERE m.channel_id = d.channel)",
            [&mia.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(empty, 100);
    let there = |id: &str| -> bool {
        db.query_row(
            "SELECT EXISTS (SELECT 1 FROM channels WHERE id = ?1)",
            [id],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert!(!there(&format!("{:024x}", 0)), "the oldest went");
    assert!(there(&format!("{:024x}", 1)));
    assert!(there(&opened));
    assert!(there(&kept), "one with a message stays");
    let gone_members: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM dm_members WHERE channel = ?1",
            [format!("{:024x}", 0)],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(gone_members, 0);
}

/// R02-9: an action id used again for something else is refused, and uses
/// up none of the day's text.
#[tokio::test]
async fn fix02_a_taken_action_id_costs_no_text() {
    let (_server, mut owner, _, mut others) =
        server_with_args(&["--text-daily-kb=1"], &["Mo"]).await;
    let mut mo = others.pop().unwrap();
    owner
        .acted(json!({"k": "server_update", "invites_by": "member"}))
        .await;
    let id = auth::random_hex::<10>();
    let first = mo.stated(&id, &json!({"k": "invite_create"})).await;
    assert_eq!(first["t"], "acted", "{first}");
    // About 285 bytes each, if they were counted: the third would not fit.
    for uses in 2..6 {
        let other = mo
            .stated(&id, &json!({"k": "invite_create", "max_uses": uses}))
            .await;
        assert_eq!(other["code"], "bad_request", "{other}");
    }
    let next = mo
        .stated(&auth::random_hex::<10>(), &json!({"k": "invite_create"}))
        .await;
    assert_eq!(next["t"], "acted", "{next}");
}

// fix-03: voice. Tests for the December 2026 review's findings on the
// voice requests (docs/review/04-server-voice.md and others); see
// docs/review/fixes/03-server-voice.md.

/// A private voice channel `name` that only `who` may view.
async fn private_voice(owner: &mut Client, name: &str, who: &str) -> String {
    owner
        .acted(json!({"k": "channel_create", "name": name, "kind": "voice"}))
        .await;
    let ready = owner.resynced(|r| channel_named(r, name).is_some()).await;
    let id = channel_named(&ready, name).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    owner
        .acted(json!({"k": "acl_set", "channel": id, "perm": "view",
                      "subjects": [format!("u:{who}")]}))
        .await;
    id
}

/// R04-1 (from verify-06): a moderator's voice mute is kept in the
/// database. Neither leaving and joining again nor a restart lifts it.
#[tokio::test]
async fn a_voice_mute_survives_a_restart() {
    let dir = std::env::temp_dir().join(format!("schatter-test-{}", auth::random_hex::<8>()));
    let server = start_in(dir.clone(), &[]).await;
    let owner_key = new_key();
    let join = Join {
        name: "Olivia",
        claim: Some(&server.claim),
        ..Default::default()
    };
    let (mut owner, ready) = Client::connect(&server, owner_key.clone(), join).await;
    let lounge = channel_id(&ready, "voice");
    let code = owner.invite().await;
    let mia_key = new_key();
    let join = Join {
        name: "Mia",
        invite: Some(&code),
        ..Default::default()
    };
    let (mut mia, verdict) = Client::connect(&server, mia_key.clone(), join).await;
    assert_eq!(verdict["t"], "ready", "{verdict}");
    let offer = include_str!("fixtures/chrome_offer.sdp");

    mia.send(json!({"t": "voice_join", "channel": lounge, "sdp": offer}))
        .await;
    assert_eq!(owner.voice_state_of(&mia.id).await["gagged"], Value::Null);
    owner
        .acted(json!({"k": "voice_mute", "user": mia.id, "on": true}))
        .await;
    assert_eq!(owner.voice_state_of(&mia.id).await["gagged"], true);
    assert_eq!(audited(&mut owner, "voice_mute").await, 1);

    // Out of voice and in again: still muted.
    mia.send(json!({"t": "voice_leave"})).await;
    assert_eq!(owner.voice_state_of(&mia.id).await["channel"], Value::Null);
    mia.send(json!({"t": "voice_join", "channel": lounge, "sdp": offer}))
        .await;
    assert_eq!(owner.voice_state_of(&mia.id).await["gagged"], true);

    // The server restarts (as every update does) on the same data.
    let again = restart_in(&dir, &[]).await;
    let (mut owner, _) = Client::connect(&again, owner_key, Join::default()).await;
    let (mut mia, _) = Client::connect(&again, mia_key, Join::default()).await;
    mia.send(json!({"t": "voice_join", "channel": lounge, "sdp": offer}))
        .await;
    let state = owner.voice_state_of(&mia.id).await;
    assert_eq!(state["channel"], lounge.as_str(), "{state}");
    assert_eq!(audited(&mut owner, "voice_mute").await, 1);
    assert_eq!(
        state["gagged"], true,
        "R04-1: mute lifted by the restart: {state}"
    );
    // Still a mute to lift, and lifting it is heard.
    owner
        .acted(json!({"k": "voice_mute", "user": mia.id, "on": false}))
        .await;
    assert_eq!(owner.voice_state_of(&mia.id).await["gagged"], Value::Null);
    drop(server);
}

/// R04-9, R07-6: a moderator mutes in voice only where they can see, as
/// with `voice_kick`; someone in a hidden channel and someone in none get
/// the same answer. Lifting a mute reaches wherever the member is.
#[tokio::test]
async fn a_moderator_does_not_mute_in_a_voice_channel_they_cannot_see() {
    let (_server, mut owner, ready, mut others) = server_with(&["Mo", "Mia", "Max"]).await;
    let lounge = channel_id(&ready, "voice");
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let mut mo = others.pop().unwrap();
    owner
        .acted(json!({"k": "role", "user": mo.id, "role": "mod"}))
        .await;
    let backroom = private_voice(&mut owner, "backroom", &mia.id).await;
    let offer = include_str!("fixtures/chrome_offer.sdp");
    mia.send(json!({"t": "voice_join", "channel": backroom, "sdp": offer}))
        .await;
    mia.recv_t("voice_answer").await;
    assert_eq!(
        owner.voice_state_of(&mia.id).await["channel"],
        backroom.as_str()
    );

    // Mia in a channel Mo cannot see, and Max in none: the same answer,
    // and nothing happens to her.
    let mute = |user: &str| json!({"k": "voice_mute", "user": user, "on": true});
    assert_eq!(mo.refused(mute(&mia.id)).await, "not_found");
    assert_eq!(mo.refused(mute(&max.id)).await, "not_found");
    mia.expect_no("voice_state").await;
    assert_eq!(audited(&mut owner, "voice_mute").await, 0);

    // In the lounge, which he sees, Mo mutes Max.
    max.send(json!({"t": "voice_join", "channel": lounge, "sdp": offer}))
        .await;
    assert_eq!(mo.voice_state_of(&max.id).await["channel"], lounge.as_str());
    mo.acted(mute(&max.id)).await;
    assert_eq!(mo.voice_state_of(&max.id).await["gagged"], true);

    // An admin mutes Mia; Mo can lift it, as anyone's mute: none is left
    // that cannot be lifted.
    let mia_id = mia.id.clone();
    owner.acted(mute(&mia_id)).await;
    assert_eq!(mia.voice_state_of(&mia_id).await["gagged"], true);
    mo.acted(json!({"k": "voice_mute", "user": mia_id, "on": false}))
        .await;
    assert_eq!(mia.voice_state_of(&mia_id).await["gagged"], Value::Null);
}

/// R04-6: an offer that is not SDP ends no voice connection the member
/// already has, on another device.
#[tokio::test]
async fn a_garbage_offer_does_not_end_the_other_voice_connection() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia"]).await;
    let lounge = channel_id(&ready, "voice");
    let mut mia = others.pop().unwrap();
    let offer = include_str!("fixtures/chrome_offer.sdp");
    mia.send(json!({"t": "voice_join", "channel": lounge, "sdp": offer}))
        .await;
    mia.recv_t("voice_answer").await;
    assert_eq!(
        owner.voice_state_of(&mia.id).await["channel"],
        lounge.as_str()
    );

    let (mut other, _) = again(&server, &mia.key, "Mia").await;
    other
        .send(json!({"t": "voice_join", "channel": lounge, "sdp": "v=0\r\nnot an offer"}))
        .await;
    assert_eq!(other.recv_t("error").await["ref"], "voice_join");
    mia.expect_no("voice_closed").await;
    owner.expect_no("voice_state").await;
}

/// R04-3: starting a share again while it runs (another codec, say)
/// changes nothing anyone sees, and is not announced again.
#[tokio::test]
async fn a_share_started_again_is_not_announced_again() {
    let (_server, mut owner, ready, mut others) = server_with(&["Mia"]).await;
    let lounge = channel_id(&ready, "voice");
    let mut mia = others.pop().unwrap();
    let offer = include_str!("fixtures/chrome_offer.sdp");
    mia.send(json!({"t": "voice_join", "channel": lounge, "sdp": offer}))
        .await;
    mia.recv_t("voice_answer").await;
    assert_eq!(owner.voice_state_of(&mia.id).await["screen"], false);
    mia.send(json!({"t": "screen_start", "audio": true})).await;
    assert_eq!(owner.voice_state_of(&mia.id).await["screen"], true);
    mia.send(json!({"t": "screen_start", "audio": false})).await;
    mia.send(json!({"t": "screen_start", "audio": true})).await;
    owner.expect_no("voice_state").await;
    mia.expect_no("error").await;
    // Stopping is news again.
    mia.send(json!({"t": "screen_stop"})).await;
    assert_eq!(owner.voice_state_of(&mia.id).await["screen"], false);
}

impl Client {
    /// Sends `frame` and returns the error it is answered with.
    async fn refusal_of(&mut self, frame: Value) -> Value {
        self.send(frame).await;
        self.recv_t("error").await
    }
}

/// A share's title (feature `screen_title`) is the sharer's word for what
/// is shown: one short line, set by the connection that shares and nobody
/// else, told once, and gone with the share.
#[tokio::test]
async fn a_share_s_title_is_its_sharer_s_one_short_line() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia", "Max"]).await;
    assert!(
        ready["server"]["features"]
            .as_array()
            .unwrap()
            .contains(&json!("screen_title"))
    );
    let lounge = channel_id(&ready, "voice");
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let title = |title: &str| json!({"t": "screen_title", "title": title});

    // Without a share there is nothing to name: refused by name.
    let refused = mia.refusal_of(title("Factorio")).await;
    assert_eq!(refused["code"], "bad_request", "{refused}");
    assert_eq!(refused["ref"], "screen_title", "{refused}");
    mia.in_voice(&lounge).await;
    max.in_voice(&lounge).await;
    assert_eq!(owner.voice_state_of(&max.id).await["screen"], false);

    // A share starts with its title, trimmed; who sees the channel is told
    // in the one frame that says the share began, and whoever comes later
    // reads it in `ready`.
    mia.send(json!({"t": "screen_start", "audio": false, "title": "  Factorio \u{3000}"}))
        .await;
    let state = owner.voice_state_of(&mia.id).await;
    assert_eq!(state["screen"], true, "{state}");
    assert_eq!(state["title"], "Factorio", "{state}");
    owner.expect_no("voice_state").await;
    let (mut phone, ready) = again(&server, &mia.key, "Mia").await;
    let listed = ready["voice"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["user"] == mia.id.as_str())
        .unwrap();
    assert_eq!(listed["title"], "Factorio", "{listed}");

    // The title that stands tells nobody again, however it is spelt; nor
    // does a share started again while it runs change it.
    mia.send(title(" Factorio ")).await;
    mia.send(json!({"t": "screen_start", "audio": false, "title": "Another"}))
        .await;
    owner.expect_no("voice_state").await;
    mia.expect_no("error").await;

    // Changed, it goes to everyone at once.
    mia.send(title("Satisfactory")).await;
    let state = owner.voice_state_of(&mia.id).await;
    assert_eq!(state["title"], "Satisfactory", "{state}");
    assert_eq!(state["screen"], true, "{state}");

    // It is the share's own connection that names it: not someone else in
    // the channel, and not another device of the same member.
    let refused = max.refusal_of(title("Mine")).await;
    assert_eq!(refused["code"], "bad_request", "{refused}");
    let refused = phone.refusal_of(title("From the phone")).await;
    assert_eq!(refused["code"], "bad_request", "{refused}");
    assert_eq!(refused["ref"], "screen_title", "{refused}");
    owner.expect_no("voice_state").await;

    // Cleared, the state says nothing of a title, as it did before there
    // were any.
    mia.send(title("  ")).await;
    let state = owner.voice_state_of(&mia.id).await;
    assert_eq!(state["screen"], true, "{state}");
    assert_eq!(state["title"], Value::Null, "{state}");
    assert!(state.as_object().unwrap().get("title").is_none(), "{state}");

    // What a client must not make everyone else show: refused, and the
    // share keeps the title it had (none, then the longest there is).
    max.send(json!({"t": "screen_start", "audio": false})).await;
    assert_eq!(owner.voice_state_of(&max.id).await["screen"], true);
    for bad in [
        "x".repeat(65),
        "two\nlines".into(),
        "gpj.\u{202E}exe".into(),
    ] {
        let refused = max.refusal_of(title(&bad)).await;
        assert_eq!(refused["code"], "bad_request", "{bad:?}: {refused}");
        assert_eq!(refused["ref"], "screen_title", "{bad:?}: {refused}");
        // It does not say back what it was sent.
        assert!(!refused["message"].as_str().unwrap().contains("gpj"));
    }
    owner.expect_no("voice_state").await;
    let longest = "🦀".repeat(64);
    max.send(title(&longest)).await;
    assert_eq!(
        owner.voice_state_of(&max.id).await["title"],
        longest.as_str()
    );
    // The same holds for the title a `screen_start` carries, also when the
    // share runs already and the title would not be taken.
    for bad in [
        json!("a\u{2028}b"),
        json!("a\u{2066}b"),
        json!("a\tb"),
        json!("\u{200B}\u{2800}"),
        json!(" ".repeat(257)),
    ] {
        let refused = max
            .refusal_of(json!({"t": "screen_start", "audio": false, "title": bad}))
            .await;
        assert_eq!(refused["code"], "bad_request", "{bad}: {refused}");
        assert_eq!(refused["ref"], "screen_start", "{bad}: {refused}");
    }
    // A title that is no text is no frame of this protocol.
    let refused = max
        .refusal_of(json!({"t": "screen_title", "title": ["Factorio"]}))
        .await;
    assert_eq!(refused["code"], "bad_request", "{refused}");
    owner.expect_no("voice_state").await;
    let (_late, ready) = again(&server, &max.key, "Max").await;
    let listed = ready["voice"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["user"] == max.id.as_str())
        .unwrap();
    assert_eq!(listed["title"], longest.as_str(), "{listed}");

    // Nothing of it is kept: not in the database, not in any file.
    let needle = "Satisfactory".as_bytes();
    let mut dirs = vec![server.dir.clone()];
    let mut read = 0;
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                let bytes = std::fs::read(&path).unwrap();
                assert!(
                    !bytes.windows(needle.len()).any(|w| w == needle),
                    "a title in {}",
                    path.display()
                );
                read += 1;
            }
        }
    }
    assert!(read > 0);
}

/// The title goes when the share does: stopped, taken away by a
/// moderator's mute, left behind with the channel or with the connection.
#[tokio::test]
async fn a_share_s_title_ends_with_the_share() {
    let (server, mut owner, ready, mut others) = server_with(&["Ada"]).await;
    let lounge = channel_id(&ready, "voice");
    let mut ada = others.pop().unwrap();
    let start = |title: &str| json!({"t": "screen_start", "audio": false, "title": title});
    ada.in_voice(&lounge).await;
    assert_eq!(owner.voice_state_of(&ada.id).await["screen"], false);

    // Stopped: the next share starts without the last one's title.
    ada.send(start("One")).await;
    assert_eq!(owner.voice_state_of(&ada.id).await["title"], "One");
    ada.send(json!({"t": "screen_stop"})).await;
    let state = owner.voice_state_of(&ada.id).await;
    assert_eq!(state["screen"], false, "{state}");
    assert_eq!(state["title"], Value::Null, "{state}");
    ada.send(json!({"t": "screen_start", "audio": false})).await;
    let state = owner.voice_state_of(&ada.id).await;
    assert_eq!(state["screen"], true, "{state}");
    assert_eq!(state["title"], Value::Null, "{state}");
    // Taking away a title that is not there tells nobody, in any spelling.
    ada.send(json!({"t": "screen_title", "title": ""})).await;
    ada.send(json!({"t": "screen_title", "title": null})).await;
    ada.send(json!({"t": "screen_title"})).await;
    owner.expect_no("voice_state").await;
    ada.expect_no("error").await;

    // Left: gone with the stay, and not back with the next.
    ada.send(json!({"t": "screen_title", "title": "Two"})).await;
    assert_eq!(owner.voice_state_of(&ada.id).await["title"], "Two");
    ada.send(json!({"t": "voice_leave"})).await;
    let state = owner.voice_state_of(&ada.id).await;
    assert_eq!(state["channel"], Value::Null, "{state}");
    assert_eq!(state["title"], Value::Null, "{state}");
    ada.in_voice(&lounge).await;
    let state = owner.voice_state_of(&ada.id).await;
    assert_eq!(state["screen"], false, "{state}");
    assert_eq!(state["title"], Value::Null, "{state}");

    // A title that cannot be starts no share.
    let refused = ada.refusal_of(start(&"x".repeat(65))).await;
    assert_eq!(refused["code"], "bad_request", "{refused}");
    assert_eq!(refused["ref"], "screen_start", "{refused}");
    owner.expect_no("voice_state").await;

    // Muted by a moderator: the share ends in the frame that tells of the
    // mute, its title with it, and a silenced member names nothing.
    ada.send(start("Three")).await;
    assert_eq!(owner.voice_state_of(&ada.id).await["title"], "Three");
    owner
        .acted(json!({"k": "voice_mute", "user": ada.id, "on": true}))
        .await;
    let state = owner.voice_state_of(&ada.id).await;
    assert_eq!(state["screen"], false, "{state}");
    assert_eq!(state["gagged"], true, "{state}");
    assert_eq!(state["title"], Value::Null, "{state}");
    let refused = ada
        .refusal_of(json!({"t": "screen_title", "title": "Four"}))
        .await;
    assert_eq!(refused["code"], "forbidden", "{refused}");
    assert_eq!(refused["ref"], "screen_title", "{refused}");
    owner
        .acted(json!({"k": "voice_mute", "user": ada.id, "on": false}))
        .await;
    assert_eq!(owner.voice_state_of(&ada.id).await["gagged"], Value::Null);
    owner.expect_no("voice_state").await;

    // Disconnected: nobody is left in voice, with or without a title.
    ada.send(start("Five")).await;
    assert_eq!(owner.voice_state_of(&ada.id).await["title"], "Five");
    let (key, id) = (ada.key.clone(), ada.id.clone());
    drop(ada);
    let state = owner.voice_state_of(&id).await;
    assert_eq!(state["channel"], Value::Null, "{state}");
    assert_eq!(state["title"], Value::Null, "{state}");
    let (_back, ready) = again(&server, &key, "Ada").await;
    assert_eq!(ready["voice"], json!([]), "{}", ready["voice"]);
}

/// Each change of a title goes to everyone who sees the channel, so it
/// draws on a budget of the member's that a second connection does not
/// refill.
#[tokio::test]
async fn a_share_s_title_changes_only_so_often() {
    let (server, mut owner, ready, mut others) = server_with(&["Mo"]).await;
    let lounge = channel_id(&ready, "voice");
    let mut mo = others.pop().unwrap();
    mo.in_voice(&lounge).await;
    assert_eq!(owner.voice_state_of(&mo.id).await["screen"], false);
    mo.send(json!({"t": "screen_start", "audio": false})).await;
    assert_eq!(owner.voice_state_of(&mo.id).await["screen"], true);

    for n in 0..40 {
        mo.send(json!({"t": "screen_title", "title": format!("Ticker {n}")}))
            .await;
    }
    mo.send(json!({"t": "expect_no_fence"})).await;
    let mut limited = 0;
    loop {
        let frame = mo.recv().await;
        if frame["t"] != "error" {
            continue;
        }
        if frame["code"] != "rate_limited" {
            break;
        }
        assert_eq!(frame["ref"], "screen_title", "{frame}");
        limited += 1;
    }
    // Five at once, and one more for every five seconds this took.
    assert!((30..=35).contains(&limited), "{limited} of 40 refused");
    // The others were told of those that passed, and of no more.
    owner.send(json!({"t": "expect_no_fence"})).await;
    let mut told = 0;
    loop {
        let frame = owner.recv().await;
        if frame["t"] == "error" {
            break;
        }
        if frame["t"] == "voice_state" {
            told += 1;
        }
    }
    assert_eq!(told, 40 - limited);

    // Another connection of the same member has the same budget.
    let (mut second, _) = again(&server, &mo.key, "Mo").await;
    let mut refused = 0;
    for n in 0..3 {
        let answer = second
            .refusal_of(json!({"t": "screen_title", "title": format!("Again {n}")}))
            .await;
        if answer["code"] == "rate_limited" {
            refused += 1;
        }
    }
    assert!(refused >= 2, "a new connection had a full budget");
}

/// The head of a JPEG that states this size, and `len` bytes in all: as
/// much of a camera's still as a server looks at.
fn still(width: u16, height: u16, len: usize) -> Vec<u8> {
    let mut file = vec![0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, 0xc0, 0, 11, 8];
    file.extend(height.to_be_bytes());
    file.extend(width.to_be_bytes());
    file.extend([1, 1, 0x11, 0]);
    file.resize(len.max(file.len()), 0);
    file
}

fn snap(data: &[u8]) -> Value {
    json!({"t": "camera_snap", "data": b64(data)})
}

fn watch_camera(user: &str, on: bool) -> Value {
    json!({"t": "watch", "user": user, "kind": "camera", "on": on})
}

/// A camera (feature `camera`) is told to everyone who sees the channel,
/// its stills to those in the call and to nobody else, its picture to who
/// asks; and with the camera all of it is over.
#[tokio::test]
async fn a_camera_shows_stills_to_the_call_and_itself_to_who_asks() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia", "Max", "Ada"]).await;
    let info = &ready["server"];
    assert!(lists(info, "camera"));
    assert_eq!(info["limits"]["camera_kbit"], 2500);
    assert_eq!(info["limits"]["still_side"], 320);
    let lounge = channel_id(&ready, "voice");
    let mut ada = others.pop().unwrap();
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    mia.in_voice(&lounge).await;
    max.in_voice(&lounge).await;

    mia.send(json!({"t": "camera_start"})).await;
    let state = owner.voice_state_of(&mia.id).await;
    // Mia came, Max came, then the camera: the first of hers says nothing
    // of one, as before there were any.
    assert_eq!(state["camera"], Value::Null, "{state}");
    let state = owner.voice_state_of(&mia.id).await;
    assert_eq!(state["camera"], true, "{state}");
    assert_eq!(state["screen"], false, "{state}");
    let offer = mia.recv_t("voice_offer").await;
    assert!(offer["camera"]["video"].is_string(), "{offer}");
    assert_eq!(offer["screen"], Value::Null, "{offer}");
    // Started again (another codec), it is no news.
    mia.send(json!({"t": "camera_start"})).await;
    owner.expect_no("voice_state").await;

    // A still goes to the others in the call as it was sent, not back, and
    // not to who only sees the channel.
    let first = still(320, 180, 32 * 1024);
    mia.send(snap(&first)).await;
    let shown = max.recv_t("camera_snap").await;
    assert_eq!(shown["user"], mia.id.as_str());
    assert_eq!(unb64(&shown["data"]), first);
    owner.expect_no("camera_snap").await;
    mia.expect_no("camera_snap").await;
    // The same again is told to nobody; an upright one is one too.
    mia.send(snap(&first)).await;
    max.expect_no("camera_snap").await;
    let second = still(180, 320, 900);
    mia.send(snap(&second)).await;
    assert_eq!(unb64(&max.recv_t("camera_snap").await["data"]), second);

    // Whoever joins gets the latest there is, once.
    // It may come before the answer to the join: every frame from the join on
    // counts, up to the answer to something asked after that.
    let offer = include_str!("fixtures/chrome_offer.sdp");
    ada.send(json!({"t": "voice_join", "channel": lounge, "sdp": offer}))
        .await;
    let mut got = Vec::new();
    loop {
        let frame = ada.recv().await;
        match frame["t"].as_str() {
            Some("camera_snap") => {
                assert_eq!(frame["user"], mia.id.as_str());
                got.push(unb64(&frame["data"]));
            }
            Some("voice_answer") => ada.send(json!({"t": "expect_no_fence"})).await,
            Some("error") => break,
            _ => {}
        }
    }
    assert_eq!(got, [second]);

    // Watched and not, for all to see; asking twice is no news.
    max.send(watch_camera(&mia.id, true)).await;
    let state = max.voice_state_of(&mia.id).await;
    assert_eq!(state["camera_viewers"], json!([max.id]), "{state}");
    assert_eq!(state["viewers"], Value::Null, "{state}");
    max.send(watch_camera(&mia.id, true)).await;
    max.expect_no("voice_state").await;
    max.send(watch_camera(&mia.id, false)).await;
    let state = max.voice_state_of(&mia.id).await;
    assert_eq!(state["camera_viewers"], Value::Null, "{state}");
    // The general way to ask works for a screen as `screen_watch` does.
    mia.send(json!({"t": "screen_start", "audio": false})).await;
    let state = max.voice_state_of(&mia.id).await;
    assert!(
        state["screen"] == true && state["camera"] == true,
        "{state}"
    );
    max.send(json!({"t": "watch", "user": mia.id, "kind": "screen", "on": true}))
        .await;
    let state = max.voice_state_of(&mia.id).await;
    assert_eq!(state["viewers"], json!([max.id]), "{state}");

    // The camera goes off: the screen stays, and whoever joins now is shown
    // no still of a camera that is not on.
    max.send(watch_camera(&mia.id, true)).await;
    max.voice_state_of(&mia.id).await;
    mia.send(json!({"t": "camera_stop"})).await;
    let state = max.voice_state_of(&mia.id).await;
    assert_eq!(state["camera"], Value::Null, "{state}");
    assert_eq!(state["camera_viewers"], Value::Null, "{state}");
    assert_eq!(state["viewers"], json!([max.id]), "{state}");
    mia.send(json!({"t": "camera_stop"})).await;
    max.expect_no("voice_state").await;
    owner.in_voice(&lounge).await;
    owner.expect_no("camera_snap").await;

    // Leaving ends it, still and all.
    max.send(json!({"t": "camera_start"})).await;
    assert_eq!(mia.voice_state_of(&max.id).await["screen"], false);
    max.send(snap(&still(16, 9, 0))).await;
    mia.recv_t("camera_snap").await;
    max.send(json!({"t": "voice_leave"})).await;
    assert_eq!(mia.voice_state_of(&max.id).await["channel"], Value::Null);
    let (mut late, ready) = again(&server, &max.key, "Max").await;
    let listed = ready["voice"].as_array().unwrap();
    assert!(listed.iter().all(|v| v["camera"].is_null()), "{listed:?}");
    late.in_voice(&lounge).await;
    late.expect_no("camera_snap").await;
}

/// What a hostile client tries with a camera: stills that are none, too
/// large or of no camera, and watching what is not there.
#[tokio::test]
async fn a_camera_s_stills_and_watchers_are_held_to_their_form() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia", "Max"]).await;
    let lounge = channel_id(&ready, "voice");
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let fine = still(320, 180, 900);

    // Not in a call.
    let refused = mia.refusal_of(json!({"t": "camera_start"})).await;
    assert_eq!(refused["code"], "bad_request", "{refused}");
    assert_eq!(refused["ref"], "camera_start", "{refused}");
    mia.in_voice(&lounge).await;
    max.in_voice(&lounge).await;
    // No camera on: a still of nothing.
    let refused = mia.refusal_of(snap(&fine)).await;
    assert_eq!(refused["code"], "bad_request", "{refused}");
    assert_eq!(refused["ref"], "camera_snap", "{refused}");
    // Nor of another device of the same member, whose camera it is not.
    mia.send(json!({"t": "camera_start"})).await;
    let (mut phone, _) = again(&server, &mia.key, "Mia").await;
    let refused = phone.refusal_of(snap(&fine)).await;
    assert_eq!(refused["code"], "bad_request", "{refused}");

    // Each on a connection and a budget of its own would be tedious: the
    // form is looked at after the budget, which has room for three, and
    // two of Mia's are gone. So Max shows the rest, twice three.
    max.send(json!({"t": "camera_start"})).await;
    for bad in [
        b64(&png(64, 64)),
        b64(&still(320, 180, 32 * 1024 + 1)),
        b64(&still(321, 180, 0)),
    ] {
        let refused = max
            .refusal_of(json!({"t": "camera_snap", "data": bad}))
            .await;
        assert_eq!(refused["code"], "bad_request", "{refused}");
        assert_eq!(refused["ref"], "camera_snap", "{refused}");
    }
    owner.in_voice(&lounge).await;
    owner.send(json!({"t": "camera_start"})).await;
    for bad in [
        // Not base64, not in its one spelling, and nothing at all.
        "/9j/ 4AA".to_owned(),
        b64(&fine).trim_end_matches('=').to_owned() + "====",
        String::new(),
    ] {
        let refused = owner
            .refusal_of(json!({"t": "camera_snap", "data": bad}))
            .await;
        assert_eq!(refused["code"], "bad_request", "{refused}");
    }
    let refused = owner.refusal_of(snap(&fine)).await;
    assert_eq!(refused["code"], "rate_limited", "{refused}");
    assert_eq!(refused["ref"], "camera_snap", "{refused}");
    mia.expect_no("camera_snap").await;

    // Whoever is not in the call, oneself and a kind there is not.
    let nobody = "f".repeat(64);
    for user in [nobody, max.id.clone()] {
        let refused = max.refusal_of(watch_camera(&user, true)).await;
        assert_eq!(refused["code"], "not_found", "{refused}");
        assert_eq!(refused["ref"], user.as_str(), "{refused}");
    }
    let refused = max
        .refusal_of(json!({"t": "watch", "user": mia.id, "kind": "thoughts", "on": true}))
        .await;
    assert_eq!(refused["code"], "bad_request", "{refused}");
    // Closing what one does not watch is nothing.
    max.send(watch_camera(&mia.id, false)).await;
    max.expect_no("error").await;
}

/// A picture in several sizes (feature `simulcast`): offered only to who
/// says that they can send them, which of them are looked at is told to
/// them alone, and choosing one is news to nobody.
#[tokio::test]
async fn who_sends_several_sizes_is_told_which_are_looked_at() {
    let (_server, mut owner, ready, mut others) = server_with(&["Mia", "Max"]).await;
    assert!(lists(&ready["server"], "simulcast"));
    let lounge = channel_id(&ready, "voice");
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    mia.in_voice(&lounge).await;
    max.in_voice(&lounge).await;

    // As a client asks that knows of none: nothing it could not read.
    mia.send(json!({"t": "camera_start"})).await;
    let offer = mia.recv_t("voice_offer").await;
    assert!(!offer["sdp"].as_str().unwrap().contains("simulcast"));
    mia.expect_no("layers_wanted").await;
    mia.send(json!({"t": "camera_stop"})).await;
    loop {
        if owner.voice_state_of(&mia.id).await["camera"] == true {
            break;
        }
    }
    assert_eq!(owner.voice_state_of(&mia.id).await["camera"], Value::Null);

    // Max offers what he can; without a viewer that is the high one alone.
    let wanted = |of: &mut Value| (of["kind"].take(), of["layers"].take());
    max.send(json!({"t": "screen_start", "audio": false, "layers": ["l", "h"]}))
        .await;
    let mut first = max.recv_t("layers_wanted").await;
    assert_eq!(wanted(&mut first), (json!("screen"), json!(["h"])));
    let offer = max.recv_t("voice_offer").await;
    let sdp = offer["sdp"].as_str().unwrap();
    assert!(sdp.contains("a=simulcast:recv l;h"), "{sdp}");

    let sharer = max.id.clone();
    let look = |layer: &str| json!({"t": "watch", "user": sharer, "kind": "screen", "on": true, "layer": layer});
    mia.send(look("l")).await;
    let mut now = max.recv_t("layers_wanted").await;
    assert_eq!(wanted(&mut now), (json!("screen"), json!(["l"])));
    loop {
        let state = owner.voice_state_of(&max.id).await;
        if state["viewers"] == json!([mia.id]) {
            break;
        }
    }
    // Who watches is told what their own line loses, and nobody else is.
    assert_eq!(mia.recv_t("line").await["lost"], 0);
    max.expect_no("line").await;
    // Another size is another wish of the same viewer: nobody hears of it
    // but the one who sends it. A screen has no middle one, so who asks for
    // that is sent the high one.
    mia.send(look("m")).await;
    let mut now = max.recv_t("layers_wanted").await;
    assert_eq!(wanted(&mut now), (json!("screen"), json!(["l", "h"])));
    mia.send(look("h")).await;
    owner.expect_no("voice_state").await;
    mia.expect_no("layers_wanted").await;
    max.expect_no("layers_wanted").await;
}

/// Sizes there are not, twice the same, and none: refused before anything
/// is started, and a watch of one that is none changes nothing.
#[tokio::test]
async fn sizes_that_are_none_are_refused() {
    let (_server, _owner, ready, mut others) = server_with(&["Mia", "Max"]).await;
    let lounge = channel_id(&ready, "voice");
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    mia.in_voice(&lounge).await;
    max.in_voice(&lounge).await;
    for layers in [
        json!([]),
        json!(["l"]),
        json!(["h", "h"]),
        json!(["h", "xl"]),
        json!("h"),
        json!([["h"]]),
        json!(vec!["h"; 5000]),
    ] {
        let refused = mia
            .refusal_of(json!({"t": "camera_start", "layers": layers}))
            .await;
        assert_eq!(refused["code"], "bad_request", "{refused}");
    }
    // What a line loses is measured here, and not a client's to say.
    let refused = mia.refusal_of(json!({"t": "line", "lost": 100})).await;
    assert_eq!(refused["code"], "bad_request", "{refused}");
    let refused = max
        .refusal_of(json!({"t": "screen_start", "layers": ["l", "m", "h"]}))
        .await;
    assert_eq!(refused["code"], "bad_request", "{refused}");
    assert_eq!(refused["ref"], "screen_start", "{refused}");
    max.send(json!({"t": "camera_start", "layers": ["h"]}))
        .await;
    let offer = max.recv_t("voice_offer").await;
    // One size is a picture like any other.
    assert!(!offer["sdp"].as_str().unwrap().contains("simulcast"));
    loop {
        if mia.voice_state_of(&max.id).await["camera"] == true {
            break;
        }
    }
    for layer in [json!("auto"), json!("H"), json!(1), json!(["h"])] {
        let refused = mia
            .refusal_of(
                json!({"t": "watch", "user": max.id, "kind": "camera", "on": true, "layer": layer}),
            )
            .await;
        assert_eq!(refused["code"], "bad_request", "{refused}");
    }
    mia.expect_no("voice_state").await;
}

/// What a client calls its join comes back with all that is said of it, and
/// tells the call of one device from that of another; it goes to nobody else,
/// and is held to its form.
#[tokio::test]
async fn a_call_is_told_by_the_name_its_client_gave_it() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia", "Max"]).await;
    assert!(ready["server"]["features"].to_string().contains("\"call\""));
    let lounge = channel_id(&ready, "voice");
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let offer = include_str!("fixtures/chrome_offer.sdp");
    let join =
        |call: Value| json!({"t": "voice_join", "channel": lounge, "sdp": offer, "call": call});
    for bad in [
        json!(""),
        json!("short"),
        json!("a".repeat(41)),
        json!("a".repeat(100_000)),
        json!("not/an/id/at/all/no"),
        json!("aaaaaaaaaaaaaaa\n"),
        json!(1234567890123456u64),
        json!(["aaaaaaaaaaaaaaaaaaaa"]),
    ] {
        let refused = mia.refusal_of(join(bad.clone())).await;
        assert_eq!(refused["code"], "bad_request", "{refused}");
        assert_eq!(refused["call"], Value::Null, "{refused}");
    }
    // A refusal says of which join it is.
    let mut nowhere = join(json!("a".repeat(40)));
    nowhere["channel"] = json!("nowhere");
    let refused = mia.refusal_of(nowhere).await;
    assert_eq!(refused["ref"], "voice_join", "{refused}");
    assert_eq!(refused["call"], "a".repeat(40), "{refused}");
    assert_eq!(again(&server, &mia.key, "Mia").await.1["call"], Value::Null);

    let (first, second) = ("a".repeat(16), "B7".repeat(20));
    max.in_voice(&lounge).await;
    mia.send(join(json!(first))).await;
    assert_eq!(mia.recv_t("voice_answer").await["call"], first);
    let state = max.voice_state_of(&mia.id).await;
    assert!(!state.to_string().contains(&first), "{state}");
    // Max, who called his nothing, is answered as before.
    max.send(json!({"t": "voice_leave"})).await;
    max.send(json!({"t": "voice_join", "channel": lounge, "sdp": offer}))
        .await;
    assert_eq!(max.recv_t("voice_answer").await["call"], Value::Null);
    // She comes back on another connection: the call there is her own.
    let (mut phone, ready) = again(&server, &mia.key, "Mia").await;
    assert_eq!(ready["call"], first);
    let of_max = again(&server, &max.key, "Max").await.1;
    assert_eq!(of_max["call"], Value::Null);
    phone.send(join(json!(second))).await;
    assert_eq!(phone.recv_t("voice_answer").await["call"], second);
    let closed = mia.recv_t("voice_closed").await;
    assert_eq!(
        (&closed["reason"], &closed["call"]),
        (&json!("moved"), &json!(first))
    );
    assert_eq!(again(&server, &mia.key, "Mia").await.1["call"], second);
    owner
        .acted(json!({"k": "voice_kick", "user": mia.id}))
        .await;
    let closed = phone.recv_t("voice_closed").await;
    assert_eq!(
        (&closed["reason"], &closed["call"]),
        (&json!("kicked"), &json!(second))
    );
    assert_eq!(again(&server, &mia.key, "Mia").await.1["call"], Value::Null);
}

/// Silenced or without the `share` permission, nobody shows their camera;
/// one that is on ends in the frame that says why.
#[tokio::test]
async fn a_camera_ends_when_its_owner_is_silenced() {
    let (_server, mut owner, ready, mut others) = server_with(&["Mia", "Max"]).await;
    let lounge = channel_id(&ready, "voice");
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    max.in_voice(&lounge).await;
    mia.in_voice(&lounge).await;
    assert_eq!(max.voice_state_of(&mia.id).await["camera"], Value::Null);
    let start = || json!({"t": "camera_start"});
    let mute = |on: bool, user: &str| json!({"k": "voice_mute", "user": user, "on": on});
    let share = |subjects: Value| json!({"k": "acl_set", "channel": lounge, "perm": "share", "subjects": subjects});

    mia.send(start()).await;
    assert_eq!(max.voice_state_of(&mia.id).await["camera"], true);
    mia.send(json!({"t": "screen_start", "audio": false})).await;
    assert_eq!(max.voice_state_of(&mia.id).await["screen"], true);
    owner.acted(mute(true, &mia.id)).await;
    let state = max.voice_state_of(&mia.id).await;
    assert_eq!(state["gagged"], true, "{state}");
    assert_eq!(state["camera"], Value::Null, "{state}");
    assert_eq!(state["screen"], false, "{state}");
    max.expect_no("voice_state").await;
    for frame in [start(), snap(&still(320, 180, 900))] {
        let refused = mia.refusal_of(frame).await;
        assert_eq!(refused["code"], "forbidden", "{refused}");
    }
    owner.acted(mute(false, &mia.id)).await;
    assert_eq!(max.voice_state_of(&mia.id).await["gagged"], Value::Null);

    // The channel lets her share no more: the camera ends, she stays.
    mia.send(start()).await;
    assert_eq!(max.voice_state_of(&mia.id).await["camera"], true);
    owner.acted(share(json!([format!("u:{}", max.id)]))).await;
    let state = max.voice_state_of(&mia.id).await;
    assert_eq!(state["camera"], Value::Null, "{state}");
    assert_eq!(state["listen_only"], Value::Null, "{state}");
    assert_eq!(state["channel"], lounge.as_str(), "{state}");
    assert_eq!(mia.refusal_of(start()).await["code"], "forbidden");
    max.send(start()).await;
    loop {
        if mia.voice_state_of(&max.id).await["camera"] == true {
            break;
        }
    }
}

/// What one channel shows at a time has an end, screens and cameras taken
/// together: each is sent on to all who watch it.
#[tokio::test]
async fn a_channel_shows_only_so_many_videos() {
    let (_server, _owner, ready, mut others) = server_with_args(
        &["--max-video-publishers=2", "--camera-max-mbit=1.5"],
        &["Mia", "Max"],
    )
    .await;
    assert_eq!(ready["server"]["limits"]["camera_kbit"], 1500);
    let lounge = channel_id(&ready, "voice");
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    mia.in_voice(&lounge).await;
    max.in_voice(&lounge).await;
    mia.send(json!({"t": "camera_start"})).await;
    mia.send(json!({"t": "screen_start", "audio": false})).await;
    loop {
        let state = max.voice_state_of(&mia.id).await;
        if state["screen"] == true && state["camera"] == true {
            break;
        }
    }
    for (frame, name) in [
        (json!({"t": "camera_start"}), "camera_start"),
        (json!({"t": "screen_start", "audio": false}), "screen_start"),
    ] {
        let refused = max.refusal_of(frame).await;
        assert_eq!(refused["code"], "full", "{refused}");
        assert_eq!(refused["ref"], name, "{refused}");
    }
    // What runs may start again.
    mia.send(json!({"t": "camera_start"})).await;
    mia.expect_no("error").await;
    // One ends, another may.
    mia.send(json!({"t": "screen_stop"})).await;
    max.voice_state_of(&mia.id).await;
    max.send(json!({"t": "camera_start"})).await;
    max.expect_no("error").await;
}

/// R07-2: who sees the voice channel someone leaves, and not the one they
/// move to, is told that they left; who sees both, that they moved.
#[tokio::test]
async fn moving_between_voice_channels_tells_the_old_channel() {
    let (_server, mut owner, ready, mut others) = server_with(&["Mia", "Max"]).await;
    let lounge = channel_id(&ready, "voice");
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let backroom = private_voice(&mut owner, "backroom", &mia.id).await;
    let offer = include_str!("fixtures/chrome_offer.sdp");
    mia.send(json!({"t": "voice_join", "channel": lounge, "sdp": offer}))
        .await;
    assert_eq!(
        max.voice_state_of(&mia.id).await["channel"],
        lounge.as_str()
    );
    assert_eq!(
        owner.voice_state_of(&mia.id).await["channel"],
        lounge.as_str()
    );

    mia.send(json!({"t": "voice_join", "channel": backroom, "sdp": offer}))
        .await;
    let state = max.voice_state_of(&mia.id).await;
    assert_eq!(state["channel"], Value::Null, "{state}");
    // The owner sees both: one frame, the move.
    let state = owner.voice_state_of(&mia.id).await;
    assert_eq!(state["channel"], backroom.as_str(), "{state}");
    owner.expect_no("voice_state").await;
    max.expect_no("voice_state").await;
}

/// R07-9: a member who leaves the server is out of voice at once: the
/// others hear of it before, or with, the news that they are gone.
#[tokio::test]
async fn leaving_ends_voice_at_once() {
    let (_server, mut owner, ready, mut others) = server_with(&["Mia"]).await;
    let lounge = channel_id(&ready, "voice");
    let mut mia = others.pop().unwrap();
    let offer = include_str!("fixtures/chrome_offer.sdp");
    mia.send(json!({"t": "voice_join", "channel": lounge, "sdp": offer}))
        .await;
    mia.recv_t("voice_answer").await;
    assert_eq!(
        owner.voice_state_of(&mia.id).await["channel"],
        lounge.as_str()
    );

    mia.act(json!({"k": "leave"})).await;
    let mut left_voice = false;
    loop {
        let frame = owner.recv().await;
        if frame["t"] == "voice_state" && frame["state"]["user"] == mia.id.as_str() {
            assert_eq!(frame["state"]["channel"], Value::Null, "{frame}");
            left_voice = true;
        }
        if frame["t"] == "member" && frame["member"]["id"] == mia.id.as_str() {
            assert_eq!(frame["member"]["gone"], true, "{frame}");
            break;
        }
    }
    assert!(left_voice, "still in voice when she was gone");
}

/// R24-3: joining the voice channel one is in again, as one was, tells
/// nobody anything new.
#[tokio::test]
async fn joining_the_same_voice_channel_again_tells_nobody() {
    let (_server, mut owner, ready, mut others) = server_with(&["Mia"]).await;
    let lounge = channel_id(&ready, "voice");
    let mut mia = others.pop().unwrap();
    let offer = include_str!("fixtures/chrome_offer.sdp");
    let join = json!({"t": "voice_join", "channel": lounge, "sdp": offer});
    mia.send(join.clone()).await;
    mia.recv_t("voice_answer").await;
    assert_eq!(
        owner.voice_state_of(&mia.id).await["channel"],
        lounge.as_str()
    );
    mia.send(join.clone()).await;
    mia.recv_t("voice_answer").await;
    owner.expect_no("voice_state").await;

    // Muted, a join again is news: a fresh stay is not muted.
    mia.send(json!({"t": "voice_state", "muted": true, "deafened": false}))
        .await;
    assert_eq!(owner.voice_state_of(&mia.id).await["muted"], true);
    mia.send(join).await;
    assert_eq!(owner.voice_state_of(&mia.id).await["muted"], false);
}

/// R04-7: when the `ready` of one member cannot be read, voice is still
/// brought in line with what the database says for everyone else.
#[tokio::test]
async fn one_unreadable_member_does_not_keep_others_in_voice() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia", "Max"]).await;
    let lounge = channel_id(&ready, "voice");
    let mut max = others.pop().unwrap();
    let mia = others.pop().unwrap();
    let offer = include_str!("fixtures/chrome_offer.sdp");
    max.send(json!({"t": "voice_join", "channel": lounge, "sdp": offer}))
        .await;
    max.recv_t("voice_answer").await;

    // Mia, online, has a row the server cannot read.
    database(&server)
        .execute(
            "UPDATE users SET muted_until = 'garbled' WHERE id = ?1",
            [&mia.id],
        )
        .unwrap();
    // Max may no longer see the lounge.
    owner
        .act(json!({"k": "acl_set", "channel": lounge, "perm": "view",
                    "subjects": [format!("u:{}", owner.id)]}))
        .await;
    assert_eq!(max.recv_t("voice_closed").await["reason"], "no_access");
}

// fix-04: server files, HTTP details, small server items.

/// R21-1: an error about a frame that is not one says where and what kind
/// of wrong, and quotes nothing of it: no unknown kind, no string of the
/// wrong type, none of the direction marks someone put there.
#[tokio::test]
async fn a_malformed_frame_is_answered_without_its_text() {
    let (_server, mut owner, _, _) = server_with(&[]).await;
    let planted = format!("\u{202e}{}", "planted".repeat(40));
    for frame in [
        json!({"t": planted}),
        json!({"t": "file_begin", "id": "fileidfileidfile1", "channel": "c",
               "size": planted, "sha256": "00"}),
        json!({"t": "read", "channel": [planted]}),
    ] {
        owner.send(frame).await;
        let (code, message) = owner.error().await;
        assert_eq!(code, "bad_request");
        assert!(message.starts_with("Malformed message"), "{message}");
        assert!(!message.contains("planted"), "{message}");
        assert!(!message.contains('\u{202e}'), "{message}");
    }
    // Not JSON at all.
    owner
        .ws
        .send(Message::Text("{\"t\": planted".into()))
        .await
        .unwrap();
    let (code, message) = owner.error().await;
    assert_eq!(code, "bad_request");
    assert!(!message.contains("planted"), "{message}");
}

/// R13-1, the server's half (`verify/01-soundboard/` on its branch): an
/// MP4 whose `lpcm` entry claims 2^32 - 1 frames a packet makes the native
/// client ask for 64 GiB when it is played, and is refused; the same file
/// with one frame a packet is taken.
#[tokio::test]
async fn a_sound_that_asks_a_decoder_for_too_much_is_refused() {
    let bomb = include_bytes!("fixtures/lpcm-v2-fpp-max.mp4");
    let fine = include_bytes!("fixtures/lpcm-v2-fpp-1.mp4");
    let (_server, mut owner, _, mut others) = server_with(&["Mia"]).await;
    let mut mia = others.pop().unwrap();
    let add = |name: &str, file: &[u8]| json!({"t": "sound_add", "name": name, "color": "#aa3355", "role": "member", "data": b64(file)});
    owner.send(add("Bomb", bomb)).await;
    assert_eq!(owner.error().await.0, "bad_request");
    // A file whose boxes do not fit together is not a sound either.
    let mut cut = fine.to_vec();
    cut.truncate(fine.len() - 3);
    owner.send(add("Cut", &cut)).await;
    assert_eq!(owner.error().await.0, "bad_request");
    owner.send(add("Fine", fine)).await;
    let ready = mia
        .resynced(|r| r["soundboard"]["sounds"][0].is_object())
        .await;
    let sounds = ready["soundboard"]["sounds"].as_array().unwrap();
    assert_eq!(sounds.len(), 1, "{sounds:?}");
    assert_eq!(sounds[0]["name"], "Fine");
}

/// R2-18-1: a WebM or a WAV that states lengths the file does not hold
/// makes a reader that believes them ask for a terabyte, which ends the
/// native client of everyone who presses the pad. Such a file is not taken
/// as a sound; the honest ones are.
#[tokio::test]
async fn a_sound_that_states_more_than_it_holds_is_refused() {
    let (_server, mut owner, _, mut others) = server_with(&["Mia"]).await;
    let mut mia = others.pop().unwrap();
    let add = |name: &str, file: &[u8]| json!({"t": "sound_add", "name": name, "color": "#aa3355", "role": "member", "data": b64(file)});

    // A WebM: a segment of no stated length, in it a track list, an entry
    // and a codec name that claim 2^42, 2^41 and 2^40 bytes.
    let claiming = |id: &[u8], bits: u32, body: &[u8]| {
        let mut out = id.to_vec();
        out.push(0x01);
        out.extend_from_slice(&(1u64 << bits).to_be_bytes()[1..]);
        out.extend_from_slice(body);
        out
    };
    let mut webm = vec![0x1a, 0x45, 0xdf, 0xa3, 0x87, 0x42, 0x82, 0x84];
    webm.extend_from_slice(b"webm");
    webm.extend_from_slice(&[0x18, 0x53, 0x80, 0x67, 0xff]);
    webm.extend_from_slice(&claiming(
        &[0x16, 0x54, 0xae, 0x6b],
        42,
        &claiming(&[0xae], 41, &claiming(&[0x86], 40, b"")),
    ));
    webm.resize(4096, 0);
    owner.send(add("Webm", &webm)).await;
    assert_eq!(owner.error().await.0, "bad_request");

    // A WAV: a tag of four gigabytes in a list of twelve bytes.
    let mut wav = b"RIFF\x40\0\0\0WAVEfmt \x10\0\0\0".to_vec();
    wav.extend_from_slice(&[1, 0, 1, 0, 0x44, 0xac, 0, 0, 0x88, 0x58, 1, 0, 2, 0, 16, 0]);
    let samples = b"data\x04\0\0\0\0\0\0\0";
    let mut bomb = wav.clone();
    bomb.extend_from_slice(b"LIST\x0c\0\0\0INFOINAM\xf0\xff\xff\xff");
    bomb.extend_from_slice(samples);
    owner.send(add("Wav", &bomb)).await;
    assert_eq!(owner.error().await.0, "bad_request");

    // The honest ones are taken: a WAV, and WebM as an encoder and as a
    // recording write it.
    wav.extend_from_slice(samples);
    owner.send(add("Wav", &wav)).await;
    owner
        .send(add("Opus", include_bytes!("fixtures/tone-opus.webm")))
        .await;
    owner
        .send(add("Live", include_bytes!("fixtures/tone-opus-live.webm")))
        .await;
    let ready = mia
        .resynced(|r| r["soundboard"]["sounds"][2].is_object())
        .await;
    let sounds = ready["soundboard"]["sounds"].as_array().unwrap();
    let names: Vec<&str> = sounds.iter().filter_map(|s| s["name"].as_str()).collect();
    assert_eq!(names.len(), 3, "{names:?}");
    for name in ["Wav", "Opus", "Live"] {
        assert!(names.contains(&name), "{names:?}");
    }
}

/// R06-6, R06-10: a download is saved under the name it was attached as
/// in a channel the member may see, not the one in the address, and a
/// browser keeps it for minutes, not a year.
#[tokio::test]
async fn a_download_is_named_as_it_was_attached() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia", "Max"]).await;
    let max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let text = channel_id(&ready, "text");
    owner
        .acted(json!({"k": "channel_create", "name": "secret", "kind": "text"}))
        .await;
    let ready = owner
        .resynced(|r| {
            r["channels"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["name"] == "secret")
        })
        .await;
    let secret = channel_named(&ready, "secret").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    owner
        .acted(json!({"k": "acl_set", "channel": secret, "perm": "view",
                      "subjects": [format!("u:{}", mia.id)]}))
        .await;
    let (_max2, r) = again(&server, &max.key, "Max").await;
    let max_key = r["file_key"].as_str().unwrap().to_owned();

    let picture = png(30, 30);
    let h = mia.upload(&server, &text, &picture).await;
    let meta =
        |name: &str| json!({"files": [{"h": h, "n": name, "s": picture.len(), "m": "image/png"}]});
    let sent = mia
        .send_meta(&text, "namedpicture0001", "", &meta("p.png"))
        .await;
    assert_eq!(sent["t"], "message", "{sent}");
    // The same bytes again, later, where Max cannot look.
    let h2 = mia.upload(&server, &secret, &picture).await;
    assert_eq!(h, h2);
    let sent = mia
        .send_meta(&secret, "namedpicture0002", "", &meta("hidden.png"))
        .await;
    assert_eq!(sent["t"], "message", "{sent}");

    let (s, head, body) = http(&server, "GET", &get_file(&h, "Invoice.html", &max_key), b"").await;
    assert_eq!((s, body), (200, picture));
    assert!(
        head.contains("content-disposition: inline; filename*=utf-8''p.png\r\n"),
        "{head}"
    );
    assert!(!head.contains("invoice"), "{head}");
    assert!(!head.contains("hidden"), "{head}");
    assert!(
        head.contains("cache-control: private, max-age=600\r\n"),
        "{head}"
    );
    assert!(!head.contains("immutable"), "{head}");
}

/// R06-11: an address under `/api/` or `/f/` that is no route is not
/// there; any other gets the app (or, without one, a page that is held to
/// a policy as strict as the app's).
#[tokio::test]
async fn unknown_api_paths_are_not_found_and_pages_carry_a_policy() {
    let server = start(&["--open"]).await;
    for path in [
        "/api/nothing",
        "/api",
        "/api/",
        "/f/abc",
        "/f/",
        "/api/file/",
    ] {
        let (s, head, body) = http(&server, "GET", path, b"").await;
        assert_eq!((s, body.len()), (404, 0), "{path}: {head}");
    }
    for path in ["/", "/somewhere", "/apis", "/fun"] {
        let (s, head, _) = http(&server, "GET", path, b"").await;
        assert_eq!(s, 200, "{path}");
        assert!(head.contains("content-security-policy: "), "{path}: {head}");
        assert!(
            head.contains("x-content-type-options: nosniff"),
            "{path}: {head}"
        );
        assert!(
            head.contains("referrer-policy: no-referrer"),
            "{path}: {head}"
        );
        assert!(!head.contains("strict-transport-security"), "{head}");
    }
}

/// One request over TLS to a server whose certificate is `cert`; the head.
async fn https_head(server: &TestServer, cert: &std::path::Path, path: &str) -> String {
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_rustls::rustls::pki_types::pem::PemObject;
    use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName};
    use tokio_rustls::rustls::{self, ClientConfig, RootCertStore};
    let mut roots = RootCertStore::empty();
    for c in CertificateDer::pem_file_iter(cert).unwrap() {
        roots.add(c.unwrap()).unwrap();
    }
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let tcp = tokio::net::TcpStream::connect(server.addr).await.unwrap();
    let mut tls = tokio_rustls::TlsConnector::from(Arc::new(config))
        .connect(ServerName::try_from("localhost").unwrap(), tcp)
        .await
        .unwrap();
    let request = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    tls.write_all(request.as_bytes()).await.unwrap();
    let mut response = Vec::new();
    tls.read_to_end(&mut response).await.ok();
    let response = String::from_utf8_lossy(&response).to_lowercase();
    response.split("\r\n\r\n").next().unwrap().to_owned()
}

/// R06-11: with a certificate of its own the server tells browsers to come
/// back over HTTPS only, on every answer; with a self-signed one, which
/// browsers would not take it from, it does not.
#[tokio::test]
async fn a_certificate_of_its_own_brings_strict_transport_security() {
    let dir = std::env::temp_dir().join(format!("schatter-test-{}", auth::random_hex::<8>()));
    std::fs::create_dir_all(&dir).unwrap();
    let made = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
    let (cert, key) = (dir.join("given-cert.pem"), dir.join("given-key.pem"));
    std::fs::write(&cert, made.cert.pem()).unwrap();
    std::fs::write(&key, made.signing_key.serialize_pem()).unwrap();
    let args = [
        "--open".to_owned(),
        format!("--tls-cert={}", cert.display()),
        format!("--tls-key={}", key.display()),
    ];
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let server = start_in(dir, &args).await;
    for path in ["/", "/api/info", "/api/nothing", "/f/x/y"] {
        let head = https_head(&server, &cert, path).await;
        assert!(
            head.contains("strict-transport-security: max-age=31536000\r\n")
                || head.ends_with("strict-transport-security: max-age=31536000"),
            "{path}: {head}"
        );
    }

    let server = start(&["--open", "--tls-self-signed"]).await;
    let head = https_head(&server, &server.dir.join("tls/cert.pem"), "/").await;
    assert!(head.starts_with("http/1.1 200"), "{head}");
    assert!(!head.contains("strict-transport-security"), "{head}");
}

/// R06-9: what the scan listed is served, and nothing put in its place
/// since: not another file of the same size moved over it, not the same
/// file written over.
#[tokio::test]
async fn desktop_download_refuses_a_same_size_replacement() {
    let server = server_with_package().await;
    let path = server.dir.join("desktop").join(PACKAGE);
    let (head, body) = http_get(&server, &format!("/desktop/{PACKAGE}")).await;
    assert!(head.starts_with("http/1.1 200"), "{head}");
    assert_eq!(body, b"abc");

    // Another file of the same size renamed over it.
    let other = server.dir.join("other");
    std::fs::write(&other, b"xyz").unwrap();
    std::fs::rename(&other, &path).unwrap();
    let (head, _) = http_get(&server, &format!("/desktop/{PACKAGE}")).await;
    assert!(head.starts_with("http/1.1 404"), "{head}");

    // Put back as the scan saw it, then written over in place.
    let server = server_with_package().await;
    let path = server.dir.join("desktop").join(PACKAGE);
    tokio::time::sleep(Duration::from_millis(50)).await;
    std::fs::write(&path, b"xyz").unwrap();
    let (head, _) = http_get(&server, &format!("/desktop/{PACKAGE}")).await;
    assert!(head.starts_with("http/1.1 404"), "{head}");
}

/// R06-4: a file under `files/` that no upload names (a crash came between
/// keeping it and recording it) is gone when the server starts again; one
/// that is named stays.
#[tokio::test]
async fn files_no_upload_names_are_swept_at_start() {
    let dir = std::env::temp_dir().join(format!("schatter-test-{}", auth::random_hex::<8>()));
    let kept = {
        let server = start_in(dir.clone(), &["--open"]).await;
        let (mut mia, ready) = Client::connect(
            &server,
            new_key(),
            Join {
                name: "Mia",
                ..Default::default()
            },
        )
        .await;
        let text = channel_id(&ready, "text");
        let file = blob(2000);
        let h = mia.upload(&server, &text, &file).await;
        // Kept alive past the drop below, which would remove the directory.
        std::mem::forget(server);
        h
    };
    let orphan = sha256(b"left by a crash");
    let at = |h: &str| dir.join("files").join(&h[..2]).join(h);
    std::fs::create_dir_all(at(&orphan).parent().unwrap()).unwrap();
    std::fs::write(at(&orphan), b"left by a crash").unwrap();
    // Something the store never names is not its to remove.
    let foreign = dir.join("files").join(&orphan[..2]).join("README");
    std::fs::write(&foreign, b"mine").unwrap();
    assert!(at(&kept).exists());

    stop(&dir).await;
    let _server = start_in(dir.clone(), &["--open"]).await;
    assert!(!at(&orphan).exists());
    assert!(at(&kept).exists());
    assert!(foreign.exists());
}

/// R2-33-1: a database that is empty next to stored files is not the one
/// of this data directory (an empty file, a copy made while the server ran
/// and without its journal). The server does not start on it: it would
/// make itself a new key and sweep every upload away as named by nothing.
#[tokio::test]
async fn an_empty_database_beside_uploads_starts_no_server() {
    let dir = std::env::temp_dir().join(format!("schatter-test-{}", auth::random_hex::<8>()));
    let (key, kept) = {
        let server = start_in(dir.clone(), &["--open"]).await;
        let (mut mia, ready) = Client::connect(
            &server,
            new_key(),
            Join {
                name: "Mia",
                ..Default::default()
            },
        )
        .await;
        let text = channel_id(&ready, "text");
        let h = mia.upload(&server, &text, &blob(2000)).await;
        // Kept alive past the drop below, which would remove the directory.
        std::mem::forget(server);
        (mia.server_id.clone(), h)
    };
    let at = dir.join("files").join(&kept[..2]).join(&kept);
    assert!(at.exists());
    let args = || {
        Config::parse_from([
            "schatter".to_owned(),
            "--listen=127.0.0.1:0".to_owned(),
            "--guest-mode=off".to_owned(),
            "--voice-port=0".to_owned(),
            "--voice-ip=127.0.0.1".to_owned(),
            "--open".to_owned(),
            format!("--data-dir={}", dir.display()),
        ])
    };

    // While it runs, the directory is its alone (R2-33-3): a second server
    // would migrate the database under it and sweep what it is storing.
    let second = Server::bind(args()).await.err().expect("a second server");
    assert!(
        second.to_string().contains("another Schatter server"),
        "{second}"
    );
    stop(&dir).await;

    // The database is put aside, journal and all, and an empty file takes
    // its place, as a copy of `schatter.db` alone is while the data is in
    // the journal.
    let names = ["schatter.db", "schatter.db-wal", "schatter.db-shm"];
    let aside = dir.join("aside");
    std::fs::create_dir(&aside).unwrap();
    for name in names {
        let _ = std::fs::rename(dir.join(name), aside.join(name));
    }
    let clear = || {
        for name in names {
            let _ = std::fs::remove_file(dir.join(name));
        }
    };
    std::fs::write(dir.join("schatter.db"), b"").unwrap();
    let refused = Server::bind(args()).await.err().expect("no server");
    assert!(refused.to_string().contains("is empty"), "{refused}");
    assert!(at.exists(), "the upload went with the refusal");
    // With no database at all it is the same.
    clear();
    assert!(Server::bind(args()).await.is_err());
    assert!(at.exists());

    // The right database back: the same server, and the file is there.
    clear();
    for name in names {
        let _ = std::fs::rename(aside.join(name), dir.join(name));
    }
    let again = restart_in(&dir, &["--open"]).await;
    let (mia, _) = Client::connect(
        &again,
        new_key(),
        Join {
            name: "Mia2",
            ..Default::default()
        },
    )
    .await;
    assert_eq!(mia.server_id, key);
    assert!(at.exists());
}

// fix-05: database costs, tables, small leaks

/// R03-4: a purge of more than one batch is not done in one transaction
/// under the turn. The first batch goes with the ban; the rest follows in
/// turns of their own, each told to everyone, until nothing in the window
/// is left. Conversations are kept to, as before.
#[tokio::test]
async fn a_large_purge_goes_in_batches() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia"]).await;
    let text = channel_id(&ready, "text");
    let mia = others.pop().unwrap();
    let many = schatter_server::db::PURGE_BATCH * 2 + 10;
    {
        let mut conn = database(&server);
        let tx = conn.transaction().unwrap();
        let now = db_now();
        for n in 0..many {
            tx.execute(
                "INSERT INTO messages (id, channel_id, author, content, ts, at, sig)
                 VALUES (?1, ?2, ?3, 'spam', 1, ?4, 's')",
                rusqlite::params![format!("{n:032x}"), text, mia.id, now],
            )
            .unwrap();
        }
        tx.commit().unwrap();
    }
    owner
        .acted(json!({"k": "ban", "user": mia.id, "purge": 3600}))
        .await;
    // At least three batches, the last one saying all of the window.
    let mut told = Vec::new();
    loop {
        let purged = owner.recv_t("purged").await;
        assert_eq!(purged["user"], mia.id.as_str());
        let since = purged["since_seq"].as_i64().unwrap();
        told.push(since);
        if since == 0 {
            break;
        }
    }
    assert!(told.len() >= 3, "{told:?}");
    assert!(told.windows(2).all(|w| w[0] > w[1]), "{told:?}");
    let live: i64 = database(&server)
        .query_row(
            "SELECT COUNT(*) FROM messages WHERE author = ?1 AND del_ts IS NULL",
            [&mia.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(live, 0);
}

/// R14-1: a table id is a name within its channel. Joining an id that is
/// in use at a channel one cannot see answers as joining an unused one:
/// with a seat free, and with none.
#[tokio::test]
async fn a_table_id_in_use_where_one_cannot_see_makes_no_difference() {
    let (_server, mut owner, ready, mut others) = server_with_tables(&["Mo"]).await;
    let text = channel_id(&ready, "text");
    let mut mo = others.pop().unwrap();
    owner
        .acted(json!({"k": "channel_create", "name": "staff", "kind": "text", "view": ["r:mod"]}))
        .await;
    let staff = owner
        .resynced(|r| channel_named(r, "staff").is_some())
        .await;
    let staff = channel_named(&staff, "staff").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    owner.table_join(T1, &staff).await;
    owner.table(T1).await;

    let answer = |frame: Value| {
        (
            frame["t"].clone(),
            frame["channel"].clone(),
            frame["users"].clone(),
        )
    };
    mo.table_join(T1, &text).await;
    let used = answer(mo.recv_t("table").await);
    mo.table_join(T2, &text).await;
    let free = answer(mo.recv_t("table").await);
    assert_eq!(used, (json!("table"), json!(text), json!([mo.id])));
    assert_eq!(free, (json!("table"), json!(text), json!([mo.id])));
    // The two tables of T1 are apart: what Mo sends there, the owner
    // does not get, nor Mo what is sent at #staff.
    mo.table_send(T1, b"mine").await;
    assert_eq!(mo.table_data_from(T1, &mo.id.clone()).await, b"mine");
    owner.expect_no("table_data").await;
    owner.table_send(T1, b"theirs").await;
    let o = owner.id.clone();
    assert_eq!(owner.table_data_from(T1, &o).await, b"theirs");
    mo.expect_no("table_data").await;

    // At as many tables as one may, both are refused alike.
    for id in ["table000000000003", "table000000000004"] {
        mo.table_join(id, &text).await;
        mo.table(id).await;
    }
    mo.table_leave(T1).await;
    mo.seated(T1, &[]).await;
    mo.table_join("table000000000005", &text).await;
    mo.table("table000000000005").await;
    mo.table_join(T1, &text).await;
    let used = mo.error().await;
    mo.table_join("table000000000006", &text).await;
    let free = mo.error().await;
    assert_eq!(used, free);
    assert_eq!(used.0, "full");
    owner.expect_no("table").await;
}

/// R19-2 (V6): a member in a timeout passes nothing on to a table, and
/// cannot sit down at one.
#[tokio::test]
async fn verify_r19_2_a_timed_out_member_sends_nothing_to_a_table() {
    let (_server, mut owner, ready, mut others) = server_with_tables(&["Mia"]).await;
    let text = channel_id(&ready, "text");
    let mut mia = others.pop().unwrap();
    let (o, m) = (owner.id.clone(), mia.id.clone());
    owner.table_join(T1, &text).await;
    owner.seated(T1, &[&o]).await;
    mia.table_join(T1, &text).await;
    owner.seated(T1, &[&o, &m]).await;

    owner
        .acted(json!({"k": "timeout", "user": m, "until": db_now() + 3_600_000}))
        .await;
    mia.table_send(T1, b"still here").await;
    assert_eq!(mia.error().await.0, "timed_out");
    owner.expect_no("table_data").await;
    mia.table_join(T2, &text).await;
    assert_eq!(mia.error().await.0, "timed_out");
}

/// R19-2 (V6, un-ignored by fix-05): a member who is timed out is taken
/// off the tables they sit at, the others are told, and they receive no
/// more `table_data`.
#[tokio::test]
async fn verify_r19_2_a_timed_out_member_is_taken_off_tables() {
    let (_server, mut owner, ready, mut others) = server_with_tables(&["Mia"]).await;
    let text = channel_id(&ready, "text");
    let mut mia = others.pop().unwrap();
    let (o, m) = (owner.id.clone(), mia.id.clone());
    owner.table_join(T1, &text).await;
    owner.seated(T1, &[&o]).await;
    mia.table_join(T1, &text).await;
    owner.seated(T1, &[&o, &m]).await;
    mia.seated(T1, &[&o, &m]).await;

    owner
        .acted(json!({"k": "timeout", "user": m, "until": db_now() + 3_600_000}))
        .await;
    // Taken off and told; the owner sits there alone.
    mia.seated(T1, &[]).await;
    owner.seated(T1, &[&o]).await;
    mia.table_send(T1, b"x").await;
    assert_eq!(mia.error().await.0, "timed_out");

    owner.table_send(T1, b"secret move").await;
    assert_eq!(owner.table_data_from(T1, &o).await, b"secret move");
    let got = tokio::time::timeout(Duration::from_millis(500), mia.table_data(T1)).await;
    assert!(
        got.is_err(),
        "R19-2: timed-out member still receives table_data: {:?}",
        got.ok()
    );
}

/// R19-2: a timeout the action did not take off a table (one written by
/// another process, or one that raced it) ends the seat at the member's
/// next table request.
#[tokio::test]
async fn a_timeout_written_elsewhere_ends_the_seat_too() {
    let (server, mut owner, ready, mut others) = server_with_tables(&["Mia"]).await;
    let text = channel_id(&ready, "text");
    let mut mia = others.pop().unwrap();
    let (o, m) = (owner.id.clone(), mia.id.clone());
    owner.table_join(T1, &text).await;
    owner.seated(T1, &[&o]).await;
    mia.table_join(T1, &text).await;
    mia.table_join(T2, &text).await;
    owner.seated(T1, &[&o, &m]).await;
    mia.seated(T2, &[&m]).await;
    database(&server)
        .execute(
            "UPDATE users SET muted_until = ?2 WHERE id = ?1",
            rusqlite::params![m, db_now() + 3_600_000],
        )
        .unwrap();
    mia.table_send(T1, b"x").await;
    // Off both tables at once and told, then refused; the owner is told.
    mia.seated(T2, &[]).await;
    assert_eq!(mia.error().await.0, "timed_out");
    owner.seated(T1, &[&o]).await;
}

/// R02-4: the answer to `reactions_get` has an end, however many reacted:
/// the oldest `MAX_REACTIONS_LISTED` and `more`. Fewer go out as before.
#[tokio::test]
async fn the_reactions_of_a_message_have_an_end() {
    let (server, mut owner, ready, _) = server_with(&[]).await;
    let text = channel_id(&ready, "text");
    let id = "reacted000000000";
    owner.say(&text, id, "react to me").await;
    owner.recv_t("message").await;
    owner.send(json!({"t": "reactions_get", "id": id})).await;
    let none = owner.recv_t("reactions").await;
    assert_eq!(none["items"], json!([]));
    assert!(none.get("more").is_none(), "{none}");

    let most = schatter_server::proto::MAX_REACTIONS_LISTED;
    {
        let mut conn = database(&server);
        let tx = conn.transaction().unwrap();
        for n in 0..most + 700 {
            for emoji in ["a", "b"] {
                tx.execute(
                    "INSERT INTO reactions (msg_id, user, emoji, ts, sig) VALUES (?1, ?2, ?3, ?4, ?5)",
                    rusqlite::params![id, format!("{n:064x}"), emoji, n as i64, "ab".repeat(64)],
                )
                .unwrap();
            }
        }
        tx.commit().unwrap();
    }
    owner.send(json!({"t": "reactions_get", "id": id})).await;
    let some = owner.recv_t("reactions").await;
    let items = some["items"].as_array().unwrap();
    assert_eq!(items.len(), most);
    assert_eq!(some["more"], true);
    // The oldest first.
    assert_eq!(items[0]["ts"], 0);
    assert_eq!(items[most - 1]["ts"], (most / 2 - 1) as i64);
}

/// R07-4: `file_move` and `file_delete` of a file in a channel one may not
/// see are refused in the same words as for a file that is not there. One
/// that one sees and may not manage stays `forbidden`.
#[tokio::test]
async fn a_file_in_a_channel_one_cannot_see_is_not_there() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia"]).await;
    let mut mia = others.pop().unwrap();
    let text = channel_id(&ready, "text");
    owner
        .acted(json!({"k": "channel_create", "name": "staff", "kind": "text", "view": ["r:admin"]}))
        .await;
    let staff = owner
        .resynced(|r| channel_named(r, "staff").is_some())
        .await;
    let staff = channel_named(&staff, "staff").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut ids = Vec::new();
    for (channel, msg) in [(&staff, "hiddenfile000001"), (&text, "seenfile00000001")] {
        let h = owner.upload(&server, channel, &blob(1000)).await;
        let sent = owner
            .send_meta(channel, msg, "", &file_meta(&h, 1000))
            .await;
        assert_eq!(sent["t"], "message", "{sent}");
        owner
            .send(json!({"t": "files_list", "channel": channel}))
            .await;
        let list = owner.recv_t("files").await;
        ids.push(list["entries"][0]["id"].as_str().unwrap().to_owned());
    }
    let (hidden, seen) = (&ids[0], &ids[1]);
    let absent = "f".repeat(32);
    for act in [
        |f: &str| json!({"k": "file_delete", "file": f, "name": "/a.bin"}),
        |f: &str| json!({"k": "file_move", "file": f, "from": "/a.bin", "folder": "/x", "name": "a.bin"}),
    ] {
        let not_there = mia.refused(act(&absent)).await;
        let not_seen = mia.refused(act(hidden)).await;
        assert_eq!(not_seen, not_there);
        assert_eq!(not_there, "not_found");
        assert_eq!(mia.refused(act(seen)).await, "forbidden");
    }
}

/// R07-3: what the author of an ephemeral message is told does not depend
/// on who blocked them: `to` and `relay` are the same with every online
/// viewer blocking them as with none, and a transfer to nobody ends at
/// its first piece as one whose recipients went away.
#[tokio::test]
async fn ephemeral_counts_do_not_tell_who_blocked() {
    let (_server, mut owner, ready, mut others) = server_with(&["Mia"]).await;
    let text = channel_id(&ready, "text");
    let mut mia = others.pop().unwrap();
    let file = blob(100);
    let meta = eph_meta(&[&file]);
    let answer = |sent: Value| (sent["to"].clone(), sent["relay"].clone());

    owner.eph(&text, "before", Some(&meta)).await;
    let before = answer(owner.recv_t("eph_sent").await);
    mia.recv_t("eph").await;
    mia.send(json!({"t": "block", "user": owner.id, "on": true}))
        .await;
    mia.recv_t("dm_settings").await;
    let id = owner.eph(&text, "after", Some(&meta)).await;
    let after = answer(owner.recv_t("eph_sent").await);
    assert_eq!(before, after);
    assert_eq!(after, (json!(1), json!(true)));
    mia.expect_no("eph").await;
    owner.piece(&id, 0, 0, &file).await;
    assert_eq!(owner.recv_t("eph_end").await["reason"], "nobody");
}

/// R07-5: a `send` or `edit` with a bad signature is refused for that,
/// whoever it names: an unsigned probe does not tell who may see a
/// channel with a list.
#[tokio::test]
async fn mentions_do_not_tell_who_may_view_a_private_channel() {
    let (_server, mut owner, _, mut others) = server_with(&["Mia", "Max"]).await;
    let max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    owner
        .acted(
            json!({"k": "channel_create", "name": "club", "kind": "text",
                      "view": [format!("u:{}", mia.id)]}),
        )
        .await;
    let club = mia.resynced(|r| channel_named(r, "club").is_some()).await;
    let club = channel_named(&club, "club").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let mine = mia
        .send_meta(&club, "clubmessage00001", "hi", &json!({}))
        .await;
    assert_eq!(mine["t"], "message", "{mine}");
    let bad = "00".repeat(64);
    let mut answers = Vec::new();
    // The owner may see it; Max may not.
    for who in [&owner.id, &max.id] {
        let meta = json!({"at": [who]}).to_string();
        mia.send(
            json!({"t": "send", "channel": club, "id": "clubprobe0000001", "ts": 1,
                        "content": "x", "meta": meta, "sig": bad}),
        )
        .await;
        let send = mia.recv_t("error").await["code"].clone();
        mia.send(
            json!({"t": "edit", "channel": club, "id": "clubmessage00001", "ts": FILE_TS + 1,
                        "content": "x", "meta": meta, "sig": bad}),
        )
        .await;
        let edit = mia.recv_t("error").await["code"].clone();
        answers.push((send, edit));
    }
    assert_eq!(answers[0], answers[1]);
    assert_eq!(answers[0], (json!("bad_signature"), json!("bad_signature")));
}

/// R07-8: `presence.active_at` is told to the minute, so writing in a
/// conversation does not show to a third member as a jump at that moment.
#[tokio::test]
async fn activity_in_a_conversation_is_not_told_to_the_millisecond() {
    let (_server, mut owner, _, mut others) = server_with(&["Mia", "Max"]).await;
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    mia.send(json!({"t": "dm_open", "user": owner.id})).await;
    let dm = mia.recv_t("dm").await["dm"]["channel"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut seen = Vec::new();
    for n in 0..3 {
        tokio::time::sleep(Duration::from_millis(5)).await;
        mia.say(&dm, &format!("whisper{n:010}"), "psst").await;
        owner.recv_t("message").await;
        max.send(json!({"t": "presence_get", "user": mia.id})).await;
        let at = max.recv_t("presence").await["presence"]["active_at"]
            .as_i64()
            .unwrap();
        assert_eq!(at % 60_000, 0, "{at}");
        seen.push(at);
    }
    assert!(seen.windows(2).all(|w| w[1] - w[0] <= 60_000), "{seen:?}");
}

// fix-14: tests
//
// Tests for checks the server already makes, which no test failed without
// (review 08). Each was seen to fail with its check taken out of
// `server/src/ws.rs`, and to pass with it back in.
mod fix14 {
    use super::*;

    /// What no server takes for a request: its answer is a `bad_request`
    /// that says the frame was malformed. It costs nothing but the generic
    /// `requests` budget, so it marks a point in what a connection is sent:
    /// everything the server did for this connection before it read this
    /// has been sent before its answer.
    const FENCE: &str = "fix14_fence";

    fn is_fence(frame: &Value) -> bool {
        frame["t"] == "error"
            && frame["code"] == "bad_request"
            && frame["message"]
                .as_str()
                // The server does not repeat the frame (fix-04, R21-1).
                .is_some_and(|m| m.starts_with("Malformed message: not a frame of this protocol"))
    }

    impl Client {
        /// Sends a fence and returns everything that came before its answer.
        async fn fenced(&mut self) -> Vec<Value> {
            self.send(json!({"t": FENCE})).await;
            let mut before = Vec::new();
            loop {
                let frame = self.recv().await;
                if is_fence(&frame) {
                    return before;
                }
                before.push(frame);
            }
        }

        /// How many `rate_limited` errors came before the fence.
        async fn limited(&mut self) -> usize {
            self.fenced()
                .await
                .iter()
                .filter(|f| f["t"] == "error" && f["code"] == "rate_limited")
                .count()
        }

        /// Sends `frame` and returns the error it is answered with, or
        /// `None` if none came before the fence.
        async fn answer(&mut self, frame: Value) -> Option<Value> {
            self.send(frame).await;
            self.fenced().await.into_iter().find(|f| f["t"] == "error")
        }

        async fn code_of(&mut self, frame: Value) -> String {
            let answer = self.answer(frame).await;
            answer
                .as_ref()
                .and_then(|e| e["code"].as_str())
                .unwrap_or("none")
                .to_owned()
        }

        fn signed_react(&self, channel: &str, id: &str, on: bool) -> Value {
            let ts = 1_700_000_000_000i64;
            let sig = self.sign(&auth::react_payload(
                &self.server_id,
                channel,
                id,
                ts,
                on,
                "👍",
            ));
            json!({"t": "react", "channel": channel, "id": id, "emoji": "👍", "on": on,
                   "ts": ts, "sig": sig})
        }

        fn signed_edit(&self, channel: &str, id: &str, ts: i64) -> Value {
            let sig = self.sign(&auth::edit_payload(
                &self.server_id,
                channel,
                id,
                ts,
                "",
                "changed",
            ));
            json!({"t": "edit", "channel": channel, "id": id, "ts": ts, "content": "changed",
                   "sig": sig})
        }

        fn signed_poke(&self, to: &str, ts: i64) -> Value {
            let id = auth::random_hex::<10>();
            let sig = self.sign(&auth::poke_payload(&self.server_id, to, &id, ts, "hey"));
            json!({"t": "poke", "to": to, "id": id, "ts": ts, "text": "hey", "sig": sig})
        }

        fn signed_act(&self, act: &Value) -> Value {
            let id = auth::random_hex::<10>();
            let ts = 1_700_000_000_000i64;
            let act = act.to_string();
            let sig = self.sign(&auth::act_payload(&self.server_id, &id, ts, &act));
            json!({"t": "act", "id": id, "ts": ts, "act": act, "sig": sig})
        }

        fn signed_delete(&self, channel: &str, id: &str) -> Value {
            let ts = 1_700_000_000_001i64;
            let sig = self.sign(&auth::delete_payload(&self.server_id, channel, id, ts));
            json!({"t": "delete", "channel": channel, "id": id, "ts": ts, "sig": sig})
        }
    }

    fn some_user() -> String {
        hex::encode(new_key().verifying_key().to_bytes())
    }

    /// Puts `n` messages of `size` bytes into `channel`, as if they had
    /// been said over a long time.
    fn fill(server: &TestServer, channel: &str, author: &str, n: usize, size: usize) {
        let db = database(server);
        let content = "x".repeat(size);
        for k in 0..n {
            db.execute(
                "INSERT INTO messages (id, channel_id, author, content, ts, at, sig)
                 VALUES (?1, ?2, ?3, ?4, 1700000000000, 1700000000000, ?5)",
                rusqlite::params![
                    format!("filled{}", auth::random_hex::<8>()),
                    channel,
                    author,
                    content,
                    "0".repeat(128)
                ],
            )
            .unwrap();
            let _ = k;
        }
    }

    // R08-2: the ends of what a member asks for.
    #[tokio::test]
    async fn what_a_member_asks_for_has_an_end() {
        let (server, mut owner, ready, mut others) = server_with(&["Mo"]).await;
        let general = channel_id(&ready, "text");
        let mut mo = others.pop().unwrap();

        // Fifty ids are an answer, fifty-one are refused, for members and
        // for messages alike.
        let ids: Vec<String> = (0..51).map(|_| some_user()).collect();
        mo.send(json!({"t": "members_get", "ids": ids[..50]})).await;
        let before = mo.fenced().await;
        assert!(before.iter().any(|f| f["t"] == "members"), "{before:?}");
        assert_eq!(
            mo.code_of(json!({"t": "members_get", "ids": ids})).await,
            "bad_request"
        );
        let ids: Vec<String> = (0..51).map(|n| format!("nothing{n:010}")).collect();
        mo.send(json!({"t": "messages_get", "channel": general, "ids": ids[..50]}))
            .await;
        let before = mo.fenced().await;
        assert!(before.iter().any(|f| f["t"] == "messages"), "{before:?}");
        assert_eq!(
            mo.code_of(json!({"t": "messages_get", "channel": general, "ids": ids}))
                .await,
            "bad_request"
        );

        // A page of history is at most fifty, whatever is asked for.
        fill(&server, &general, &owner.id, 120, 10);
        for limit in [1000u64, u32::MAX as u64] {
            mo.send(json!({"t": "history", "channel": general, "limit": limit}))
                .await;
            let page = mo.recv_t("history").await;
            assert_eq!(page["messages"].as_array().unwrap().len(), 50, "{limit}");
            assert_eq!(page["more"], true);
        }

        // A page of the log is at most a hundred.
        {
            let db = database(&server);
            for n in 0..150 {
                db.execute(
                    "INSERT INTO audit_log (id, actor, ts, at, act) VALUES (?1, ?2, 1, 1, ?3)",
                    rusqlite::params![
                        format!("auditfill{n:08}"),
                        owner.id,
                        json!({"k": "invite_create"}).to_string()
                    ],
                )
                .unwrap();
            }
        }
        for limit in [1000u64, u32::MAX as u64] {
            owner.send(json!({"t": "audit_get", "limit": limit})).await;
            let page = owner.recv_t("audit").await;
            assert_eq!(page["entries"].as_array().unwrap().len(), 100, "{limit}");
            assert_eq!(page["more"], true);
        }
    }

    // R08-3: a timeout holds for every request that checks it.
    #[tokio::test]
    async fn a_timeout_holds_for_everything_that_takes_part() {
        use base64::Engine as _;
        let (server, mut owner, ready, mut others) = server_with(&["Ada", "Mo"]).await;
        let general = channel_id(&ready, "text");
        let mo = others.pop().unwrap();
        let mut ada = others.pop().unwrap();
        owner
            .acted(json!({"k": "role", "user": ada.id, "role": "admin"}))
            .await;
        ada.say(&general, "adasownmessage01", "mine").await;
        ada.recv_t("message").await;

        // Before the timeout each of these gets past it (and is refused for
        // something else, or done).
        let picture = base64::engine::general_purpose::STANDARD.encode(png(64, 64));
        let wav = base64::engine::general_purpose::STANDARD.encode(b"RIFF\0\0\0\0WAVEnot really");
        let frames = |ada: &Client| {
            vec![
                ada.signed_edit(&general, "adasownmessage01", 1_700_000_000_500),
                ada.signed_react(&general, "adasownmessage01", true),
                json!({"t": "dm_open", "user": mo.id}),
                json!({"t": "set_avatar", "data": picture}),
                json!({"t": "sound_add", "name": "horn", "role": "member", "data": wav}),
                json!({"t": "sound_update", "id": "0".repeat(16), "name": "horn",
                       "role": "member"}),
                json!({"t": "screen_start", "audio": false}),
                json!({"t": "camera_start"}),
            ]
        };
        for frame in frames(&ada) {
            assert_ne!(
                ada.code_of(frame.clone()).await,
                "timed_out",
                "before the timeout: {frame}"
            );
        }

        let until = db_now() + 3_600_000;
        owner
            .acted(json!({"k": "timeout", "user": ada.id, "until": until}))
            .await;
        for frame in frames(&ada) {
            assert_eq!(ada.code_of(frame.clone()).await, "timed_out", "{frame}");
        }

        // An owner in a timeout (which only the database can give them)
        // changes the server's picture no more than anyone else.
        let icon = json!({"t": "set_icon", "data": picture});
        assert_ne!(owner.code_of(icon.clone()).await, "timed_out");
        database(&server)
            .execute(
                "UPDATE users SET muted_until = ?2 WHERE id = ?1",
                rusqlite::params![owner.id, until],
            )
            .unwrap();
        assert_eq!(owner.code_of(icon).await, "timed_out");
    }

    // R08-7, R08-8, R08-10: small form and authority checks.
    #[tokio::test]
    async fn times_ids_and_policies_are_checked_on_every_request() {
        let (server, mut owner, ready, mut others) = server_with(&["Mo", "Mia"]).await;
        let general = channel_id(&ready, "text");
        let mut mia = others.pop().unwrap();
        let mut mo = others.pop().unwrap();
        const LAST: i64 = 8_640_000_000_000_000;

        // An edit and a poke with a time no browser can show (R08-7).
        mo.say(&general, "mosownmessage001", "mine").await;
        mo.recv_t("message").await;
        for ts in [-1, LAST + 1, (1 << 53) + 1] {
            let edit = mo.signed_edit(&general, "mosownmessage001", ts);
            assert_eq!(mo.code_of(edit).await, "bad_request", "edit at {ts}");
            let poke = mo.signed_poke(&mia.id, ts);
            assert_eq!(mo.code_of(poke).await, "bad_request", "poke at {ts}");
        }
        let edit = mo.signed_edit(&general, "mosownmessage001", 1_700_000_000_500);
        assert_eq!(mo.code_of(edit).await, "none");

        // What the moderators know of someone is theirs (R08-8).
        let info = json!({"t": "member_info", "user": mia.id});
        assert_eq!(mo.code_of(info.clone()).await, "forbidden");
        owner.send(info).await;
        assert_eq!(owner.recv_t("member_info").await["info"]["user"], mia.id);

        // Who may write to them is everyone or nobody, and nothing else
        // changes it; nobody blocks themselves (R08-10).
        let policy = |allow: &str| json!({"t": "dm_policy", "allow": allow});
        assert_eq!(mia.code_of(policy("nobody")).await, "none");
        assert_eq!(mia.code_of(policy("friends")).await, "bad_request");
        assert_eq!(mia.code_of(policy("")).await, "bad_request");
        let stored: String = database(&server)
            .query_row(
                "SELECT dm_policy FROM users WHERE id = ?1",
                [&mia.id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(stored, "nobody");
        assert_eq!(
            mo.code_of(json!({"t": "dm_open", "user": mia.id})).await,
            "blocked"
        );
        let me = mia.id.clone();
        assert_eq!(
            mia.code_of(json!({"t": "block", "user": me, "on": true}))
                .await,
            "bad_request"
        );
        let blocks: i64 = database(&server)
            .query_row("SELECT COUNT(*) FROM blocks", [], |r| r.get(0))
            .unwrap();
        assert_eq!(blocks, 0);
    }

    /// Sends what `frame` makes until the server refuses one as
    /// `rate_limited`, then shows that a new connection of the same member
    /// starts with what is left, not with a full budget. Nothing here
    /// depends on how large the budget is.
    async fn runs_out(
        server: &TestServer,
        mut client: Client,
        name: &str,
        frame: impl Fn(&Client, usize) -> Value,
    ) {
        let mut n = 0;
        let mut refused = 0;
        while refused == 0 {
            assert!(n < 400, "{name}: {n} frames and none refused");
            for _ in 0..5 {
                client.send(frame(&client, n)).await;
                n += 1;
            }
            refused = client.limited().await;
        }
        let key = client.key.clone();
        drop(client);
        let (mut again, _) = again(server, &key, "Again").await;
        for _ in 0..4 {
            again.send(frame(&again, n)).await;
            n += 1;
        }
        let refused = again.limited().await;
        assert!(refused >= 1, "{name}: a new connection had a full budget");
    }

    // R08-4: every budget runs out, and a new connection does not fill it.
    #[tokio::test]
    async fn every_budget_runs_out_and_a_new_connection_brings_none_back() {
        use base64::Engine as _;
        let names: Vec<String> = (0..21).map(|n| format!("Spender {n}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let (server, mut owner, ready, mut others) = server_with(&names).await;
        let general = channel_id(&ready, "text");
        owner.say(&general, "somethingtoreact", "react to me").await;
        owner.recv_t("message").await;
        // People to start conversations with, more than anyone may start.
        let strangers: Vec<String> = (0..300).map(|_| some_user()).collect();
        {
            let db = database(&server);
            for (n, id) in strangers.iter().enumerate() {
                db.execute(
                    "INSERT INTO users (id, name, role, joined_at) VALUES (?1, ?2, 'member', 1)",
                    rusqlite::params![id, format!("Stranger {n}")],
                )
                .unwrap();
            }
        }
        let pictures: Vec<String> = [png(64, 64), png(65, 65)]
            .iter()
            .map(|p| base64::engine::general_purpose::STANDARD.encode(p))
            .collect();
        let g = general.clone();
        let mut next = || others.pop().unwrap();

        runs_out(&server, next(), "reactions", |c, n| {
            c.signed_react(&g, "somethingtoreact", n % 2 == 0)
        })
        .await;
        runs_out(
            &server,
            next(),
            "new_dms",
            |_, n| json!({"t": "dm_open", "user": strangers[n]}),
        )
        .await;
        runs_out(
            &server,
            next(),
            "profile: set_name",
            |_, n| json!({"t": "set_name", "name": format!("Name {}", n % 2)}),
        )
        .await;
        runs_out(
            &server,
            next(),
            "profile: set_avatar",
            |_, n| json!({"t": "set_avatar", "data": pictures[n % 2]}),
        )
        .await;
        runs_out(&server, next(), "prefs: notify_set", |_, n| {
            json!({"t": "notify_set", "scope": "server",
                   "level": if n % 2 == 0 { "all" } else { "none" }})
        })
        .await;
        let someone = some_user();
        runs_out(
            &server,
            next(),
            "prefs: block",
            |_, n| json!({"t": "block", "user": someone, "on": n % 2 == 0}),
        )
        .await;
        runs_out(&server, next(), "prefs: dm_policy", |_, n| {
            json!({"t": "dm_policy", "allow": if n % 2 == 0 { "nobody" } else { "everyone" }})
        })
        .await;
        runs_out(
            &server,
            next(),
            "cases: case_open",
            |_, _| json!({"t": "case_open"}),
        )
        .await;
        runs_out(
            &server,
            next(),
            "cases: case_craft",
            |_, _| json!({"t": "case_craft", "ids": ["no id"]}),
        )
        .await;
        runs_out(
            &server,
            next(),
            "voice: voice_join",
            |_, _| json!({"t": "voice_join", "channel": "f".repeat(16), "sdp": "v=0"}),
        )
        .await;
        runs_out(
            &server,
            next(),
            "voice: screen_start",
            |_, _| json!({"t": "screen_start", "audio": false}),
        )
        .await;
        runs_out(
            &server,
            next(),
            "screen_title: screen_title",
            |_, n| json!({"t": "screen_title", "title": format!("Title {n}")}),
        )
        .await;
        runs_out(
            &server,
            next(),
            "voice: camera_start",
            |_, _| json!({"t": "camera_start"}),
        )
        .await;
        runs_out(
            &server,
            next(),
            "stills: camera_snap",
            |_, _| json!({"t": "camera_snap", "data": "no picture"}),
        )
        .await;
        runs_out(
            &server,
            next(),
            "voice_signal: watch",
            |_, _| json!({"t": "watch", "user": "f".repeat(64), "kind": "camera", "on": true}),
        )
        .await;
        runs_out(
            &server,
            next(),
            "voice_signal: screen_watch",
            |_, _| json!({"t": "screen_watch", "user": "f".repeat(64), "watch": true}),
        )
        .await;
        runs_out(
            &server,
            next(),
            "reads: reactions_get",
            |_, _| json!({"t": "reactions_get", "id": "somethingtoreact"}),
        )
        .await;
        runs_out(
            &server,
            next(),
            "reads: history",
            |_, _| json!({"t": "history", "channel": g, "limit": 1}),
        )
        .await;
        runs_out(&server, next(), "actions: act", |c, _| {
            c.signed_act(&json!({"k": "channel_create", "name": "mine", "kind": "text"}))
        })
        .await;
        runs_out(&server, next(), "actions: delete", |c, _| {
            c.signed_delete(&g, "somethingtoreact")
        })
        .await;

        // A refusal in voice still names what was refused.
        let mut last = next();
        let mut named = None;
        for _ in 0..400 {
            last.send(json!({"t": "voice_join", "channel": "f".repeat(16), "sdp": "v=0"}))
                .await;
            let errors = last.fenced().await;
            if let Some(e) = errors.iter().find(|f| f["code"] == "rate_limited") {
                named = Some(e["ref"].clone());
                break;
            }
        }
        assert_eq!(named, Some(json!("voice_join")));
    }

    // R08-5: what is handed to the SDP parser has an end.
    #[tokio::test]
    async fn an_offer_or_an_answer_too_large_is_refused_by_name() {
        let (_server, _owner, ready, mut others) = server_with(&["Mia", "Mo"]).await;
        let lounge = channel_id(&ready, "voice");
        let mut mo = others.pop().unwrap();
        let mut mia = others.pop().unwrap();

        // A real offer, made larger than any browser's with lines nobody
        // reads: refused before anyone is told of a join.
        let offer = include_str!("fixtures/chrome_offer.sdp");
        let mut large = offer.to_owned();
        while large.len() <= 33 * 1024 {
            large.push_str("a=x-padding:0123456789abcdef0123456789abcdef\r\n");
        }
        mia.send(json!({"t": "voice_join", "channel": lounge, "sdp": large}))
            .await;
        let before = mia.fenced().await;
        let error = before.iter().find(|f| f["t"] == "error");
        assert_eq!(
            error.map(|e| (e["code"].clone(), e["ref"].clone())),
            Some((json!("bad_request"), json!("voice_join"))),
            "{before:?}"
        );
        mo.expect_no("voice_state").await;

        // An answer: refused whether or not one was asked for.
        let answer = "a=x\r\n".repeat(129 * 1024 / 5 + 1);
        assert_eq!(
            mia.code_of(json!({"t": "voice_sdp", "sdp": answer})).await,
            "bad_request"
        );
        mia.send(json!({"t": "voice_join", "channel": lounge, "sdp": offer}))
            .await;
        assert_eq!(mo.recv_t("voice_state").await["state"]["user"], mia.id);
        assert_eq!(
            mia.code_of(json!({"t": "voice_sdp", "sdp": answer})).await,
            "bad_request"
        );
        // And the call is still there.
        mia.expect_no("voice_closed").await;
    }

    // R08-9: one who asks and never reads is not sent more.
    #[tokio::test]
    async fn asking_and_never_reading_keeps_little() {
        let (server, owner, ready, mut others) = server_with(&["Mo"]).await;
        let general = channel_id(&ready, "text");
        let mut mo = others.pop().unwrap();
        // Each page is about 1.5 MB.
        fill(&server, &general, &owner.id, 50, 30_000);

        // Asked for slower than the budget for reads refills, so that only
        // what lies unread can make the server refuse.
        let asked = 30;
        for _ in 0..asked {
            mo.send(json!({"t": "history", "channel": general})).await;
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        let mut pages = 0;
        let mut refused = 0;
        for frame in mo.fenced().await {
            if frame["t"] == "history" {
                pages += 1;
            } else if frame["t"] == "error" && frame["code"] == "rate_limited" {
                refused += 1;
            }
        }
        assert_eq!(pages + refused, asked, "every request is answered");
        assert!(refused > 0, "all {pages} pages were put together");
    }

    // R08-15: what one may not see is refused in the very words used for
    // what is not there.
    #[tokio::test]
    async fn what_is_hidden_is_refused_in_the_words_of_what_is_absent() {
        let (_server, mut owner, ready, mut others) = server_with(&["Max"]).await;
        let mut max = others.pop().unwrap();
        let general = channel_id(&ready, "text");
        owner
            .acted(json!({"k": "channel_create", "name": "hidden", "kind": "text"}))
            .await;
        let state = owner
            .resynced(|r| channel_named(r, "hidden").is_some())
            .await;
        let hidden = channel_named(&state, "hidden").unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        owner
            .acted(json!({"k": "acl_set", "channel": hidden, "perm": "view",
                          "subjects": ["r:mod"]}))
            .await;
        owner.say(&hidden, "hiddenmessage001", "secret").await;
        owner.recv_t("message").await;
        owner.say(&general, "openmessage00001", "public").await;
        owner.recv_t("message").await;
        let absent = "f".repeat(hidden.len());

        // The same request about a hidden channel and one that does not
        // exist: code, words and ref.
        let same = |channel: &str, message: &str, max: &Client| {
            vec![
                json!({"t": "history", "channel": channel}),
                json!({"t": "messages_get", "channel": channel, "ids": [message]}),
                json!({"t": "read", "channel": channel, "seq": 1}),
                json!({"t": "notify_set", "scope": channel, "level": "none"}),
                json!({"t": "files_list", "channel": channel}),
                max.signed_react(channel, message, true),
                max.signed_edit(channel, message, 1_700_000_000_500),
                max.signed_delete(channel, message),
            ]
        };
        let pairs = same(&hidden, "hiddenmessage001", &max)
            .into_iter()
            .zip(same(&absent, "hiddenmessage001", &max));
        for (seen, unseen) in pairs {
            let a = max.answer(seen.clone()).await;
            let b = max.answer(unseen).await;
            let words = |e: &Option<Value>| {
                e.as_ref()
                    .map(|e| (e["code"].clone(), e["message"].clone(), e["ref"].clone()))
            };
            assert!(a.is_some(), "{seen} was not refused");
            assert_eq!(words(&a), words(&b), "{seen}");
        }
        // A message in a channel one may not see, and one that is not there.
        let a = max
            .answer(json!({"t": "reactions_get", "id": "hiddenmessage001"}))
            .await;
        let b = max
            .answer(json!({"t": "reactions_get", "id": "nosuchmessage001"}))
            .await;
        assert!(a.is_some());
        assert_eq!(a, b);
        let a = max
            .answer(json!({"t": "history", "channel": general, "around": "hiddenmessage001"}))
            .await;
        let b = max
            .answer(json!({"t": "history", "channel": general, "around": "nosuchmessage001"}))
            .await;
        assert!(a.is_some());
        assert_eq!(
            a.map(|e| (e["code"].clone(), e["message"].clone())),
            b.map(|e| (e["code"].clone(), e["message"].clone()))
        );
    }
}

impl Client {
    /// Reads until nothing has come for a short while.
    async fn quiet(&mut self) {
        while tokio::time::timeout(Duration::from_millis(150), self.recv())
            .await
            .is_ok()
        {}
    }
}

/// A request that changes nothing is not passed on and not logged: asking
/// again and again for what is so already must cost the others nothing.
#[tokio::test]
async fn what_is_so_already_is_not_said_again() {
    let (_server, mut owner, ready, mut others) = server_with(&["Mia", "Max"]).await;
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let general = channel_id(&ready, "text");
    let entries = |frame: &Value| frame["entries"].as_array().unwrap().len();
    // What was said while people came in is behind them.
    for client in [&mut owner, &mut mia, &mut max] {
        client.quiet().await;
    }

    // A name and a picture.
    mia.send(json!({"t": "set_name", "name": "Mia"})).await;
    mia.send(json!({"t": "set_avatar"})).await;
    max.expect_no("member").await;
    let picture = b64(&png(64, 64));
    mia.send(json!({"t": "set_avatar", "data": picture})).await;
    assert_eq!(max.recv_t("member").await["member"]["id"], mia.id);
    owner.recv_t("member").await;
    for _ in 0..3 {
        mia.send(json!({"t": "set_avatar", "data": picture})).await;
    }
    max.expect_no("member").await;

    // The server's picture.
    owner.send(json!({"t": "set_icon", "data": picture})).await;
    max.recv_t("server").await;
    owner.send(json!({"t": "set_icon", "data": picture})).await;
    max.expect_no("server").await;

    // A group as it is, a list as it stands, a timeout to the same time:
    // confirmed to whoever asked, and nothing else.
    owner
        .acted(json!({"k": "group_create", "name": "crew"}))
        .await;
    let group = owner
        .resynced(|r| !r["groups"].as_array().unwrap().is_empty())
        .await["groups"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    max.resynced(|r| !r["groups"].as_array().unwrap().is_empty())
        .await;
    let list = json!([format!("g:{group}"), format!("u:{}", mia.id)]);
    owner
        .acted(json!({"k": "acl_set", "channel": general, "perm": "send", "subjects": list}))
        .await;
    max.recv_t("ready").await;
    let until = now_ms() + 3_600_000;
    owner
        .acted(json!({"k": "timeout", "user": max.id, "until": until}))
        .await;
    max.recv_t("member").await;
    owner.send(json!({"t": "audit_get"})).await;
    let before = entries(&owner.recv_t("audit").await);
    for client in [&mut owner, &mut mia, &mut max] {
        client.quiet().await;
    }

    for _ in 0..3 {
        owner
            .acted(json!({"k": "group_update", "id": group, "name": "crew"}))
            .await;
        owner.acted(json!({"k": "group_update", "id": group})).await;
        // The same list in another order, a subject twice.
        owner
            .acted(
                json!({"k": "acl_set", "channel": general, "perm": "send", "subjects":
                [format!("u:{}", mia.id), format!("g:{group}"), format!("g:{group}")]}),
            )
            .await;
        owner
            .acted(json!({"k": "acl_set", "channel": general, "perm": "view", "subjects": null}))
            .await;
        owner
            .acted(json!({"k": "timeout", "user": max.id, "until": until}))
            .await;
    }
    max.expect_no("ready").await;
    mia.expect_no("member").await;
    owner.send(json!({"t": "audit_get"})).await;
    assert_eq!(entries(&owner.recv_t("audit").await), before);

    // What does change is still said.
    owner
        .acted(json!({"k": "group_update", "id": group, "name": "team"}))
        .await;
    max.resynced(|r| r["groups"][0]["name"] == "team").await;
}

/// Leaving is free, so that nobody is held on a server, and each leaving
/// and coming back is told to everyone and written into the audit log for
/// good. So being let in, by a key that is no member, has a budget of its
/// own: going in and out is not a way to write into that log all day.
#[tokio::test]
async fn going_in_and_out_has_an_end() {
    let server = start(&[]).await;
    let (mut owner, _) = Client::connect(
        &server,
        new_key(),
        Join {
            name: "Olivia",
            claim: Some(&server.claim),
            ..Default::default()
        },
    )
    .await;
    let code = owner.invite().await;
    let key = new_key();
    let join = |invite| Join {
        name: "Gus",
        invite,
        ..Default::default()
    };
    // In three times, out three times.
    for _ in 0..3 {
        let (mut gus, verdict) = Client::connect(&server, key.clone(), join(Some(&code))).await;
        assert_eq!(verdict["t"], "ready", "{verdict}");
        gus.acted(json!({"k": "leave"})).await;
    }
    // A fourth time is too often; and what is wrong with an attempt for
    // another reason is still what is said about it.
    let (_, verdict) = Client::connect(&server, key.clone(), join(Some(&code))).await;
    assert_eq!(verdict["code"], "rate_limited", "{verdict}");
    let (_, verdict) = Client::connect(&server, key.clone(), join(None)).await;
    assert_eq!(verdict["code"], "invite_required", "{verdict}");
    // The invite was not used up by being turned away, and someone else
    // comes in on it.
    let (_, verdict) = Client::connect(&server, new_key(), join(Some(&code))).await;
    assert_eq!(verdict["t"], "ready", "{verdict}");
    // The log has their three leavings and no more.
    owner.send(json!({"t": "audit_get"})).await;
    let audit = owner.recv_t("audit").await;
    let left = audit["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["act"].as_str().unwrap().contains("\"leave\""))
        .count();
    assert_eq!(left, 3);
}

/// What needs no login has no member to count it against, and a connection
/// that is kept open asks as often as it likes: requests over HTTP are
/// counted by address, so that asking has an end for a stranger too.
#[tokio::test]
async fn requests_without_a_login_have_an_end() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let server = start(&[]).await;
    let mut stream = tokio::net::TcpStream::connect(server.addr).await.unwrap();
    let request = b"GET /api/info HTTP/1.1\r\nHost: localhost\r\n\r\n";
    let most = schatter_server::limits::HTTP_PER_MINUTE as usize;
    let mut answers = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    let count = |answers: &[u8], status: &[u8]| {
        answers
            .windows(status.len())
            .filter(|w| *w == status)
            .count()
    };
    // In batches, each read to its end before the next goes out.
    let mut asked = 0;
    while asked < most + 100 {
        for _ in 0..100 {
            stream.write_all(request).await.unwrap();
        }
        asked += 100;
        while count(&answers, b"HTTP/1.1 ") < asked {
            let n = tokio::time::timeout(Duration::from_secs(10), stream.read(&mut buf))
                .await
                .expect("the server stopped answering")
                .unwrap();
            assert!(n > 0, "the connection was closed");
            answers.extend_from_slice(&buf[..n]);
        }
    }
    let served = count(&answers, b"HTTP/1.1 200");
    let refused = count(&answers, b"HTTP/1.1 429");
    assert_eq!(served + refused, asked);
    // As many as there may be at once, and the few that a second brings.
    assert!((most..most + 60).contains(&served), "{served} served");
    assert!(refused > 0);
}

/// A carriage return is white space to a JSON parser and a line break to
/// whoever checks a signature: `meta` with one would be taken here and then
/// shown by every honest client as signed by nobody.
#[tokio::test]
async fn meta_with_a_carriage_return_is_not_taken() {
    let (_server, mut owner, ready, _) = server_with(&[]).await;
    let text = channel_id(&ready, "text");
    for (n, meta) in ["{\"at\":[]}\r", "\r{\"at\":[]}", "{\"at\":\r[]}"]
        .into_iter()
        .enumerate()
    {
        let id = format!("carriagereturn{n:04}");
        let ts = now_ms();
        let sig = owner.sign(&auth::message_payload_v2(
            &owner.server_id,
            &text,
            &id,
            ts,
            meta,
            "x",
        ));
        owner
            .send(
                json!({"t": "send", "channel": text, "id": id, "content": "x", "ts": ts,
                         "meta": meta, "sig": sig}),
            )
            .await;
        assert_eq!(owner.recv_t("error").await["code"], "bad_request");
    }
}

// Review 3: what the requests of a member leave behind.
impl Client {
    async fn say_meta(&mut self, channel: &str, id: &str, meta: &str, content: &str) {
        let ts = 1_700_000_000_000i64;
        let sig = self.sign(&auth::message_payload_v2(
            &self.server_id,
            channel,
            id,
            ts,
            meta,
            content,
        ));
        self.send(json!({"t": "send", "channel": channel, "id": id, "ts": ts,
            "content": content, "meta": meta, "sig": sig}))
            .await;
    }
    async fn edit_meta(&mut self, channel: &str, id: &str, meta: &str, content: &str, ts: i64) {
        let sig = self.sign(&auth::edit_payload(
            &self.server_id,
            channel,
            id,
            ts,
            meta,
            content,
        ));
        self.send(json!({"t": "edit", "channel": channel, "id": id, "ts": ts,
            "content": content, "meta": meta, "sig": sig}))
            .await;
    }
    /// Every frame that comes in within a moment.
    async fn frames(&mut self) -> Vec<Value> {
        tokio::time::sleep(Duration::from_millis(300)).await;
        self.send(json!({"t": "fence"})).await;
        let mut out = Vec::new();
        loop {
            let f = self.recv().await;
            if f["t"] == "error"
                && f["message"]
                    .as_str()
                    .is_some_and(|m| m.starts_with("Malformed"))
            {
                return out;
            }
            out.push(f);
        }
    }
}

#[tokio::test]
async fn r3_own_other_device_learns_of_a_new_conversation() {
    let (server, _owner, _, mut others) = server_with(&["Mia", "Max"]).await;
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let key = mia.key.clone();
    let (mut laptop, _) = again(&server, &key, "Mia").await;
    mia.send(json!({"t": "dm_open", "user": max.id})).await;
    let dm = mia.recv_t("dm").await["dm"]["channel"]
        .as_str()
        .unwrap()
        .to_owned();
    mia.say(&dm, "firstfirstfirst1", "hello").await;
    max.recv_t("dm").await;
    max.recv_t("message").await;
    max.say(&dm, "replyreplyreply1", "hi back").await;
    mia.recv_t("message").await;
    mia.recv_t("message").await;
    let got = laptop.frames().await;
    let kinds: Vec<&str> = got.iter().map(|f| f["t"].as_str().unwrap()).collect();
    let first_msg = kinds.iter().position(|k| *k == "message").unwrap();
    assert!(kinds[..first_msg].contains(&"dm"), "{kinds:?}");
    // Told once, and the device that opened it not again.
    assert_eq!(kinds.iter().filter(|k| **k == "dm").count(), 1);
    assert!(mia.frames().await.iter().all(|f| f["t"] != "dm"));
}

#[tokio::test]
async fn r3_claiming_with_a_member_online_is_told() {
    let (server, mut owner, _, mut others) = server_with(&["Mia"]).await;
    let mut mia = others.pop().unwrap();
    let cfg = Config::parse_from([
        "schatter".to_owned(),
        format!("--data-dir={}", server.dir.display()),
    ]);
    let token = schatter_server::reset_owner(&cfg).unwrap();
    owner.frames().await;
    mia.frames().await;
    let (_second, verdict) = Client::connect(
        &server,
        mia.key.clone(),
        Join {
            name: "Mia",
            claim: Some(&token),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(verdict["me"]["role"], "owner");
    let a = owner.frames().await;
    let b = mia.frames().await;
    // Who was owner, and the new one's first device, are told everything
    // again: with the roles as they are now.
    for (frames, role) in [(a, "admin"), (b, "owner")] {
        let ready = frames.iter().find(|f| f["t"] == "ready").unwrap();
        assert_eq!(ready["me"]["role"], role);
    }
    // It is in the log, on the server's word.
    owner.send(json!({"t": "audit_get"})).await;
    let entry = owner.recv_t("audit").await["entries"][0].clone();
    assert_eq!(entry["actor"], mia.id.as_str());
    assert!(entry["sig"].is_null());
    let act: Value = serde_json::from_str(entry["act"].as_str().unwrap()).unwrap();
    assert_eq!(act, json!({"k": "role", "user": mia.id, "role": "owner"}));
}

#[tokio::test]
async fn r3_an_edit_that_keeps_an_old_mention_is_taken() {
    let (_server, mut owner, ready, mut others) = server_with(&["Mia", "Max"]).await;
    let text = channel_id(&ready, "text");
    let max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let meta = format!(r#"{{"at":["{}"]}}"#, max.id);
    mia.say_meta(&text, "mentionmention01", &meta, "my password is hunter2")
        .await;
    mia.recv_t("message").await;
    mia.edit_meta(
        &text,
        "mentionmention01",
        &meta,
        "redacted",
        1_700_000_000_001,
    )
    .await;
    assert_eq!(mia.recv_t("edited").await["content"], "redacted");
    owner
        .acted(json!({"k": "kick", "user": max.id, "reason": null}))
        .await;
    mia.edit_meta(
        &text,
        "mentionmention01",
        &meta,
        "redacted again",
        1_700_000_000_002,
    )
    .await;
    let got = mia.frames().await;
    assert!(got.iter().any(|f| f["t"] == "edited"));
}

#[tokio::test]
async fn r3_an_edit_by_a_former_moderator_keeps_everyone() {
    let (_server, mut owner, ready, mut others) = server_with(&["Mia"]).await;
    let text = channel_id(&ready, "text");
    let mut mia = others.pop().unwrap();
    owner
        .acted(json!({"k": "role", "user": mia.id, "role": "mod"}))
        .await;
    mia.say_meta(&text, "everyoneeveryone", r#"{"all":true}"#, "typo")
        .await;
    mia.recv_t("message").await;
    owner
        .acted(json!({"k": "role", "user": mia.id, "role": "member"}))
        .await;
    mia.edit_meta(
        &text,
        "everyoneeveryone",
        r#"{"all":true}"#,
        "fixed",
        1_700_000_000_002,
    )
    .await;
    let got = mia.frames().await;
    assert!(got.iter().any(|f| f["t"] == "edited"));
    // What an edit adds is checked as ever.
    mia.say(&text, "nobodynobody0001", "hi").await;
    mia.edit_meta(
        &text,
        "nobodynobody0001",
        r#"{"all":true}"#,
        "hi",
        1_700_000_000_002,
    )
    .await;
    assert_eq!(mia.recv_t("error").await["code"], "forbidden");
    let stranger = format!(r#"{{"at":["{}"]}}"#, "ab".repeat(32));
    mia.edit_meta(
        &text,
        "nobodynobody0001",
        &stranger,
        "hi",
        1_700_000_000_003,
    )
    .await;
    assert_eq!(mia.recv_t("error").await["code"], "bad_request");
}

#[tokio::test]
async fn r3_a_blocked_persons_mention_is_not_counted() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia", "Max"]).await;
    let text = channel_id(&ready, "text");
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    mia.send(json!({"t": "read", "channel": text, "seq": 0}))
        .await;
    mia.recv_t("read").await;
    mia.send(json!({"t": "block", "user": max.id, "on": true}))
        .await;
    mia.recv_t("dm_settings").await;
    let meta = format!(r#"{{"at":["{}"]}}"#, mia.id);
    max.say_meta(&text, "blockedblocked01", &meta, "hey").await;
    max.recv_t("message").await;
    let (_m, ready) = again(&server, &mia.key.clone(), "Mia").await;
    let c = ready["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == text.as_str())
        .unwrap()
        .clone();
    assert_eq!(c["mentions"], 0);
    // One from before the block goes and comes with it.
    let author = max.id.clone();
    let count = async |mia: &mut Client, on: bool| {
        mia.send(json!({"t": "block", "user": author, "on": on}))
            .await;
        mia.recv_t("dm_settings").await;
        let (_, ready) = again(&server, &mia.key, "Mia").await;
        channel_named(&ready, "general").unwrap()["mentions"].clone()
    };
    assert_eq!(count(&mut mia, false).await, 0);
    max.say_meta(&text, "beforetheblock01", &meta, "hey").await;
    max.recv_t("message").await;
    assert_eq!(count(&mut mia, true).await, 0);
    assert_eq!(count(&mut mia, false).await, 1);
    assert_eq!(count(&mut mia, true).await, 0);
    // Nor is their @everyone.
    owner
        .acted(json!({"k": "role", "user": max.id, "role": "mod"}))
        .await;
    max.say_meta(&text, "blockedblocked02", r#"{"all":true}"#, "all of you")
        .await;
    max.recv_t("message").await;
    let (_m, ready) = again(&server, &mia.key.clone(), "Mia").await;
    assert_eq!(channel_named(&ready, "general").unwrap()["mentions"], 0);
}

#[tokio::test]
async fn r3_two_pictures_with_one_thumbnail() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia"]).await;
    let text = channel_id(&ready, "text");
    let mut mia = others.pop().unwrap();
    let small = png(64, 64);
    let thumb = sha256(&small);
    let mut hashes = Vec::new();
    // As the web client uploads them: each picture's thumbnail before it.
    for size in 1000..1003 {
        mia.upload(&server, &text, &small).await;
        hashes.push(mia.upload(&server, &text, &blob(size)).await);
    }
    let file = |n: usize| {
        json!({"h": hashes[n], "n": "a.png", "s": 1000 + n, "m": "image/png",
               "w": 64, "ht": 64, "t": thumb})
    };
    // Two in one message, and one in the next.
    let two = json!({"files": [file(0), file(1)]});
    let got = mia.send_meta(&text, "samethumbsametb1", "", &two).await;
    assert_eq!(got["t"], "message", "{got}");
    let one = json!({"files": [file(2)]});
    let got = mia.send_meta(&text, "samethumbsametb2", "", &one).await;
    assert_eq!(got["t"], "message", "{got}");
    // The same file twice is still refused, and so is a thumbnail that is
    // one of the files.
    let a = mia.upload(&server, &text, &blob(900)).await;
    let f = |t: Option<&str>| json!({"h": a, "n": "b", "s": 900, "m": "image/png", "t": t});
    for files in [json!([f(None), f(None)]), json!([f(Some(&a))])] {
        let got = mia
            .send_meta(&text, "samethumbsametb3", "", &json!({"files": files}))
            .await;
        assert_eq!(got["code"], "bad_request", "{got}");
    }
    // Someone else's thumbnail is not theirs to attach.
    let mine = owner.upload(&server, &text, &blob(800)).await;
    let theft = json!({"files": [{"h": mine, "n": "c", "s": 800, "m": "image/png", "t": thumb}]});
    let got = owner.send_meta(&text, "samethumbsametb4", "", &theft).await;
    assert_eq!(got["code"], "bad_request", "{got}");
}

/// A byte that is no text in what the client wrote of X-Forwarded-For does
/// not hide what the proxy added behind it.
#[tokio::test]
async fn r3_a_client_cannot_hide_its_address_from_the_proxys_word() {
    let server = start(&["--trust-proxy", "--open", "--public-url=http://chat.test"]).await;
    let mut verdicts = Vec::new();
    for n in 0..4 {
        let name = format!("someone{n}");
        let join = Join {
            name: &name,
            host: Some("chat.test"),
            forwarded: Some(b"\xff, 198.51.100.9"),
            ..Default::default()
        };
        verdicts.push(Client::connect(&server, new_key(), join).await.1);
    }
    assert!(verdicts[..3].iter().all(|v| v["t"] == "ready"));
    assert_eq!(verdicts[3]["code"], "rate_limited");
}

/// A claim counts even where the connection that made it is turned away:
/// everyone is told all the same.
#[tokio::test]
async fn r3_a_claim_from_one_place_too_many_is_told() {
    let (server, mut owner, _, mut others) = server_with(&["Mia"]).await;
    let mut mia = others.pop().unwrap();
    let mut places = Vec::new();
    for _ in 1..8 {
        places.push(again(&server, &mia.key, "Mia").await);
    }
    let cfg = Config::parse_from([
        "schatter".to_owned(),
        format!("--data-dir={}", server.dir.display()),
    ]);
    let token = schatter_server::reset_owner(&cfg).unwrap();
    owner.frames().await;
    mia.frames().await;
    let join = Join {
        name: "Mia",
        claim: Some(&token),
        ..Default::default()
    };
    let (_, verdict) = Client::connect(&server, mia.key.clone(), join).await;
    assert_eq!(verdict["code"], "rate_limited", "{verdict}");
    for (who, role) in [(&mut owner, "admin"), (&mut mia, "owner")] {
        let frames = who.frames().await;
        let ready = frames.iter().find(|f| f["t"] == "ready").unwrap();
        assert_eq!(ready["me"]["role"], role);
    }
}

/// Revoking an invite that brought someone in ends it and keeps who they
/// came through.
#[tokio::test]
async fn r3_a_revoked_invite_still_says_who_invited() {
    let (server, mut owner, _, mut others) = server_with(&["Mo"]).await;
    let mut mo = others.pop().unwrap();
    owner
        .acted(json!({"k": "role", "user": mo.id, "role": "mod"}))
        .await;
    mo.act(json!({"k": "invite_create"})).await;
    let code = mo.recv_t("invite").await["code"]
        .as_str()
        .unwrap()
        .to_owned();
    let join = |name| Join {
        name,
        invite: Some(&code),
        ..Default::default()
    };
    let (troll, verdict) = Client::connect(&server, new_key(), join("Troll")).await;
    assert_eq!(verdict["t"], "ready");
    mo.acted(json!({"k": "invite_revoke", "code": code})).await;
    // It lets nobody in, and is not revoked a second time.
    let (_, verdict) = Client::connect(&server, new_key(), join("Another")).await;
    assert_eq!(verdict["code"], "invite_required");
    assert_eq!(
        mo.refused(json!({"k": "invite_revoke", "code": code}))
            .await,
        "not_found"
    );
    // Nor listed, as nothing is left to revoke.
    mo.send(json!({"t": "invite_list"})).await;
    let listed = mo.recv_t("invites").await["invites"].clone();
    let listed = listed.as_array().unwrap();
    assert!(listed.iter().all(|i| i["code"] != code.as_str()));
    owner
        .send(json!({"t": "member_info", "user": troll.id}))
        .await;
    let info = owner.recv_t("member_info").await["info"].clone();
    assert_eq!(info["invited_by"], mo.id.as_str());
}

/// Whoever may invite can see and end their own invites, and no others.
#[tokio::test]
async fn r3_a_member_ends_their_own_invites_only() {
    let (_server, mut owner, _, mut others) = server_with(&["Mia", "Max"]).await;
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    owner
        .acted(json!({"k": "server_update", "invites_by": "member"}))
        .await;
    let mut codes = Vec::new();
    for who in [&mut mia, &mut max] {
        who.act(json!({"k": "invite_create"})).await;
        codes.push(
            who.recv_t("invite").await["code"]
                .as_str()
                .unwrap()
                .to_owned(),
        );
    }
    mia.send(json!({"t": "invite_list"})).await;
    let listed = mia.recv_t("invites").await["invites"].clone();
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["code"], codes[0].as_str());
    // Someone else's looks like one that is not there.
    for code in [codes[1].as_str(), "abcdefghjkmn"] {
        let revoke = json!({"k": "invite_revoke", "code": code});
        assert_eq!(mia.refused(revoke).await, "not_found");
    }
    mia.acted(json!({"k": "invite_revoke", "code": codes[0]}))
        .await;
    mia.send(json!({"t": "invite_list"})).await;
    assert_eq!(mia.recv_t("invites").await["invites"], json!([]));
}

/// Nobody could lift a mute or a timeout from an owner.
#[tokio::test]
async fn r3_a_new_owner_is_not_muted() {
    let (_server, mut owner, ready, mut others) = server_with(&["Mia"]).await;
    let mut mia = others.pop().unwrap();
    let lounge = channel_id(&ready, "voice");
    let offer = include_str!("fixtures/chrome_offer.sdp");
    mia.send(json!({"t": "voice_join", "channel": lounge, "sdp": offer}))
        .await;
    owner.voice_state_of(&mia.id).await;
    owner
        .acted(json!({"k": "voice_mute", "user": mia.id, "on": true}))
        .await;
    let until = now_ms() + 3_600_000;
    owner
        .acted(json!({"k": "timeout", "user": mia.id, "until": until}))
        .await;
    mia.frames().await;
    owner
        .acted(json!({"k": "role", "user": mia.id, "role": "owner"}))
        .await;
    let frames = mia.frames().await;
    let me = &frames.iter().rfind(|f| f["t"] == "ready").unwrap()["me"];
    assert_eq!(me["role"], "owner");
    assert!(me["muted_until"].is_null(), "{me}");
    // What the server holds them to in voice, too.
    if let Some(state) = frames.iter().rfind(|f| f["t"] == "voice_state") {
        assert_ne!(state["state"]["gagged"], true, "{state}");
    }
    mia.send(json!({"t": "voice_leave"})).await;
    mia.send(json!({"t": "voice_join", "channel": lounge, "sdp": offer}))
        .await;
    loop {
        let state = owner.voice_state_of(&mia.id).await;
        if state["channel"].is_string() {
            assert_ne!(state["gagged"], true, "{state}");
            break;
        }
    }
}

/// A ban that ran out is not told as one.
#[tokio::test]
async fn r3_a_ban_that_ran_out_is_over() {
    let (_server, mut owner, _, mut others) = server_with(&["Mia"]).await;
    let mia = others.pop().unwrap();
    let status = async |owner: &mut Client| {
        owner
            .send(json!({"t": "member_info", "user": mia.id}))
            .await;
        owner.recv_t("member_info").await["info"]["status"].clone()
    };
    let until = now_ms() + 1_000;
    owner
        .acted(json!({"k": "ban", "user": mia.id, "until": until}))
        .await;
    assert_eq!(status(&mut owner).await, "banned");
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    assert_eq!(status(&mut owner).await, "kicked");
}

/// However far back an admin's client puts a channel, the others can still
/// be put behind it.
#[tokio::test]
async fn r3_channel_places_do_not_run_out() {
    let (_server, mut owner, ready, _others) = server_with(&[]).await;
    let first = channel_id(&ready, "text");
    let place =
        |id: &str, position: i64| json!({"k": "channel_update", "id": id, "position": position});
    owner.acted(place(&first, 100_000)).await;
    owner
        .acted(json!({"k": "channel_create", "name": "late", "kind": "text"}))
        .await;
    let frames = owner.frames().await;
    let ready = frames.iter().rfind(|f| f["t"] == "ready");
    let late = channel_named(ready.unwrap(), "late").unwrap().clone();
    assert_eq!(late["position"], 2);
    owner.acted(place(&first, 3)).await;
    let frames = owner.frames().await;
    let ready = frames.iter().rfind(|f| f["t"] == "ready").unwrap();
    let order: Vec<&str> = ready["channels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(order, ["Lounge", "late", "general"]);
    assert_eq!(owner.refused(place(&first, 100_001)).await, "bad_request");
    assert_eq!(owner.refused(place(&first, -1)).await, "bad_request");
}

// Guest mode: who only joined sees what is opened to them, from the day
// they came, and may do little. Every rule is tried by a client that asks
// for what the official one never would.

/// The names of the channels in a `ready`, in its order.
fn channel_names(ready: &Value) -> Vec<&str> {
    let channels = ready["channels"].as_array().unwrap();
    channels
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect()
}

fn id_named(ready: &Value, name: &str) -> String {
    let channel = channel_named(ready, name).unwrap_or_else(|| panic!("no {name}: {ready}"));
    channel["id"].as_str().unwrap().to_owned()
}

fn view(channel: &str, subjects: Value) -> Value {
    json!({"k": "acl_set", "channel": channel, "perm": "view", "subjects": subjects})
}

fn role(user: &str, role: &str) -> Value {
    json!({"k": "role", "user": user, "role": role})
}

/// A server in guest mode, its owner, their `ready`, and `guests`.
async fn guest_house(guests: &[&str]) -> (TestServer, Client, Value, Vec<Client>) {
    server_with_args(&["--guest-mode=on"], guests).await
}

/// Lets `name` in through a new invite.
async fn let_in(server: &TestServer, owner: &mut Client, name: &str) -> (Client, Value) {
    let code = invite_by(owner).await;
    let join = Join {
        name,
        invite: Some(&code),
        ..Default::default()
    };
    let (client, ready) = Client::connect(server, new_key(), join).await;
    assert_eq!(ready["t"], "ready", "{ready}");
    assert_eq!(ready["me"]["role"], "member");
    (client, ready)
}

/// The last `ready` among what came in within a moment.
async fn settled(client: &mut Client) -> Value {
    let frames = client.frames().await;
    let ready = frames.into_iter().rfind(|f| f["t"] == "ready");
    ready.expect("a ready")
}

impl Client {
    async fn code_for(&mut self, frame: Value) -> String {
        self.refusal_of(frame).await["code"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// Made a member by `owner`, and told so.
    async fn vouched(&mut self, owner: &mut Client) -> Value {
        owner.acted(role(&self.id, "regular")).await;
        self.resynced(|r| r["me"]["role"] == "regular").await
    }

    /// The ids of what `history` with these fields holds, and `more`,
    /// `more_after`.
    async fn log(&mut self, channel: &str, page: Value) -> (Vec<String>, bool, bool) {
        let mut frame = json!({"t": "history", "channel": channel});
        for (key, value) in page.as_object().unwrap() {
            frame[key] = value.clone();
        }
        self.send(frame).await;
        let page = loop {
            let frame = self.recv().await;
            assert_ne!(frame["t"], "error", "{frame}");
            if frame["t"] == "history" {
                break frame;
            }
        };
        let ids = page["messages"].as_array().unwrap().iter();
        (
            ids.map(|m| m["id"].as_str().unwrap().to_owned()).collect(),
            page["more"].as_bool().unwrap(),
            page["more_after"].as_bool().unwrap_or(false),
        )
    }
}

const OLD: &str = "guestoldmessage1";
const NEW: &str = "guestnewmessage1";

/// Frames about a message that is there already.
const ABOUT: [&str; 4] = ["edited", "deleted", "reaction", "file_changed"];

#[tokio::test]
async fn a_new_server_starts_with_a_lobby_and_its_guests_see_nothing_else() {
    // Started as it is without any flag, which `start` does not do.
    let dir = std::env::temp_dir().join(format!("schatter-test-{}", auth::random_hex::<8>()));
    let bound = Server::bind(Config::parse_from([
        "schatter".to_owned(),
        "--listen=127.0.0.1:0".to_owned(),
        "--voice-port=0".to_owned(),
        "--voice-ip=127.0.0.1".to_owned(),
        format!("--data-dir={}", dir.display()),
    ]))
    .await
    .unwrap();
    let server = TestServer {
        addr: bound.addr,
        claim: bound.claim_token.clone().unwrap(),
        dir: dir.clone(),
    };
    serving(bound, &dir);
    let join = Join {
        name: "Olivia",
        claim: Some(&server.claim),
        ..Default::default()
    };
    let (mut owner, ready) = Client::connect(&server, new_key(), join).await;
    assert_eq!(ready["server"]["guests"], true, "{ready}");
    assert!(lists(&ready["server"], "guests"));
    assert_eq!(channel_names(&ready), ["general", "Lounge", "Lobby"]);
    for name in ["general", "Lounge", "Lobby"] {
        let c = channel_named(&ready, name).unwrap();
        // Every member sees all three: none is marked as closed.
        assert_eq!(c["restricted"], Value::Null, "{c}");
        let open = if name == "Lobby" {
            json!(true)
        } else {
            Value::Null
        };
        assert_eq!(c["guests"], open, "{c}");
    }
    let lobby = channel_named(&ready, "Lobby").unwrap();
    assert_eq!(lobby["kind"], "voice");
    let (general, lounge) = (id_named(&ready, "general"), id_named(&ready, "Lounge"));
    let lobby = id_named(&ready, "Lobby");

    owner.in_voice(&lounge).await;
    let (mut gus, ready) = let_in(&server, &mut owner, "Gus").await;
    assert_eq!(channel_names(&ready), ["Lobby"]);
    assert_eq!(ready["voice"], json!([]), "{ready}");
    let mut can: Vec<&str> = ready["channels"][0]["can"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_str().unwrap())
        .collect();
    can.sort_unstable();
    assert_eq!(can, ["react", "send", "speak", "view"]);

    // What is not open to him is refused like what is not there.
    let offer = include_str!("fixtures/chrome_offer.sdp");
    let nowhere = "ab".repeat(12);
    for channel in [&general, &lounge, &nowhere] {
        for frame in [
            json!({"t": "history", "channel": channel}),
            json!({"t": "messages_get", "channel": channel, "ids": [OLD]}),
            json!({"t": "read", "channel": channel, "seq": 1}),
            json!({"t": "notify_set", "scope": channel, "level": "all"}),
            json!({"t": "voice_join", "channel": channel, "sdp": offer}),
            json!({"t": "file_begin", "id": "fileidfileidfile1", "channel": channel,
                   "size": 10, "sha256": "ab".repeat(32)}),
        ] {
            let refused = gus.refusal_of(frame.clone()).await;
            assert_eq!(refused["code"], "not_found", "{frame}: {refused}");
        }
        gus.say(channel, "intruderintruder", "hello?").await;
        assert_eq!(gus.error_code().await, "not_found");
        gus.eph(channel, "psst", None).await;
        assert_eq!(gus.error_code().await, "not_found");
    }

    // Nor is he told what happens there: words, voice, a new channel, one
    // that is renamed, one that goes.
    gus.quiet().await;
    owner.say(&general, OLD, "among members").await;
    owner.eph(&general, "among members", None).await;
    owner.send(json!({"t": "voice_leave"})).await;
    owner
        .acted(json!({"k": "channel_create", "name": "plans", "kind": "text"}))
        .await;
    owner
        .acted(json!({"k": "channel_update", "id": general, "topic": "secret topic"}))
        .await;
    owner
        .acted(json!({"k": "channel_delete", "id": lounge}))
        .await;
    for frame in gus.frames().await {
        let said = frame.to_string();
        for hidden in [
            &*general,
            &*lounge,
            "plans",
            "secret topic",
            "among members",
        ] {
            assert!(!said.contains(hidden), "{hidden} in {frame}");
        }
    }

    // In the lobby he takes part; who becomes a member sees the rest.
    gus.say(&lobby, NEW, "hello").await;
    assert_eq!(owner.recv_t("message").await["m"]["content"], "hello");
    let ready = gus.vouched(&mut owner).await;
    assert_eq!(channel_names(&ready), ["general", "Lobby", "plans"]);
    // The mode is the database's from here on, not the flag's.
    let server_id = gus.server_id.clone();
    let owner_key = owner.key.clone();
    let server2 = restart_in(&dir, &["--guest-mode=off"]).await;
    let (_owner, ready) = again(&server2, &owner_key, "Olivia").await;
    assert_eq!(ready["server"]["id"], server_id.as_str());
    assert_eq!(ready["server"]["guests"], true);
}

#[tokio::test]
async fn a_server_that_is_there_already_keeps_guest_mode_off() {
    let dir = std::env::temp_dir().join(format!("schatter-test-{}", auth::random_hex::<8>()));
    let server = start_in(dir.clone(), &[]).await;
    let join = Join {
        name: "Olivia",
        claim: Some(&server.claim),
        ..Default::default()
    };
    let (owner, ready) = Client::connect(&server, new_key(), join).await;
    assert_eq!(ready["server"]["guests"], false, "{ready}");
    assert!(lists(&ready["server"], "guests"));
    assert_eq!(channel_names(&ready), ["general", "Lounge"]);

    let setting: String = database(&server)
        .query_row("SELECT value FROM meta WHERE key = 'guests'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(setting, "off");

    // Neither the flag nor its absence changes it, nor a database from
    // before there was a setting.
    for (round, args) in [&["--guest-mode=on"][..], &[], &[]].into_iter().enumerate() {
        if round == 2 {
            stop(&dir).await;
            database(&server)
                .execute("DELETE FROM meta WHERE key = 'guests'", [])
                .unwrap();
        }
        let server = std::mem::ManuallyDrop::new(restart_in(&dir, args).await);
        let (_owner, ready) = again(&server, &owner.key, "Olivia").await;
        assert_eq!(ready["server"]["guests"], false, "round {round}");
        assert_eq!(channel_names(&ready), ["general", "Lounge"]);
    }
}

/// Who a channel's list shows it to and who is sent what is said there are
/// the same people, for every kind of list, the server's defaults included.
#[tokio::test]
async fn only_a_channel_s_own_list_lets_a_guest_in() {
    let (_server, mut owner, ready, mut others) = guest_house(&["Gus", "Greta", "Mia", "Mo"]).await;
    let general = id_named(&ready, "general");
    let mut mo = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let mut greta = others.pop().unwrap();
    let mut gus = others.pop().unwrap();
    mia.vouched(&mut owner).await;
    owner.acted(role(&mo.id, "mod")).await;
    owner
        .acted(json!({"k": "group_create", "name": "friends"}))
        .await;
    let ready = settled(&mut owner).await;
    let group = ready["groups"][0]["id"].as_str().unwrap().to_owned();
    // Both a guest and a member are in the group.
    for user in [&greta.id, &mia.id] {
        owner
            .acted(json!({"k": "group_member", "group": group, "user": user, "on": true}))
            .await;
    }
    let him = format!("u:{}", gus.id);
    let friends = format!("g:{group}");
    // The server's default list, the channel's own, and who sees it then:
    // Gus, Greta (guests), Mia (member), Mo (moderator).
    let none = Value::Null;
    let cases = [
        (none.clone(), none.clone(), [false, false, true, true]),
        (
            json!(["r:member"]),
            none.clone(),
            [false, false, true, true],
        ),
        (
            json!([him, friends]),
            none.clone(),
            [false, false, true, false],
        ),
        (json!(["r:mod"]), none.clone(), [false, false, false, true]),
        (none.clone(), json!(["r:member"]), [true, true, true, true]),
        (
            none.clone(),
            json!(["r:regular"]),
            [false, false, true, true],
        ),
        (none.clone(), json!(["r:mod"]), [false, false, false, true]),
        (none.clone(), json!([him]), [true, false, false, false]),
        (none.clone(), json!([friends]), [false, true, true, false]),
        (
            none.clone(),
            json!([him, "r:mod"]),
            [true, false, false, true],
        ),
        (
            json!(["r:mod"]),
            json!(["r:member"]),
            [true, true, true, true],
        ),
        (
            json!(["r:member"]),
            json!(["r:mod"]),
            [false, false, false, true],
        ),
    ];
    for (n, (defaults, own, seen)) in cases.into_iter().enumerate() {
        owner.acted(view("", defaults.clone())).await;
        owner.acted(view(&general, own.clone())).await;
        owner.quiet().await;
        for client in [&mut gus, &mut greta, &mut mia, &mut mo] {
            client.quiet().await;
        }
        let id = format!("guestlistmsg{n:04}");
        owner.say(&general, &id, "who hears this").await;
        for (client, seen) in [&mut gus, &mut greta, &mut mia, &mut mo]
            .into_iter()
            .zip(seen)
        {
            let what = format!("defaults {defaults}, own {own}, {}", client.id);
            let frames = client.frames().await;
            let told = frames.iter().any(|f| f["t"] == "message");
            assert_eq!(told, seen, "told: {what}");
            client
                .send(json!({"t": "messages_get", "channel": general, "ids": [id]}))
                .await;
            let answer = loop {
                let f = client.recv().await;
                if f["t"] == "messages" || f["t"] == "error" {
                    break f;
                }
            };
            assert_eq!(answer["t"] == "messages", seen, "reads: {what}: {answer}");
        }
    }
}

#[tokio::test]
async fn a_guest_does_what_guests_may_even_where_a_list_names_them_for_more() {
    let (server, mut owner, ready, mut others) = guest_house(&["Gus", "Mia"]).await;
    let lobby = id_named(&ready, "Lobby");
    let mut mia = others.pop().unwrap();
    let mut gus = others.pop().unwrap();
    // A file uploaded as a member and attached as a guest is not taken.
    gus.vouched(&mut owner).await;
    let file = blob(1000);
    let hash = gus.upload(&server, &lobby, &file).await;
    owner.acted(role(&gus.id, "member")).await;
    for perm in ["attach", "share", "manage_messages", "mention_everyone"] {
        for channel in [&*lobby, ""] {
            owner
                .acted(json!({"k": "acl_set", "channel": channel, "perm": perm,
                              "subjects": [format!("u:{}", gus.id), "r:member"]}))
                .await;
        }
    }
    let ready = settled(&mut gus).await;
    let can = ready["channels"][0]["can"].as_array().unwrap();
    for perm in ["attach", "share", "manage_messages", "mention_everyone"] {
        assert!(!can.contains(&json!(perm)), "{can:?}");
    }
    let refused = gus
        .send_meta(&lobby, "guestfileguest01", "", &file_meta(&hash, 1000))
        .await;
    assert_eq!(refused["code"], "forbidden", "{refused}");
    let refused = gus.begin_with(&lobby, &blob(500)).await;
    assert_eq!(refused["code"], "forbidden", "{refused}");
    for meta in [json!({"all": true}), json!({"here": true})] {
        let refused = gus
            .send_meta(&lobby, "guestpingguest01", "all!", &meta)
            .await;
        assert_eq!(refused["code"], "forbidden", "{meta}: {refused}");
    }
    let refused = gus
        .refusal_of(json!({"t": "files_list", "channel": lobby}))
        .await;
    assert_eq!(refused["code"], "forbidden", "{refused}");
    mia.say(&lobby, NEW, "mine").await;
    gus.recv_t("message").await;
    gus.delete(&lobby, NEW).await;
    assert_eq!(gus.error_code().await, "forbidden");

    // Heard, and shown the screens of others, but sharing none.
    owner.in_voice(&lobby).await;
    gus.in_voice(&lobby).await;
    let state = owner.voice_state_of(&gus.id).await;
    assert_eq!(state["listen_only"], Value::Null, "{state}");
    assert_eq!(gus.share_refused().await["code"], "forbidden");
    let refused = gus.refusal_of(json!({"t": "camera_start"})).await;
    assert_eq!(refused["code"], "forbidden", "{refused}");
    owner
        .send(json!({"t": "screen_start", "audio": false}))
        .await;
    assert_eq!(gus.voice_state_of(&owner.id).await["screen"], true);
    gus.send(json!({"t": "screen_watch", "user": owner.id, "watch": true}))
        .await;
    let state = gus.voice_state_of(&owner.id).await;
    assert_eq!(state["viewers"], json!([gus.id]), "{state}");

    // What the lists say of writing and speaking still holds for him.
    owner
        .acted(json!({"k": "acl_set", "channel": lobby, "perm": "send", "subjects": ["r:regular"]}))
        .await;
    gus.say(&lobby, "guestguestguest1", "may I?").await;
    assert_eq!(gus.error_code().await, "not_found");
    owner
        .acted(
            json!({"k": "acl_set", "channel": lobby, "perm": "speak", "subjects": ["r:regular"]}),
        )
        .await;
    let state = owner.voice_state_of(&gus.id).await;
    assert_eq!(state["listen_only"], true, "{state}");
}

#[tokio::test]
async fn what_was_said_before_a_guest_came_is_not_there_for_them() {
    let (server, mut owner, ready, mut others) = guest_house(&["Mia"]).await;
    let mut mia = others.pop().unwrap();
    let lobby = id_named(&ready, "Lobby");
    mia.vouched(&mut owner).await;
    // Before: a message with a file that pings everyone, and a reaction.
    let file = blob(1000);
    let hash = owner.upload(&server, &lobby, &file).await;
    let mut meta = file_meta(&hash, 1000);
    meta["files"][0]["n"] = json!("before.bin");
    meta["all"] = json!(true);
    let old = owner.send_meta(&lobby, OLD, "before", &meta).await["m"].clone();
    let old_file = old["files"][0]["id"].as_str().unwrap().to_owned();
    let second = "guestoldmessage2";
    owner.say(&lobby, second, "also before").await;
    owner.recv_t("message").await;
    mia.react_to(&lobby, OLD, "👍", true, 1).await;
    owner.recv_t("reaction").await;

    let (mut gus, ready) = let_in(&server, &mut owner, "Gus").await;
    let key = ready["file_key"].as_str().unwrap().to_owned();
    assert_eq!(ready["channels"][0]["last_seq"], 0, "{ready}");
    assert_eq!(ready["channels"][0]["mentions"], 0, "{ready}");
    let old_seq = old["seq"].as_i64().unwrap();
    let nothing = (Vec::<String>::new(), false, false);
    for page in [
        json!({}),
        json!({"before": i64::MAX}),
        json!({"before": old_seq + 1}),
        json!({"after": 0}),
        json!({"after": -5}),
        json!({"after": old_seq - 1, "limit": 1}),
    ] {
        assert_eq!(gus.log(&lobby, page.clone()).await, nothing, "{page}");
    }
    let refused = gus
        .code_for(json!({"t": "history", "channel": lobby, "around": OLD}))
        .await;
    assert_eq!(refused, "not_found");
    gus.send(json!({"t": "messages_get", "channel": lobby, "ids": [OLD, second]}))
        .await;
    let got = gus.recv_t("messages").await;
    assert_eq!(got["messages"], json!([]), "{got}");
    assert_eq!(got["gone"], json!([OLD, second]), "{got}");
    assert_eq!(
        gus.code_for(json!({"t": "reactions_get", "id": OLD})).await,
        "not_found"
    );
    gus.react_to(&lobby, OLD, "👀", true, 1).await;
    assert_eq!(gus.error_code().await, "not_found");
    // Not "forbidden", which would say that there is one.
    gus.edit_to(&lobby, OLD, "mine now", 1_700_000_000_005)
        .await;
    assert_eq!(gus.error_code().await, "not_found");
    gus.delete(&lobby, OLD).await;
    assert_eq!(gus.error_code().await, "not_found");
    let reply = gus
        .send_meta(&lobby, "guestreplyguest1", "what?", &json!({"re": OLD}))
        .await;
    assert_eq!(reply["code"], "not_found", "{reply}");
    let path = get_file(&hash, "before.bin", &key);
    assert_eq!(http(&server, "GET", &path, b"").await.0, 404);
    assert_eq!(http(&server, "HEAD", &path, b"").await.0, 404);

    // After: he reads it, and only it, and nothing says there is more.
    // The same file attached again, now where he sees it, is his to load.
    let again_hash = owner.upload(&server, &lobby, &file).await;
    assert_eq!(again_hash, hash);
    let mut meta = file_meta(&hash, 1000);
    meta["files"][0]["n"] = json!("after.bin");
    meta["all"] = json!(true);
    let new = owner.send_meta(&lobby, NEW, "after", &meta).await["m"].clone();
    let (new_seq, new_file) = (
        new["seq"].as_i64().unwrap(),
        new["files"][0]["id"].as_str().unwrap().to_owned(),
    );
    assert_eq!(gus.recv_t("message").await["m"]["content"], "after");
    let only = (vec![NEW.to_owned()], false, false);
    for page in [
        json!({}),
        json!({"after": 0}),
        json!({"after": old_seq - 1}),
        json!({"around": NEW}),
        json!({"limit": 1}),
    ] {
        assert_eq!(gus.log(&lobby, page.clone()).await, only, "{page}");
    }
    assert_eq!(gus.log(&lobby, json!({"before": new_seq})).await, nothing);
    let (status, head, body) = http(&server, "GET", &path, b"").await;
    assert_eq!((status, body), (200, file.clone()));
    assert!(
        head.contains("after.bin") && !head.contains("before.bin"),
        "{head}"
    );
    let (_too, ready) = again(&server, &gus.key, "Gus").await;
    assert_eq!(ready["channels"][0]["last_seq"], new_seq);
    assert_eq!(ready["channels"][0]["mentions"], 1);

    // What happens to the old ones is no news to him: an edit would carry
    // their text. What happens to the new one is.
    gus.quiet().await;
    mia.quiet().await;
    mia.react_to(&lobby, OLD, "🎉", true, 2).await;
    owner
        .edit_to(&lobby, second, "rewritten", 1_700_000_000_005)
        .await;
    owner
        .acted(json!({"k": "file_delete", "file": old_file, "name": "/before.bin"}))
        .await;
    owner.delete(&lobby, OLD).await;
    // A purge or an edit that drops a file is told by the same frames.
    let told = |frames: &[Value]| -> Vec<String> {
        let about = frames.iter().map(|f| f["t"].as_str().unwrap().to_owned());
        let mut about: Vec<String> = about.filter(|t| ABOUT.contains(&t.as_str())).collect();
        about.sort();
        about
    };
    let heard = gus.frames().await;
    assert_eq!(told(&heard), Vec::<String>::new(), "{heard:?}");
    let heard = mia.frames().await;
    let mut all = ABOUT.map(str::to_owned).to_vec();
    all.sort();
    assert_eq!(told(&heard), all, "{heard:?}");

    mia.react_to(&lobby, NEW, "🎉", true, 2).await;
    owner
        .edit_to(&lobby, NEW, "rewritten", 1_700_000_000_005)
        .await;
    let _ = new_file;
    owner.delete(&lobby, NEW).await;
    let heard = gus.frames().await;
    // The edit dropped the file as well.
    assert_eq!(told(&heard), all, "{heard:?}");
}

/// Coming back is coming anew: neither what was said meanwhile nor what
/// they had read, or written, before they left is there.
#[tokio::test]
async fn a_guest_who_comes_back_starts_anew_and_keeps_their_conversations() {
    let (server, mut owner, ready, mut others) = guest_house(&["Gus"]).await;
    let lobby = id_named(&ready, "Lobby");
    let mut gus = others.pop().unwrap();
    gus.say(&lobby, OLD, "I was here").await;
    owner.recv_t("message").await;
    owner.send(json!({"t": "dm_open", "user": gus.id})).await;
    let dm = owner.recv_t("dm").await["dm"]["channel"]
        .as_str()
        .unwrap()
        .to_owned();
    owner.say(&dm, "guestdmguestdm01", "welcome").await;
    gus.recv_t("message").await;
    let key = gus.key.clone();
    gus.act(json!({"k": "leave"})).await;
    gus.closed_with().await;
    owner.say(&lobby, "guestmeanwhile01", "he is gone").await;
    owner.recv_t("message").await;

    let code = invite_by(&mut owner).await;
    let join = Join {
        name: "Gus",
        invite: Some(&code),
        ..Default::default()
    };
    let (mut gus, ready) = Client::connect(&server, key, join).await;
    assert_eq!(ready["t"], "ready", "{ready}");
    assert_eq!(ready["channels"][0]["last_seq"], 0, "{ready}");
    assert_eq!(gus.log(&lobby, json!({})).await.0, Vec::<String>::new());
    gus.edit_to(&lobby, OLD, "I was not", 1_700_000_000_005)
        .await;
    assert_eq!(gus.error_code().await, "not_found");
    // What he wrote he may take away all the same, and hears of it.
    gus.delete(&lobby, OLD).await;
    assert_eq!(gus.recv_t("deleted").await["id"], OLD);
    gus.delete(&lobby, "guestmeanwhile01").await;
    assert_eq!(gus.error_code().await, "not_found");
    // A conversation is its two people's, whenever they came.
    assert_eq!(gus.log(&dm, json!({})).await.0, ["guestdmguestdm01"]);
}

#[tokio::test]
async fn a_guest_answers_people_and_does_not_seek_them_out() {
    let (_server, mut owner, ready, mut others) = guest_house(&["Gus", "Greta", "Mia"]).await;
    let lobby = id_named(&ready, "Lobby");
    let mut mia = others.pop().unwrap();
    let greta = others.pop().unwrap();
    let mut gus = others.pop().unwrap();
    mia.vouched(&mut owner).await;
    for them in [&owner.id, &mia.id, &greta.id] {
        let refused = gus.code_for(json!({"t": "dm_open", "user": them})).await;
        assert_eq!(refused, "guest");
        let refused = gus
            .refusal_of(json!({"t": "presence_get", "user": them}))
            .await;
        assert_eq!(refused["code"], "guest", "{refused}");
        for told in ["joined", "devices", "active"] {
            assert!(!refused.to_string().contains(told), "{refused}");
        }
    }
    // One attempt: a poke that is refused is paid for all the same.
    let poke = gus.poke(&mia.id, "hey").await;
    assert_eq!(gus.refusal(&poke).await, "guest");
    let him = gus.id.clone();
    gus.send(json!({"t": "presence_get", "user": him})).await;
    assert_eq!(gus.recv_t("presence").await["presence"]["user"], *him);
    // The channel of a conversation nobody opened is guessed easily, and
    // is not there all the same.
    let dm = auth::dm_channel_id(&gus.server_id, &gus.id, &mia.id);
    gus.say(&dm, "guestdmguestdm00", "found you").await;
    assert_eq!(gus.error_code().await, "not_found");
    mia.expect_no("poke").await;

    // Mia opens one and writes nothing: to him it is not there, though he
    // can work out its id.
    mia.send(json!({"t": "dm_open", "user": gus.id})).await;
    mia.recv_t("dm").await;
    let refused = gus.code_for(json!({"t": "dm_open", "user": mia.id})).await;
    assert_eq!(refused, "guest");
    let poke = gus.poke(&mia.id, "hey").await;
    assert_eq!(gus.refusal(&poke).await, "guest");
    gus.say(&dm, "guestdmguestdm00", "found you").await;
    assert_eq!(gus.error_code().await, "not_found");
    gus.eph(&dm, "found you", None).await;
    assert_eq!(gus.error_code().await, "not_found");
    for frame in [
        json!({"t": "history", "channel": dm}),
        json!({"t": "read", "channel": dm, "seq": 1}),
        json!({"t": "dm_archive", "channel": dm, "on": true}),
    ] {
        assert_eq!(gus.code_for(frame.clone()).await, "not_found", "{frame}");
    }
    for told in mia.frames().await {
        assert!(!told.to_string().contains("found you"), "{told}");
        assert_ne!(told["t"], "poke", "{told}");
    }

    // Mia writes first: now he answers, pokes back and opens it again.
    mia.say(&dm, "guestdmguestdm01", "hi Gus").await;
    assert_eq!(gus.recv_t("message").await["m"]["content"], "hi Gus");
    gus.say(&dm, "guestdmguestdm02", "hi Mia").await;
    mia.recv_t("message").await;
    assert_eq!(mia.recv_t("message").await["m"]["content"], "hi Mia");
    gus.react_to(&dm, "guestdmguestdm01", "👍", true, 1).await;
    mia.recv_t("reaction").await;
    gus.send(json!({"t": "dm_open", "user": mia.id})).await;
    assert_eq!(gus.recv_t("dm").await["dm"]["channel"], dm.as_str());
    let poke = gus.poke(&mia.id, "hey").await;
    assert_eq!(gus.recv_t("poked").await["id"], poke.as_str());
    mia.recv_t("poke").await;
    // Fleeting words pass, fleeting files do not: not in the conversation,
    // which has no list, and not in the lobby.
    gus.eph(&dm, "psst", None).await;
    assert_eq!(mia.recv_t("eph").await["e"]["content"], "psst");
    let meta = eph_meta(&[b"a file"]);
    gus.quiet().await;
    for channel in [&dm, &lobby] {
        gus.eph(channel, "look", Some(&meta)).await;
        assert_eq!(gus.error_code().await, "guest", "{channel}");
    }
    mia.expect_no("eph").await;
    // Mia sends him one.
    mia.eph(&dm, "look", Some(&meta)).await;
    gus.recv_t("eph").await;
}

#[tokio::test]
async fn a_guest_may_answer_what_was_taken_back_and_is_told_guest_before_anything_else() {
    let (_server, mut owner, _, mut others) = guest_house(&["Gus", "Greta"]).await;
    let greta = others.pop().unwrap();
    let mut gus = others.pop().unwrap();
    // Neither that someone is away nor that they blocked him is said to
    // someone who may not poke them at all.
    let away = greta.id.clone();
    drop(greta);
    owner.went_offline(&away).await;
    owner
        .send(json!({"t": "block", "user": gus.id, "on": true}))
        .await;
    owner.recv_t("dm_settings").await;
    for them in [&away, &owner.id] {
        let poke = gus.poke(them, "hey").await;
        assert_eq!(gus.refusal(&poke).await, "guest");
    }
    owner
        .send(json!({"t": "block", "user": gus.id, "on": false}))
        .await;
    owner.recv_t("dm_settings").await;

    // Written to and taken back is written to.
    owner.send(json!({"t": "dm_open", "user": gus.id})).await;
    let dm = owner.recv_t("dm").await["dm"]["channel"]
        .as_str()
        .unwrap()
        .to_owned();
    owner.say(&dm, "guestdmguestdm01", "oops").await;
    owner.recv_t("message").await;
    owner.delete(&dm, "guestdmguestdm01").await;
    owner.recv_t("deleted").await;
    gus.say(&dm, "guestdmguestdm02", "what was that?").await;
    let m = owner.recv_t("message").await["m"].clone();
    assert_eq!(m["content"], "what was that?");
}

#[tokio::test]
async fn an_answer_to_someone_who_no_longer_sees_the_channel_is_taken_and_pings_nobody() {
    let (server, mut owner, ready, mut others) = guest_house(&["Gus", "Mia", "Max"]).await;
    let general = id_named(&ready, "general");
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let mut gus = others.pop().unwrap();
    for client in [&mut gus, &mut mia, &mut max] {
        client.vouched(&mut owner).await;
    }
    gus.say(&general, OLD, "who is in?").await;
    gus.recv_t("message").await;
    owner.acted(role(&gus.id, "member")).await;
    let gus_id = gus.id.clone();
    let max_id = max.id.clone();
    gus.quiet().await;
    mia.quiet().await;

    // Without the message they wrote, he is named to nobody; nor is
    // someone else who may not see it, next to him or in his place.
    let refused = mia
        .send_meta(&general, NEW, "Gus!", &json!({"at": [gus_id]}))
        .await;
    assert_eq!(refused["code"], "bad_request", "{refused}");
    owner.say(&general, "guestothermessag", "not his").await;
    mia.recv_t("message").await;
    let other = json!({"re": "guestothermessag", "at": [gus_id]});
    let refused = mia.send_meta(&general, NEW, "Gus!", &other).await;
    assert_eq!(refused["code"], "bad_request", "{refused}");
    let stranger = json!({"re": OLD, "at": [gus_id, "ab".repeat(32)]});
    let refused = mia.send_meta(&general, NEW, "both!", &stranger).await;
    assert_eq!(refused["code"], "bad_request", "{refused}");

    // As an answer to him it is taken. Who else is named is pinged.
    let answer = json!({"re": OLD, "at": [gus_id, max_id]});
    let taken = mia.send_meta(&general, NEW, "me", &answer).await;
    assert_eq!(taken["t"], "message", "{taken}");
    let pinged: Vec<String> = {
        let db = database(&server);
        let mut stmt = db.prepare("SELECT user FROM mentions").unwrap();
        let rows = stmt.query_map([], |r| r.get(0)).unwrap();
        rows.map(Result::unwrap).collect()
    };
    assert_eq!(pinged, [max_id]);
    let answer = answer.to_string();
    mia.edit_meta(&general, NEW, &answer, "me too", 1_700_000_000_005)
        .await;
    assert_eq!(mia.recv_t("edited").await["content"], "me too");
    // An edit adds nobody who may not see it.
    mia.edit_meta(
        &general,
        "guestplainmessag",
        &answer,
        "nothing",
        1_700_000_000_006,
    )
    .await;
    assert_eq!(mia.error_code().await, "not_found");
    mia.say(&general, "guestplainmessag", "plain").await;
    mia.recv_t("message").await;
    let named = json!({"at": [gus_id]}).to_string();
    mia.edit_meta(
        &general,
        "guestplainmessag",
        &named,
        "Gus!",
        1_700_000_000_006,
    )
    .await;
    assert_eq!(mia.error_code().await, "bad_request");
    gus.expect_no("message").await;
}

/// How far a channel had gone before a guest came is not told by where
/// their read mark ends up.
#[tokio::test]
async fn a_guest_s_read_mark_does_not_say_what_was_there_before() {
    let (server, mut owner, ready, _) = guest_house(&[]).await;
    let lobby = id_named(&ready, "Lobby");
    for n in 0..3 {
        owner
            .say(&lobby, &format!("guestoldmessag{n:02}"), "before")
            .await;
        owner.recv_t("message").await;
    }
    let (mut gus, _) = let_in(&server, &mut owner, "Gus").await;
    let read = |seq: i64| json!({"t": "read", "channel": lobby, "seq": seq});
    for seq in [i64::MAX, 2, -1] {
        gus.send(read(seq)).await;
        assert_eq!(gus.recv_t("read").await["seq"], 0, "asked for {seq}");
    }
    let (_too, ready) = again(&server, &gus.key, "Gus").await;
    assert_eq!(ready["channels"][0]["read_seq"], Value::Null, "{ready}");
    owner.say(&lobby, NEW, "after").await;
    let new = gus.recv_t("message").await["m"]["seq"].clone();
    gus.send(read(i64::MAX)).await;
    assert_eq!(gus.recv_t("read").await["seq"], new);
}

#[tokio::test]
async fn a_guest_moves_and_deletes_no_file() {
    let (server, mut owner, ready, mut others) = guest_house(&["Gus"]).await;
    let lobby = id_named(&ready, "Lobby");
    let mut gus = others.pop().unwrap();
    gus.vouched(&mut owner).await;
    owner
        .acted(
            json!({"k": "acl_set", "channel": lobby, "perm": "manage_messages",
                      "subjects": ["r:member"]}),
        )
        .await;
    // His own, from when he was a member, and with a list that names him.
    let hash = gus.upload(&server, &lobby, &blob(300)).await;
    let sent = gus.send_meta(&lobby, OLD, "", &file_meta(&hash, 300)).await;
    let file = sent["m"]["files"][0]["id"].as_str().unwrap().to_owned();
    owner.acted(role(&gus.id, "member")).await;
    gus.quiet().await;
    for act in [
        json!({"k": "file_move", "file": file, "from": "/a.bin", "folder": "/b", "name": "c.bin"}),
        json!({"k": "file_delete", "file": file, "name": "/a.bin"}),
        json!({"k": "file_delete", "file": file, "name": "/wrong.bin"}),
        json!({"k": "file_delete", "file": "f".repeat(32), "name": "/a.bin"}),
    ] {
        assert_eq!(gus.refused(act.clone()).await, "not_found", "{act}");
    }
    gus.expect_no("file_changed").await;
}

#[tokio::test]
async fn a_file_on_its_way_ends_when_its_sender_is_a_guest_again() {
    let (_server, mut owner, _, mut others) = guest_house(&["Mia", "Max"]).await;
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    mia.vouched(&mut owner).await;
    max.vouched(&mut owner).await;
    mia.send(json!({"t": "dm_open", "user": max.id})).await;
    let dm = mia.recv_t("dm").await["dm"]["channel"]
        .as_str()
        .unwrap()
        .to_owned();
    let file = blob(PIECE + 10);
    let id = mia.eph(&dm, "look", Some(&eph_meta(&[&file]))).await;
    mia.piece(&id, 0, 0, &file[..PIECE]).await;
    mia.acked(&id).await;
    owner.acted(role(&mia.id, "member")).await;
    max.recv_t("eph_piece").await;
    mia.piece(&id, 0, PIECE, &file[PIECE..]).await;
    let end = max.recv_t("eph_end").await;
    assert_eq!(end["id"], id.as_str(), "{end}");
    max.expect_no("eph_piece").await;
}

#[tokio::test]
async fn a_guest_uploads_no_picture_and_may_take_theirs_away() {
    let (_server, mut owner, _, mut others) = guest_house(&["Gus", "Mia"]).await;
    let mut mia = others.pop().unwrap();
    let mut gus = others.pop().unwrap();
    owner.quiet().await;
    for frame in [
        json!({"t": "set_avatar", "data": b64(&png(64, 64))}),
        json!({"t": "set_card", "data": b64(&band(600, 200))}),
    ] {
        assert_eq!(gus.code_for(frame).await, "guest");
    }
    owner.expect_no("member").await;
    gus.send(json!({"t": "set_name", "name": "Gustav"})).await;
    assert_eq!(owner.member(&gus.id).await["name"], "Gustav");

    mia.vouched(&mut owner).await;
    mia.send(json!({"t": "set_avatar", "data": b64(&png(64, 64))}))
        .await;
    while owner.member(&mia.id).await["avatar"].is_null() {}
    owner.acted(role(&mia.id, "member")).await;
    owner.quiet().await;
    mia.quiet().await;
    mia.send(json!({"t": "set_avatar", "data": null})).await;
    let now = owner.member(&mia.id).await;
    assert_eq!(now["avatar"], Value::Null, "{now}");
}

#[tokio::test]
async fn a_guest_invites_nobody_and_neither_do_the_invites_they_made() {
    let (server, mut owner, _, mut others) = server_with(&["Gus", "Mia"]).await;
    let mut mia = others.pop().unwrap();
    let mut gus = others.pop().unwrap();
    owner
        .acted(json!({"k": "server_update", "invites_by": "member"}))
        .await;
    // Made while there was no guest mode.
    let his = invite_by(&mut gus).await;
    owner.acted(json!({"k": "guests", "on": true})).await;
    assert_eq!(join_with(&server, &his).await["code"], "invite_required");
    assert_eq!(invite_uses(&server, &his), 0);
    assert_eq!(gus.refused(json!({"k": "invite_create"})).await, "guest");
    // Members still do; so does he once he is one, and his old one works.
    mia.vouched(&mut owner).await;
    let hers = invite_by(&mut mia).await;
    assert_eq!(join_with(&server, &hers).await["t"], "ready");
    gus.vouched(&mut owner).await;
    assert_eq!(join_with(&server, &his).await["t"], "ready");
    // A moderator who is one no more, but a guest.
    owner.acted(role(&mia.id, "member")).await;
    assert_eq!(join_with(&server, &hers).await["code"], "invite_required");
}

#[tokio::test]
async fn a_guest_sits_at_no_table() {
    let (_server, mut owner, ready, mut others) = guest_house(&["Gus", "Mia"]).await;
    owner.acted(json!({"k": "tables", "on": true})).await;
    let lobby = id_named(&ready, "Lobby");
    let mut mia = others.pop().unwrap();
    let mut gus = others.pop().unwrap();
    mia.vouched(&mut owner).await;
    mia.table_join(T1, &lobby).await;
    mia.seated(T1, &[&mia.id.clone()]).await;
    gus.table_join(T1, &lobby).await;
    assert_eq!(gus.error().await.0, "guest");
    gus.table_send(T1, b"let me play").await;
    assert_eq!(gus.error().await.0, "guest");
    mia.expect_no("table_data").await;
    // Made a guest, a member gets up.
    owner.acted(role(&mia.id, "member")).await;
    mia.seated(T1, &[]).await;
    mia.table_send(T1, b"one more").await;
    assert_eq!(mia.error().await.0, "guest");
}

#[tokio::test]
async fn a_guest_s_ready_names_no_groups_sounds_or_who_earns_cases() {
    let (server, mut owner, _, mut others) = guest_house(&["Gus", "Mia"]).await;
    let mut mia = others.pop().unwrap();
    let mut gus = others.pop().unwrap();
    for name in ["inner circle", "visitors"] {
        owner
            .acted(json!({"k": "group_create", "name": name}))
            .await;
    }
    let groups = settled(&mut owner).await["groups"].clone();
    let of = |name: &str| {
        let mut all = groups.as_array().unwrap().iter();
        all.find(|g| g["name"] == name).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let (inner, visitors) = (of("inner circle"), of("visitors"));
    owner
        .acted(json!({"k": "group_member", "group": visitors, "user": gus.id, "on": true}))
        .await;
    owner.acted(json!({"k": "cases", "group": inner})).await;
    owner
        .send(
            json!({"t": "sound_add", "name": "Horn", "color": "#aa3355", "role": "member",
                     "data": b64(b"OggS a horn")}),
        )
        .await;
    owner
        .resynced(|r| r["soundboard"]["sounds"][0].is_object())
        .await;
    gus.quiet().await;
    let (_too, ready) = again(&server, &gus.key, "Gus").await;
    let named = ready["groups"].as_array().unwrap();
    assert_eq!(named.len(), 1, "{named:?}");
    assert_eq!(named[0]["name"], "visitors");
    assert_eq!(ready["soundboard"]["sounds"], json!([]));
    assert_eq!(ready["cases_group"], Value::Null);
    assert!(!ready["groups"].to_string().contains("inner circle"));
    // What moderators ask for is refused as to anyone below them.
    for frame in [
        json!({"t": "audit_get"}),
        json!({"t": "bans_get"}),
        json!({"t": "member_info", "user": mia.id}),
        json!({"t": "acl_get", "channel": ""}),
    ] {
        assert_eq!(gus.code_for(frame).await, "forbidden");
    }
    let ready = mia.vouched(&mut owner).await;
    assert_eq!(ready["groups"].as_array().unwrap().len(), 2);
    assert_eq!(ready["soundboard"]["sounds"][0]["name"], "Horn");
    assert_eq!(ready["cases_group"], inner.as_str());
}

#[tokio::test]
async fn becoming_a_member_opens_everything_and_ceasing_to_be_one_closes_it() {
    let (server, mut owner, ready, _) = guest_house(&[]).await;
    let (general, lounge) = (id_named(&ready, "general"), id_named(&ready, "Lounge"));
    let lobby = id_named(&ready, "Lobby");
    let file = blob(1000);
    let hash = owner.upload(&server, &lobby, &file).await;
    owner
        .send_meta(&lobby, OLD, "before", &file_meta(&hash, 1000))
        .await;
    owner.say(&general, "guestoldgeneral1", "rules").await;
    owner.recv_t("message").await;
    let (mut gus, ready) = let_in(&server, &mut owner, "Gus").await;
    let key = ready["file_key"].as_str().unwrap().to_owned();
    let path = get_file(&hash, "a.bin", &key);
    owner.say(&lobby, NEW, "welcome").await;
    gus.recv_t("message").await;
    assert_eq!(gus.log(&lobby, json!({})).await.0, [NEW]);
    // Someone he could not see the presence of, in voice he could not see.
    owner.in_voice(&lounge).await;

    let ready = gus.vouched(&mut owner).await;
    assert_eq!(channel_names(&ready), ["general", "Lounge", "Lobby"]);
    assert_eq!(ready["voice"][0]["user"], owner.id.as_str());
    assert_eq!(gus.log(&lobby, json!({})).await.0, [OLD, NEW]);
    assert_eq!(gus.log(&general, json!({})).await.0, ["guestoldgeneral1"]);
    assert_eq!(http(&server, "GET", &path, b"").await.0, 200);
    gus.send(json!({"t": "presence_get", "user": owner.id}))
        .await;
    gus.recv_t("presence").await;
    gus.in_voice(&lounge).await;
    let ticket = gus.begin_with(&lobby, &blob(700)).await;
    assert_eq!(ticket["t"], "file_ticket", "{ticket}");

    // And back. What he is in the middle of ends.
    owner.acted(role(&gus.id, "member")).await;
    assert_eq!(gus.recv_t("voice_closed").await["reason"], "no_access");
    let (_too, ready) = again(&server, &gus.key, "Gus").await;
    assert_eq!(channel_names(&ready), ["Lobby"]);
    assert_eq!(ready["voice"], json!([]));
    assert_eq!(gus.log(&lobby, json!({})).await.0, [NEW]);
    assert_eq!(http(&server, "GET", &path, b"").await.0, 404);
    let (status, _, _) = http(&server, "PUT", &put_url(&ticket, 0), &blob(700)).await;
    assert_eq!(status, 404, "the upload went on");
    gus.say(&general, "guestguestguest1", "still here?").await;
    assert_eq!(gus.error_code().await, "not_found");
}

/// Someone going from the lobby to a channel guests do not see is, to a
/// guest, someone who left.
#[tokio::test]
async fn where_people_go_from_the_lobby_is_not_told_to_guests() {
    let (_server, mut owner, ready, mut others) = guest_house(&["Gus"]).await;
    let (lounge, lobby) = (id_named(&ready, "Lounge"), id_named(&ready, "Lobby"));
    let mut gus = others.pop().unwrap();
    owner.in_voice(&lobby).await;
    let state = gus.voice_state_of(&owner.id).await;
    assert_eq!(state["channel"], lobby.as_str());
    owner.in_voice(&lounge).await;
    let state = gus.voice_state_of(&owner.id).await;
    assert_eq!(state["channel"], Value::Null, "{state}");
    gus.expect_no("voice_state").await;
    // Nor can a member call him where he is not.
    let refused = owner
        .send_meta(
            &id_named(&ready, "general"),
            "guestpingguest01",
            "Gus!",
            &json!({"at": [gus.id]}),
        )
        .await;
    assert_eq!(refused["code"], "bad_request", "{refused}");
    gus.expect_no("message").await;
}

#[tokio::test]
async fn guest_mode_is_switched_by_the_owner_alone_and_only_when_it_changes() {
    let (_server, mut owner, _, mut others) = server_with(&["Ada", "Mo", "Mia"]).await;
    let mut mia = others.pop().unwrap();
    let mut mo = others.pop().unwrap();
    let mut ada = others.pop().unwrap();
    owner.acted(role(&ada.id, "admin")).await;
    owner.acted(role(&mo.id, "mod")).await;
    let on = json!({"k": "guests", "on": true});
    let off = json!({"k": "guests", "on": false});
    for client in [&mut ada, &mut mo, &mut mia] {
        for act in [&on, &off] {
            assert_eq!(client.refused(act.clone()).await, "forbidden");
        }
    }
    // As it is already; and people or a lobby come only with switching on.
    assert_eq!(owner.refused(off.clone()).await, "bad_request");
    for client in [&mut owner, &mut ada, &mut mia] {
        client.quiet().await;
    }
    assert_eq!(audited(&mut owner, "\"guests\"").await, 0);
    mia.expect_no("server").await;

    // Said without a signature that holds, it is nothing.
    owner
        .send(
            json!({"t": "act", "id": "guestactguestact", "ts": 1, "act": on.to_string(),
                     "sig": "00".repeat(64)}),
        )
        .await;
    assert_eq!(owner.error_code().await, "bad_signature");

    owner.acted(on.clone()).await;
    let told = mia.recv_t("server").await;
    assert_eq!(told["server"]["guests"], true, "{told}");
    // Nobody was made a member and no lobby made: that was not asked for.
    let ready = settled(&mut mia).await;
    assert_eq!(ready["me"]["role"], "member");
    assert_eq!(ready["channels"], json!([]));
    assert_eq!(
        channel_names(&settled(&mut ada).await),
        ["general", "Lounge"]
    );
    for act in [
        on.clone(),
        json!({"k": "guests", "on": true, "promote": true}),
        json!({"k": "guests", "on": true, "lobby": "Foyer"}),
        json!({"k": "guests", "on": false, "promote": true}),
        json!({"k": "guests", "on": false, "lobby": "Foyer"}),
    ] {
        assert_eq!(owner.refused(act.clone()).await, "bad_request", "{act}");
    }
    assert_eq!(audited(&mut owner, "\"guests\"").await, 1);
    let ready = settled_after(&mut owner, json!({"k": "group_create", "name": "x"})).await;
    assert_eq!(channel_names(&ready), ["general", "Lounge"]);
    assert_eq!(ready["server"]["guests"], true);

    // Off again, everyone who joined sees everything as before.
    owner.acted(off).await;
    let ready = settled(&mut mia).await;
    assert_eq!(channel_names(&ready), ["general", "Lounge"]);
    assert_eq!(ready["server"]["guests"], false);
}

/// The `ready` an action of `owner` brings them.
async fn settled_after(owner: &mut Client, act: Value) -> Value {
    owner.acted(act).await;
    settled(owner).await
}

#[tokio::test]
async fn switching_on_promotes_and_makes_a_lobby_or_does_nothing_at_all() {
    let (server, mut owner, _, mut others) = server_with(&["Mia", "Mo"]).await;
    let mo = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    owner.acted(role(&mo.id, "mod")).await;
    // Someone who left is no member to promote.
    let (mut max, _) = let_in(&server, &mut owner, "Max").await;
    max.act(json!({"k": "leave"})).await;
    max.closed_with().await;

    let ask = |lobby: Value| json!({"k": "guests", "on": true, "promote": true, "lobby": lobby});
    owner.quiet().await;
    mia.quiet().await;
    for name in [
        json!(""),
        json!("   "),
        json!("x".repeat(500)),
        json!("two\nlines"),
        json!("Lob\u{202e}yb"),
        json!(7),
        json!(["Lobby"]),
    ] {
        let refused = owner.refused(ask(name.clone())).await;
        assert!(
            ["bad_request", "unsupported"].contains(&refused.as_str()),
            "{name}: {refused}"
        );
    }
    // No room for one more channel.
    {
        let mut db = database(&server);
        let tx = db.transaction().unwrap();
        for n in 0..498 {
            tx.execute(
                "INSERT INTO channels (id, name, kind, position, created_at)
                 VALUES (?1, 'full', 'text', 9, 9)",
                [format!("{n:024x}")],
            )
            .unwrap();
        }
        tx.commit().unwrap();
    }
    assert_eq!(owner.refused(ask(json!("Lobby"))).await, "bad_request");
    database(&server)
        .execute("DELETE FROM channels WHERE name = 'full'", [])
        .unwrap();
    mia.expect_no("ready").await;
    assert_eq!(audited(&mut owner, "\"guests\"").await, 0);
    let ready = settled_after(&mut owner, json!({"k": "group_create", "name": "x"})).await;
    assert_eq!(ready["server"]["guests"], false);
    assert_eq!(channel_names(&ready), ["general", "Lounge"]);
    let role_of = |ready: &Value, user: &str| {
        let mut all = ready["members"].as_array().unwrap().iter();
        all.find(|m| m["id"] == user).unwrap()["role"].clone()
    };
    assert_eq!(role_of(&ready, &mia.id), "member");

    // In good form it does all of it, once, however often it is said.
    let act = ask(json!("  Foyer ")).to_string();
    let id = "guestswitchguest".to_owned();
    let ts = 1_700_000_000_000i64;
    let sig = owner.sign(&auth::act_payload(&owner.server_id, &id, ts, &act));
    mia.quiet().await;
    for _ in 0..2 {
        owner
            .send(json!({"t": "act", "id": id, "ts": ts, "act": act, "sig": sig}))
            .await;
        assert_eq!(owner.recv_t("acted").await["id"], id.as_str());
    }
    let ready = settled(&mut mia).await;
    assert_eq!(ready["server"]["guests"], true);
    assert_eq!(role_of(&ready, &mia.id), "regular");
    assert_eq!(role_of(&ready, &mo.id), "mod");
    assert_eq!(role_of(&ready, &owner.id), "owner");
    assert_eq!(channel_names(&ready), ["general", "Lounge", "Foyer"]);
    let foyer = channel_named(&ready, "Foyer").unwrap();
    assert_eq!(foyer["kind"], "voice");
    assert_eq!(foyer["guests"], true);
    let status: String = database(&server)
        .query_row("SELECT role FROM users WHERE id = ?1", [&max.id], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(status, "member", "someone who left was promoted");
    assert_eq!(audited(&mut owner, "\"guests\"").await, 1);
    let (_gus, ready) = let_in(&server, &mut owner, "Gus").await;
    assert_eq!(channel_names(&ready), ["Foyer"]);
}

/// Switched on under people who are in the middle of things.
#[tokio::test]
async fn switching_on_ends_what_guests_may_not_do() {
    let (server, mut owner, ready, mut others) = server_with_tables(&["Gus", "Greta", "Mia"]).await;
    let (general, lounge) = (id_named(&ready, "general"), id_named(&ready, "Lounge"));
    let mut mia = others.pop().unwrap();
    let mut greta = others.pop().unwrap();
    let mut gus = others.pop().unwrap();
    mia.vouched(&mut owner).await;
    // One voice channel is opened to guests beforehand, the other is not.
    owner
        .acted(
            json!({"k": "channel_create", "name": "Open", "kind": "voice",
                      "view": ["r:member"]}),
        )
        .await;
    let open = id_named(&settled(&mut owner).await, "Open");
    owner.say(&open, OLD, "before anyone switched").await;
    greta.recv_t("message").await;
    gus.in_voice(&lounge).await;
    greta.in_voice(&open).await;
    greta
        .send(json!({"t": "screen_start", "audio": false}))
        .await;
    while mia.voice_state_of(&greta.id).await["screen"] != true {}
    gus.table_join(T1, &general).await;
    gus.seated(T1, &[&gus.id.clone()]).await;
    let ticket = greta.begin_with(&open, &blob(700)).await;
    assert_eq!(ticket["t"], "file_ticket", "{ticket}");
    let done = gus.upload(&server, &general, &blob(300)).await;
    let _ = done;
    mia.quiet().await;

    owner.acted(json!({"k": "guests", "on": true})).await;
    // Gus is out of the Lounge and off the table.
    let heard = gus.frames().await;
    let closed = heard.iter().find(|f| f["t"] == "voice_closed");
    assert_eq!(closed.expect("out of voice")["reason"], "no_access");
    let table = heard.iter().find(|f| f["t"] == "table");
    assert_eq!(table.expect("off the table")["users"], json!([]));
    let ready = heard.iter().rfind(|f| f["t"] == "ready").unwrap();
    assert_eq!(channel_names(ready), ["Open"]);
    // Greta stays, and is heard, but her share ends for all to see.
    let state = mia.voice_state_of(&greta.id).await;
    assert_eq!(state["screen"], false, "{state}");
    assert_eq!(state["channel"], open.as_str(), "{state}");
    assert_eq!(state["listen_only"], Value::Null, "{state}");
    let heard = greta.frames().await;
    assert!(!heard.iter().any(|f| f["t"] == "voice_closed"), "{heard:?}");
    let (status, _, _) = http(&server, "PUT", &put_url(&ticket, 0), &blob(700)).await;
    assert_eq!(status, 404, "the upload went on");
    // She was here when it was said: it stays hers to read.
    assert_eq!(greta.log(&open, json!({})).await.0, [OLD]);
}

/// `restricted`: not every member sees it. `guests`: open to guests too.
#[tokio::test]
async fn a_channel_says_whom_it_is_open_to() {
    let (_server, mut owner, ready, mut others) = server_with(&["Mia"]).await;
    let general = id_named(&ready, "general");
    let mia = others.pop().unwrap();
    // The channel's list; `restricted` with the mode off, and on; `guests`.
    let cases = [
        (Value::Null, false, false, false),
        (json!(["r:member"]), false, false, true),
        (json!(["r:member", "r:mod"]), false, false, true),
        (json!(["r:regular"]), true, false, false),
        (json!(["r:mod"]), true, true, false),
        (json!([format!("u:{}", mia.id)]), true, true, false),
    ];
    for on in [false, true] {
        if on {
            owner.acted(json!({"k": "guests", "on": true})).await;
        }
        for (list, off_closed, on_closed, guests) in &cases {
            owner.acted(view(&general, list.clone())).await;
            let ready = settled_after(
                &mut owner,
                json!({"k": "group_create", "name": auth::random_hex::<4>()}),
            )
            .await;
            let c = channel_named(&ready, "general").unwrap();
            let closed = if on { *on_closed } else { *off_closed };
            let flag = |v: &Value| v.as_bool().unwrap_or(false);
            assert_eq!(flag(&c["restricted"]), closed, "on {on}, {list}: {c}");
            assert_eq!(flag(&c["guests"]), *guests, "on {on}, {list}: {c}");
        }
        owner.acted(view(&general, Value::Null)).await;
    }
}

/// A database from before guest mode knows when people joined, not after
/// which message: it is found out once, so that those who are guests when
/// the mode comes on do not see what was said before them either.
#[tokio::test]
async fn who_joined_before_there_was_guest_mode_sees_from_the_day_they_came() {
    let dir = std::env::temp_dir().join(format!("schatter-test-{}", auth::random_hex::<8>()));
    let server = std::mem::ManuallyDrop::new(start_in(dir.clone(), &[]).await);
    let join = Join {
        name: "Olivia",
        claim: Some(&server.claim),
        ..Default::default()
    };
    let (mut owner, ready) = Client::connect(&server, new_key(), join).await;
    let general = id_named(&ready, "general");
    let (first, _) = let_in(&server, &mut owner, "First").await;
    tokio::time::sleep(Duration::from_millis(20)).await;
    owner.say(&general, OLD, "before Gus").await;
    owner.recv_t("message").await;
    tokio::time::sleep(Duration::from_millis(20)).await;
    let (gus, _) = let_in(&server, &mut owner, "Gus").await;
    tokio::time::sleep(Duration::from_millis(20)).await;
    owner.say(&general, NEW, "after Gus").await;
    owner.recv_t("message").await;
    stop(&dir).await;
    let db = database(&server);
    // As version 16 left it: without what 17 to 21 brought.
    db.execute_batch(
        "ALTER TABLE users DROP COLUMN join_seq;
         ALTER TABLE users DROP COLUMN bot;
         DROP INDEX files_expires;
         ALTER TABLE files DROP COLUMN expires;
         ALTER TABLE users DROP COLUMN dm_enc;
         ALTER TABLE users DROP COLUMN dm_ts;
         ALTER TABLE users DROP COLUMN dm_sig;
         DROP TABLE push_subs;
         DELETE FROM meta WHERE key = 'guests';
         PRAGMA user_version = 16;",
    )
    .unwrap();
    drop(db);

    let server = restart_in(&dir, &[]).await;
    let (mut owner, ready) = again(&server, &owner.key, "Olivia").await;
    assert_eq!(ready["server"]["guests"], false);
    let (mut gus, _) = again(&server, &gus.key, "Gus").await;
    assert_eq!(gus.log(&general, json!({})).await.0, [OLD, NEW]);
    owner.acted(json!({"k": "guests", "on": true})).await;
    owner.acted(view(&general, json!(["r:member"]))).await;
    let (mut first, _) = again(&server, &first.key, "First").await;
    assert_eq!(gus.log(&general, json!({})).await.0, [NEW]);
    assert_eq!(first.log(&general, json!({})).await.0, [OLD, NEW]);
}

impl Client {
    /// Waits for a `member` frame about `user` that `test` holds for.
    async fn member_like(&mut self, user: &str, test: impl Fn(&Value) -> bool) -> Value {
        loop {
            let member = self.recv_t("member").await["member"].clone();
            if member["id"] == user && test(&member) {
                return member;
            }
        }
    }

    /// Edits a message and its `meta`; the first `edited` or `error` after.
    async fn edit_offer(&mut self, channel: &str, id: &str, ts: i64, meta: &Value) -> Value {
        let meta = meta.to_string();
        let sig = self.sign(&auth::edit_payload(
            &self.server_id,
            channel,
            id,
            ts,
            &meta,
            "x",
        ));
        self.send(json!({
            "t": "edit", "channel": channel, "id": id, "ts": ts,
            "content": "x", "meta": meta, "sig": sig,
        }))
        .await;
        loop {
            let frame = self.recv().await;
            if frame["t"] == "edited" || frame["t"] == "error" {
                return frame;
            }
        }
    }
}

/// Who is a bot is an admin's word, about someone below them, and nobody's
/// about themselves.
#[tokio::test]
async fn only_an_admin_says_who_is_a_bot() {
    let (server, mut owner, ready, mut others) = server_with(&["Mo", "Ada", "Robo"]).await;
    assert!(
        ready["server"]["features"]
            .as_array()
            .unwrap()
            .contains(&json!("bot"))
    );
    assert_eq!(ready["server"]["limits"]["commands"], 8);
    assert_eq!(ready["server"]["limits"]["command"], 48);
    let robo_key = others[2].key.clone();
    let mut robo = others.pop().unwrap();
    let mut ada = others.pop().unwrap();
    let mut mo = others.pop().unwrap();
    owner
        .acted(json!({"k": "role", "user": mo.id, "role": "mod"}))
        .await;
    owner
        .acted(json!({"k": "role", "user": ada.id, "role": "admin"}))
        .await;
    let bot = |user: &str, on: bool| json!({"k": "bot", "user": user, "on": on});

    // Not oneself, not as a moderator, not someone at one's own rank or
    // above, not nobody, and not without saying which.
    assert_eq!(robo.refused(bot(&robo.id.clone(), true)).await, "forbidden");
    assert_eq!(mo.refused(bot(&robo.id, true)).await, "forbidden");
    assert_eq!(ada.refused(bot(&ada.id.clone(), true)).await, "forbidden");
    assert_eq!(ada.refused(bot(&owner.id, true)).await, "forbidden");
    assert_eq!(ada.refused(bot(&"0".repeat(64), true)).await, "not_found");
    assert_eq!(
        ada.refused(json!({"k": "bot", "user": robo.id})).await,
        "unsupported"
    );
    // What is so already changes nothing.
    assert_eq!(ada.refused(bot(&robo.id, false)).await, "bad_request");

    // A bot's own picture goes with the word, and it gets no other.
    use base64::Engine as _;
    let picture = base64::engine::general_purpose::STANDARD.encode(png(64, 64));
    robo.send(json!({"t": "set_avatar", "data": picture})).await;
    let hash = robo
        .member_like(&robo.id.clone(), |m| m["avatar"].is_string())
        .await["avatar"]
        .as_str()
        .unwrap()
        .to_owned();
    ada.acted(bot(&robo.id, true)).await;
    let told = mo.member_like(&robo.id, |m| m["bot"] == true).await;
    assert!(told["avatar"].is_null(), "{told}");
    let (head, _) = http_get(&server, &format!("/api/avatar/{hash}")).await;
    assert!(head.starts_with("http/1.1 404"), "{head}");
    robo.send(json!({"t": "set_avatar", "data": picture})).await;
    assert_eq!(robo.recv_t("error").await["code"], "bad_request");
    assert_eq!(ada.refused(bot(&robo.id, true)).await, "bad_request");
    // It is in the log, under the name of who said it.
    assert_eq!(audited(&mut ada, "bot").await, 1);

    // It belongs to the key: leaving and coming back does not shed it, and
    // whoever asks for the name of one who left is told as well.
    robo.act(json!({"k": "leave"})).await;
    ada.member_like(&robo.id, |m| m["gone"] == true).await;
    ada.send(json!({"t": "members_get", "ids": [robo.id]}))
        .await;
    let names = ada.recv_t("members").await;
    assert_eq!(names["members"][0]["bot"], true, "{names}");
    owner.act(json!({"k": "invite_create"})).await;
    let code = owner.recv_t("invite").await["code"]
        .as_str()
        .unwrap()
        .to_owned();
    let (_robo, ready) = Client::connect(
        &server,
        robo_key,
        Join {
            name: "Person",
            invite: Some(&code),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(ready["me"]["bot"], true);

    // And it can be taken back.
    ada.acted(bot(&robo.id, false)).await;
    let told = mo.member_like(&robo.id, |m| m["bot"].is_null()).await;
    assert_eq!(told["online"], true);
}

/// Buttons under a message make others say something: only a bot offers
/// them, and only such as can be read for what they are.
#[tokio::test]
async fn only_a_bot_offers_commands_and_only_plain_ones() {
    let (_server, mut owner, ready, mut others) = server_with(&["Robo"]).await;
    let mut robo = others.pop().unwrap();
    let general = channel_id(&ready, "text");
    let id = |n: usize| format!("cmd{n:017}");
    let offer = json!({"cmds": ["/status", "/stumm 1h", "/größe"]});

    let refused = robo.send_meta(&general, &id(0), "x", &offer).await;
    assert_eq!(refused["code"], "forbidden", "{refused}");
    // Not by way of an edit either.
    let plain = robo.send_meta(&general, &id(1), "x", &json!({})).await;
    assert_eq!(plain["t"], "message", "{plain}");
    let refused = robo.edit_offer(&general, &id(1), FILE_TS + 1, &offer).await;
    assert_eq!(refused["code"], "forbidden", "{refused}");
    // The owner is no bot.
    owner.recv_t("message").await;
    let refused = owner.send_meta(&general, &id(2), "x", &offer).await;
    assert_eq!(refused["code"], "forbidden", "{refused}");

    owner
        .acted(json!({"k": "bot", "user": robo.id, "on": true}))
        .await;
    let sent = robo.send_meta(&general, &id(3), "x", &offer).await;
    assert_eq!(sent["m"]["meta"], offer.to_string(), "{sent}");
    let most: Vec<String> = (0..8).map(|n| format!("/c{n}")).collect();
    let edited = robo
        .edit_offer(&general, &id(1), FILE_TS + 1, &json!({"cmds": most}))
        .await;
    assert_eq!(edited["t"], "edited", "{edited}");

    // Each of these is refused by the same check; `command_ok` has the
    // rest of them.
    let nine: Vec<String> = (0..9).map(|n| format!("/c{n}")).collect();
    for (n, cmds) in [
        json!([]),
        json!(nine),
        json!("/status"),
        json!(null),
        json!([7]),
        json!(["/status", "/status"]),
        json!(["I resign"]),
        json!(["/ok\n@everyone"]),
        json!(["/ok\u{202e}live"]),
    ]
    .into_iter()
    .enumerate()
    {
        // What is refused uses up the budget for messages like the rest.
        tokio::time::sleep(Duration::from_millis(500)).await;
        let refused = robo
            .send_meta(&general, &id(10 + n), "x", &json!({ "cmds": cmds }))
            .await;
        assert_eq!(refused["code"], "bad_request", "{cmds}: {refused}");
    }

    // No bot any more: what it wrote stays, more of it is not taken.
    owner
        .acted(json!({"k": "bot", "user": robo.id, "on": false}))
        .await;
    let refused = robo.send_meta(&general, &id(4), "x", &offer).await;
    assert_eq!(refused["code"], "forbidden", "{refused}");
    // A slip in what it wrote as one can still be corrected.
    let kept = robo.edit_offer(&general, &id(3), FILE_TS + 1, &offer).await;
    assert_eq!(kept["t"], "edited", "{kept}");
    let other = json!({"cmds": ["/other"]});
    let refused = robo.edit_offer(&general, &id(3), FILE_TS + 2, &other).await;
    assert_eq!(refused["code"], "forbidden", "{refused}");
}

/// A server, and what a test turns the clock forward with.
async fn server_and_app() -> (
    TestServer,
    std::sync::Arc<schatter_server::app::App>,
    Client,
    String,
) {
    let dir = std::env::temp_dir().join(format!("schatter-test-{}", auth::random_hex::<8>()));
    let server = Server::bind(Config::parse_from([
        "schatter".to_owned(),
        "--listen=127.0.0.1:0".to_owned(),
        "--guest-mode=off".to_owned(),
        "--voice-port=0".to_owned(),
        "--voice-ip=127.0.0.1".to_owned(),
        format!("--data-dir={}", dir.display()),
    ]))
    .await
    .unwrap();
    let app = server.app.clone();
    let addr = server.addr;
    let claim = server.claim_token.clone().unwrap();
    serving(server, dir.as_ref());
    let server = TestServer { addr, claim, dir };
    let join = Join {
        name: "Olivia",
        claim: Some(&server.claim),
        ..Default::default()
    };
    let (owner, ready) = Client::connect(&server, new_key(), join).await;
    let text = channel_id(&ready, "text");
    (server, app, owner, text)
}

#[tokio::test]
async fn files_go_by_themselves_when_their_time_is_over() {
    let (server, app, mut owner, text) = server_and_app().await;
    let code = owner.invite().await;
    let join = Join {
        name: "Mo",
        invite: Some(&code),
        ..Default::default()
    };
    let (mut mo, ready) = Client::connect(&server, new_key(), join).await;
    assert!(
        ready["server"]["features"]
            .as_array()
            .unwrap()
            .contains(&json!("files_ttl"))
    );
    let key = ready["file_key"].as_str().unwrap().to_owned();
    let with_ttl = |hash: &str, size: usize, ttl: Value| {
        let mut meta = file_meta(hash, size);
        meta["ttl"] = ttl;
        meta
    };

    // How long is a whole number of seconds, a minute to thirty days, and
    // only of files. A refusal does not use the upload up.
    let short = blob(700);
    let h = mo.upload(&server, &text, &short).await;
    for (n, bad) in [
        json!(59),
        json!(0),
        json!(-3600),
        json!(30 * 86_400 + 1),
        json!(i64::MAX),
        json!(u64::MAX),
        json!(1e300),
        json!(3600.5),
        json!("3600"),
        json!(true),
        json!(null),
        json!([3600]),
    ]
    .into_iter()
    .enumerate()
    {
        let said = mo
            .send_meta(
                &text,
                &format!("badttlbadttl{n:04}"),
                "",
                &with_ttl(&h, 700, bad),
            )
            .await;
        assert_eq!(said["code"], "bad_request", "{said}");
        tokio::time::sleep(Duration::from_millis(600)).await;
    }
    let said = mo
        .send_meta(
            &text,
            "ttlofatextttl001",
            "only words",
            &json!({"ttl": 3600}),
        )
        .await;
    assert_eq!(said["code"], "bad_request", "{said}");

    // An hour, and beside it the same bytes for good, in another message.
    let sent = mo
        .send_meta(
            &text,
            "anhouranhour0001",
            "look",
            &with_ttl(&h, 700, json!(3600)),
        )
        .await;
    assert_eq!(sent["t"], "message", "{sent}");
    assert_eq!(sent["m"]["files"][0]["h"], json!(h));
    let kept = blob(900);
    let k = owner.upload(&server, &text, &kept).await;
    let sent = owner
        .send_meta(&text, "forgoodforgood01", "", &file_meta(&k, 900))
        .await;
    assert_eq!(sent["t"], "message", "{sent}");
    let again = owner.upload(&server, &text, &kept).await;
    let sent = owner
        .send_meta(
            &text,
            "sameagainsame001",
            "",
            &with_ttl(&again, 900, json!(60)),
        )
        .await;
    assert_eq!(sent["t"], "message", "{sent}");

    // What the readers were told of when it goes is what holds.
    for (n, meta) in [with_ttl(&h, 700, json!(86_400)), file_meta(&h, 700)]
        .iter()
        .enumerate()
    {
        let (meta, ts) = (meta.to_string(), FILE_TS + 1 + n as i64);
        let sig = mo.sign(&auth::edit_payload(
            &mo.server_id,
            &text,
            "anhouranhour0001",
            ts,
            &meta,
            "look",
        ));
        mo.send(
            json!({"t": "edit", "channel": text, "id": "anhouranhour0001", "ts": ts,
                       "content": "look", "meta": meta, "sig": sig}),
        )
        .await;
        assert_eq!(mo.recv_t("error").await["code"], "bad_request");
    }

    // Before its time nothing goes.
    let now = schatter_server::db::now_ms();
    app.drop_expired_files(now + 50_000).unwrap();
    mo.expect_no("file_changed").await;
    let (s, head, body) = http(&server, "GET", &get_file(&h, "a.bin", &key), b"").await;
    assert_eq!((s, body), (200, short), "{head}");
    // One with a minute left is kept no longer than that by a browser; the
    // same bytes that also stay for good are.
    let (_, head, _) = http(&server, "GET", &get_file(&k, "a.bin", &key), b"").await;
    assert!(
        head.contains("cache-control: private, max-age=600\r\n"),
        "{head}"
    );

    // Its time over: the message stays and has no file, everyone is told
    // once, and the bytes are gone from the disk, but not those another
    // message still has.
    app.drop_expired_files(now + 3_700_000).unwrap();
    let mut told = vec![];
    for _ in 0..2 {
        let f = mo.recv_t("file_changed").await;
        assert_eq!(f["files"], json!([]), "{f}");
        told.push(f["msg"].as_str().unwrap().to_owned());
    }
    told.sort();
    assert_eq!(told, ["anhouranhour0001", "sameagainsame001"]);
    app.drop_expired_files(now + 3_700_000).unwrap();
    mo.expect_no("file_changed").await;
    let on_disk = |h: &str| server.dir.join("files").join(&h[..2]).join(h).exists();
    assert!(!on_disk(&h) && on_disk(&k));
    let (s, _, _) = http(&server, "GET", &get_file(&h, "a.bin", &key), b"").await;
    assert_eq!(s, 404);
    let (s, _, _) = http(&server, "GET", &get_file(&k, "a.bin", &key), b"").await;
    assert_eq!(s, 200);
    mo.send(json!({"t": "history", "channel": text})).await;
    let page = mo.recv_t("history").await;
    let of = |id: &str| {
        page["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(of("anhouranhour0001")["content"], "look");
    assert!(of("anhouranhour0001").get("files").is_none());
    assert_eq!(of("forgoodforgood01")["files"][0]["h"], json!(k));
}

#[tokio::test]
async fn a_file_whose_time_is_over_is_not_handed_out_until_it_is_swept() {
    let (server, app, mut owner, text) = server_and_app().await;
    let (_two, ready) = again(&server, &owner.key, "Olivia").await;
    let key = ready["file_key"].as_str().unwrap().to_owned();
    let h = owner.upload(&server, &text, &blob(700)).await;
    let mut meta = file_meta(&h, 700);
    meta["ttl"] = json!(60);
    let sent = owner.send_meta(&text, "aminuteaminute01", "", &meta).await;
    assert_eq!(sent["t"], "message", "{sent}");
    let (s, head, _) = http(&server, "GET", &get_file(&h, "a.bin", &key), b"").await;
    assert_eq!(s, 200);
    assert!(!head.contains("max-age=600"), "{head}");
    // The minute is over, and no sweep has come by yet.
    app.db.end_files_of("aminuteaminute01").unwrap();
    let (s, _, _) = http(&server, "GET", &get_file(&h, "a.bin", &key), b"").await;
    assert_eq!(s, 404);
}

// ------------------------------------------- sealed conversations (dm_enc)

/// What a sealed text looks like from outside, of the size `text` filled up
/// to. The server never opens one, so here nothing is inside.
fn sealed(text: usize) -> String {
    b64(&blob(text + 40))
}

impl Client {
    async fn dm_key(&mut self, enc: u32, ts: i64) {
        let sig = self.sign(&auth::dm_key_payload(&self.server_id, enc, ts));
        self.send(json!({"t": "dm_key", "enc": enc, "ts": ts, "sig": sig}))
            .await;
    }

    /// The conversation with `peer`.
    async fn talk_to(&mut self, peer: &str) -> String {
        self.send(json!({"t": "dm_open", "user": peer})).await;
        self.recv_t("dm").await["dm"]["channel"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// Edits a message, with `meta`; the first `edited` or `error` after.
    async fn edit_text(&mut self, channel: &str, id: &str, content: &str, meta: &str) -> Value {
        let ts = now_ms();
        let payload = auth::edit_payload(&self.server_id, channel, id, ts, meta, content);
        let sig = self.sign(&payload);
        self.send(json!({"t": "edit", "channel": channel, "id": id, "ts": ts,
                         "content": content, "meta": meta, "sig": sig}))
            .await;
        loop {
            let frame = self.recv().await;
            if frame["t"] == "edited" || frame["t"] == "error" {
                return frame;
            }
        }
    }
}

#[tokio::test]
async fn who_can_open_sealed_messages_says_so_and_is_passed_on() {
    let (server, mut owner, ready, mut others) = server_with(&["Mia"]).await;
    assert!(lists(&ready["server"], "dm_enc"));
    let mut mia = others.pop().unwrap();
    assert!(ready["me"].get("dm_key").is_none());

    let now = now_ms();
    mia.dm_key(1, now).await;
    let has = |m: &Value| m["dm_key"].is_object();
    let member = owner.member_like(&mia.id.clone(), has).await;
    assert_eq!(member["dm_key"]["enc"], 1);
    assert_eq!(member["dm_key"]["ts"], now);
    assert!(auth::verify(
        &mia.id,
        &auth::dm_key_payload(&mia.server_id, 1, now),
        member["dm_key"]["sig"].as_str().unwrap(),
    ));

    // The same again, and an older one, change nothing and are told nobody.
    mia.dm_key(1, now).await;
    owner.expect_no("member").await;
    mia.dm_key(1, now - 1).await;
    owner.expect_no("member").await;

    // Whoever comes later is told with the member, and so is she herself:
    // her other devices need not say it again.
    let (_, ready) = again(&server, &owner.key, "Olivia").await;
    let listed = ready["members"].as_array().unwrap();
    let there = listed.iter().find(|m| m["id"] == mia.id.as_str()).unwrap();
    assert_eq!(there["dm_key"]["ts"], now);
    let (mut mia, ready) = again(&server, &mia.key, "Mia").await;
    assert_eq!(ready["me"]["dm_key"]["ts"], now);

    // Leaving does not take it back: what was written to her sealed is not
    // to be followed by something in the clear once she is here again.
    mia.act(json!({"k": "leave"})).await;
    owner
        .member_like(&mia.id.clone(), |m| m["gone"] == true)
        .await;
    let code = invite_by(&mut owner).await;
    let join = Join {
        name: "Mia",
        invite: Some(&code),
        ..Default::default()
    };
    let (_, ready) = Client::connect(&server, mia.key.clone(), join).await;
    assert_eq!(ready["me"]["dm_key"]["ts"], now);
}

/// A clock that is far ahead makes a statement from the future, which could
/// never be replaced. The client makes it again under the earliest time
/// there is, and that one counts and can be replaced.
#[tokio::test]
async fn a_statement_from_the_future_can_be_made_again() {
    let (_server, mut owner, _, mut others) = server_with(&["Mia"]).await;
    let mut mia = others.pop().unwrap();
    mia.dm_key(1, now_ms() + 3_600_000).await;
    assert_eq!(mia.recv_t("error").await["code"], "bad_request");
    for ts in [1, now_ms()] {
        mia.dm_key(1, ts).await;
        owner
            .member_like(&mia.id.clone(), |m| m["dm_key"]["ts"] == ts)
            .await;
    }
}

/// A client makes its statement by itself as it joins. What the person then
/// does to their name and picture has all of its own budget left.
#[tokio::test]
async fn a_statement_takes_nothing_from_a_persons_name() {
    let (_server, mut owner, _, mut others) = server_with(&["Mia"]).await;
    let mut mia = others.pop().unwrap();
    for ts in 0..3 {
        mia.dm_key(1, now_ms() + ts).await;
    }
    for name in ["Mia A", "Mia B", "Mia C"] {
        mia.send(json!({"t": "set_name", "name": name})).await;
        owner
            .member_like(&mia.id.clone(), |m| m["name"] == name)
            .await;
    }
}

#[tokio::test]
async fn a_statement_that_is_none_is_refused() {
    let names = ["Mia", "Max", "Ida", "Ben"];
    let (server, owner, _, mut others) = server_with(&names).await;
    let now = now_ms();
    let sid = owner.server_id.clone();
    let good = |c: &Client, server: &str, enc: u32, ts: i64| {
        c.sign(&auth::dm_key_payload(server, enc, ts))
    };
    let frame =
        |enc: u32, ts: i64, sig: String| json!({"t": "dm_key", "enc": enc, "ts": ts, "sig": sig});
    let day = 86_400_000;
    // Three each: that is how many there are at once.
    for (n, who) in others.iter_mut().enumerate() {
        let bad = match n {
            // Signed by nobody, by someone else, for another server.
            0 => [
                frame(1, now, "00".repeat(64)),
                frame(1, now, good(&owner, &sid, 1, now)),
                frame(1, now, good(who, &"ab".repeat(32), 1, now)),
            ],
            // For another form or another time, and no signature at all.
            1 => [
                frame(1, now, good(who, &sid, 2, now)),
                frame(1, now, good(who, &sid, 1, now - 1)),
                frame(1, now, String::new()),
            ],
            // A form this server does not know, a time not yet come.
            2 => [
                frame(0, now, good(who, &sid, 0, now)),
                frame(2, now, good(who, &sid, 2, now)),
                frame(1, now + day, good(who, &sid, 1, now + day)),
            ],
            // Times there are none, and a fourth beyond the budget.
            _ => [
                frame(1, i64::MAX, good(who, &sid, 1, i64::MAX)),
                frame(1, -1, good(who, &sid, 1, -1)),
                frame(1, i64::MIN, good(who, &sid, 1, i64::MIN)),
            ],
        };
        for frame in bad {
            who.send(frame.clone()).await;
            let error = who.recv_t("error").await;
            assert_eq!(error["ref"], "dm_key", "{frame}: {error}");
            let code = error["code"].as_str().unwrap();
            let fault = ["bad_request", "bad_signature"].contains(&code);
            assert!(fault, "{frame}: {error}");
        }
        who.dm_key(1, now).await;
        assert_eq!(who.recv_t("error").await["code"], "rate_limited");
        // Not even its shape.
        for frame in [
            json!({"t": "dm_key"}),
            json!({"t": "dm_key", "enc": "1", "ts": now, "sig": "x"}),
            json!({"t": "dm_key", "enc": -1, "ts": now, "sig": "x"}),
            json!({"t": "dm_key", "enc": 1, "ts": 1.5, "sig": "x"}),
        ] {
            who.send(frame).await;
            assert_eq!(who.recv_t("error").await["code"], "bad_request");
        }
    }
    let (_, ready) = again(&server, &owner.key, "Olivia").await;
    let listed = ready["members"].as_array().unwrap();
    assert!(listed.iter().all(|m| m.get("dm_key").is_none()), "{ready}");
}

#[tokio::test]
async fn a_sealed_message_goes_through_a_conversation_as_it_is() {
    let (server, _owner, _, mut others) = server_with(&["Mia", "Max"]).await;
    let mut max = others.pop().unwrap();
    let mut mia = others.pop().unwrap();
    let dm = mia.talk_to(&max.id).await;
    let enc = json!({"enc": 1});

    // Every length there is, the longest of them four thousand characters
    // of four bytes each and more: none is refused as a long text.
    for (n, size) in schatter_proto::SEALED_SIZES.into_iter().enumerate() {
        let id = format!("sealedsealed{n:04}");
        let text = sealed(size);
        let sent = mia.send_meta(&dm, &id, &text, &enc).await;
        assert_eq!(sent["t"], "message", "{size}: {}", sent["message"]);
        let m = max.recv_t("message").await["m"].clone();
        assert_eq!(m["content"], text.as_str());
        assert_eq!(m["meta"], enc.to_string());
        // The budget of messages, eight at once, is not what is tested.
        tokio::time::sleep(Duration::from_millis(300)).await;
    }

    // What it answers stays visible, and is checked like any answer.
    let re = json!({"re": "sealedsealed0000", "enc": 1});
    let sent = max
        .send_meta(&dm, "sealedanswer0001", &sealed(128), &re)
        .await;
    assert_eq!(sent["t"], "message", "{sent}");
    let re = json!({"re": "nosuchmessage001", "enc": 1});
    let sent = max
        .send_meta(&dm, "sealedanswer0002", &sealed(128), &re)
        .await;
    assert_eq!(sent["code"], "not_found", "{sent}");

    // Edited to another sealed text, and one in the clear to a sealed one.
    let edited = mia
        .edit_text(&dm, "sealedsealed0001", &sealed(512), &enc.to_string())
        .await;
    assert_eq!(edited["t"], "edited", "{edited}");
    mia.say(&dm, "clearlyclear0001", "in the clear").await;
    mia.recv_t("message").await;
    let edited = mia
        .edit_text(&dm, "clearlyclear0001", &sealed(128), &enc.to_string())
        .await;
    assert_eq!(edited["t"], "edited", "{edited}");
    let stored: String = database(&server)
        .query_row(
            "SELECT content FROM messages WHERE id = 'clearlyclear0001'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, sealed(128));
}

#[tokio::test]
async fn what_is_not_sealed_as_it_should_be_is_refused() {
    let (_server, mut owner, ready, mut others) = server_with(&["Mia"]).await;
    let mut mia = others.pop().unwrap();
    let text = channel_id(&ready, "text");
    let dm = mia.talk_to(&owner.id).await;
    let enc = json!({"enc": 1});
    let good = sealed(128);
    // Refused at a pace that is not refused for its pace.
    let pause = || tokio::time::sleep(Duration::from_millis(520));

    // In a channel nobody could open it.
    let sent = mia.send_meta(&text, "sealedinchannel1", &good, &enc).await;
    assert_eq!(sent["code"], "bad_request", "{sent}");
    mia.say(&text, "plaininchannel01", "hi").await;
    mia.recv_t("message").await;
    let edited = mia
        .edit_text(&text, "plaininchannel01", &good, &enc.to_string())
        .await;
    assert_eq!(edited["code"], "bad_request", "{edited}");
    mia.eph(&text, &good, Some(&enc.to_string())).await;
    assert_eq!(mia.recv_t("error").await["code"], "bad_request");

    // Not base64, not in its one spelling, not of a length there is, far
    // too long, a text in the clear that says it is none.
    let padded = sealed(256);
    let unpadded = padded.trim_end_matches('=').to_owned();
    assert_eq!(unpadded.len() + 1, padded.len());
    // Its last digit carries two bits that are nobody's: another spelling
    // of the same bytes.
    let last = unpadded.as_bytes()[unpadded.len() - 1];
    let other = format!("{}{}=", &unpadded[..unpadded.len() - 1], (last + 1) as char);
    let mut broken = good.clone();
    broken.insert(4, '\n');
    for (n, content) in [
        String::new(),
        "hello".to_owned(),
        "!".repeat(224),
        b64(&blob(128 + 40 + 1)),
        b64(&blob(24_576 + 40 + 1)),
        unpadded,
        other,
        broken,
        "A".repeat(200_000),
    ]
    .into_iter()
    .enumerate()
    {
        pause().await;
        let id = format!("notsealedatall{n:02}");
        let sent = mia.send_meta(&dm, &id, &content, &enc).await;
        assert_eq!(sent["code"], "bad_request", "{n}: {sent}");
    }

    // Beside `enc` stands only what is answered: a mention, a command, a
    // file or anything else would be there for the server to read.
    for (n, meta) in [
        json!({"enc": 2}),
        json!({"enc": 0}),
        json!({"enc": true}),
        json!({"enc": "1"}),
        json!({"enc": null}),
        json!({"enc": 1, "at": [owner.id]}),
        json!({"enc": 1, "all": true}),
        json!({"enc": 1, "cmds": ["/help"]}),
        json!({"enc": 1, "x": "a word to the server"}),
        json!({"enc": 1, "files": [{"n": "a", "s": 1, "h": "ab".repeat(32), "m": "x"}]}),
    ]
    .into_iter()
    .enumerate()
    {
        pause().await;
        let id = format!("sealedwithmeta{n:02}");
        let sent = mia.send_meta(&dm, &id, &good, &meta).await;
        assert_eq!(sent["t"], "error", "{meta}");
        assert_eq!(sent["code"], "bad_request", "{meta}: {sent}");
    }
    // Of all this she heard one message, in the channel.
    assert_eq!(owner.recv_t("message").await["m"]["content"], "hi");
    owner.expect_no("message").await;
}

/// The bytes that are kept are what the day counts, not the few that were
/// written.
#[tokio::test]
async fn a_sealed_message_counts_as_what_it_takes() {
    let (_server, mut owner, _, mut others) =
        server_with_args(&["--text-daily-kb=2"], &["Mia"]).await;
    let mut mia = others.pop().unwrap();
    let dm = mia.talk_to(&owner.id).await;
    let enc = json!({"enc": 1});
    // 168 bytes are 224 of base64, and a row counts 250 on top.
    for n in 0..4 {
        let id = format!("sealedonbudget{n:02}");
        let sent = mia.send_meta(&dm, &id, &sealed(128), &enc).await;
        assert_eq!(sent["t"], "message", "{sent}");
    }
    let sent = mia
        .send_meta(&dm, "sealedonbudget99", &sealed(128), &enc)
        .await;
    assert_eq!(sent["code"], "daily_limit", "{sent}");
    owner.recv_t("message").await;
}

#[tokio::test]
async fn sealed_ephemeral_messages_say_no_more_than_they_must() {
    let (_server, mut owner, _, mut others) = server_with(&["Mia"]).await;
    let mut mia = others.pop().unwrap();
    let dm = mia.talk_to(&owner.id).await;
    mia.say(&dm, "firstfirstfirst1", "hi").await;
    owner.recv_t("message").await;

    // A text alone.
    mia.eph(&dm, &sealed(128), Some(r#"{"enc":1}"#)).await;
    assert_eq!(mia.recv_t("eph_sent").await["relay"], false);
    let e = owner.recv_t("eph").await["e"].clone();
    assert_eq!(
        (&e["content"], &e["meta"]),
        (&json!(sealed(128)), &json!(r#"{"enc":1}"#))
    );

    // With a file, of which the server is told size and hash.
    let file = blob(PIECE + 1000);
    let one = json!({"s": file.len(), "h": sha256(&file)});
    let meta = json!({"enc": 1, "files": [one]}).to_string();
    let id = mia.eph(&dm, &sealed(256), Some(&meta)).await;
    assert_eq!(mia.recv_t("eph_sent").await["relay"], true);
    assert_eq!(owner.recv_t("eph").await["e"]["meta"], meta.as_str());
    mia.piece(&id, 0, 0, &file[..PIECE]).await;
    mia.acked(&id).await;
    mia.piece(&id, 0, PIECE, &file[PIECE..]).await;
    mia.acked(&id).await;
    owner.recv_t("eph_piece").await;
    owner.recv_t("eph_piece").await;

    let named = json!({"n": "secret.txt", "m": "text/plain", "s": 1, "h": "ab".repeat(32)});
    let only = json!({"s": 1, "h": "ab".repeat(32)});
    for (content, meta) in [
        // A name and a type have no business outside.
        (sealed(128), json!({"enc": 1, "files": [named]})),
        // Without a seal they have to be there.
        ("hi".to_owned(), json!({"files": [only]})),
        (sealed(128), json!({"enc": 1, "files": []})),
        (
            sealed(128),
            json!({"enc": 1, "files": [{"s": 0, "h": "ab".repeat(32)}]}),
        ),
        (
            sealed(128),
            json!({"enc": 1, "files": [{"s": 1, "h": "ab"}]}),
        ),
        (sealed(128), json!({"enc": 1, "files": [only, only]})),
        (
            sealed(128),
            json!({"enc": 1, "files": [{"s": 9_000_000, "h": "ab".repeat(32)}]}),
        ),
        (sealed(128), json!({"enc": 1, "re": "firstfirstfirst1"})),
        (sealed(128), json!({"enc": 2})),
        ("in the clear".to_owned(), json!({"enc": 1})),
        (String::new(), json!({"enc": 1, "files": [only]})),
    ] {
        tokio::time::sleep(Duration::from_millis(520)).await;
        mia.eph(&dm, &content, Some(&meta.to_string())).await;
        let error = mia.recv_t("error").await;
        assert_eq!(error["code"], "bad_request", "{meta}: {error}");
    }
    owner.expect_no("eph").await;
}

// Web push (feature `push`): notifications with no client open.

use aws_lc_rs::{aead, agreement, hkdf, signature};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64URL;

type Posted = (String, String, Vec<u8>);

/// What stands in for the push services: answers over TLS as each of them,
/// and hands on the head, the path and the body of what it is sent. A path
/// that begins with a number is answered with it.
struct PushService {
    stand_in: schatter_server::push::StandIn,
    posted: tokio::sync::mpsc::UnboundedReceiver<Posted>,
}

impl PushService {
    async fn start() -> Self {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio_rustls::rustls::{self, pki_types::PrivateKeyDer};
        let names = ["fcm.googleapis.com", "web.push.apple.com"].map(str::to_owned);
        let made = rcgen::generate_simple_self_signed(names).unwrap();
        let cert = made.cert.der().clone();
        let key = PrivateKeyDer::try_from(made.signing_key.serialize_der()).unwrap();
        let provider = rustls::crypto::aws_lc_rs::default_provider();
        let config = rustls::ServerConfig::builder_with_provider(provider.into())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert.clone()], key)
            .unwrap();
        let acceptor = tokio_rustls::TlsAcceptor::from(std::sync::Arc::new(config));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tell, posted) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let mut tls = acceptor.accept(tcp).await.unwrap();
                let mut got = Vec::new();
                let end = loop {
                    tls.read_buf(&mut got).await.unwrap();
                    if let Some(at) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                        break at;
                    }
                };
                let head = String::from_utf8(got[..end].to_vec()).unwrap();
                let header = |name: &str| value_of(&head, name);
                let len: usize = header("Content-Length").parse().unwrap();
                while got.len() < end + 4 + len {
                    tls.read_buf(&mut got).await.unwrap();
                }
                let path = head.split(' ').nth(1).unwrap().to_owned();
                let code = path[1..].split('/').next().unwrap().parse().unwrap_or(201);
                // More than is ever read, and somewhere else to go.
                let answer = format!(
                    "HTTP/1.1 {code} So\r\nLocation: https://fcm.googleapis.com/moved\r\n\r\n{}",
                    "x".repeat(100_000)
                );
                let _ = tell.send((head, path, got[end + 4..].to_vec()));
                let _ = tls.write_all(answer.as_bytes()).await;
            }
        });
        let stand_in = schatter_server::push::StandIn { addr, cert };
        Self { stand_in, posted }
    }

    async fn next(&mut self) -> Posted {
        let next = tokio::time::timeout(Duration::from_secs(8), self.posted.recv());
        next.await.expect("nothing was pushed").unwrap()
    }

    async fn quiet(&mut self) {
        tokio::time::sleep(Duration::from_millis(2500)).await;
        assert!(self.posted.try_recv().is_err(), "something was pushed");
    }
}

fn value_of(head: &str, name: &str) -> String {
    let line = head
        .lines()
        .find_map(|l| l.strip_prefix(name)?.strip_prefix(": "));
    line.unwrap_or_else(|| panic!("no {name}: {head}"))
        .to_owned()
}

/// A browser's side of a subscription.
struct Browser {
    endpoint: String,
    key: agreement::PrivateKey,
    auth: [u8; 16],
}

impl Browser {
    fn at(endpoint: &str) -> Self {
        Self {
            endpoint: endpoint.to_owned(),
            key: agreement::PrivateKey::generate(&agreement::ECDH_P256).unwrap(),
            auth: auth::random_bytes(),
        }
    }

    fn public(&self) -> Vec<u8> {
        self.key.compute_public_key().unwrap().as_ref().to_vec()
    }

    fn frame(&self) -> Value {
        json!({
            "t": "push_subscribe", "endpoint": self.endpoint,
            "p256dh": B64URL.encode(self.public()), "auth": B64URL.encode(self.auth),
        })
    }

    /// What was sent to it, opened as a browser does (RFC 8291).
    fn open(&self, body: &[u8]) -> Value {
        struct Len(usize);
        impl hkdf::KeyType for Len {
            fn len(&self) -> usize {
                self.0
            }
        }
        let derive = |salt: &[u8], secret: &[u8], info: &[&[u8]], len: usize| {
            let mut out = vec![0; len];
            let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(secret);
            prk.expand(info, Len(len)).unwrap().fill(&mut out).unwrap();
            out
        };
        let (salt, rest) = body.split_at(16);
        assert_eq!(rest[4], 65);
        let (theirs, sealed) = rest[5..].split_at(65);
        let peer = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, theirs);
        let info: [&[u8]; 3] = [b"WebPush: info\0", &self.public(), theirs];
        let ikm = agreement::agree(&self.key, peer, (), |shared| {
            Ok(derive(&self.auth, shared, &info, 32))
        })
        .unwrap();
        let cek = derive(salt, &ikm, &[b"Content-Encoding: aes128gcm\0"], 16);
        let nonce = derive(salt, &ikm, &[b"Content-Encoding: nonce\0"], 12);
        let cek = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &cek).unwrap());
        let nonce = aead::Nonce::try_assume_unique_for_key(&nonce).unwrap();
        let mut sealed = sealed.to_vec();
        let plain = cek
            .open_in_place(nonce, aead::Aad::empty(), &mut sealed)
            .unwrap();
        let end = plain.iter().rposition(|b| *b != 0).unwrap();
        assert_eq!(plain[end], 2);
        serde_json::from_slice(&plain[..end]).unwrap()
    }
}

/// A server with `--web-push`, its stand-in, and the people on it.
struct PushHouse {
    server: TestServer,
    app: std::sync::Arc<schatter_server::app::App>,
    service: PushService,
    owner: Client,
    ready: Value,
    others: Vec<Client>,
}

async fn push_house(args: &[&str], names: &[&str]) -> PushHouse {
    let service = PushService::start().await;
    let dir = std::env::temp_dir().join(format!("schatter-test-{}", auth::random_hex::<8>()));
    let mut cfg = config_in(&dir, &[&["--web-push"], args].concat());
    cfg.push_stand_in = Some(service.stand_in.clone());
    let (server, app) = start_as(cfg, dir).await;
    let (owner, ready, others) = people_at(&server, names).await;
    PushHouse {
        server,
        app,
        service,
        owner,
        ready,
        others,
    }
}

impl PushHouse {
    /// Takes in a subscription that is fine: nothing is said to it.
    async fn subscribed(&self, who: &mut Client, browser: &Browser) {
        who.send(browser.frame()).await;
        assert!(!who.frames().await.iter().any(|f| f["t"] == "error"));
        let subs = self.app.db.push_subs(&who.id).unwrap();
        assert!(subs.iter().any(|s| s.endpoint == browser.endpoint));
    }

    async fn gone_offline(&mut self, who: &mut Client) {
        who.ws.close(None).await.unwrap();
        self.owner.went_offline(&who.id).await;
    }

    fn wanted(&self, channel: &str, message: &Value) -> Vec<String> {
        let seq = message["m"]["seq"]
            .as_i64()
            .unwrap_or_else(|| panic!("{message}"));
        let mut users: Vec<_> = self
            .app
            .push_wanted(channel, seq, None)
            .unwrap()
            .into_iter()
            .collect();
        users.sort();
        users
    }
}

/// A mention of someone with no client open reaches their browser through
/// the push service, sealed, signed by this server, and with no word of who
/// wrote or what. Nothing goes out while they have one open, and not one
/// for each message.
#[tokio::test]
async fn a_mention_reaches_a_browser_with_no_client_open_and_says_only_where() {
    let mut house = push_house(&[], &["Mia"]).await;
    let general = channel_id(&house.ready, "text");
    let key = house.ready["server"]["push"].as_str().unwrap().to_owned();
    let features = house.ready["server"]["features"].as_array().unwrap();
    assert!(features.contains(&json!("push")));
    let mut mia = house.others.pop().unwrap();
    let browser = Browser::at("https://fcm.googleapis.com/fcm/send/mia");
    house.subscribed(&mut mia, &browser).await;
    let at = json!({"at": [mia.id]});

    house
        .owner
        .send_meta(&general, "pushpushpushpu01", "You there?", &at)
        .await;
    house.service.quiet().await;

    house.gone_offline(&mut mia).await;
    house
        .owner
        .say(&general, "pushpushpushpu02", "to nobody")
        .await;
    house.owner.recv_t("message").await;
    house.service.quiet().await;

    house
        .owner
        .send_meta(&general, "pushpushpushpu03", "Secret words", &at)
        .await;
    let (head, path, body) = house.service.next().await;
    assert_eq!(browser.open(&body), json!({"channel_id": general}));
    assert_eq!(path, "/fcm/send/mia");
    assert!(head.starts_with("POST "));
    for (name, value) in [
        ("Host", "fcm.googleapis.com"),
        ("Content-Encoding", "aes128gcm"),
        ("TTL", "86400"),
        ("Topic", "m"),
    ] {
        assert_eq!(value_of(&head, name), value);
    }

    // RFC 8292: a token for this push service, under the key the browser
    // subscribed with.
    let said = value_of(&head, "Authorization");
    let (token, k) = said
        .strip_prefix("vapid t=")
        .unwrap()
        .split_once(", k=")
        .unwrap();
    assert_eq!(k, key);
    let (signed, sig) = token.rsplit_once('.').unwrap();
    signature::UnparsedPublicKey::new(
        &signature::ECDSA_P256_SHA256_FIXED,
        B64URL.decode(k).unwrap(),
    )
    .verify(signed.as_bytes(), &B64URL.decode(sig).unwrap())
    .unwrap();
    let claims = B64URL.decode(signed.split_once('.').unwrap().1).unwrap();
    let claims: Value = serde_json::from_slice(&claims).unwrap();
    assert_eq!(claims["aud"], "https://fcm.googleapis.com");
    let hours =
        (claims["exp"].as_i64().unwrap() * 1000 - schatter_server::db::now_ms()) / 3_600_000;
    assert!((1..24).contains(&hours), "{hours}");

    // Another within the half minute waits, and is not sent once read.
    house
        .owner
        .send_meta(&general, "pushpushpushpu04", "And?", &at)
        .await;
    house.service.quiet().await;
}

/// Whom a message is pushed to, as the database stands: whom an open client
/// would notify.
#[tokio::test]
async fn a_push_follows_the_rules_of_a_notification() {
    let mut house = push_house(&[], &["Mia", "Ben"]).await;
    let general = channel_id(&house.ready, "text");
    let mut ben = house.others.pop().unwrap();
    let mut mia = house.others.pop().unwrap();
    for (who, path) in [(&mut mia, "mia"), (&mut ben, "ben")] {
        let browser = Browser::at(&format!("https://fcm.googleapis.com/201/{path}"));
        house.subscribed(who, &browser).await;
    }
    let (mia_id, ben_id, owner_id) = (mia.id.clone(), ben.id.clone(), house.owner.id.clone());
    house
        .owner
        .send(json!({"t": "dm_open", "user": mia_id}))
        .await;
    let dm = house.owner.recv_t("dm").await["dm"]["channel"]
        .as_str()
        .unwrap()
        .to_owned();
    house.gone_offline(&mut mia).await;
    house.gone_offline(&mut ben).await;
    let both = {
        let mut both = vec![mia_id.clone(), ben_id.clone()];
        both.sort();
        both
    };
    let none: [String; 0] = [];

    let plain = house
        .owner
        .send_meta(&general, "rulesrulesrule01", "hi", &json!({}))
        .await;
    let at = json!({"at": [mia_id]});
    let named = house
        .owner
        .send_meta(&general, "rulesrulesrule02", "hi", &at)
        .await;
    let all = house
        .owner
        .send_meta(&general, "rulesrulesrule03", "hi", &json!({"all": true}))
        .await;
    let direct = house
        .owner
        .send_meta(&dm, "rulesrulesrule04", "hi", &json!({}))
        .await;
    assert_eq!(house.wanted(&general, &plain), none);
    assert_eq!(house.wanted(&general, &named), [mia_id.as_str()]);
    assert_eq!(house.wanted(&general, &all), both);
    assert_eq!(house.wanted(&dm, &direct), [mia_id.as_str()]);

    // The level of the channel before that of the server; a conversation
    // has only its own.
    let db = &house.app.db;
    db.set_notify_pref(&mia_id, "server", Some("none")).unwrap();
    db.set_notify_pref(&ben_id, "server", Some("all")).unwrap();
    assert_eq!(house.wanted(&general, &plain), [ben_id.as_str()]);
    assert_eq!(house.wanted(&general, &named), [ben_id.as_str()]);
    assert_eq!(house.wanted(&dm, &direct), [mia_id.as_str()]);
    db.set_notify_pref(&mia_id, &general, Some("mentions"))
        .unwrap();
    db.set_notify_pref(&ben_id, &general, Some("none")).unwrap();
    assert_eq!(house.wanted(&general, &all), [mia_id.as_str()]);
    db.set_notify_pref(&mia_id, &dm, Some("mentions")).unwrap();
    assert_eq!(house.wanted(&dm, &direct), [mia_id.as_str()]);
    db.set_notify_pref(&mia_id, &dm, Some("none")).unwrap();
    assert_eq!(house.wanted(&dm, &direct), none);
    for (who, scope) in [(&mia_id, "server"), (&mia_id, &dm), (&ben_id, "server")] {
        db.set_notify_pref(who, scope, None).unwrap();
    }
    db.set_notify_pref(&ben_id, &general, None).unwrap();

    // Who blocked the author, and who has read it on another device.
    db.set_block(&ben_id, &owner_id, true).unwrap();
    assert_eq!(house.wanted(&general, &all), [mia_id.as_str()]);
    db.set_block(&ben_id, &owner_id, false).unwrap();
    db.set_read(&ben_id, &general, i64::MAX).unwrap();
    assert_eq!(house.wanted(&general, &all), [mia_id.as_str()]);

    // A message taken back, and a channel they may no longer see.
    house.owner.delete(&general, "rulesrulesrule02").await;
    house.owner.recv_t("deleted").await;
    assert_eq!(house.wanted(&general, &named), none);
    house.owner.acted(view(&general, json!(["r:mod"]))).await;
    assert_eq!(house.wanted(&general, &all), none);
    house.owner.acted(view(&general, Value::Null)).await;
    assert_eq!(house.wanted(&general, &all), [mia_id.as_str()]);

    // Who is removed, or leaves, has no browser here any more.
    house.owner.acted(json!({"k": "ban", "user": mia_id})).await;
    assert_eq!(house.wanted(&general, &all), none);
    assert!(db.push_subs(&mia_id).unwrap().is_empty());
    let (mut ben, _) = again(&house.server, &ben.key, "Ben").await;
    assert_eq!(db.push_subs(&ben_id).unwrap().len(), 1);
    ben.act(json!({"k": "leave"})).await;
    ben.closed_with().await;
    assert!(db.push_subs(&ben_id).unwrap().is_empty());
}

/// In guest mode a channel that is not open to guests is none for them.
#[tokio::test]
async fn a_guest_is_pushed_only_what_guests_see() {
    let mut house = push_house(&["--guest-mode=on"], &["Gus"]).await;
    let (general, lobby) = (
        id_named(&house.ready, "general"),
        id_named(&house.ready, "Lobby"),
    );
    let mut gus = house.others.pop().unwrap();
    let browser = Browser::at("https://web.push.apple.com/201/gus");
    house.subscribed(&mut gus, &browser).await;
    house.gone_offline(&mut gus).await;
    let all = json!({"all": true});
    let inside = house
        .owner
        .send_meta(&general, "guestpushguest01", "hi", &all)
        .await;
    let open = house
        .owner
        .send_meta(&lobby, "guestpushguest02", "hi", &all)
        .await;
    assert!(house.wanted(&general, &inside).is_empty());
    assert_eq!(house.wanted(&lobby, &open), [gus.id.clone()]);
    assert_eq!(
        browser.open(&house.service.next().await.2),
        json!({"channel_id": lobby})
    );
}

/// An endpoint is a URL the server sends requests to: only those of the
/// push services are taken, whole, and only with keys that are keys.
#[tokio::test]
async fn no_client_makes_the_server_send_requests_anywhere_else() {
    let mut house = push_house(&[], &["Mia", "Ben"]).await;
    let mut ben = house.others.pop().unwrap();
    let mut mia = house.others.pop().unwrap();
    let good = Browser::at("https://fcm.googleapis.com/201/mia");
    let addr = house.server.addr;
    for endpoint in [
        String::new(),
        "http://fcm.googleapis.com/x".to_owned(),
        format!("https://{addr}/x"),
        "https://169.254.169.254/latest/meta-data/".to_owned(),
        "https://localhost/x".to_owned(),
        "https://fcm.googleapis.com:22/x".to_owned(),
        "https://fcm.googleapis.com@127.0.0.1/x".to_owned(),
        "https://fcm.googleapis.com.evil.example/x".to_owned(),
        "https://evil.example/.push.apple.com/x".to_owned(),
        "https://fcm.googleapis.com/x\r\nX-Evil: 1".to_owned(),
        format!("https://fcm.googleapis.com/{}", "a".repeat(5000)),
    ] {
        let mut frame = good.frame();
        frame["endpoint"] = endpoint.clone().into();
        let refusal = mia.refusal_of(frame).await;
        assert_eq!(refusal["code"], "bad_request", "{endpoint}");
        assert_eq!(refusal["ref"], "push_subscribe");
    }
    for (field, value) in [
        ("p256dh", json!("")),
        ("p256dh", json!(B64URL.encode([4; 65]))),
        ("p256dh", json!("a".repeat(20_000))),
        ("auth", json!("")),
        ("auth", json!(B64URL.encode([1; 200]))),
        ("auth", json!("not base64!")),
        ("auth", Value::Null),
        ("endpoint", json!(7)),
    ] {
        let mut frame = good.frame();
        frame[field] = value.clone();
        assert_eq!(mia.code_for(frame).await, "bad_request", "{field} {value}");
    }
    assert!(house.app.db.push_subs(&mia.id).unwrap().is_empty());

    // What is someone else's is neither taken over nor taken away.
    house.subscribed(&mut mia, &good).await;
    let mut theirs = Browser::at(&good.endpoint).frame();
    assert_eq!(ben.code_for(theirs.clone()).await, "bad_request");
    theirs["t"] = "push_unsubscribe".into();
    ben.send(theirs.clone()).await;
    ben.frames().await;
    let kept = house.app.db.push_subs(&mia.id).unwrap();
    assert_eq!(B64URL.decode(&kept[0].p256dh).unwrap(), good.public());
    mia.send(theirs).await;
    mia.frames().await;
    assert!(house.app.db.push_subs(&mia.id).unwrap().is_empty());

    // Nobody keeps more than so many: the oldest go.
    for n in 0..12 {
        let browser = Browser::at(&format!("https://fcm.googleapis.com/201/{n}"));
        ben.send(browser.frame()).await;
    }
    ben.frames().await;
    let kept = house.app.db.push_subs(&ben.id).unwrap();
    let mut kept: Vec<_> = kept
        .iter()
        .map(|s| s.endpoint.rsplit('/').next().unwrap())
        .collect();
    kept.sort_by_key(|n| n.parse::<u8>().unwrap());
    assert_eq!(kept, ["4", "5", "6", "7", "8", "9", "10", "11"]);

    // And not as often as they like.
    for _ in 0..40 {
        mia.send(good.frame()).await;
    }
    let refused = mia.recv_t("error").await;
    assert_eq!(refused["code"], "rate_limited");
}

/// A browser that is there no more is forgotten, no redirect is followed,
/// and what the answer goes on with is not read.
#[tokio::test]
async fn a_browser_that_is_gone_is_forgotten() {
    let mut house = push_house(&[], &["Mia"]).await;
    let general = channel_id(&house.ready, "text");
    let mut mia = house.others.pop().unwrap();
    let paths = ["404/a", "410/b", "307/c", "500/d", "201/e"];
    for path in paths {
        let browser = Browser::at(&format!("https://fcm.googleapis.com/{path}"));
        house.subscribed(&mut mia, &browser).await;
    }
    house.gone_offline(&mut mia).await;
    let at = json!({"at": [mia.id]});
    house
        .owner
        .send_meta(&general, "gonegonegonego01", "hi", &at)
        .await;
    let mut posted = Vec::new();
    for _ in paths {
        posted.push(house.service.next().await.1);
    }
    posted.sort();
    assert_eq!(posted, ["/201/e", "/307/c", "/404/a", "/410/b", "/500/d"]);
    house.service.quiet().await;
    let left = house.app.db.push_subs(&mia.id).unwrap();
    let mut left: Vec<_> = left
        .iter()
        .map(|s| s.endpoint.rsplit('/').next().unwrap())
        .collect();
    left.sort_unstable();
    assert_eq!(left, ["c", "d", "e"]);
}

/// Without `--web-push` there is nothing of it.
#[tokio::test]
async fn without_web_push_nothing_of_it_is_there() {
    let (server, mut owner, ready, _) = server_with(&[]).await;
    let features = ready["server"]["features"].as_array().unwrap();
    assert!(!features.contains(&json!("push")));
    assert_eq!(ready["server"].get("push"), None);
    let browser = Browser::at("https://fcm.googleapis.com/201/a");
    assert_eq!(owner.code_for(browser.frame()).await, "unsupported");
    let off = json!({"t": "push_unsubscribe", "endpoint": browser.endpoint});
    assert_eq!(owner.code_for(off).await, "unsupported");
    for path in ["/sw.js", "/app.webmanifest", "/icon.png"] {
        assert!(
            http_get(&server, path).await.0.starts_with("http/1.1 404"),
            "{path}"
        );
    }
    let (_, page) = http_get(&server, "/").await;
    assert!(!String::from_utf8(page).unwrap().contains("manifest"));
    assert_eq!(server_meta(&server, "push_key"), None);
}

fn server_meta(server: &TestServer, key: &str) -> Option<String> {
    use rusqlite::OptionalExtension as _;
    let sql = "SELECT value FROM meta WHERE key = ?1";
    database(server)
        .query_row(sql, [key], |r| r.get(0))
        .optional()
        .unwrap()
}
