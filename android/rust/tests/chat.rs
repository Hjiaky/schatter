//! Open logs against a real server: pages both ways, jumps, what a lost
//! connection leaves, messages that are not confirmed, and how much is told.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use common::{App, TestServer, server};
use schatter_core::Identity;
use schatter_server::db::{InsertMessage, NewMessage};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};

/// The id of message number `n`.
fn id(n: usize) -> String {
    format!("{n:032x}")
}

/// Puts messages numbered `which` into a channel, signed by `author`, and
/// gives their places.
fn seed(
    server: &TestServer,
    channel: &str,
    author: &Identity,
    which: std::ops::Range<usize>,
) -> Vec<i64> {
    let db = &server.app.db;
    which
        .map(|n| {
            let (id, content) = (id(n), format!("message {n}"));
            let payload = schatter_proto::message_payload(
                server.app.key.id(),
                channel,
                &id,
                n as i64,
                &content,
            );
            let sig = author.sign(&payload);
            let put = db.insert_message(&NewMessage {
                id: &id,
                channel,
                author: author.id(),
                content: &content,
                meta: None,
                reply_to: None,
                mentions: &[],
                mention_all: false,
                ts: n as i64,
                sig: &sig,
                files: &[],
            });
            match put.unwrap() {
                InsertMessage::Inserted(m) => m.seq,
                _ => panic!("message {n} was not taken"),
            }
        })
        .collect()
}

fn texts(log: &Value) -> Vec<&str> {
    let messages = log["messages"].as_array().unwrap();
    messages
        .iter()
        .filter_map(|m| m["content"].as_str())
        .collect()
}

/// Whether a log holds exactly the messages numbered `which`, in order.
fn holds(log: &Value, which: std::ops::Range<usize>) -> bool {
    let wanted: Vec<String> = which.map(|n| format!("message {n}")).collect();
    log["t"] == "log" && log["messages"].is_array() && texts(log) == wanted
}

fn cmd(url: &str, channel: &str, t: &str, more: Value) -> Value {
    let mut cmd = json!({ "area": "chat", "t": t, "server": url, "channel": channel });
    for (k, v) in more.as_object().into_iter().flatten() {
        cmd[k] = v.clone();
    }
    cmd
}

fn unsent(u: &Value, n: usize) -> bool {
    u["t"] == "unsent" && u["messages"].as_array().unwrap().len() == n
}

async fn olivia(server: &TestServer) -> (App, Identity, String) {
    let mut app = App::start("Olivia");
    let general = app.join(server, ("claim", &server.claim)).await;
    let me = Identity::from_secret_hex(&app.secret, "Olivia").unwrap();
    (app, me, general)
}

