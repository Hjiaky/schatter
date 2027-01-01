//! Encrypted channels as Kotlin sees them, with the real server: how they
//! stand, what is written there, and that they come back whole after the
//! system ended the app. What the groups hold to is the core's to test
//! (`core/tests/channels_server.rs`, `channels.rs`, `hostile.rs`).

mod common;

use std::path::Path;
use std::time::Duration;

use common::{App, TestServer, server_with};
use schatter_core::Devices;
use serde_json::{Value, json};

const KEY: [u8; 32] = [7; 32];

async fn trial() -> TestServer {
    server_with(&["--trial-encrypted-channels"]).await
}

/// A phone that keeps what it is in `dir`, as `secret` or as somebody new.
fn phone(name: &str, secret: Option<&str>, dir: &Path, key: [u8; 32]) -> App {
    let (own, dir) = (secret.map(str::to_owned), dir.to_owned());
    let mut app = App::with(name, move |c| {
        if let Some(secret) = own {
            c.identities[0].secret = secret;
        }
        c.devices = Some(Devices::new("android", dir, Some(key)));
    });
    if let Some(secret) = secret {
        app.id = schatter_android::pure::identity_of(secret, name)["id"]
            .as_str()
            .unwrap()
            .to_owned();
        app.secret = secret.to_owned();
    }
    app
}

/// One of the channels in an update, if it tells of them.
fn of<'a>(u: &'a Value, channel: &str) -> Option<&'a Value> {
    let all = u["encrypted"]["channels"].as_array()?;
    all.iter().find(|c| c["channel"] == channel)
}

/// Waits until a channel stands as `pick` wants it: as it is said last, also
/// where that was a while ago.
async fn stands(app: &mut App, channel: &str, what: &str, pick: impl Fn(&Value) -> bool) -> Value {
    let last = app.seen().iter().rev().find_map(|u| of(u, channel));
    if let Some(is) = last.filter(|c| pick(c)) {
        return is.clone();
    }
    let most = Duration::from_secs(60);
    let hit = app
        .wait_within(most, what, |u| of(u, channel).is_some_and(&pick))
        .await;
    of(&hit, channel).unwrap().clone()
}

fn open(c: &Value) -> bool {
    c["access"]["is"] == "open"
}

fn people(n: usize) -> impl Fn(&Value) -> bool {
    move |c| open(c) && c["readers"].as_array().is_some_and(|r| r.len() == n)
}

/// A press, and how it was answered: null, or what was said instead.
async fn press(app: &mut App, url: &str, word: &str, mut cmd: Value) -> Value {
    let id = id(word);
    cmd["area"] = json!("encrypted");
    cmd["server"] = json!(url);
    cmd["id"] = json!(id);
    app.send(cmd);
    let done = app
        .wait_within(Duration::from_secs(60), "the answer", |u| {
            u["frame"]["id"] == id || u["frame"]["ref"] == id
        })
        .await;
    done["frame"]["message"].clone()
}

async fn make(app: &mut App, url: &str) -> String {
    let no = press(
        app,
        url,
        "make",
        json!({ "t": "create", "name": "harbour" }),
    )
    .await;
    assert!(no.is_null(), "{no}");
    let made = app
        .wait("which one", |u| {
            u["area"] == "encrypted" && u["t"] == "made" && u["id"] == id("make")
        })
        .await;
    made["channel"].as_str().unwrap().to_owned()
}

async fn let_in(app: &mut App, url: &str, channel: &str, user: &str) {
    let cmd = json!({ "t": "let_in", "channel": channel, "users": [user] });
    let no = press(app, url, &format!("in{}", &user[..8]), cmd).await;
    assert!(no.is_null(), "{no}");
}

/// An id a server takes, with a word in it for whoever reads this.
fn id(word: &str) -> String {
    format!("{word:x<24}")
}

fn say(app: &App, url: &str, channel: &str, word: &str, content: &str) {
    app.send(json!({ "area": "chat", "t": "say", "server": url,
        "channel": channel, "id": id(word), "content": content }));
}

async fn came(app: &mut App, word: &str) -> Value {
    app.wait_within(Duration::from_secs(40), word, |u| {
        u["t"] == "came" && u["message"]["id"] == id(word)
    })
    .await["message"]
        .clone()
}

async fn device(app: &mut App) -> String {
    let told = app
        .wait("a device", |u| {
            u["encrypted"]["devices"][0]["key"].is_string()
        })
        .await;
    let all = told["encrypted"]["devices"].as_array().unwrap();
    let here = all.iter().find(|d| d["here"] == true).unwrap();
    assert_eq!(here["kind"], "android");
    here["key"].as_str().unwrap().to_owned()
}

