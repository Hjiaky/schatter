//! Ephemeral messages, as Kotlin uses them: over the real server, and from
//! a server that lies.

mod common;

use std::time::Duration;

use common::{App, server};
use futures_util::{SinkExt, StreamExt};
use schatter_core::Identity;
use schatter_core::ephemeral::{self as eph, File};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nnot much of a picture";

fn bytes(len: usize, seed: u8) -> Vec<u8> {
    (0..len).map(|i| (i / 7) as u8 ^ seed).collect()
}

fn id(n: u8) -> String {
    format!("{n:020x}")
}

/// Exactly what Kotlin sends: the words as JSON, the files beside them.
fn say(app: &App, url: &str, channel: &str, id: &str, text: &str, files: &[(&str, &[u8])]) {
    let named: Vec<Value> = files.iter().map(|(n, _)| json!({ "name": n })).collect();
    let cmd = json!({ "area": "ephemeral", "t": "say", "server": url, "channel": channel,
        "id": id, "content": text, "ttl": 600, "files": named });
    let data = files.iter().map(|(_, d)| d.to_vec()).collect();
    app.engine
        .ephemeral(serde_json::from_value(cmd).unwrap(), data)
        .unwrap();
}

/// The list of a server once `pick` holds for the message `id` in it.
async fn item(app: &mut App, what: &str, id: &str, pick: impl Fn(&Value) -> bool) -> Value {
    let mut found = Value::Null;
    app.wait(what, |u| {
        let Some(items) = u["items"].as_array() else {
            return false;
        };
        match items.iter().find(|i| i["id"] == id).filter(|i| pick(i)) {
            Some(i) => {
                found = i.clone();
                true
            }
            None => false,
        }
    })
    .await;
    found
}

async fn said(app: &mut App, id: &str) -> Value {
    app.wait("answer", |u| u["t"] == "said" && u["id"] == id)
        .await
}

