//! The engine against servers that lie, stall, flood and forge, in the way
//! of `core/tests/hostile.rs`. What such a server does ends its own
//! connection at worst: the others go on, what waits stays small, and
//! Kotlin is handed nothing it cannot read.

mod common;

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use common::{App, server};
use futures_util::{SinkExt, StreamExt};
use schatter_core::Identity;
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

type Ws = WebSocketStream<TcpStream>;

/// The longest update the engine may hand over (`bounds::MAX_UPDATE`).
const MOST: usize = 8 * 1024 * 1024;
const INT: u64 = i32::MAX as u64;

struct Trap {
    url: String,
    /// How often it was connected to.
    visits: Arc<AtomicUsize>,
}

impl Trap {
    fn visits(&self) -> usize {
        self.visits.load(Ordering::SeqCst)
    }
}

/// A server that does what `script` says with every connection.
async fn trap<F, Fut>(script: F) -> Trap
where
    F: Fn(Ws) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let visits = Arc::new(AtomicUsize::new(0));
    let count = visits.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            count.fetch_add(1, Ordering::SeqCst);
            if let Ok(ws) = tokio_tungstenite::accept_async(stream).await {
                tokio::spawn(script(ws));
            }
        }
    });
    Trap { url, visits }
}

/// An app that waits for no server longer than a moment.
fn hasty(name: &str) -> App {
    App::with(name, |config| {
        config.timeouts.connect = Duration::from_secs(2);
        config.timeouts.handshake = Duration::from_millis(500);
    })
}

fn add(app: &App, url: &str) {
    app.send(json!({ "area": "server", "t": "add", "address": url }));
}

