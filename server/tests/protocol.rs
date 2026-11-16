//! End-to-end protocol tests: a real server on a random port, real WebSocket
//! clients with real keys.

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

impl Drop for TestServer {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn start(extra_args: &[&str]) -> TestServer {
    let dir = std::env::temp_dir().join(format!("schatter-test-{}", auth::random_hex::<8>()));
    let mut args = vec![
        "schatter".to_owned(),
        "--listen=127.0.0.1:0".to_owned(),
        "--voice-port=0".to_owned(),
        "--voice-ip=127.0.0.1".to_owned(),
        format!("--data-dir={}", dir.display()),
    ];
    args.extend(extra_args.iter().map(|s| (*s).to_owned()));
    let server = Server::bind(Config::parse_from(args)).await.unwrap();
    let addr = server.addr;
    let claim = server.claim_token.clone().unwrap();
    tokio::spawn(server.serve(std::future::pending()));
    TestServer { addr, claim, dir }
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
}

impl Client {
    /// Runs the handshake. Returns the client and the server's verdict
    /// (`ready` or `error`).
    async fn connect(server: &TestServer, key: SigningKey, join: Join<'_>) -> (Client, Value) {
        let (ws, _) = tokio_tungstenite::connect_async(format!("ws://{}/ws", server.addr))
            .await
            .unwrap();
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
        .send(json!({"t": "invite_create", "max_uses": 1}))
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
        .send(json!({"t": "channel_create", "name": "mine", "kind": "text"}))
        .await;
    assert_eq!(guest.recv_t("error").await["code"], "forbidden");

    owner
        .send(json!({"t": "channel_create", "name": "  Gaming  ", "kind": "voice"}))
        .await;
    let created = guest.recv_t("channel").await;
    assert_eq!(created["channel"]["name"], "Gaming");
    assert_eq!(created["channel"]["kind"], "voice");

    // Promotion takes effect immediately.
    owner
        .send(json!({"t": "set_role", "user": guest.id, "role": "admin"}))
        .await;
    assert_eq!(guest.recv_t("member").await["member"]["role"], "admin");
    guest
        .send(json!({"t": "channel_create", "name": "mine", "kind": "text"}))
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

    // A garbage offer is announced, then closed again by the engine.
    a.send(json!({"t": "voice_join", "channel": lounge, "sdp": "not sdp"}))
        .await;
    let joined = b.recv_t("voice_state").await;
    assert_eq!(joined["state"]["user"], a.id);
    assert_eq!(joined["state"]["channel"], lounge);
    assert_eq!(joined["state"]["screen"], false);
    assert_eq!(
        a.recv_t("voice_closed").await["reason"],
        "negotiation_failed"
    );
    let left = b.recv_t("voice_state").await;
    assert_eq!(left["state"]["user"], a.id);
    assert_eq!(left["state"]["channel"], Value::Null);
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
    // Keys that will mean something later are refused until they do.
    let mut early = frame;
    early["id"] = json!("metametametametc");
    early["meta"] = json!(r#"{"re":"x"}"#);
    member.send(early).await;
    assert_eq!(member.recv_t("error").await["code"], "unsupported");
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

    // A new invite, asked for the old way, brings them back as a member.
    owner.send(json!({"t": "invite_create"})).await;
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
