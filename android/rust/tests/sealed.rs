//! Sealed conversations as Kotlin sees them: the text, how it came, and
//! which conversations are sealed. That the server cannot read them, and
//! what a hostile one can do, is the core's to test (`core/tests/dm.rs`,
//! `hostile.rs`); that the app uses it that way is tested here.

mod common;

use common::{App, TestServer, server};
use serde_json::{Value, json};

/// Everything under the server's folder, as one heap of bytes.
fn on_disk(dir: &std::path::Path) -> Vec<u8> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(on_disk(&path));
        } else {
            out.extend(std::fs::read(&path).unwrap_or_default());
        }
    }
    out
}

fn holds(server: &TestServer, needle: &str) -> bool {
    let disk = on_disk(server.dir.path());
    disk.windows(needle.len()).any(|w| w == needle.as_bytes())
}

/// The conversation with `peer`, once it is sealed.
async fn talk(app: &mut App, url: &str, peer: &str) -> String {
    app.send(json!({ "area": "server", "t": "ask", "server": url,
        "request": { "t": "dm_open", "user": peer } }));
    let mut channel = String::new();
    app.wait("the conversation", |u| {
        let found = u["dms"].as_array().into_iter().flatten();
        for dm in found.filter(|d| d["peer"] == peer) {
            channel = dm["channel"].as_str().unwrap().to_owned();
        }
        !channel.is_empty()
    })
    .await;
    channel
}