#[tokio::test(flavor = "multi_thread")]
async fn pages_come_both_ways_and_around_a_message() {
    let server = server().await;
    let url = server.url.clone();
    let (mut app, me, general) = olivia(&server).await;
    seed(&server, &general, &me, 0..230);

    app.send(cmd(&url, &general, "open", json!({})));
    let log = app.wait("newest", |u| holds(u, 180..230)).await;
    assert_eq!(log["more_before"], true);
    assert_eq!(log["more_after"], false);
    assert_eq!(log["messages"][0]["verified"], true);
    // Asked for twice in a row is asked for once: the next page is the next one.
    app.send(cmd(&url, &general, "more", json!({})));
    app.send(cmd(&url, &general, "more", json!({})));
    let log = app.wait("older", |u| holds(u, 130..230)).await;
    assert_eq!(log["changes"]["messages"].as_array().unwrap().len(), 50);

    // One further back than what is held takes its place at once: there is
    // no empty log in between.
    app.forget();
    app.send(cmd(&url, &general, "around", json!({ "id": id(60) })));
    let next = app.wait("any log", |u| u["t"] == "log").await;
    assert!(holds(&next, 35..86), "{:?}", texts(&next));
    assert_eq!(next["more_before"], true);
    assert_eq!(next["more_after"], true);
    // One that is held is not asked for: what comes next is the next page.
    app.send(cmd(&url, &general, "around", json!({ "id": id(40) })));
    app.send(cmd(&url, &general, "more", json!({ "newer": true })));
    app.wait("newer", |u| holds(u, 35..136)).await;
    app.send(cmd(&url, &general, "more", json!({})));
    let log = app.wait("the beginning", |u| holds(u, 0..136)).await;
    assert_eq!(log["more_before"], false);

    // Said from an older place: one is back at the newest, with it there.
    app.send(cmd(&url, &general, "say", json!({ "content": "here" })));
    let log = app
        .wait("back", |u| {
            u["t"] == "log" && texts(u).last() == Some(&"here")
        })
        .await;
    assert_eq!(log["more_after"], false);
    app.wait("confirmed", |u| unsent(u, 0)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_jump_before_the_channel_is_open_and_one_to_nothing() {
    let server = server().await;
    let url = server.url.clone();
    let (mut app, me, general) = olivia(&server).await;
    seed(&server, &general, &me, 0..200);

    // As a notification does it.
    app.send(cmd(&url, &general, "around", json!({ "id": id(20) })));
    app.send(cmd(&url, &general, "open", json!({})));
    app.wait("around", |u| holds(u, 0..46)).await;
    // The message is gone: said so, and what is newest shown.
    app.send(cmd(&url, &general, "around", json!({ "id": id(999) })));
    app.wait("refusal", |u| u["frame"]["ref"] == id(999)).await;
    app.wait("newest", |u| holds(u, 150..200)).await;
    app.send(cmd(&url, &general, "around", json!({ "id": id(20) })));
    app.send(cmd(&url, &general, "newest", json!({})));
    // There and back at once: the last word holds.
    tokio::time::sleep(Duration::from_millis(500)).await;
    app.forget();
    app.send(cmd(&url, &general, "open", json!({})));
    let log = app.wait("whole", |u| u["changes"].is_null() && u["t"] == "log");
    assert!(holds(&log.await, 150..200));
}

#[tokio::test(flavor = "multi_thread")]
async fn only_what_changed_is_told() {
    let server = server().await;
    let url = server.url.clone();
    let (mut app, me, general) = olivia(&server).await;
    seed(&server, &general, &me, 0..1500);
    app.send(cmd(&url, &general, "open", json!({})));
    // More pages at once than the server has time for: none is lost.
    for n in 1..30 {
        app.wait("page", |u| holds(u, 1500 - n * 50..1500)).await;
        app.send(cmd(&url, &general, "more", json!({})));
    }
    app.wait("all", |u| holds(u, 0..1500)).await;

    let since = Instant::now();
    app.send(cmd(
        &url,
        &general,
        "react",
        json!({ "id": id(700), "emoji": "👍", "on": true }),
    ));
    let log = app
        .wait("reaction", |u| {
            u["t"] == "log" && u["messages"][700]["reactions"][0]["n"] == 1
        })
        .await;
    println!("a reaction among 1500 took {:?}", since.elapsed());
    let told = &log["changes"];
    assert_eq!(told["at"], json!([700]));
    assert_eq!(told["messages"].as_array().unwrap().len(), 1);
    assert_eq!(told["gone"], json!([]));
    assert!(told.to_string().len() < 2000);

    app.send(cmd(&url, &general, "delete", json!({ "id": id(700) })));
    let log = app
        .wait("deletion", |u| u["changes"]["gone"] == json!([id(700)]))
        .await;
    assert_eq!(log["messages"].as_array().unwrap().len(), 1499);
    // Opened again it is told whole.
    app.send(cmd(&url, &general, "open", json!({})));
    let log = app.wait("whole", |u| u["t"] == "log").await;
    assert!(log["changes"].is_null());
    assert_eq!(log["messages"].as_array().unwrap().len(), 1499);
}

/// A way to the server that can be cut.
struct Wire {
    url: String,
    whole: Arc<AtomicBool>,
}

impl Wire {
    async fn to(server: &TestServer) -> Wire {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let whole = Arc::new(AtomicBool::new(true));
        let (on, to) = (whole.clone(), server.app.clone());
        let addr = server.url.trim_start_matches("http://").to_owned();
        tokio::spawn(async move {
            let _server = to;
            while let Ok((mut near, _)) = listener.accept().await {
                let (on, addr) = (on.clone(), addr.clone());
                tokio::spawn(async move {
                    if !on.load(Ordering::SeqCst) {
                        return;
                    }
                    let mut far = TcpStream::connect(addr).await.unwrap();
                    let cut = async {
                        while on.load(Ordering::SeqCst) {
                            tokio::time::sleep(Duration::from_millis(5)).await;
                        }
                    };
                    tokio::select! {
                        _ = tokio::io::copy_bidirectional(&mut near, &mut far) => {}
                        () = cut => {}
                    }
                });
            }
        });
        Wire { url, whole }
    }

    async fn cut(&self, app: &mut App) {
        self.whole.store(false, Ordering::SeqCst);
        app.wait("loss", |u| u["status"] == "offline").await;
    }

    async fn mend(&self, app: &mut App) {
        self.whole.store(true, Ordering::SeqCst);
        app.send(json!({ "area": "server", "t": "wake" }));
        app.wait("return", |u| u["status"] == "ready").await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_loss_what_was_missed_is_there_and_the_place_is_kept() {
    let mut server = server().await;
    let direct = server.url.clone();
    let wire = Wire::to(&server).await;
    server.url = wire.url.clone();
    let url = server.url.clone();
    let (mut app, me, general) = olivia(&server).await;
    server.url = direct;
    let seqs = seed(&server, &general, &me, 0..300);
    app.send(cmd(&url, &general, "open", json!({})));
    app.wait("newest", |u| holds(u, 250..300)).await;

    // At the newest: what came meanwhile is there, and nothing was empty
    // on the way.
    wire.cut(&mut app).await;
    seed(&server, &general, &me, 300..310);
    server
        .app
        .db
        .delete_message(&id(299), me.id(), 1, "")
        .unwrap();
    app.forget();
    wire.mend(&mut app).await;
    let log = app.wait("any log", |u| u["t"] == "log").await;
    let held = texts(&log);
    assert_eq!(held.len(), 50);
    assert_eq!(held.last(), Some(&"message 309"));
    assert!(!held.contains(&"message 299"));

    // Further up: read again from the place on, even if the message that
    // was there is gone.
    app.send(cmd(&url, &general, "around", json!({ "id": id(100) })));
    app.wait("around", |u| holds(u, 75..126)).await;
    app.send(cmd(&url, &general, "place", json!({ "seq": seqs[90] })));
    app.send(cmd(&url, &general, "more", json!({})));
    app.wait("older", |u| holds(u, 25..126)).await;
    wire.cut(&mut app).await;
    server
        .app
        .db
        .delete_message(&id(90), me.id(), 1, "")
        .unwrap();
    wire.mend(&mut app).await;
    let log = app.wait("the place", |u| holds(u, 91..141)).await;
    assert_eq!(log["more_before"], true);
    assert_eq!(log["more_after"], true);

    // Nothing is left from there on: what is newest.
    app.send(cmd(&url, &general, "place", json!({ "seq": i64::MAX })));
    wire.cut(&mut app).await;
    wire.mend(&mut app).await;
    app.wait("newest", |u| {
        u["t"] == "log" && texts(u).last() == Some(&"message 309")
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_does_not_get_through_waits() {
    let mut server = server().await;
    let direct = server.url.clone();
    let wire = Wire::to(&server).await;
    server.url = wire.url.clone();
    let url = server.url.clone();
    let (mut app, me, general) = olivia(&server).await;
    server.url = direct;
    app.send(cmd(&url, &general, "open", json!({})));
    app.wait("empty log", |u| u["t"] == "log" && u["loaded"] == true)
        .await;

    // Shown at once; refused, it says why and can be let go of.
    let long = "x".repeat(5000);
    app.send(cmd(
        &url,
        &general,
        "say",
        json!({ "content": long, "id": id(1) }),
    ));
    let refused = |u: &Value| u["t"] == "unsent" && u["messages"][0]["failed"].is_string();
    let failed = app.wait("refused", refused).await;
    assert_eq!(failed["messages"][0]["id"], id(1));
    assert_eq!(failed["messages"][0]["channel"], general.as_str());
    assert_eq!(failed["messages"][0]["failed"], "Message is too long.");
    app.send(json!({ "area": "chat", "t": "discard", "server": url, "id": id(1) }));
    app.wait("discarded", |u| unsent(u, 0)).await;

    // Without a connection it waits, over the return of the connection,
    // until it is sent again, and is there once then.
    wire.cut(&mut app).await;
    app.send(cmd(
        &url,
        &general,
        "say",
        json!({ "content": "later", "id": id(2) }),
    ));
    let failed = app.wait("failed", refused).await;
    assert_eq!(failed["messages"][0]["failed"], "core.conn.notConnected");
    wire.mend(&mut app).await;
    app.send(json!({ "area": "chat", "t": "again", "server": url, "id": id(2) }));
    let log = app
        .wait("said", |u| u["t"] == "log" && texts(u) == ["later"])
        .await;
    assert_ne!(log["messages"][0]["id"], id(2));
    app.wait("confirmed", |u| unsent(u, 0)).await;

    // One that got through though its answer did not is not offered again.
    wire.cut(&mut app).await;
    app.send(cmd(
        &url,
        &general,
        "say",
        json!({ "content": "message 3", "id": id(3) }),
    ));
    app.wait("failed", refused).await;
    seed(&server, &general, &me, 3..4);
    wire.mend(&mut app).await;
    app.wait("found", |u| unsent(u, 0)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn how_far_one_has_read_is_told_and_does_not_go_back() {
    let server = server().await;
    let url = server.url.clone();
    let (mut app, me, general) = olivia(&server).await;
    let read = |u: &Value| {
        u["channels"]
            .as_array()
            .and_then(|all| all.iter().find(|c| c["id"] == general.as_str()))
            .and_then(|c| c["read_seq"].as_i64())
    };
    let seqs = seed(&server, &general, &me, 0..5);
    app.send(cmd(&url, &general, "read", json!({ "seq": seqs[2] })));
    app.wait("here", |u| read(u) == Some(seqs[2])).await;
    app.send(cmd(&url, &general, "read", json!({ "seq": seqs[4] })));
    app.wait("here", |u| read(u) == Some(seqs[4])).await;
    // The server was told, and what it says back is here: said after the
    // next line it would count, as from another device that read further.
    app.wait("the server's answer", |u| {
        u["frame"]["t"] == "read" && u["frame"]["seq"] == seqs[4]
    })
    .await;
    let told = server.app.db.read_seq(&app.id, &general).unwrap();
    assert_eq!(told, Some(seqs[4]));
    // Unread again from the third on: here, whatever the server holds.
    app.send(cmd(&url, &general, "read", json!({ "seq": seqs[1] })));
    app.wait("unread", |u| read(u) == Some(seqs[1])).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn who_wrote_and_is_gone_is_asked_for_by_name() {
    let server = server().await;
    let url = server.url.clone();
    let (mut app, _, general) = olivia(&server).await;
    let invite = app.invite(&server).await;
    let mut gus = App::start("Gus");
    gus.join(&server, ("invite", &invite)).await;
    app.wait("him here", |u| {
        let all = u["members"].as_array();
        all.is_some_and(|all| all.iter().any(|m| m["id"] == gus.id.as_str()))
    })
    .await;
    let him = Identity::from_secret_hex(&gus.secret, "Gus").unwrap();
    seed(&server, &general, &him, 0..3);
    gus.send(json!({ "area": "server", "t": "act", "server": url, "action": { "k": "leave" } }));
    app.wait("gone", |u| {
        let all = u["members"].as_array();
        all.is_some_and(|all| all.iter().all(|m| m["id"] != gus.id.as_str()))
    })
    .await;
    drop(app);

    // Someone who was not here then.
    let mut later = App::start("Mei");
    later.join(&server, ("invite", &invite)).await;
    later.send(cmd(&url, &general, "open", json!({})));
    later
        .wait("his name", |u| u["former"][gus.id.as_str()] == "Gus")
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mention_after_what_was_read_still_counts() {
    let server = server().await;
    let url = server.url.clone();
    let (mut app, me, general) = olivia(&server).await;
    let seqs = seed(&server, &general, &me, 0..2);
    let sent = server.app.db.insert_message(&NewMessage {
        id: &id(2),
        channel: &general,
        author: me.id(),
        content: "you",
        meta: None,
        reply_to: None,
        mentions: std::slice::from_ref(&app.id),
        mention_all: false,
        ts: 2,
        sig: "",
        files: &[],
    });
    let InsertMessage::Inserted(last) = sent.unwrap() else {
        panic!("not taken");
    };
    let is = |u: &Value, read: i64, mentions: i64| {
        u["channels"].as_array().is_some_and(|all| {
            all.iter().any(|c| {
                c["id"] == general.as_str() && c["read_seq"] == read && c["mentions"] == mentions
            })
        })
    };
    app.send(json!({ "area": "server", "t": "retry", "server": url }));
    app.wait("the mention", |u| is(u, 0, 1)).await;
    // Read up to before it, here and as the server answers.
    app.send(cmd(&url, &general, "read", json!({ "seq": seqs[1] })));
    app.wait("the answer", |u| {
        u["frame"]["t"] == "read" && u["frame"]["seq"] == seqs[1]
    })
    .await;
    app.forget();
    app.send(cmd(&url, &general, "read", json!({ "seq": seqs[0] })));
    app.wait("still there", |u| is(u, seqs[0], 1)).await;
    app.send(cmd(&url, &general, "read", json!({ "seq": last.seq })));
    app.wait("read", |u| is(u, last.seq, 0)).await;
}