/// Olivia and Mo, each with a phone, in a channel Olivia made.
async fn two(server: &TestServer, olivia: &Path, mo: &Path) -> (App, App, String) {
    let url = &server.url;
    let mut olivia = phone("Olivia", None, olivia, KEY);
    olivia.join(server, ("claim", &server.claim)).await;
    device(&mut olivia).await;
    let invite = olivia.invite(server).await;
    let mut mo = phone("Mo", None, mo, KEY);
    mo.join(server, ("invite", &invite)).await;
    device(&mut mo).await;
    let channel = make(&mut olivia, url).await;
    let_in(&mut olivia, url, &channel, &mo.id.clone()).await;
    (olivia, mo, channel)
}

fn holds(dir: &Path, needle: &str) -> bool {
    std::fs::read_dir(dir).unwrap().flatten().any(|e| {
        let path = e.path();
        match path.is_dir() {
            true => holds(&path, needle),
            false => std::fs::read(&path)
                .unwrap_or_default()
                .windows(needle.len())
                .any(|w| w == needle.as_bytes()),
        }
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_channel_from_its_making_to_its_end() {
    let server = trial().await;
    let url = &server.url.clone();
    let dirs = tempfile::tempdir().unwrap();
    let (at_hers, at_his) = (dirs.path().join("olivia"), dirs.path().join("mo"));
    let (mut olivia, mut mo, c) = two(&server, &at_hers, &at_his).await;
    // (Each is told of it at another moment.)
    let hers = stands(&mut olivia, &c, "hers", people(2)).await;
    let his = stands(&mut mo, &c, "his", |c| c["code"] == hers["code"]).await;
    assert_eq!(
        (&hers["code"], &hers["keeper"]),
        (&his["code"], &json!(true))
    );
    assert_eq!(
        (&his["keeper"], &his["name"]),
        (&json!(false), &json!("harbour"))
    );

    // Written, answered and edited, as in any other channel.
    say(
        &olivia,
        url,
        &c,
        "first",
        "the key is under the **blue pot**",
    );
    let first = came(&mut mo, "first").await;
    assert_eq!(first["content"], "the key is under the **blue pot**");
    assert_eq!(
        (&first["seal"], &first["verified"]),
        (&json!("open"), &json!(true))
    );
    assert_eq!(first["blocks"][0]["c"][1]["t"], "b");
    olivia
        .wait("that it is sent", |u| {
            u["t"] == "unsent" && u["messages"] == json!([])
        })
        .await;
    olivia.send(
        json!({ "area": "chat", "t": "edit", "server": url, "channel": c,
        "id": id("first"), "content": "it is by the door" }),
    );
    mo.send(json!({ "area": "chat", "t": "open", "server": url, "channel": c }));
    let meta = json!({ "re": id("first"), "at": [olivia.id] }).to_string();
    mo.send(
        json!({ "area": "chat", "t": "say", "server": url, "channel": c,
        "id": id("second"), "content": "which pot?", "meta": meta }),
    );
    // Who is called is found out here: the server cannot know.
    assert_eq!(came(&mut olivia, "second").await["ping"], true);
    olivia
        .wait("a mention", |u| {
            u["channels"].as_array().is_some_and(|all| {
                all.iter()
                    .any(|l| l["id"] == c.as_str() && l["mentions"] == 1)
            })
        })
        .await;
    // The lines stand in the log, and the messages opened.
    let log = mo
        .wait("the log", |u| {
            u["t"] == "log"
                && u["messages"].as_array().is_some_and(|m| m.len() == 2)
                && u["messages"][0]["content"] == "it is by the door"
                && u["lines"].is_array()
        })
        .await;
    assert!(log["messages"][0].get("shut").is_none());

    // Ephemeral text goes sealed, and says so.
    let cmd = json!({ "area": "ephemeral", "t": "say", "server": url, "channel": c,
        "id": "000000000000000000e1", "content": "the door code is 4711", "ttl": 600 });
    olivia.send(cmd);
    let e = mo
        .wait("it", |u| {
            u["items"][0]["content"] == "the door code is 4711"
        })
        .await;
    assert_eq!(e["items"][0]["seal"], "open");

    // What may not go there goes nowhere, and is said.
    let meta = json!({ "files": [{ "h": "ab".repeat(32), "n": "a", "s": 1 }] }).to_string();
    olivia.send(
        json!({ "area": "chat", "t": "say", "server": url, "channel": c,
        "id": id("file"), "content": "", "meta": meta }),
    );
    let no = olivia
        .wait("why not", |u| u["frame"]["ref"] == id("file"))
        .await;
    assert_eq!(no["frame"]["message"], "encrypted.stopped");

    // Mo cannot let anybody in, and hears why it did not happen.
    let cmd = json!({ "t": "let_in", "channel": c, "users": [olivia.id] });
    assert_eq!(press(&mut mo, url, "no", cmd).await, "encrypted.busy");
    // A second keeper, and a line that says so.
    let both = json!([olivia.id, mo.id]);
    let cmd = json!({ "t": "keepers", "channel": c, "users": both });
    assert!(press(&mut olivia, url, "keep", cmd).await.is_null());
    stands(&mut mo, &c, "Mo a keeper", |c| c["keeper"] == true).await;
    mo.wait("the line", |u| {
        u["lines"].as_array().is_some_and(|all| {
            all.iter()
                .any(|l| l["is"] == "keeper" && l["who"] == mo_id(&both))
        })
    })
    .await;

    // He goes by his own press: nothing of it stays with him.
    let cmd = json!({ "t": "leave", "channel": c });
    assert!(press(&mut mo, url, "leave", cmd).await.is_null());
    mo.wait("that it is gone", |u| {
        u["encrypted"]["channels"].as_array().is_some_and(|all| {
            all.iter()
                .all(|x| x["channel"] != c.as_str() || x["access"]["is"] == "closed")
        })
    })
    .await;
    stands(&mut olivia, &c, "her alone", people(1)).await;
    say(&mo, url, &c, "late", "still here?");
    let no = mo
        .wait("why not", |u| u["frame"]["ref"] == id("late"))
        .await;
    assert_eq!(no["frame"]["message"], "encrypted.notNow");

    for word in [
        "blue pot",
        "by the door",
        "which pot",
        "door code",
        "still here",
    ] {
        assert!(!holds(server.dir.path(), word), "the server has \"{word}\"");
    }
    // Nor does anything lie open on the phone.
    for file in std::fs::read_dir(at_hers.join(server.app.key.id()).join(&olivia.id)).unwrap() {
        let bytes = std::fs::read(file.unwrap().path()).unwrap();
        assert!(!bytes.windows(7).any(|w| w == b"harbour"));
    }

    // Taken off the list, nothing of that server is left.
    let hers = at_hers.join(server.app.key.id()).join(&olivia.id);
    assert!(hers.exists());
    olivia.send(json!({ "area": "server", "t": "remove", "server": url }));
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while hers.exists() {
        assert!(std::time::Instant::now() < until, "it is still there");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The second of two people in a list.
fn mo_id(both: &Value) -> Value {
    both[1].clone()
}

/// The phone without a key for what it keeps is in no such channel and says
/// why. It writes nothing of them down, and above all nothing open.
#[tokio::test(flavor = "multi_thread")]
async fn without_a_key_there_are_none_and_it_is_said() {
    let server = trial().await;
    let mut app = App::start("Olivia");
    app.send(json!({ "area": "server", "t": "add", "address": server.url, "claim": server.claim }));
    let told = app
        .wait("why", |u| !u["encrypted"]["trouble"].is_null())
        .await;
    assert_eq!(told["encrypted"]["trouble"], "locked");
    let cmd = json!({ "t": "create", "name": "harbour" });
    assert_eq!(
        press(&mut app, &server.url, "make", cmd).await,
        "encrypted.notNow"
    );
    let c = "ab".repeat(16);
    say(&app, &server.url, &c, "one", "a secret");
    let no = app
        .wait("why not", |u| u["frame"]["ref"] == id("one"))
        .await;
    assert_eq!(no["frame"]["message"], "encrypted.notNow");
    assert!(!holds(server.dir.path(), "a secret"));
}

/// The Keystore lost the key: the phone begins anew in an empty folder, and
/// comes back into its channels as another device, since one of its person's
/// is in them still. Where none is it waits for a keeper.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_that_lost_its_key_comes_back_as_a_new_device() {
    let server = trial().await;
    let url = &server.url.clone();
    let dirs = tempfile::tempdir().unwrap();
    let at = |name: &str| dirs.path().join(name);
    let (mut olivia, mo, c) = two(&server, &at("olivia"), &at("mo")).await;
    say(&olivia, url, &c, "before", "written before");
    let secret = mo.secret.clone();
    drop(mo);
    // A wrong key opens nothing and overwrites nothing.
    let kept = || {
        let mut all: Vec<_> = std::fs::read_dir(at("mo").join(server.app.key.id()))
            .unwrap()
            .flat_map(|d| std::fs::read_dir(d.unwrap().path()).unwrap())
            .map(|f| f.unwrap().path())
            .filter(|f| f.file_name().unwrap() != "lock")
            .map(|f| (f.clone(), std::fs::read(f).unwrap()))
            .collect();
        all.sort();
        all
    };
    // (The engine that was dropped may still be at it for a moment.)
    let mut before = Vec::new();
    while before != kept() || before.is_empty() {
        before = kept();
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    let mut wrong = phone("Mo", Some(&secret), &at("mo"), [9; 32]);
    wrong.send(json!({ "area": "server", "t": "add", "address": url }));
    let told = wrong
        .wait("why", |u| !u["encrypted"]["trouble"].is_null())
        .await;
    assert_eq!(told["encrypted"]["trouble"], "locked");
    assert!(before == kept());
    drop(wrong);

    // A second device of his, and then the first one anew.
    let mut tablet = phone("Mo", Some(&secret), &at("tablet"), KEY);
    tablet.send(json!({ "area": "server", "t": "add", "address": url }));
    stands(&mut tablet, &c, "the tablet waiting or in", |c| {
        open(c) || c["access"]["is"] == "waiting"
    })
    .await;
    stands(&mut tablet, &c, "the tablet in", people(2)).await;
    let mut anew = phone("Mo", Some(&secret), &at("anew"), KEY);
    anew.send(json!({ "area": "server", "t": "add", "address": url }));
    stands(&mut anew, &c, "the phone in", people(2)).await;
    // His other device hears that there is a new one.
    tablet
        .wait("the word", |u| {
            u["encrypted"]["new"]
                .as_array()
                .is_some_and(|n| n.len() == 1)
        })
        .await;
    anew.send(json!({ "area": "chat", "t": "open", "server": url, "channel": c }));
    let log = anew
        .wait("the log", |u| {
            u["t"] == "log" && u["messages"][0]["id"] == id("before")
        })
        .await;
    assert_eq!(log["messages"][0]["shut"], "no_key", "{log}");
    assert_eq!(log["messages"][0]["content"], "");
    say(&olivia, url, &c, "after", "written after");
    assert_eq!(came(&mut anew, "after").await["content"], "written after");

    // One taken back is gone from the list at once, and says so next time.
    let key = device(&mut anew).await;
    tablet.forget();
    tablet.send(json!({ "area": "encrypted", "t": "remove_device", "server": url, "key": key }));
    tablet
        .wait("the list without it", |u| {
            let all = u["encrypted"]["devices"].as_array();
            all.is_some_and(|all| !all.is_empty() && all.iter().all(|d| d["key"] != key.as_str()))
        })
        .await;
    drop(anew);
    let mut again = phone("Mo", Some(&secret), &at("anew"), KEY);
    again.send(json!({ "area": "server", "t": "add", "address": url }));
    again
        .wait("that it was removed", |u| {
            u["encrypted"]["out"] == "removed"
        })
        .await;
    stands(&mut olivia, &c, "still two", people(2)).await;
}

/// What is written while a channel waits is not said to have failed, or it
/// would be sent by hand and then a second time.
#[tokio::test(flavor = "multi_thread")]
async fn a_channel_that_is_gone_takes_nothing_and_nothing_takes_its_place() {
    let server = trial().await;
    let url = &server.url.clone();
    let dirs = tempfile::tempdir().unwrap();
    let (mut olivia, mut mo, c) =
        two(&server, &dirs.path().join("o"), &dirs.path().join("m")).await;
    mo.forget();
    let cmd = json!({ "t": "take_out", "channel": c, "users": [mo.id] });
    assert!(press(&mut olivia, url, "out", cmd).await.is_null());
    let gone = stands(&mut mo, &c, "him out", |c| c["access"]["is"] == "closed").await;
    assert_eq!(
        gone["access"]["why"],
        json!({ "how": "taken_out", "by": olivia.id })
    );
    // Its row is gone, and what is known of it stays: the app says so there.
    mo.wait("no row", |u| {
        u["channels"]
            .as_array()
            .is_some_and(|all| all.iter().all(|x| x["id"] != c.as_str()))
    })
    .await;
    say(&mo, url, &c, "typed", "typed meanwhile");
    let no = mo
        .wait("why not", |u| u["frame"]["ref"] == id("typed"))
        .await;
    assert_eq!(no["frame"]["message"], "encrypted.notNow");
    // An admin deletes it: closed for her too, by her own press gone.
    olivia.send(
        json!({ "area": "server", "t": "act", "server": url, "id": id("del"),
        "action": { "k": "channel_delete", "id": c } }),
    );
    olivia
        .wait("that it is gone", |u| {
            u["encrypted"]["channels"]
                .as_array()
                .is_some_and(|all| all.iter().all(|x| !open(x)))
        })
        .await;
    for (name, app) in [("olivia", &olivia), ("mo", &mo)] {
        let wrong = app
            .seen()
            .iter()
            .any(|u| u["t"] == "came" && u["message"]["content"] == "typed meanwhile");
        assert!(!wrong, "{name} got it in the clear");
    }
    assert!(!holds(server.dir.path(), "typed meanwhile"));
}

// ------------------------------------------------- ended by the system

/// Not a test: the app in a process of its own, which the test below ends in
/// the middle of its work as Android does.
#[tokio::test(flavor = "multi_thread")]
async fn the_app_that_is_ended() {
    let Ok(how) = std::env::var("SCHATTER_ENDED") else {
        return;
    };
    let how: Value = serde_json::from_str(&how).unwrap();
    let s = |k: &str| how[k].as_str().unwrap().to_owned();
    let (url, channel, mo) = (s("url"), s("channel"), s("mo"));
    let app = phone("Olivia", Some(&s("secret")), Path::new(&s("dir")), KEY);
    app.send(json!({ "area": "server", "t": "add", "address": url }));
    let round = s("round");
    for n in 0.. {
        // Every one of these changes the group, or writes under its key.
        let keepers = match n % 2 {
            0 => json!([app.id, mo]),
            _ => json!([app.id]),
        };
        app.send(json!({ "area": "encrypted", "t": "keepers", "server": url,
            "id": format!("k{n}"), "channel": channel, "users": keepers }));
        say(
            &app,
            &url,
            &channel,
            &format!("r{round}n{n}n"),
            "from a short life",
        );
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
}

/// Ended between writing down and sending, again and again and at any moment,
/// the phone is the same device in the same channel, reads what was written
/// meanwhile, and writes.
#[tokio::test(flavor = "multi_thread")]
async fn ended_at_any_moment_it_comes_back_whole() {
    let server = trial().await;
    let url = &server.url.clone();
    let dirs = tempfile::tempdir().unwrap();
    let hers = dirs.path().join("olivia");
    let (olivia, mut mo, c) = two(&server, &hers, &dirs.path().join("mo")).await;
    let secret = olivia.secret.clone();
    drop(olivia);
    let mut keys = std::collections::BTreeSet::new();
    for round in 0..6u64 {
        let how = json!({ "url": url, "channel": c, "mo": mo.id, "secret": secret,
            "dir": hers, "round": round.to_string() });
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["the_app_that_is_ended", "--exact", "--nocapture"])
            .env("SCHATTER_ENDED", how.to_string())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        // Once it is at work, and then at another moment each time.
        let first = format!("r{round}n");
        mo.wait_within(Duration::from_secs(40), "its work", |u| {
            u["t"] == "came"
                && u["message"]["id"]
                    .as_str()
                    .is_some_and(|i| i.starts_with(&first))
        })
        .await;
        tokio::time::sleep(Duration::from_millis(round * 37)).await;
        child.kill().unwrap();
        child.wait().unwrap();

        let word = format!("meanwhile{round}");
        say(&mo, url, &c, &word, "written meanwhile");
        let mut back = phone("Olivia", Some(&secret), &hers, KEY);
        back.send(json!({ "area": "server", "t": "add", "address": url }));
        keys.insert(device(&mut back).await);
        let is = stands(&mut back, &c, "her in it", people(2)).await;
        assert!(is["access"]["is"] == "open", "{is}");
        let id_back = format!("back{round}");
        say(&back, url, &c, &id_back, "back again");
        assert_eq!(came(&mut mo, &id_back).await["content"], "back again");
        back.send(json!({ "area": "chat", "t": "open", "server": url, "channel": c }));
        back.wait_within(Duration::from_secs(40), "what was written", |u| {
            u["t"] == "log"
                && u["messages"].as_array().is_some_and(|all| {
                    all.iter()
                        .any(|m| m["id"] == id(&word) && m["content"] == "written meanwhile")
                })
        })
        .await;
        drop(back);
        mo.forget();
    }
    assert_eq!(keys.len(), 1, "it became another device");
}
