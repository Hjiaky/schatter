//! What is unread, kept up while connected.

mod common;

use common::{App, server};
use serde_json::{Value, json};

fn say(url: &str, channel: &str, content: &str, meta: Option<Value>) -> Value {
    json!({ "area": "chat", "t": "say", "server": url, "channel": channel,
        "content": content, "meta": meta.map(|m| m.to_string()) })
}

fn channel<'a>(update: &'a Value, id: &str) -> Option<&'a Value> {
    update["channels"]
        .as_array()?
        .iter()
        .find(|c| c["id"] == id)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mention_and_a_conversation_count_until_they_are_read() {
    let server = server().await;
    let url = server.url.clone();
    let mut olivia = App::start("Olivia");
    let general = olivia.join(&server, ("claim", &server.claim)).await;
    let invite = olivia.invite(&server).await;
    let mut gus = App::start("Gus");
    gus.join(&server, ("invite", &invite)).await;

    // One that calls Gus, and one that does not.
    let at = json!({ "at": [gus.id] });
    olivia.send(say(&url, &general, &format!("<@{}>", gus.id), Some(at)));
    let state = gus
        .wait("a mention", |u| {
            channel(u, &general).is_some_and(|c| c["mentions"] == 1)
        })
        .await;
    let last = channel(&state, &general).unwrap()["last_seq"].clone();
    olivia.send(say(&url, &general, "and to everyone", None));
    let state = gus
        .wait("a second message", |u| {
            channel(u, &general).is_some_and(|c| c["last_seq"].as_i64() > last.as_i64())
        })
        .await;
    let c = channel(&state, &general).unwrap();
    assert_eq!(c["mentions"], 1);
    assert!(c["read_seq"].as_i64() < c["last_seq"].as_i64());
    let last = c["last_seq"].clone();
    gus.send(
        json!({ "area": "chat", "t": "read", "server": url, "channel": general, "seq": last }),
    );
    gus.wait("read", |u| {
        channel(u, &general).is_some_and(|c| c["mentions"] == 0 && c["read_seq"] == last)
    })
    .await;

    // In a conversation every message counts, and its positions move.
    olivia.send(json!({ "area": "server", "t": "ask", "server": url,
        "request": { "t": "dm_open", "user": gus.id } }));
    let id = gus.id.clone();
    let state = olivia
        .wait("the conversation", |u| u["dms"][0]["peer"] == id.as_str())
        .await;
    let dm = state["dms"][0]["channel"].as_str().unwrap().to_owned();
    olivia.send(say(&url, &dm, "one", None));
    olivia.send(say(&url, &dm, "two", None));
    let state = gus
        .wait("two waiting", |u| u["dm_mentions"][&dm] == 2)
        .await;
    let last = state["dms"][0]["last_seq"].clone();
    gus.send(json!({ "area": "chat", "t": "read", "server": url, "channel": dm, "seq": last }));
    gus.wait("none waiting", |u| {
        u["dms"][0]["read_seq"] == last && u["dm_mentions"].get(&dm).is_none()
    })
    .await;

    // On the screen a message is read, not counted.
    gus.send(json!({ "area": "chat", "t": "open", "server": url, "channel": dm }));
    gus.wait("the log", |u| u["t"] == "log" && u["loaded"] == true)
        .await;
    olivia.send(say(&url, &dm, "three", None));
    let state = gus
        .wait("three", |u| {
            u["dms"][0]["last_seq"].as_i64() > last.as_i64()
        })
        .await;
    assert!(state["dm_mentions"].get(&dm).is_none());

    // But not with the app in the background, though the channel is open.
    gus.send(json!({ "area": "server", "t": "front", "on": false }));
    olivia.send(say(&url, &dm, "four", None));
    gus.wait("one waiting", |u| u["dm_mentions"][&dm] == 1)
        .await;
}
