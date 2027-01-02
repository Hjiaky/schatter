//! The engine against a real server, as Kotlin uses it.

mod common;

use common::{App, server, server_with};
use serde_json::{Value, json};

fn text(log: &Value, at: usize) -> &str {
    log["messages"][at]["content"].as_str().unwrap_or("")
}

#[tokio::test(flavor = "multi_thread")]
async fn two_people_talk() {
    let server = server().await;
    let url = server.url.clone();
    let mut olivia = App::start("Olivia");
    let general = olivia.join(&server, ("claim", &server.claim)).await;
    let invite = olivia.invite(&server).await;

    // Without an invite it is asked for one, and one that is wrong is said to be.
    let mut gus = App::start("Gus");
    gus.send(json!({ "area": "server", "t": "add", "address": url }));
    let asked = gus.wait("asked", |u| u["status"] == "needs_invite").await;
    assert_eq!(asked["why"], "core.conn.inviteOnly");
    gus.send(json!({ "area": "server", "t": "add", "address": url, "invite": "nonsense" }));
    let asked = gus.wait("refused", |u| u["status"] == "needs_invite").await;
    assert_eq!(asked["why"], "core.conn.inviteInvalid");
    gus.join(&server, ("invite", &invite)).await;

    for app in [&olivia, &gus] {
        app.send(json!({ "area": "chat", "t": "open", "server": url, "channel": general }));
    }
    gus.wait("empty log", |u| u["t"] == "log" && u["loaded"] == true)
        .await;
    olivia.send(
        json!({ "area": "chat", "t": "say", "server": url, "channel": general,
        "id": "0123456789abcdef0123456789abcdef", "content": "**hello** Gus" }),
    );
    let log = gus
        .wait("message", |u| {
            u["t"] == "log" && text(u, 0) == "**hello** Gus"
        })
        .await;
    let message = &log["messages"][0];
    assert_eq!(message["verified"], true);
    assert_eq!(message["author"], olivia.id.as_str());
    assert_eq!(message["blocks"][0]["c"][0]["t"], "b");
    let id = message["id"].clone();
    gus.wait("news", |u| u["t"] == "came").await;

    gus.send(
        json!({ "area": "chat", "t": "react", "server": url, "channel": general,
        "id": id, "emoji": "👍", "on": true }),
    );
    olivia
        .wait("reaction", |u| {
            u["t"] == "log" && u["messages"][0]["reactions"][0]["e"] == "👍"
        })
        .await;
    olivia.send(
        json!({ "area": "chat", "t": "edit", "server": url, "channel": general,
        "id": id, "content": "bye" }),
    );
    gus.wait("edit", |u| u["t"] == "log" && text(u, 0) == "bye")
        .await;
    olivia.send(
        json!({ "area": "chat", "t": "delete", "server": url, "channel": general, "id": id }),
    );
    gus.wait("deletion", |u| {
        u["t"] == "log" && u["loaded"] == true && u["messages"].as_array().unwrap().is_empty()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_server_answers_comes_as_a_frame() {
    let server = server().await;
    let url = server.url.clone();
    let mut olivia = App::start("Olivia");
    olivia.join(&server, ("claim", &server.claim)).await;
    olivia.send(json!({ "area": "server", "t": "ask", "server": url,
        "request": { "t": "audit_get" } }));
    let audit = olivia
        .wait("audit log", |u| u["frame"]["t"] == "audit")
        .await;
    assert!(audit["frame"]["entries"].is_array());

    // What is refused comes back under the id it was asked with.
    let id = "fedcba9876543210fedcba9876543210";
    olivia.send(
        json!({ "area": "server", "t": "act", "server": url, "id": id,
        "action": { "k": "channel_delete", "id": "0123456789abcdef0123456789abcdef" } }),
    );
    olivia
        .wait("refusal", |u| {
            u["frame"]["t"] == "error" && u["frame"]["ref"] == id
        })
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_poke_is_answered_under_the_id_it_was_sent_with() {
    let server = server().await;
    let url = server.url.clone();
    let mut olivia = App::start("Olivia");
    olivia.join(&server, ("claim", &server.claim)).await;
    let invite = olivia.invite(&server).await;
    let mut gus = App::start("Gus");
    gus.join(&server, ("invite", &invite)).await;

    let id = "fedcba9876543210fedcba9876543210";
    let poke = |id: &str, text: &str| {
        json!({ "area": "server", "t": "poke", "server": url, "id": id,
            "user": gus.id, "text": text })
    };
    olivia.send(poke(id, "come"));
    olivia
        .wait("answer", |u| {
            u["frame"]["t"] == "poked" && u["frame"]["id"] == id
        })
        .await;
    // What is refused on this side, before it is sent, names it as well.
    let bad = "0123456789abcdef0123456789abcdef";
    olivia.send(poke(bad, "two\nlines"));
    olivia
        .wait("refusal", |u| {
            u["frame"]["t"] == "error" && u["frame"]["ref"] == bad
        })
        .await;
    let came = gus.wait("poke", |u| u["frame"]["t"] == "poke").await;
    assert_eq!(came["frame"]["text"], "come");
    assert_eq!(came["frame"]["from"], olivia.id);
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_else_goes_where_the_identity_chosen_is_not_there() {
    let server = common::server_with(&["--open"]).await;
    let url = server.url.clone();
    let other = schatter_android::pure::identity_new("Gus elsewhere");
    let mut gus = App::with("Gus", |c| {
        c.servers =
            serde_json::from_value(json!([{ "address": url, "who": other["id"] }])).unwrap();
    });
    let first = gus.wait("a status", |u| u["t"] == "status").await;
    assert_eq!(first["status"], "failed", "{first}");
    assert_eq!(first["why"], "android.identity.notOpened");
    // Chosen anew, it is gone to.
    gus.send(json!({ "area": "server", "t": "add", "address": url, "who": "" }));
    gus.wait("login", |u| u["t"] == "status" && u["status"] == "ready")
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_with_another_key_is_not_let_in() {
    let server = server().await;
    let own = schatter_android::pure::identity_new("Olivia");
    let engine = schatter_android::Engine::start(
        serde_json::from_value(json!({
            "identities": [{ "secret": own["secret"], "name": "Olivia" }],
            "servers": [{ "address": server.url, "pin": "ab".repeat(32) }],
            "cache": "/nonexistent",
        }))
        .unwrap(),
    )
    .unwrap();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        assert!(std::time::Instant::now() < until);
        let Some(text) = engine.next(std::time::Duration::from_millis(100)) else {
            continue;
        };
        let update: Value = serde_json::from_str(&text).unwrap();
        assert_ne!(update["status"], "ready");
        if update["status"] == "failed" {
            assert_eq!(update["changed"], true);
            assert_eq!(update["why"], "core.conn.identityChanged");
            break;
        }
    }
}

/// A server no authority vouches for is not gone to before the person took
/// its key; then it is, and that its key's word let it in is told, to be
/// kept. With that kept, another server there is refused.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_no_authority_vouches_for_waits_for_the_persons_word() {
    let server = server_with(&["--open", "--tls-self-signed"]).await;
    let address = server.url.replace("http://", "https://");
    let own = schatter_android::pure::identity_new("Olivia");
    let start = |kept: Value| {
        schatter_android::Engine::start(
            serde_json::from_value(json!({
                "identities": [{ "secret": own["secret"], "name": "Olivia" }],
                "servers": [kept],
                "cache": "/nonexistent",
            }))
            .unwrap(),
        )
        .unwrap()
    };
    let wait = |engine: &schatter_android::Engine, t: &str, status: &str| -> Value {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            assert!(std::time::Instant::now() < until, "no {t} {status}");
            let Some(text) = engine.next(std::time::Duration::from_millis(100)) else {
                continue;
            };
            let update: Value = serde_json::from_str(&text).unwrap();
            if update["t"] == t && (status.is_empty() || update["status"] == status) {
                return update;
            }
            assert_ne!(update["status"], "ready");
        }
    };
    let engine = start(json!({ "address": address }));
    let asked = wait(&engine, "status", "failed");
    assert_eq!(asked["why"], "core.conn.newServer");
    assert_eq!(asked["changed"], false);
    let id = asked["detail"].clone();
    engine.send(
        serde_json::from_value(
            json!({ "area": "server", "t": "retry", "server": address, "id": id }),
        )
        .unwrap(),
    );
    let online = wait(&engine, "online", "");
    assert_eq!(online["id"], id);
    assert_eq!(online["by_key"], true);

    let kept = json!({ "address": address, "pin": "ab".repeat(32), "by_key": true });
    let engine = start(kept);
    let refused = wait(&engine, "status", "failed");
    assert_eq!(refused["why"], "core.conn.identityChanged");
    // "It moved" is no word for another server; "trust the new one" asks
    // about its key.
    for (how, why) in [
        ("drop_key", "core.conn.identityChanged"),
        ("trust", "core.conn.newServer"),
    ] {
        engine.send(
            serde_json::from_value(
                json!({ "area": "server", "t": "retry", "server": address, how: true }),
            )
            .unwrap(),
        );
        assert_eq!(wait(&engine, "status", "failed")["why"], why);
    }
}