async fn say(ws: &mut Ws, frame: Value) -> bool {
    ws.send(Message::Text(frame.to_string().into()))
        .await
        .is_ok()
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

async fn park(mut ws: Ws) {
    while let Some(Ok(_)) = ws.next().await {}
}

fn key() -> Identity {
    Identity::from_secret([7; 32], "Trap")
}

fn info(id: &str) -> Value {
    json!({"id": id, "name": "Trap", "open": true, "version": "0", "features": ["act"]})
}

fn ready(server: &str, user: &str) -> Value {
    json!({"t": "ready",
           "me": {"id": user, "name": "x", "role": "member", "online": true},
           "server": info(server), "members": [], "voice": [],
           "channels": [{"id": "c", "name": "general", "kind": "text"}]})
}

/// The handshake up to the login; the id of who logs in.
async fn challenge(ws: &mut Ws) -> String {
    let hello = hear(ws).await;
    let nonce = "ab".repeat(32);
    let given = hello["nonce"].as_str().unwrap_or("");
    let proof = schatter_proto::server_proof_payload(given, &nonce);
    let key = key();
    say(
        ws,
        json!({"t": "challenge", "v": 1, "server": info(key.id()), "nonce": nonce,
               "sig": key.sign(&proof)}),
    )
    .await;
    let auth = hear(ws).await;
    auth["user"].as_str().unwrap_or("").to_owned()
}

/// All of it, as an honest server does it.
async fn let_in(ws: &mut Ws) -> String {
    let user = challenge(ws).await;
    say(ws, ready(key().id(), &user)).await;
    user
}

fn message(author: &str, seq: i64, content: &str) -> Value {
    json!({"seq": seq, "id": format!("msg{seq:016}"), "channel": "c", "author": author,
           "content": content, "ts": 5, "at": 5, "sig": "0".repeat(128)})
}

fn is_status(u: &Value, url: &str, status: &str) -> bool {
    u["server"] == url && u["t"] == "status" && u["status"] == status
}

/// Says something on an honest server and waits until it is there; how
/// long that took.
async fn talks(app: &mut App, url: &str, channel: &str, text: &str) -> Duration {
    let begun = Instant::now();
    app.send(
        json!({ "area": "chat", "t": "say", "server": url, "channel": channel,
        "content": text }),
    );
    app.wait("own message", |u| {
        u["t"] == "came" && u["server"] == url && u["message"]["content"] == text
    })
    .await;
    begun.elapsed()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_cannot_prove_its_key_is_left_alone() {
    let trap = trap(|mut ws| async move {
        hear(&mut ws).await;
        let other = Identity::from_secret([8; 32], "");
        say(
            &mut ws,
            json!({"t": "challenge", "v": 1, "server": info(key().id()),
                   "nonce": "ab".repeat(32), "sig": other.sign("anything")}),
        )
        .await;
        // Nobody tells it who asked.
        assert_eq!(hear(&mut ws).await, Value::Null);
    })
    .await;
    let mut app = hasty("Olivia");
    add(&app, &trap.url);
    let end = app.wait("end", |u| is_status(u, &trap.url, "failed")).await;
    assert_eq!(end["why"], "core.conn.serverProof");
    assert_eq!(end["changed"], false);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(trap.visits(), 1, "not gone to again by itself");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_becomes_another_is_left_for_good() {
    let other = || Identity::from_secret([9; 32], "").id().to_owned();
    // At the login, and later: as another server, and as if somebody else
    // had logged in.
    for case in 0..4 {
        let trap = trap(move |mut ws| async move {
            let user = challenge(&mut ws).await;
            let (server, honest) = (other(), key().id().to_owned());
            match case {
                0 => say(&mut ws, ready(&server, &user)).await,
                1 => say(&mut ws, ready(&honest, &server)).await,
                2 => {
                    say(&mut ws, ready(&honest, &user)).await;
                    say(&mut ws, json!({"t": "server", "server": info(&server)})).await
                }
                _ => {
                    say(&mut ws, ready(&honest, &user)).await;
                    say(&mut ws, ready(&honest, &server)).await
                }
            };
            park(ws).await;
        })
        .await;
        let mut app = hasty("Olivia");
        add(&app, &trap.url);
        let end = app.wait("end", |u| is_status(u, &trap.url, "failed")).await;
        assert_eq!(end["why"], "core.conn.identityMismatch", "case {case}");
        tokio::time::sleep(Duration::from_millis(1300)).await;
        assert_eq!(trap.visits(), 1, "case {case}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn who_was_removed_does_not_come_back_by_itself() {
    let trap = trap(|mut ws| async move {
        let_in(&mut ws).await;
        say(
            &mut ws,
            json!({"t": "error", "code": "kicked", "message": "Enough. ".repeat(1000)}),
        )
        .await;
        let _ = ws.close(None).await;
    })
    .await;
    let mut app = hasty("Olivia");
    add(&app, &trap.url);
    let end = app.wait("end", |u| is_status(u, &trap.url, "failed")).await;
    let said = end["detail"].as_str().unwrap();
    assert!(said.starts_with("Enough.") && said.len() < 400, "{said}");
    tokio::time::sleep(Duration::from_millis(1300)).await;
    assert_eq!(trap.visits(), 1);
    // The person may ask, and is let in as before.
    app.send(json!({ "area": "server", "t": "retry", "server": trap.url }));
    app.wait("again", |u| is_status(u, &trap.url, "ready"))
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_drops_everyone_is_not_hammered() {
    let trap = trap(|mut ws| async move {
        let_in(&mut ws).await;
    })
    .await;
    let mut app = hasty("Olivia");
    add(&app, &trap.url);
    app.wait("loss", |u| is_status(u, &trap.url, "offline"))
        .await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    // After about one, two and four seconds: a login that does not hold
    // does not start the waits anew.
    let visits = trap.visits();
    assert!((2..=4).contains(&visits), "{visits} visits");
}

#[tokio::test(flavor = "multi_thread")]
async fn silence_and_nonsense_end_soon_and_hold_up_nobody() {
    let honest = server().await;
    let silent = trap(park).await;
    let nonsense = trap(|mut ws| async move {
        hear(&mut ws).await;
        let _ = ws
            .send(Message::Text(
                format!("{{\"t\":{}", "[".repeat(5000)).into(),
            ))
            .await;
        park(ws).await;
    })
    .await;
    let mut app = hasty("Olivia");
    add(&app, &silent.url);
    add(&app, &nonsense.url);
    let general = app.join(&honest, ("claim", &honest.claim)).await;
    let took = talks(&mut app, &honest.url, &general, "hello").await;
    assert!(took < Duration::from_secs(2), "{took:?}");
    for trap in [&silent, &nonsense] {
        app.wait("loss", |u| is_status(u, &trap.url, "offline"))
            .await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_reads_nothing_holds_up_nobody() {
    let honest = server().await;
    let deaf = trap(|mut ws| async move {
        let_in(&mut ws).await;
        // Never read from again, and not hung up on.
        tokio::time::sleep(Duration::from_secs(60)).await;
        drop(ws);
    })
    .await;
    let mut app = App::start("Olivia");
    let general = app.join(&honest, ("claim", &honest.claim)).await;
    add(&app, &deaf.url);
    app.wait("login", |u| is_status(u, &deaf.url, "ready"))
        .await;
    // More than the network and every queue on the way hold.
    let much = "x".repeat(60_000);
    for n in 0..600 {
        app.send(
            json!({ "area": "chat", "t": "say", "server": deaf.url, "channel": "c",
            "id": format!("{n:032x}"), "content": much }),
        );
    }
    let took = talks(&mut app, &honest.url, &general, "still here").await;
    assert!(took < Duration::from_secs(5), "{took:?}");
    // What could not be sent is said to be refused, under its own id.
    let refused = app.wait("refusal", |u| u["frame"]["code"] == "local").await;
    assert_eq!(refused["frame"]["ref"].as_str().unwrap().len(), 32);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_flood_leaves_the_others_their_turn() {
    let honest = server().await;
    let flood = trap(|mut ws| async move {
        let user = let_in(&mut ws).await;
        // Large messages into the open channel, each of which has the
        // whole log told again, and members without end.
        let text = "**a** `b` ||c|| ".repeat(2000);
        let mut seq = 0;
        loop {
            seq += 1;
            let sent = say(
                &mut ws,
                json!({"t": "message", "m": message(&user, seq, &text)}),
            )
            .await
                && say(
                    &mut ws,
                    json!({"t": "member", "member": {"id": format!("{seq:064x}"),
                           "name": "n".repeat(400), "role": "member"}}),
                )
                .await;
            if !sent {
                return;
            }
        }
    })
    .await;
    let mut app = App::start("Olivia");
    let general = app.join(&honest, ("claim", &honest.claim)).await;
    app.send(json!({ "area": "chat", "t": "open", "server": honest.url, "channel": general }));
    app.send(json!({ "area": "chat", "t": "open", "server": flood.url, "channel": "c" }));
    add(&app, &flood.url);
    app.wait("login", |u| is_status(u, &flood.url, "ready"))
        .await;
    app.send(json!({ "area": "chat", "t": "open", "server": flood.url, "channel": "c" }));
    tokio::time::sleep(Duration::from_secs(1)).await;
    for n in 0..3 {
        let took = talks(&mut app, &honest.url, &general, &format!("turn {n}")).await;
        assert!(took < Duration::from_secs(5), "{took:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_waits_for_a_slow_phone_has_an_end() {
    let sent = Arc::new(AtomicUsize::new(0));
    let count = sent.clone();
    let flood = trap(move |mut ws| {
        let count = count.clone();
        async move {
            let_in(&mut ws).await;
            // A megabyte each, passed on as it is.
            let entries: Vec<Value> = (0..4000)
                .map(|n| {
                    json!({"id": format!("{n:032x}"), "folder": "", "name": "n".repeat(120),
                           "hash": "", "size": 1, "mime": "", "uploader": "", "ts": 1, "msg": ""})
                })
                .collect();
            let frame = json!({"t": "files", "channel": "c", "entries": entries}).to_string();
            while ws.send(Message::Text(frame.clone().into())).await.is_ok() {
                count.fetch_add(frame.len(), Ordering::SeqCst);
            }
        }
    })
    .await;
    let mut app = App::start("Olivia");
    add(&app, &flood.url);
    app.wait("login", |u| is_status(u, &flood.url, "ready"))
        .await;
    // Nothing is taken meanwhile. What the server got rid of settles.
    let mut before = 0;
    let settled = loop {
        tokio::time::sleep(Duration::from_millis(1000)).await;
        let now = sent.load(Ordering::SeqCst);
        if now == before && now > 0 {
            break now;
        }
        before = now;
        assert!(now < 200_000_000, "{now} bytes and no end");
    };
    // 16 MB in the core, 16 MB here, and what the network holds.
    assert!(settled < 80_000_000, "{settled} bytes are waiting");
    // And it goes on once they are taken.
    app.wait("files", |u| u["frame"]["t"] == "files").await;
}

/// Every number and list as large as the core lets through, and each entry
/// twice.
#[tokio::test(flavor = "multi_thread")]
async fn kotlin_is_handed_nothing_it_cannot_read() {
    let trap = trap(|mut ws| async move {
        let user = challenge(&mut ws).await;
        let (int, long) = (u64::from(u32::MAX), u64::MAX);
        let mut limits = serde_json::Map::new();
        for name in [
            "content",
            "meta",
            "name",
            "channel_name",
            "server_name",
            "reason",
            "avatar",
            "upload",
            "upload_chunk",
            "files_per_msg",
            "eph_files",
            "eph_piece",
            "card",
            "items",
            "commands",
            "command",
            "case_craft",
        ] {
            limits.insert(name.into(), json!(long));
        }
        for name in [
            "avatar_side",
            "screen_mbit",
            "camera_kbit",
            "watched",
            "card_width",
            "card_height",
            "cases",
            "case_minutes",
            "cases_daily",
            "case_gift",
        ] {
            limits.insert(name.into(), json!(int));
        }
        let mut frame = ready(key().id(), &user);
        frame["server"]["limits"] = Value::Object(limits);
        frame["server"]["desktop"] = json!({"x": "y".repeat(1000)});
        frame["channels"][0]["mentions"] = json!(int);
        frame["channels"][0]["last_seq"] = json!(i64::MAX);
        frame["channels"][0]["position"] = json!(i64::MIN);
        frame["groups"] = json!([{"id": "g", "name": "one"}, {"id": "g", "name": "two"}]);
        let sound = json!({"id": "s", "name": "s", "role": "from the future", "file": "f"});
        frame["soundboard"] = json!({"slots": {"member": int, "mod": int, "admin": int},
                                     "sounds": [sound, sound]});
        frame["cases"] = json!({"n": int, "today": int, "ms": int, "items": [
            {"id": "i", "tier": 4, "seed": int, "heat": 1000}]});
        say(&mut ws, frame).await;
        let mut m = message(&user, i64::MAX, "nul \u{0} and \u{1f600}");
        m["reactions"] = json!([{"e": "a", "n": int}, {"e": "a", "n": 1}]);
        let file = json!({"id": "f", "h": "", "n": ""});
        m["files"] = json!([file, file]);
        say(&mut ws, json!({"t": "message", "m": m})).await;
        let mut again = message(&user, 1, "x");
        again["reactions"] = json!([{"e": "a", "n": int}]);
        say(
            &mut ws,
            json!({"t": "messages", "channel": "c", "messages": [again, again]}),
        )
        .await;
        let invite = json!({"code": "a", "created_by": "b", "created_at": i64::MAX,
                            "uses": int, "max_uses": int});
        say(
            &mut ws,
            json!({"t": "invites", "invites": [invite, invite]}),
        )
        .await;
        say(
            &mut ws,
            json!({"t": "presence", "presence": {"user": "u", "joined_at": 0, "devices": long,
                   "voice": {"rtt": 1e300, "bytes_up": long}}}),
        )
        .await;
        park(ws).await;
    })
    .await;
    let mut app = hasty("Olivia");
    add(&app, &trap.url);

    let online = app.wait("login", |u| u["t"] == "online").await;
    assert_eq!(online["soundboard"]["sounds"].as_array().unwrap().len(), 1);
    assert_eq!(online["soundboard"]["sounds"][0]["role"], "unknown");
    assert_eq!(online["soundboard"]["slots"]["mod"], INT);
    assert_eq!(online["cases"]["n"], INT);
    // A seed is any of 32 bits, and Kotlin has room for it.
    assert_eq!(online["cases"]["items"][0]["seed"], u64::from(u32::MAX));

    let state = app.wait("state", |u| u["t"] == "state").await;
    for (name, value) in state["info"]["limits"].as_object().unwrap() {
        let most = if matches!(name.as_str(), "upload" | "eph_files") {
            i64::MAX as u64
        } else {
            INT
        };
        assert_eq!(value.as_u64(), Some(most), "{name}");
    }
    assert!(state["info"]["desktop"].is_null());
    assert_eq!(state["channels"][0]["mentions"], INT);
    assert_eq!(state["channels"][0]["last_seq"], i64::MAX);
    assert_eq!(state["groups"].as_array().unwrap().len(), 1);

    let came = app.wait("message", |u| u["t"] == "came").await;
    assert_eq!(
        came["message"]["reactions"],
        json!([{"e": "a", "n": INT, "me": false}])
    );
    assert_eq!(came["message"]["files"].as_array().unwrap().len(), 1);
    assert_eq!(came["message"]["verified"], false);

    let looked_up = app
        .wait("messages", |u| u["frame"]["t"] == "messages")
        .await;
    let messages = looked_up["frame"]["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["reactions"][0]["n"], INT);

    let invites = app.wait("invites", |u| u["frame"]["t"] == "invites").await;
    assert_eq!(invites["frame"]["invites"].as_array().unwrap().len(), 1);
    assert_eq!(invites["frame"]["invites"][0]["uses"], INT);
    let presence = app
        .wait("presence", |u| u["frame"]["t"] == "presence")
        .await;
    assert_eq!(presence["frame"]["presence"]["devices"], i64::MAX);
    assert_eq!(presence["frame"]["presence"]["voice"]["bytes_up"], i64::MAX);
    assert!(presence["frame"]["presence"]["voice"]["rtt"].is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_of_any_size_fits_into_an_update() {
    let trap = trap(|mut ws| async move {
        let user = challenge(&mut ws).await;
        let mut frame = ready(key().id(), &user);
        // Close to the 16 MB a frame may have; those there now come last.
        let members: Vec<Value> = (0..24_000)
            .map(|n| {
                json!({"id": format!("{n:064x}"), "name": "n".repeat(500), "role": "member",
                       "online": n >= 23_990})
            })
            .collect();
        frame["members"] = Value::Array(members);
        say(&mut ws, frame).await;
        // A page of the log, 12 MB of it.
        hear(&mut ws).await;
        let messages: Vec<Value> = (1..=1200)
            .map(|seq| message(&user, seq, &"long ".repeat(2000)))
            .collect();
        say(
            &mut ws,
            json!({"t": "history", "channel": "c", "messages": messages, "more": false}),
        )
        .await;
        park(ws).await;
    })
    .await;
    let mut app = App::start("Olivia");
    add(&app, &trap.url);
    let state = app.wait("state", |u| u["t"] == "state").await;
    assert!(state.to_string().len() < MOST);
    let members = state["members"].as_array().unwrap();
    assert!(members.len() > 1000);
    let online = members.iter().filter(|m| m["online"] == true).count();
    assert_eq!(online, 10, "those who are there are told first");

    app.wait("ready", |u| is_status(u, &trap.url, "ready"))
        .await;
    app.send(json!({ "area": "chat", "t": "open", "server": trap.url, "channel": "c" }));
    let log = app
        .wait("log", |u| u["t"] == "log" && u["loaded"] == true)
        .await;
    assert!(log.to_string().len() < MOST);
    let messages = log["messages"].as_array().unwrap();
    assert!(messages.len() > 100 && messages.len() < 1200);
    assert_eq!(messages.last().unwrap()["seq"], 1200, "the newest stay");
    assert_eq!(log["more_before"], true, "and that there are older is said");
}

/// What comes one by one ends where a page does, and is told as what changed:
/// `App` holds what Kotlin would, and panics where the two sides differ.
#[tokio::test(flavor = "multi_thread")]
async fn a_log_that_grows_message_by_message_has_an_end() {
    let trap = trap(|mut ws| async move {
        let user = let_in(&mut ws).await;
        while hear(&mut ws).await["t"] != "history" {}
        say(
            &mut ws,
            json!({"t": "history", "channel": "c", "messages": [], "more": false}),
        )
        .await;
        for seq in 1..=700 {
            let m = message(&user, seq, &"long ".repeat(2000));
            say(&mut ws, json!({"t": "message", "m": m})).await;
        }
        park(ws).await;
    })
    .await;
    let mut app = App::start("Olivia");
    add(&app, &trap.url);
    app.wait("login", |u| is_status(u, &trap.url, "ready"))
        .await;
    app.send(json!({ "area": "chat", "t": "open", "server": trap.url, "channel": "c" }));
    let log = app
        // 700 long messages, each read, checked and marked up.
        .wait_within(Duration::from_secs(60), "newest", |u| {
            let last = u["messages"].as_array().and_then(|m| m.last());
            u["t"] == "log" && last.is_some_and(|m| m["seq"] == 700)
        })
        .await;
    assert!(log["changes"].is_object(), "not told whole each time");
    let held = log["messages"].as_array().unwrap();
    let bytes: usize = held.iter().map(|m| m.to_string().len()).sum();
    assert!(held.len() > 100 && bytes < MOST / 2 + 100_000, "{bytes}");
    let seqs: Vec<i64> = held.iter().map(|m| m["seq"].as_i64().unwrap()).collect();
    assert!(seqs.windows(2).all(|w| w[1] == w[0] + 1), "none is missing");
    assert_eq!(log["more_before"], true);
}

/// Everyone may sign: a server can have as many authors as it likes.
#[tokio::test(flavor = "multi_thread")]
async fn ephemeral_messages_fit_into_an_update() {
    let trap = trap(|mut ws| async move {
        let_in(&mut ws).await;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap();
        let ts = i64::try_from(now.as_millis()).unwrap();
        let mut n = 0u32;
        let mut eph = |author: u8, content: &str| {
            n += 1;
            let author = Identity::from_secret([author; 32], "");
            let id = format!("{n:032x}");
            let sig = author.sign(&schatter_proto::ephemeral_payload(
                key().id(),
                "c",
                &id,
                ts,
                600,
                "",
                content,
            ));
            json!({"t": "eph", "e": {"id": id, "channel": "c", "author": author.id(), "ts": ts,
                   "ttl": 600, "content": content, "sig": sig, "at": ts}})
        };
        say(&mut ws, eph(100, &"far too long ".repeat(20_000))).await;
        let text = "*a* `b` ".repeat(7_000);
        for author in 101..=109 {
            for _ in 0..20 {
                say(&mut ws, eph(author, &text)).await;
            }
        }
        say(&mut ws, eph(110, "the last")).await;
        park(ws).await;
    })
    .await;
    let mut app = App::start("Olivia");
    add(&app, &trap.url);
    let list = app
        .wait("list", |u| {
            let last = u["items"].as_array().and_then(|i| i.last());
            u["area"] == "ephemeral" && last.is_some_and(|i| i["content"] == "the last")
        })
        .await;
    let items = list["items"].as_array().unwrap();
    assert!(items.len() > 1 && list.to_string().len() < MOST);
    let long = |u: &Value| {
        let content = |i: &Value| i["content"].as_str().unwrap_or("").len() > 65_536;
        u["items"].as_array().is_some_and(|i| i.iter().any(content))
    };
    assert!(!app.seen().iter().any(long));
}

/// A new channel is answered with how far it is read: to a server that makes
/// them without end and reads nothing, only so often.
#[tokio::test(flavor = "multi_thread")]
async fn channels_without_end_hold_up_nobody() {
    let honest = server().await;
    let deaf = trap(|mut ws| async move {
        let user = challenge(&mut ws).await;
        let mut frame = ready(key().id(), &user);
        frame["server"]["features"] = json!(["act", "read"]);
        say(&mut ws, frame).await;
        for n in 0u64.. {
            let channel = json!({"id": format!("{:032x}", n % 3000), "name": "n",
                                 "kind": "text", "last_seq": n});
            if !say(&mut ws, json!({"t": "channel", "channel": channel})).await {
                return;
            }
        }
    })
    .await;
    let mut app = App::start("Olivia");
    let general = app.join(&honest, ("claim", &honest.claim)).await;
    add(&app, &deaf.url);
    app.wait("login", |u| is_status(u, &deaf.url, "ready"))
        .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let took = talks(&mut app, &honest.url, &general, "still here").await;
    assert!(took < Duration::from_secs(5), "{took:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_has_words_put_in_their_mouth() {
    let victim = Identity::from_secret([3; 32], "Mei");
    let mei = victim.id().to_owned();
    let trap = trap(move |mut ws| {
        let mei = mei.clone();
        async move {
            let_in(&mut ws).await;
            hear(&mut ws).await;
            say(
                &mut ws,
                json!({"t": "history", "channel": "c",
                       "messages": [message(&mei, 1, "I never said this")]}),
            )
            .await;
            let id = "msg0000000000000001";
            let sig = "0".repeat(128);
            say(
                &mut ws,
                json!({"t": "reaction", "channel": "c", "id": id, "user": mei, "emoji": "👍",
                       "on": true, "ts": 5, "sig": sig}),
            )
            .await;
            say(
                &mut ws,
                json!({"t": "poke", "from": mei, "id": id, "ts": 5, "text": "hi", "sig": sig}),
            )
            .await;
            say(
                &mut ws,
                json!({"t": "deleted", "channel": "c", "id": id, "by": mei, "ts": 5, "sig": sig}),
            )
            .await;
            park(ws).await;
        }
    })
    .await;
    let mut app = hasty("Olivia");
    add(&app, &trap.url);
    app.wait("login", |u| is_status(u, &trap.url, "ready"))
        .await;
    app.send(json!({ "area": "chat", "t": "open", "server": trap.url, "channel": "c" }));
    for what in ["reaction", "poke"] {
        let told = app
            .wait(what, |u| u["t"] == "forged" && u["what"] == what)
            .await;
        assert_eq!(told["user"], victim.id());
    }
    let gone = app.wait("deletion", |u| u["frame"]["t"] == "deleted").await;
    assert_eq!(gone["frame"]["verified"], false);
    for log in app.seen().iter().filter(|u| u["t"] == "log") {
        for m in log["messages"].as_array().unwrap() {
            assert_eq!(m["verified"], false);
            assert_eq!(m["reactions"], json!([]));
        }
    }
    assert!(app.seen().iter().all(|u| u["frame"]["t"] != "poke"));
}

/// Damaged frames, from a fixed seed: the engine outlives them, and another
/// server on it does not notice.
#[tokio::test(flavor = "multi_thread")]
async fn damaged_frames_end_a_connection_at_worst() {
    let honest = server().await;
    let trap = trap(|mut ws| async move {
        let user = let_in(&mut ws).await;
        let whole = [
            ready(key().id(), &user).to_string(),
            json!({"t": "message", "m": message(&user, 3, "**x** ```y``` <@z>")}).to_string(),
            json!({"t": "history", "channel": "c", "messages": [message(&user, 1, "a")]})
                .to_string(),
            json!({"t": "error", "code": "x", "message": "y", "ref": "z"}).to_string(),
            json!({"t": "voice_state", "state": {"user": user, "channel": "c"}}).to_string(),
            json!({"t": "acl", "channel": "c", "lists": {"view": ["a"]}}).to_string(),
        ];
        let mut random = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move |below: usize| {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            usize::try_from(random % below as u64).unwrap()
        };
        for n in 0..5000 {
            let mut bytes = whole[next(whole.len())].clone().into_bytes();
            for _ in 0..=next(3) {
                let at = next(bytes.len());
                match next(3) {
                    0 => bytes[at] = b" \"{}[]0:,-e9x"[next(13)],
                    1 => drop(bytes.remove(at)),
                    _ => bytes.insert(at, b"9\"{[,"[next(5)]),
                }
            }
            let text = String::from_utf8_lossy(&bytes).into_owned();
            if ws.send(Message::Text(text.into())).await.is_err() {
                return;
            }
            // A sound one now and then, or it is left after 64 in a row.
            if n % 20 == 0 && !say(&mut ws, json!({"t": "acted", "id": "x"})).await {
                return;
            }
        }
        park(ws).await;
    })
    .await;
    let mut app = App::start("Olivia");
    let general = app.join(&honest, ("claim", &honest.claim)).await;
    add(&app, &trap.url);
    app.wait("login", |u| is_status(u, &trap.url, "ready"))
        .await;
    app.send(json!({ "area": "chat", "t": "open", "server": trap.url, "channel": "c" }));
    let took = talks(&mut app, &honest.url, &general, "still here").await;
    assert!(took < Duration::from_secs(5), "{took:?}");
    tokio::time::sleep(Duration::from_secs(1)).await;
    talks(&mut app, &honest.url, &general, "and here").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_address_that_is_none_is_said_and_can_be_removed() {
    let mut app = App::with("Olivia", |config| {
        // As an app from before kept them: this one takes neither.
        config.servers = serde_json::from_value(json!([
            {"address": "http://chat.example"}, {"address": "nonsense://x"}]))
        .unwrap();
    });
    for (address, why) in [
        ("http://chat.example", "core.conn.httpsOnlyApp"),
        ("nonsense://x", "core.conn.badAddress"),
    ] {
        let end = app.wait("end", |u| is_status(u, address, "failed")).await;
        assert_eq!(end["why"], why);
        app.send(json!({ "area": "server", "t": "remove", "server": address }));
        app.wait("removal", |u| u["t"] == "removed" && u["server"] == address)
            .await;
    }
}

/// As many conversations as can be known: a press on "Message" for another
/// asks for nothing, and says so.
#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_too_many_is_said() {
    let id = |n: usize| format!("{n:064x}");
    let asked = Arc::new(AtomicUsize::new(0));
    let heard = asked.clone();
    let trap = trap(move |mut ws| {
        let heard = heard.clone();
        async move {
            let user = challenge(&mut ws).await;
            let mut first = ready(key().id(), &user);
            let dms = (0..10_000).map(|n| {
                let channel = schatter_proto::dm_channel_id(key().id(), &user, &id(n));
                json!({"channel": channel, "peer": id(n), "last_seq": 1})
            });
            first["dms"] = dms.collect();
            say(&mut ws, first).await;
            loop {
                let f = hear(&mut ws).await;
                if f.is_null() {
                    return;
                }
                if f["t"] == "dm_open" {
                    heard.fetch_add(1, Ordering::SeqCst);
                }
            }
        }
    })
    .await;
    // (Not hasty: ten thousand ids are worked out on both sides of the login,
    // which takes a machine with other work longer than half a second.)
    let mut app = App::start("Olivia");
    add(&app, &trap.url);
    app.wait("the login", |u| is_status(u, &trap.url, "ready"))
        .await;
    for n in [10_000, 5] {
        app.send(json!({ "area": "server", "t": "ask", "server": trap.url,
            "request": { "t": "dm_open", "user": id(n) } }));
    }
    let said = app.wait("why", |u| u["frame"]["t"] == "error").await;
    assert_eq!(said["frame"]["message"], "sidebar.dm.full");
    // About nothing with an id, or the app would not take it for its answer.
    assert!(said["frame"]["ref"].is_null());
    let until = Instant::now() + Duration::from_secs(5);
    while asked.load(Ordering::SeqCst) == 0 && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(asked.load(Ordering::SeqCst), 1, "the one there is, alone");
}

/// A server with encrypted channels that takes what is made there, and then
/// shows a channel of the same name that is none, calls the real one
/// deleted without anybody's word, passes on what is in the clear, says
/// that this phone is no device, and lists devices without end. What is
/// written into the channel goes nowhere, nothing takes its place, and the
/// app is told all of it in something it can read.
#[tokio::test(flavor = "multi_thread")]
async fn an_encrypted_channel_is_not_talked_out_of_it() {
    let heard = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let (note, turns) = (heard.clone(), Arc::new(AtomicUsize::new(0)));
    let turn = turns.clone();
    let server = trap(move |mut ws| {
        let (note, turn) = (note.clone(), turn.clone());
        async move {
            let user = challenge(&mut ws).await;
            let mut first = ready(key().id(), &user);
            first["server"]["features"] = json!(["act", "mls", "read", "eph"]);
            say(&mut ws, first).await;
            let mut made = String::new();
            loop {
                let next = tokio::time::timeout(Duration::from_millis(50), hear(&mut ws)).await;
                if let Ok(f) = next {
                    if f.is_null() {
                        return;
                    }
                    note.lock().unwrap().push(f.to_string());
                    match f["t"].as_str().unwrap_or("") {
                        "mls_hello" => {
                            let devices: Vec<Value> = (0..3000)
                                .map(|n| {
                                    json!({"user": user, "key": format!("{n:064x}"), "kind": "web",
                                           "ts": n, "sig": "", "package": "", "seen": u64::MAX})
                                })
                                .collect();
                            say(&mut ws, json!({"t": "mls_ready", "devices": devices, "channels": []})).await;
                            say(&mut ws, json!({"t": "mls_ready", "devices": [], "channels": []})).await;
                        }
                        "send" => {
                            say(&mut ws, json!({"t": "error", "code": "enc_late", "message": "x", "ref": f["id"]})).await;
                        }
                        "act" if made.is_empty() => {
                            let act: Value = serde_json::from_str(f["act"].as_str().unwrap()).unwrap();
                            made = act["id"].as_str().unwrap().to_owned();
                            let row = json!({"id": made, "name": "harbour", "kind": "text",
                                             "can": ["view", "send"], "last_seq": 0, "read_seq": 0});
                            say(&mut ws, json!({"t": "channel", "channel": row})).await;
                            // The group as an honest server names it, or the app would take
                            // it for another one.
                            let place = schatter_mls::Place::new(&key().id(), &made, 1).unwrap();
                            let state = serde_json::from_value(f["state"].clone()).unwrap();
                            let crypto = schatter_mls::RustCrypto::default();
                            let mark = schatter_mls::Outside::new(&crypto, place, &state).unwrap().mark().unwrap();
                            say(&mut ws, json!({"t": "mls_state", "channel": made, "generation": 1, "epoch": 0, "mark": mark})).await;
                            say(&mut ws, json!({"t": "acted", "id": f["id"]})).await;
                        }
                        _ => {}
                    }
                }
                if turn.compare_exchange(1, 2, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                    let mut clear = message(&user, 1, "in the clear");
                    clear["channel"] = json!(made);
                    say(&mut ws, json!({"t": "message", "m": clear})).await;
                    say(&mut ws, json!({"t": "error", "code": "enc_closed", "message": "x".repeat(4000), "ref": "no"})).await;
                    for _ in 0..50 {
                        for code in ["full", "no_device"] {
                            say(&mut ws, json!({"t": "error", "code": code, "message": "", "ref": "mls_device"})).await;
                        }
                    }
                    // Nobody signed that.
                    say(&mut ws, json!({"t": "mls_gone", "channel": made})).await;
                    say(&mut ws, json!({"t": "channel_deleted", "id": made})).await;
                    let same = json!({"id": "c2", "name": "harbour", "kind": "text", "last_seq": 0, "read_seq": 0});
                    say(&mut ws, json!({"t": "channel", "channel": same})).await;
                }
            }
        }
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::with("x", |c| {
        c.devices = Some(schatter_android::encrypted::Kept::new(dir.path(), [7; 32]));
    });
    add(&app, &server.url);
    // Devices nobody vouched for are none.
    let told = app
        .wait("this phone", |u| {
            u["encrypted"]["devices"][0]["here"] == true
        })
        .await;
    assert_eq!(told["encrypted"]["devices"].as_array().unwrap().len(), 1);
    app.send(
        json!({"area": "encrypted", "t": "create", "server": server.url,
                    "id": "m".repeat(20), "name": "harbour"}),
    );
    let made = app.wait("which", |u| u["t"] == "made").await;
    let c = made["channel"].as_str().unwrap().to_owned();
    let is = |u: &Value, pick: &dyn Fn(&Value) -> bool| {
        let all = u["encrypted"]["channels"].as_array();
        all.is_some_and(|all| all.iter().any(|x| x["channel"] == c.as_str() && pick(x)))
    };
    app.wait("it open", |u| is(u, &|x| x["access"]["is"] == "open"))
        .await;
    app.send(json!({"area": "chat", "t": "open", "server": server.url, "channel": c}));
    // One that is given up says why, and its text stays with the person.
    app.send(
        json!({"area": "chat", "t": "say", "server": server.url, "channel": c,
                    "id": "k".repeat(20), "content": "kept, a secret"}),
    );
    let kept = app
        .wait("that it was given up", |u| {
            u["t"] == "unsent" && u["messages"][0]["failed"].is_string()
        })
        .await;
    assert_eq!(kept["messages"][0]["failed"], "encrypted.noKeyCame");
    assert_eq!(kept["messages"][0]["content"], "kept, a secret");
    turns.store(1, Ordering::SeqCst);
    let came = app.wait("the message", |u| u["t"] == "came").await;
    assert_eq!(
        (&came["message"]["content"], &came["message"]["shut"]),
        (&json!(""), &json!("form"))
    );
    app.wait("that it is missing", |u| is(u, &|x| x["missing"] == true))
        .await;
    // Whoever was writing goes on, to the same channel as before.
    for (id, t, area) in [("said", "say", "chat"), ("eph", "say", "ephemeral")] {
        app.send(
            json!({"area": area, "t": t, "server": server.url, "channel": c,
                        "id": format!("{id:x<20}"), "content": "a secret", "ttl": 60}),
        );
        app.wait("that it did not go", |u| {
            u["frame"]["message"] == "encrypted.notNow" || u["items"][0]["failed"].is_string()
        })
        .await;
    }
    // It goes on with the others, and came back to nobody by itself.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(server.visits(), 1);
    let heard = heard.lock().unwrap().join("\n");
    assert!(!heard.contains("secret"), "{heard}");
    assert!(heard.contains("mls_hello"));
}