/// Two people on one server: Olivia, Gus, and the channel they are in.
async fn two() -> (common::TestServer, App, App, String) {
    let server = server().await;
    let mut olivia = App::start("Olivia");
    let general = olivia.join(&server, ("claim", &server.claim)).await;
    let invite = olivia.invite(&server).await;
    let mut gus = App::start("Gus");
    gus.join(&server, ("invite", &invite)).await;
    (server, olivia, gus, general)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_text_reaches_who_is_here_and_is_kept_nowhere() {
    let (server, mut olivia, mut gus, general) = two().await;
    let url = &server.url;
    say(
        &olivia,
        url,
        &general,
        &id(1),
        " the door is **4711** ",
        &[],
    );
    assert!(said(&mut olivia, &id(1)).await["why"].is_null());
    let ours = item(&mut olivia, "sent", &id(1), |i| i["to"] == 1).await;
    assert_eq!(ours["mine"], true);
    assert_eq!(ours["sending"], false);
    assert!(ours["failed"].is_null());

    let came = gus.wait("news", |u| u["t"] == "came").await;
    assert_eq!(came["author"], olivia.id.as_str());
    assert_eq!(came["channel"], general.as_str());
    assert!(!came.to_string().contains("4711"), "{came}");
    let theirs = item(&mut gus, "message", &id(1), |_| true).await;
    assert_eq!(theirs["content"], "the door is **4711**");
    assert_eq!(theirs["blocks"][0]["c"][1]["t"], "b");
    assert_eq!(theirs["mine"], false);
    let left = theirs["until"].as_i64().unwrap() - now_ms();
    assert!((590_000..=600_000).contains(&left), "{left}");

    // Not among the messages, and gone once put away.
    gus.send(json!({ "area": "chat", "t": "open", "server": url, "channel": general }));
    let log = gus.wait("log", |u| u["loaded"] == true).await;
    assert_eq!(log["messages"], json!([]));
    gus.send(json!({ "area": "ephemeral", "t": "dismiss", "server": url, "id": id(1) }));
    gus.wait("empty list", |u| u["items"] == json!([])).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn files_arrive_whole_and_go_with_their_message() {
    let (server, mut olivia, mut gus, general) = two().await;
    let url = &server.url;
    let big = bytes(700_000, 1);
    say(
        &olivia,
        url,
        &general,
        &id(1),
        "",
        &[("a/b.bin", &big), ("boat.png", PNG)],
    );
    let got = item(&mut gus, "files", &id(1), |i| {
        i["files"][0]["whole"] == true && i["files"][1]["whole"] == true
    })
    .await;
    assert_eq!(got["files"][0]["name"], "a_b.bin");
    assert_eq!(got["files"][0]["picture"], false);
    assert_eq!(got["files"][1]["kind"], "image/png");
    assert_eq!(got["files"][1]["picture"], true);
    let ours = item(&mut olivia, "sent", &id(1), |i| {
        i["sending"] == false && i["to"] == 1
    })
    .await;
    assert!(ours["failed"].is_null(), "{ours}");
    assert_eq!(ours["files"][0]["got"], 700_000);

    let files = gus.engine.files.clone();
    assert_eq!(files.read(url, &id(1), 0, 0, usize::MAX).unwrap(), big);
    assert_eq!(
        files.read(url, &id(1), 0, 699_990, 100).unwrap(),
        big[699_990..]
    );
    assert_eq!(files.read(url, &id(1), 0, u64::MAX, 9).unwrap(), b"");
    assert!(files.read(url, &id(1), 2, 0, 1).is_none());
    assert!(files.read(url, &id(2), 0, 0, 1).is_none());
    gus.send(json!({ "area": "ephemeral", "t": "dismiss", "server": url, "id": id(1) }));
    gus.wait("empty list", |u| u["items"] == json!([])).await;
    assert!(files.read(url, &id(1), 0, 0, 1).is_none());

    // Its server leaves the list: what it brought goes too.
    let files = olivia.engine.files.clone();
    assert!(files.read(url, &id(1), 0, 0, 1).is_some());
    olivia.send(json!({ "area": "server", "t": "remove", "server": url }));
    olivia.wait("removal", |u| u["t"] == "removed").await;
    assert!(files.read(url, &id(1), 0, 0, 1).is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn sending_can_be_stopped() {
    let (server, mut olivia, mut gus, general) = two().await;
    let url = &server.url;
    say(
        &olivia,
        url,
        &general,
        &id(1),
        "charts",
        &[("big.bin", &bytes(8_000_000, 3))],
    );
    olivia.send(json!({ "area": "ephemeral", "t": "stop", "server": url, "id": id(1) }));
    let ours = item(&mut olivia, "stopped", &id(1), |i| i["sending"] == false).await;
    assert_eq!(ours["failed"], "chat.eph.stopped");
    let got = item(&mut gus, "broken off", &id(1), |i| {
        i["files"][0]["why"].is_string()
    })
    .await;
    assert_eq!(got["files"][0]["why"], "chat.eph.senderGone");
    assert_eq!(got["content"], "charts");
    // The same for one put away at once, however the two overtake each other.
    for n in 10..15 {
        let files: &[(&str, &[u8])] = &[("big.bin", &bytes(400_000, 4))];
        say(&olivia, url, &general, &id(n), "", files);
        olivia.send(json!({ "area": "ephemeral", "t": "dismiss", "server": url, "id": id(n) }));
        item(&mut gus, "broken off", &id(n), |i| {
            i["files"][0]["why"].is_string()
        })
        .await;
    }
    // What the server says of the piece that was still out is not news.
    tokio::time::sleep(Duration::from_millis(300)).await;
    say(&olivia, url, &general, &id(2), "again", &[]);
    olivia
        .wait("the next", |u| {
            assert_ne!(u["frame"]["t"], "error", "{u}");
            u["items"][1]["id"] == id(2) && u["items"][1]["to"] == 1
        })
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_cannot_go_is_refused_before_it_goes() {
    let (server, mut olivia, mut gus, general) = two().await;
    let url = &server.url;
    let half = bytes(4_500_000, 1);
    let other = bytes(4_500_000, 2);
    let identity = Identity::generate("Olivia").unwrap().export();
    let long = "x".repeat(4001);
    type Try<'a> = (&'a str, Vec<(&'a str, &'a [u8])>, &'a str);
    let tries: Vec<Try> = vec![
        ("", vec![("a", &half), ("b", &other)], "chat.eph.tooLarge"),
        ("", vec![("a", PNG), ("b", PNG)], "chat.file.duplicate"),
        ("", vec![("a", b"")], "core.file.empty"),
        (
            "",
            vec![("me.json", identity.as_bytes())],
            "settings.identity.neverSent",
        ),
        (&long, vec![], "chat.message.tooLong"),
        ("  ", vec![], "core.msg.sendingFailed"),
    ];
    for (n, (text, files, why)) in tries.iter().enumerate() {
        let id = id(n as u8 + 1);
        say(&olivia, url, &general, &id, text, files);
        let answer = said(&mut olivia, &id).await;
        assert_eq!(answer["why"], *why);
        if *why == "chat.eph.tooLarge" {
            assert_eq!(answer["limit"], 8 * 1024 * 1024);
        }
    }
    say(
        &olivia,
        "https://nobody.example",
        &general,
        &id(20),
        "x",
        &[],
    );
    assert_eq!(
        said(&mut olivia, &id(20)).await["why"],
        "core.conn.notConnected"
    );
    // The same id twice is one message.
    say(&olivia, url, &general, &id(30), "once", &[]);
    assert!(said(&mut olivia, &id(30)).await["why"].is_null());
    say(&olivia, url, &general, &id(30), "twice", &[]);
    assert_eq!(
        said(&mut olivia, &id(30)).await["why"],
        "core.msg.sendingFailed"
    );
    // None of the refused went anywhere.
    let first = gus.wait("list", |u| u["t"] == "list").await;
    assert_eq!(first["items"].as_array().unwrap().len(), 1);
    assert_eq!(first["items"][0]["content"], "once");

    // What the server refuses is said beside the message.
    say(&olivia, url, "0123456789abcdef", &id(31), "where to", &[]);
    let ours = item(&mut olivia, "refusal", &id(31), |i| i["sending"] == false).await;
    assert!(ours["failed"].is_string(), "{ours}");
}

#[tokio::test(flavor = "multi_thread")]
async fn it_goes_when_its_time_is_up() {
    let (server, mut olivia, mut gus, general) = two().await;
    let cmd = json!({ "area": "ephemeral", "t": "say", "server": server.url,
        "channel": general, "id": id(1), "content": "ten seconds", "ttl": 10 });
    let started = std::time::Instant::now();
    olivia.send(cmd);
    item(&mut gus, "message", &id(1), |_| true).await;
    // Longer than one `wait`.
    tokio::time::sleep(Duration::from_secs(5)).await;
    for app in [&mut gus, &mut olivia] {
        app.wait("empty list", |u| u["items"] == json!([])).await;
    }
    let after = started.elapsed();
    assert!(after > Duration::from_millis(9500), "{after:?}");
}

// ------------------------------------------------------- a server that lies

type Ws = WebSocketStream<TcpStream>;

async fn tell(ws: &mut Ws, frame: Value) {
    let _ = ws.send(Message::Text(frame.to_string().into())).await;
}

async fn hear(ws: &mut Ws) -> Value {
    loop {
        match ws.next().await {
            Some(Ok(Message::Text(text))) => return serde_json::from_str(text.as_str()).unwrap(),
            Some(Ok(_)) => {}
            _ => return Value::Null,
        }
    }
}

/// The next frame of a kind.
async fn hear_t(ws: &mut Ws, t: &str) -> Value {
    loop {
        let frame = hear(ws).await;
        assert!(!frame.is_null(), "no {t}");
        if frame["t"] == t {
            return frame;
        }
    }
}

/// A server whose every frame is ours to say.
struct Trap {
    listener: tokio::net::TcpListener,
    key: Identity,
    url: String,
    /// Someone on it, whose words it passes on.
    author: Identity,
}

impl Trap {
    async fn new() -> Trap {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        Trap {
            url: format!("http://{}", listener.local_addr().unwrap()),
            listener,
            key: Identity::generate("trap").unwrap(),
            author: Identity::generate("Mallory").unwrap(),
        }
    }

    /// Lets the next connection in as an honest server does.
    async fn accept(&self, more: Value) -> (Ws, String) {
        let (stream, _) = self.listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
        let info = json!({ "id": self.key.id(), "name": "Trap", "open": true, "version": "0",
            "features": ["eph"], "member_invites": false,
            "limits": { "eph_files": 1u64 << 40, "eph_piece": 1 } });
        let hello = hear(&mut ws).await;
        let nonce = "ab".repeat(32);
        let proof = schatter_proto::server_proof_payload(hello["nonce"].as_str().unwrap(), &nonce);
        tell(
            &mut ws,
            json!({ "t": "challenge", "v": 1, "server": info, "nonce": nonce,
                "sig": self.key.sign(&proof) }),
        )
        .await;
        let user = hear(&mut ws).await["user"].as_str().unwrap().to_owned();
        let mut ready = json!({ "t": "ready",
            "me": { "id": user, "name": "x", "role": "member", "online": true },
            "server": info, "members": [], "voice": [],
            "channels": [{ "id": "c0", "name": "general", "kind": "text" }] });
        for (k, v) in more.as_object().unwrap() {
            ready[k] = v.clone();
        }
        tell(&mut ws, ready).await;
        (ws, user)
    }

    fn eph(&self, id: &str, by: &Identity, channel: &str, text: &str, files: &[File]) -> Value {
        let meta = (!files.is_empty()).then(|| eph::meta(files));
        let (ts, ttl) = (now_ms(), 600);
        let sig = by.sign(&schatter_proto::ephemeral_payload(
            self.key.id(),
            channel,
            id,
            ts,
            ttl,
            meta.as_deref().unwrap_or(""),
            text,
        ));
        json!({ "t": "eph", "e": { "id": id, "channel": channel, "author": by.id(), "ts": ts,
            "ttl": ttl, "content": text, "meta": meta, "sig": sig, "at": i64::MIN } })
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

fn listed(data: &[u8], name: &str) -> File {
    File {
        name: name.into(),
        size: data.len() as u64,
        hash: eph::hash(data),
        mime: "image/png".into(),
        spoiler: false,
    }
}

fn piece(id: &str, file: u32, at: u64, data: &[u8]) -> Value {
    json!({ "t": "eph_piece", "id": id, "file": file, "at": at, "data": eph::encode(data) })
}

async fn enter(app: &mut App, url: &str) {
    app.send(json!({ "area": "server", "t": "add", "address": url }));
}

/// The list as it is after `last`, a message sent to mark the end, came.
async fn after(app: &mut App, last: &str) -> Vec<Value> {
    let list = app
        .wait("the last one", |u| {
            u["items"]
                .as_array()
                .is_some_and(|all| all.iter().any(|i| i["id"] == last))
        })
        .await;
    list["items"].as_array().unwrap().clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_was_read_does_not_come_back() {
    let trap = Trap::new().await;
    let mut gus = App::start("Gus");
    enter(&mut gus, &trap.url).await;
    let (mut ws, _) = trap.accept(json!({})).await;
    let one = trap.eph(&id(1), &trap.author, "c0", "read me", &[]);
    tell(&mut ws, one.clone()).await;
    item(&mut gus, "message", &id(1), |_| true).await;
    gus.send(json!({ "area": "ephemeral", "t": "dismiss", "server": trap.url, "id": id(1) }));
    gus.wait("empty list", |u| u["items"] == json!([])).await;

    // The same again, over the same connection, over another, and after the
    // server was taken out of the list and put back.
    tell(&mut ws, one.clone()).await;
    drop(ws);
    let (mut ws, _) = trap.accept(json!({})).await;
    tell(&mut ws, one.clone()).await;
    tell(&mut ws, trap.eph(&id(2), &trap.author, "c0", "next", &[])).await;
    let items = after(&mut gus, &id(2)).await;
    assert_eq!(items.len(), 1, "{items:?}");
    gus.send(json!({ "area": "server", "t": "remove", "server": trap.url }));
    gus.wait("removal", |u| u["t"] == "removed").await;
    enter(&mut gus, &trap.url).await;
    let (mut ws, _) = trap.accept(json!({})).await;
    tell(&mut ws, one).await;
    tell(&mut ws, trap.eph(&id(3), &trap.author, "c0", "last", &[])).await;
    let items = after(&mut gus, &id(3)).await;
    assert_eq!(items.len(), 1, "{items:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn words_nobody_signed_or_that_go_nowhere_are_not_shown() {
    let trap = Trap::new().await;
    let blocked = Identity::generate("Blocked").unwrap();
    let friend = Identity::generate("Friend").unwrap();
    let mut gus = App::start("Gus");
    enter(&mut gus, &trap.url).await;
    let (mut ws, me) = trap.accept(json!({ "blocked": [blocked.id()] })).await;
    let mut forged = trap.eph(&id(1), &trap.author, "c0", "signed", &[]);
    forged["e"]["content"] = json!("not signed");
    tell(&mut ws, forged).await;
    for (n, by, channel, text) in [
        (2, &trap.author, "c0", "   "),
        (3, &blocked, "c0", "blocked"),
        (4, &trap.author, "c9", "a channel there is not"),
    ] {
        tell(&mut ws, trap.eph(&id(n), by, channel, text, &[])).await;
    }
    tell(&mut ws, trap.eph("short", &trap.author, "c0", "id", &[])).await;
    tell(
        &mut ws,
        trap.eph("../../0123456789abcdef", &trap.author, "c0", "id", &[]),
    )
    .await;
    // A list of files that is none, signed all the same.
    let mut bad = listed(PNG, "a.png");
    bad.name = "../a.png".into();
    tell(&mut ws, trap.eph(&id(5), &trap.author, "c0", "bad", &[bad])).await;
    // From someone new, into the conversation that is ours with them.
    let dm = schatter_proto::dm_channel_id(trap.key.id(), &me, friend.id());
    tell(&mut ws, trap.eph(&id(6), &friend, &dm, "hello", &[])).await;
    let items = after(&mut gus, &id(6)).await;
    assert_eq!(items.len(), 1, "{items:?}");
    let state = gus
        .wait("the conversation", |u| {
            u["dms"][0]["channel"] == dm.as_str()
        })
        .await;
    assert_eq!(state["dms"][0]["peer"], friend.id());
}

#[tokio::test(flavor = "multi_thread")]
async fn files_that_are_not_what_was_signed_do_not_arrive() {
    let trap = Trap::new().await;
    let mut gus = App::start("Gus");
    enter(&mut gus, &trap.url).await;
    let (mut ws, _) = trap.accept(json!({})).await;
    let html = b"<script>alert(1)</script>".to_vec();
    let files = [
        listed(PNG, "a.png"),
        listed(b"hello", "b.png"),
        listed(b"other", "c.png"),
        listed(&html, "d.png"),
        listed(b"never", "e.png"),
    ];
    let one = id(1);
    tell(&mut ws, trap.eph(&one, &trap.author, "c0", "", &files)).await;
    // Pieces of messages and files there are not, and none at all.
    tell(&mut ws, piece(&id(9), 0, 0, b"x")).await;
    tell(&mut ws, piece(&one, 77, 0, b"x")).await;
    tell(&mut ws, piece(&one, u32::MAX, u64::MAX, b"x")).await;
    // Two that hold; one with other bytes; one out of its place; one that
    // says it is a picture and is not.
    tell(&mut ws, piece(&one, 0, 0, &PNG[..9])).await;
    tell(&mut ws, piece(&one, 0, 9, &PNG[9..])).await;
    tell(&mut ws, piece(&one, 0, 0, b"after its end")).await;
    tell(&mut ws, piece(&one, 1, 0, b"hallo")).await;
    tell(&mut ws, piece(&one, 2, 3, b"er")).await;
    tell(&mut ws, piece(&one, 3, 0, &html)).await;
    tell(
        &mut ws,
        json!({ "t": "eph_end", "id": one, "reason": "\u{1f600}" }),
    )
    .await;
    let got = item(&mut gus, "the end", &one, |i| {
        i["files"][4]["why"].is_string()
    })
    .await;
    let f = &got["files"];
    assert_eq!(
        (&f[0]["whole"], &f[0]["picture"]),
        (&json!(true), &json!(true))
    );
    assert!(f[0]["why"].is_null());
    assert_eq!(f[1]["why"], "core.file.notSigned");
    assert_eq!(f[2]["why"], "chat.eph.damaged");
    assert_eq!(
        (&f[3]["whole"], &f[3]["picture"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(f[4]["why"], "chat.eph.stalled");
    let files = &gus.engine.files;
    assert_eq!(files.read(&trap.url, &one, 0, 0, 1000).unwrap(), PNG);
    assert!(files.read(&trap.url, &one, 1, 0, 1000).is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_flood_has_an_end() {
    let trap = Trap::new().await;
    let mut gus = App::start("Gus");
    enter(&mut gus, &trap.url).await;
    let (mut ws, _) = trap.accept(json!({})).await;
    // One author gets no more than their share, and all together no more
    // than there is room for: eight times eight megabytes are promised.
    let mut last = String::new();
    for n in 0..12u8 {
        let author = Identity::generate("one of many").unwrap();
        for m in 0..25u8 {
            last = format!("{n:010x}{m:010x}");
            let mut file = listed(&[n, m], "big.bin");
            file.size = eph::MAX_BYTES;
            let files = if m == 0 { vec![file] } else { vec![] };
            tell(&mut ws, trap.eph(&last, &author, "c0", "x", &files)).await;
        }
    }
    let full = gus
        .wait("a full list", |u| {
            u["items"].as_array().is_some_and(|i| i.len() >= 200)
        })
        .await;
    let items = full["items"].as_array().unwrap();
    assert_eq!(items.len(), 200);
    assert!(items.iter().all(|i| i["id"] != last.as_str()));
    let refused: Vec<bool> = items
        .iter()
        .filter_map(|i| i["files"].get(0))
        .map(|f| f["why"] == "chat.eph.tooMuch")
        .collect();
    assert_eq!(refused.len(), 10);
    assert_eq!(refused.iter().filter(|r| !**r).count(), 8);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_answers_nonsense_ends_a_transfer_and_nothing_else() {
    let trap = Trap::new().await;
    let mut gus = App::start("Gus");
    enter(&mut gus, &trap.url).await;
    let (mut ws, _) = trap.accept(json!({})).await;
    gus.wait("login", |u| u["status"] == "ready").await;
    let data = bytes(5000, 1);
    say(&gus, &trap.url, "c0", &id(1), "mine", &[("a.bin", &data)]);
    let sent = hear_t(&mut ws, "eph").await;
    assert_eq!(sent["id"], id(1));
    // An ack nobody waits for, and one of ours handed back as another's.
    tell(&mut ws, json!({ "t": "eph_ack", "id": id(1) })).await;
    tell(
        &mut ws,
        trap.eph(&id(1), &trap.author, "c0", "not mine", &[]),
    )
    .await;
    tell(
        &mut ws,
        json!({ "t": "eph_sent", "id": id(1), "to": u64::MAX, "relay": true }),
    )
    .await;
    // Pieces are never smaller than a kilobyte, whatever it asks for.
    let first = hear_t(&mut ws, "eph_piece").await;
    assert_eq!(first["at"], 0);
    assert_eq!(first["data"], eph::encode(&data[..1024]));
    tell(
        &mut ws,
        json!({ "t": "eph_sent", "id": id(1), "to": 0, "relay": true }),
    )
    .await;
    tell(&mut ws, json!({ "t": "eph_ack", "id": id(1) })).await;
    assert_eq!(hear_t(&mut ws, "eph_piece").await["at"], 1024);
    // Broken off in the middle: said so, on both sides of it.
    let half = trap.eph(&id(2), &trap.author, "c0", "", &[listed(PNG, "a.png")]);
    tell(&mut ws, half).await;
    item(&mut gus, "theirs", &id(2), |_| true).await;
    drop(ws);
    let list = gus
        .wait("failure", |u| u["items"][0]["failed"].is_string())
        .await;
    let (ours, theirs) = (&list["items"][0], &list["items"][1]);
    assert_eq!(ours["failed"], "core.conn.brokeOff");
    assert_eq!(ours["content"], "mine");
    assert_eq!(ours["to"], i32::MAX);
    assert_eq!(ours["files"][0]["got"], 1024);
    assert_eq!(theirs["id"], id(2));
    assert_eq!(theirs["files"][0]["why"], "core.conn.brokeOff");

    // Ours, put away, does not come back as if it had arrived.
    let (mut ws, me) = trap.accept(json!({})).await;
    assert_eq!(me, gus.id);
    gus.send(json!({ "area": "ephemeral", "t": "dismiss", "server": trap.url, "id": id(1) }));
    gus.send(json!({ "area": "ephemeral", "t": "dismiss", "server": trap.url, "id": id(2) }));
    gus.wait("empty list", |u| u["items"] == json!([])).await;
    let e = json!({ "id": id(1), "channel": "c0", "author": me, "ts": sent["ts"],
        "ttl": sent["ttl"], "content": sent["content"], "meta": sent["meta"],
        "sig": sent["sig"], "at": 0 });
    tell(&mut ws, json!({ "t": "eph", "e": e })).await;
    tell(&mut ws, trap.eph(&id(3), &trap.author, "c0", "last", &[])).await;
    assert_eq!(after(&mut gus, &id(3)).await.len(), 1);
}