async fn sealed(app: &mut App, channel: &str) {
    app.wait("that it is sealed", |u| {
        u["sealed"]
            .as_array()
            .is_some_and(|s| s.contains(&json!(channel)))
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_is_sealed_and_says_so() {
    let server = server().await;
    let url = &server.url;
    let keep = tempfile::tempdir().unwrap();
    let mut olivia = App::with("Olivia", |c| {
        c.keep = Some(keep.path().display().to_string());
    });
    olivia.join(&server, ("claim", &server.claim)).await;
    let invite = olivia.invite(&server).await;
    let mut gus = App::start("Gus");
    let general = gus.join(&server, ("invite", &invite)).await;
    let channel = talk(&mut gus, url, &olivia.id.clone()).await;
    if !gus.seen().iter().any(|u| u["sealed"] == json!([channel])) {
        sealed(&mut gus, &channel).await;
    }

    let say = |app: &App, content: &str, meta: Value| {
        app.send(json!({ "area": "chat", "t": "say", "server": url,
            "channel": channel, "content": content, "meta": meta }));
    };
    say(
        &gus,
        "The spare key is under the **blue pot**.",
        Value::Null,
    );
    let came = olivia
        .wait("the message", |u| {
            u["t"] == "came" && u["message"]["channel"] == channel.as_str()
        })
        .await["message"]
        .clone();
    assert_eq!(came["content"], "The spare key is under the **blue pot**.");
    assert_eq!(
        (&came["seal"], &came["verified"]),
        (&json!("open"), &json!(true))
    );
    assert!(came["meta"].is_null());
    assert_eq!(came["blocks"][0]["c"][1]["t"], "b");
    sealed(&mut olivia, &channel).await;

    // Edited, and answered with a quote; the log has the text of each.
    gus.send(
        json!({ "area": "chat", "t": "edit", "server": url, "channel": channel,
        "id": came["id"], "content": "It is by the door now." }),
    );
    olivia.send(json!({ "area": "chat", "t": "open", "server": url, "channel": channel }));
    let meta = json!({ "re": came["id"] }).to_string();
    say(&olivia, "Thanks!", json!(meta));
    let log = olivia
        .wait("both", |u| {
            u["t"] == "log"
                && u["messages"]
                    .as_array()
                    .is_some_and(|m| m.len() == 2 && m[0]["content"] == "It is by the door now.")
        })
        .await;
    for m in log["messages"].as_array().unwrap() {
        assert_eq!((&m["seal"], &m["verified"]), (&json!("open"), &json!(true)));
    }
    let answered: Value =
        serde_json::from_str(log["messages"][1]["meta"].as_str().unwrap()).unwrap();
    assert_eq!(answered, json!({ "re": came["id"] }));

    // In a channel nothing is sealed, and nothing says so.
    gus.send(json!({ "area": "chat", "t": "say", "server": url,
        "channel": general, "content": "hello all" }));
    let came = olivia
        .wait("it", |u| u["message"]["content"] == "hello all")
        .await;
    assert!(came["message"].get("seal").is_none());

    // An ephemeral message with a file.
    let plan: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let id = "000000000000000000e1";
    let cmd = json!({ "area": "ephemeral", "t": "say", "server": url, "channel": channel,
        "id": id, "content": "the door code is 4711", "ttl": 600, "files": [{ "name": "plan.bin" }] });
    let cmd = serde_json::from_value(cmd).unwrap();
    gus.engine.ephemeral(cmd, vec![plan.clone()]).unwrap();
    let whole = |u: &Value| u["items"][0]["files"][0]["whole"] == true;
    let e = olivia.wait("its file", whole).await["items"][0].clone();
    assert_eq!(
        (&e["content"], &e["seal"]),
        (&json!("the door code is 4711"), &json!("open"))
    );
    assert_eq!(e["files"][0]["name"], "plan.bin");
    assert_eq!(e["files"][0]["size"], plan.len());
    let files = olivia.engine.files.clone();
    assert!(files.read(url, id, 0, 0, usize::MAX).unwrap() == plan);
    let sent = |u: &Value| u["items"][0]["sending"] == false && u["items"][0]["to"] == 1;
    let ours = gus.wait("it sent", sent).await;
    assert_eq!(ours["items"][0]["files"][0]["got"], plan.len());

    for word in [
        "blue pot",
        "by the door",
        "Thanks!",
        "door code",
        "plan.bin",
    ] {
        assert!(!holds(&server, word), "the server keeps \"{word}\"");
    }
    assert!(holds(&server, "hello all"), "not the place to look");

    // Kept for the next time the app starts, whatever the server says then.
    let kept = std::fs::read_to_string(keep.path().join("sealed-dms")).unwrap();
    assert!(kept.contains(&gus.id[..16]), "{kept}");
}

/// Nobody has written in a conversation yet, or what was said there is not
/// kept, and the connection is lost: the server, an honest one, lists it no
/// more, and the app still has it. What is written then is as sealed as it
/// would have been before, and so is what is sent once more by hand.
#[tokio::test(flavor = "multi_thread")]
async fn the_first_words_after_a_lost_connection_are_sealed() {
    let server = server().await;
    let url = &server.url;
    let mut olivia = App::start("Olivia");
    olivia.join(&server, ("claim", &server.claim)).await;
    let invite = olivia.invite(&server).await;
    let mut gus = App::start("Gus");
    gus.join(&server, ("invite", &invite)).await;
    let channel = talk(&mut gus, url, &olivia.id.clone()).await;
    if !gus.seen().iter().any(|u| u["sealed"] == json!([channel])) {
        sealed(&mut gus, &channel).await;
    }

    let say = |app: &App, content: &str| {
        app.send(json!({ "area": "chat", "t": "say", "server": url,
            "channel": channel, "content": content, "meta": Value::Null }));
    };
    gus.forget();
    server.app.close_user(&gus.id, None);
    gus.wait("the loss", |u| u["t"] == "status" && u["status"] != "ready")
        .await;
    say(&gus, "a secret, while away");
    let unsent = gus
        .wait("that it was not sent", |u| {
            u["t"] == "unsent" && u["messages"][0]["failed"].is_string()
        })
        .await["messages"][0]["id"]
        .clone();
    gus.wait("that it is back", |u| {
        u["t"] == "status" && u["status"] == "ready"
    })
    .await;
    say(&gus, "a secret, after");
    gus.send(json!({ "area": "chat", "t": "again", "server": url, "id": unsent }));
    for _ in 0..2 {
        let came = olivia
            .wait("the message", |u| {
                u["t"] == "came" && u["message"]["channel"] == channel.as_str()
            })
            .await["message"]
            .clone();
        assert!(came["content"].as_str().unwrap().starts_with("a secret"));
        assert_eq!(came["seal"], "open", "{came}");
    }
    assert!(!holds(&server, "a secret"), "the server keeps it");
}

/// That someone can open what is sealed may first be learnt from what they
/// wrote, in the history alone: the app is told then that the conversation
/// is sealed.
#[tokio::test(flavor = "multi_thread")]
async fn a_sealed_word_in_the_history_is_enough_to_say_so() {
    use schatter_core::{Identity, Options, Pins, Session, wire::Request};
    // One that tells of no statements.
    let server = common::server_with(&["--only-features=act,dm,read"]).await;
    let url = &server.url;
    let mut olivia = App::start("Olivia");
    olivia.join(&server, ("claim", &server.claim)).await;
    let gus = Identity::generate("Gus").unwrap();
    let options = Options {
        invite: Some(olivia.invite(&server).await),
        ..Options::new(url)
    };
    // He knows of her already, from another time.
    let (his, ready) = Session::connect(&gus, &options).await.unwrap();
    let known = format!("{} {}\n", ready.server.id, &olivia.id[..16]);
    drop(his);
    let options = Options {
        pins: Pins::read(&known),
        ..Options::new(url)
    };
    let (mut his, _) = Session::connect(&gus, &options).await.unwrap();
    let user = olivia.id.clone();
    his.request(Request::DmOpen { user }).await.unwrap();
    let channel = schatter_proto::dm_channel_id(his.server_id(), &olivia.id, gus.id());
    while !matches!(his.next().await, Some(schatter_core::Event::Frame(schatter_core::wire::Frame::Dm { dm })) if dm.channel == channel)
    {
    }
    his.say(&channel, "hello", None).await.unwrap();
    olivia
        .wait("it", |u| u["t"] == "came" && u["message"]["seal"] == "open")
        .await;

    // Her other phone, which was not there.
    let secret = olivia.secret.clone();
    let mut second = App::with("Olivia", |c| c.identities[0].secret = secret);
    second.send(json!({ "area": "server", "t": "add", "address": url }));
    second
        .wait("the conversation", |u| {
            u["dms"][0]["channel"] == channel.as_str()
        })
        .await;
    assert!(
        !second
            .seen()
            .iter()
            .any(|u| u["sealed"] == json!([channel]))
    );
    second.send(json!({ "area": "chat", "t": "open", "server": url, "channel": channel }));
    sealed(&mut second, &channel).await;
}
