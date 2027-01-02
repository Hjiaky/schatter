//! Encrypted channels as Kotlin sees them, with the real server: how they
//! stand, what is written there, and that they come back whole after the
//! system ended the app. What the groups hold to is the core's to test
//! (`core/tests/channels_server.rs`, `channels.rs`, `hostile.rs`).

mod common;

use std::path::Path;
use std::time::Duration;

use common::{App, TestServer, server_with};
use schatter_android::encrypted::Kept;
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
        c.devices = Some(Kept::new(dir, key));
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

/// Waits until what is known of the encrypted channels is as `pick` wants it.
async fn known(app: &mut App, what: &str, pick: impl Fn(&Value) -> bool) -> Value {
    if !pick(&app.encrypted) {
        // What was told before was just looked at.
        app.forget_encrypted();
        app.wait_within(Duration::from_secs(40), what, |u| pick(&u["encrypted"]))
            .await;
    }
    app.encrypted.clone()
}

/// The same of one channel.
async fn stands(app: &mut App, channel: &str, what: &str, pick: impl Fn(&Value) -> bool) -> Value {
    fn of<'a>(all: &'a Value, channel: &str) -> Option<&'a Value> {
        let all = all["channels"].as_array()?;
        all.iter().find(|c| c["channel"] == channel)
    }
    let all = known(app, what, |u| of(u, channel).is_some_and(&pick)).await;
    of(&all, channel).unwrap().clone()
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
    let told = known(app, "a device", |u| u["devices"][0]["key"].is_string()).await;
    let all = told["devices"].as_array().unwrap();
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
    stands(&mut mo, &channel, "Mo in it", people(2)).await;
    stands(&mut olivia, &channel, "both in it", people(2)).await;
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

    // Nor does a request that is not for such a channel go off without a word.
    olivia.send(json!({ "area": "server", "t": "ask", "server": url,
        "request": { "t": "files_list", "channel": c } }));
    olivia
        .wait("why not", |u| u["frame"]["message"] == "encrypted.stopped")
        .await;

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
    known(&mut mo, "that it is gone", nothing_open).await;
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

    // Taken off the list, what could be read there stays: it may be added
    // again. Who leaves the server takes it along.
    let hers = at_hers.join(server.app.key.id()).join(&olivia.id);
    olivia.send(json!({ "area": "server", "t": "remove", "server": url }));
    olivia.wait("that it is off", |u| u["t"] == "removed").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(hers.join(format!("keys-{c}")).exists());
    let his = at_his.join(server.app.key.id()).join(&mo.id);
    assert!(his.exists());
    mo.send(
        json!({ "area": "server", "t": "act", "server": url, "id": id("bye"),
        "action": { "k": "leave" } }),
    );
    // An identity that is there is not forgotten; one that was removed is, also
    // of a server that is off the list.
    let forget = json!({ "area": "encrypted", "t": "forget_identity", "user": olivia.id });
    olivia.send(forget.clone());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(hers.exists());
    olivia.send(json!({ "area": "server", "t": "identities", "identities": [] }));
    olivia.send(forget);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while his.exists() || hers.exists() {
        assert!(std::time::Instant::now() < until, "it is still there");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn nothing_open(all: &Value) -> bool {
    all["channels"]
        .as_array()
        .is_some_and(|all| !all.iter().any(open))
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
    let told = known(&mut app, "why", |u| u["trouble"].is_string()).await;
    assert_eq!(told["trouble"], "locked");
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
    known(&mut tablet, "the word", |u| {
        u["new"].as_array().is_some_and(|n| n.len() == 1)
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
    tablet.send(json!({ "area": "encrypted", "t": "remove_device", "server": url, "key": key }));
    known(&mut tablet, "the list without it", |u| {
        let all = u["devices"].as_array();
        all.is_some_and(|all| !all.is_empty() && all.iter().all(|d| d["key"] != key.as_str()))
    })
    .await;
    known(&mut anew, "that it was removed", |u| u["out"] == "removed").await;
    say(&anew, url, &c, "no", "a secret");
    let no = anew
        .wait("why not", |u| u["frame"]["ref"] == id("no"))
        .await;
    assert_eq!(no["frame"]["message"], "encrypted.ownGone");
    // Used again it is a new one, and reads what it read.
    anew.send(json!({ "area": "encrypted", "t": "renew", "server": url }));
    known(&mut anew, "a new device", |u| {
        u["out"].is_null()
            && u["devices"][0]["key"].is_string()
            && u["devices"][0]["key"] != key.as_str()
    })
    .await;
    stands(&mut anew, &c, "the phone in again", people(2)).await;
    anew.forget();
    anew.send(json!({ "area": "chat", "t": "open", "server": url, "channel": c }));
    anew.wait("what it read before", |u| {
        u["t"] == "log"
            && u["messages"]
                .as_array()
                .is_some_and(|all| all.iter().any(|m| m["content"] == "written after"))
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
    known(&mut olivia, "that it is gone", nothing_open).await;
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
    // Each of these changes the group or writes under its key, and no more of
    // them than a server takes of one person in all the lives below.
    for n in 0..3 {
        say(
            &app,
            &url,
            &channel,
            &format!("r{round}n{n}n"),
            "from a short life",
        );
        let keepers = match n {
            1 => json!([app.id]),
            _ => json!([app.id, mo]),
        };
        app.send(json!({ "area": "encrypted", "t": "keepers", "server": url,
            "id": id(&format!("k{n}")), "channel": channel, "users": keepers }));
        tokio::time::sleep(Duration::from_millis(70)).await;
    }
    std::future::pending().await
}

/// Ended with the test, also where that fails.
struct Life(std::process::Child);

impl Drop for Life {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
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
        let mut child = Life(
            std::process::Command::new(std::env::current_exe().unwrap())
                .args(["the_app_that_is_ended", "--exact", "--nocapture"])
                .env("SCHATTER_ENDED", how.to_string())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .unwrap(),
        );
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
        child.0.kill().unwrap();
        child.0.wait().unwrap();

        let word = format!("meanwhile{round}");
        say(&mo, url, &c, &word, "written meanwhile");
        let mut back = phone("Olivia", Some(&secret), &hers, KEY);
        back.send(json!({ "area": "server", "t": "add", "address": url }));
        keys.insert(device(&mut back).await);
        let is = stands(&mut back, &c, "her in it", people(2)).await;
        assert!(is["access"]["is"] == "open", "{is}");
        let id_back = format!("back{round}");
        say(&back, url, &c, &id_back, "back again");
        back.wait_within(Duration::from_secs(40), "that it is sent or not", |u| {
            u["t"] == "unsent"
                && (u["messages"] == json!([]) || {
                    let why = &u["messages"][0]["failed"];
                    assert!(why.is_null(), "{why}");
                    false
                })
        })
        .await;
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
        // The server gives two messages a second back to who wrote eight.
        tokio::time::sleep(Duration::from_millis(2500)).await;
    }
    assert_eq!(keys.len(), 1, "it became another device");
}

/// Who removes one identity loses what that one could read, and nothing of
/// another, also of one that did not open this time and is in no list.
#[tokio::test(flavor = "multi_thread")]
async fn forgetting_one_identity_leaves_the_one_that_did_not_open() {
    let dir = tempfile::tempdir().unwrap();
    let (gone, shut) = ("aa".repeat(32), "bb".repeat(32));
    let of = |server: &str, user: &str| dir.path().join(server.repeat(32)).join(user);
    for (server, user) in [("51", &gone), ("52", &gone), ("51", &shut)] {
        std::fs::create_dir_all(of(server, user)).unwrap();
        std::fs::write(of(server, user).join("device"), b"sealed").unwrap();
    }
    let app = phone("Gus", None, dir.path(), KEY);
    app.send(json!({ "area": "encrypted", "t": "forget_identity", "user": gone }));
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while of("51", &gone).exists() || of("52", &gone).exists() {
        assert!(std::time::Instant::now() < until, "it is still there");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(of("51", &shut).join("device").exists());
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let to = to.join(entry.file_name());
        match entry.path().is_dir() {
            true => copy(&entry.path(), &to),
            false => drop(std::fs::copy(entry.path(), to).unwrap()),
        }
    }
}

/// What this phone keeps was copied, and both are at work. The first time the
/// app comes back by itself as a new device. A second time within a day it says
/// that it is none any more, also when it is started again, until its person
/// has it used again.
#[tokio::test(flavor = "multi_thread")]
async fn a_copied_phone_begins_anew_once_and_then_says_so() {
    let server = trial().await;
    let url = &server.url.clone();
    let dirs = tempfile::tempdir().unwrap();
    let at = |name: &str| dirs.path().join(name);
    let (mut olivia, mut mo, c) = two(&server, &at("olivia"), &at("mo")).await;
    let secret = olivia.secret.clone();
    say(&olivia, url, &c, "old", "written before");
    came(&mut mo, "old").await;
    let go = |dir: &Path| {
        let app = phone("Olivia", Some(&secret), dir, KEY);
        app.send(json!({ "area": "server", "t": "add", "address": url }));
        app
    };
    for (round, both) in [(0, true), (1, false)] {
        let key = device(&mut olivia).await;
        drop(olivia);
        // (The engine that was dropped may still be at it for a moment.)
        tokio::time::sleep(Duration::from_millis(1000)).await;
        let other = at(&format!("copy{round}"));
        copy(&at("olivia"), &other);
        olivia = go(&at("olivia"));
        let mut twin = go(&other);
        stands(&mut olivia, &c, "her in it", open).await;
        stands(&mut twin, &c, "the copy in it", open).await;
        let keepers = if both {
            json!([olivia.id, mo.id])
        } else {
            json!([olivia.id])
        };
        let cmd = json!({ "t": "keepers", "channel": c, "users": keepers });
        assert!(press(&mut twin, url, "change", cmd).await.is_null());
        if round == 0 {
            olivia
                .wait("that it is away", |u| {
                    u["t"] == "status" && u["status"] == "offline"
                })
                .await;
        } else {
            known(&mut olivia, "that it is none", |u| u["out"] == "removed").await;
            drop(olivia);
            tokio::time::sleep(Duration::from_millis(1000)).await;
            olivia = go(&at("olivia"));
            known(&mut olivia, "that it still is none", |u| {
                u["out"] == "removed"
            })
            .await;
            say(&olivia, url, &c, "no", "a secret");
            let no = olivia
                .wait("why not", |u| u["frame"]["ref"] == id("no"))
                .await;
            assert_eq!(no["frame"]["message"], "encrypted.ownGone");
            olivia.send(json!({ "area": "encrypted", "t": "renew", "server": url }));
        }
        known(&mut olivia, "a new device", |u| {
            let here = &u["devices"][0]["key"];
            u["out"].is_null() && here.is_string() && here != key.as_str()
        })
        .await;
        stands(&mut olivia, &c, "her in it again", open).await;
        let word = format!("here{round}");
        say(&olivia, url, &c, &word, "here again");
        assert_eq!(came(&mut mo, &word).await["content"], "here again");
        olivia.send(json!({ "area": "chat", "t": "open", "server": url, "channel": c }));
        olivia
            .wait("what was written before", |u| {
                u["t"] == "log"
                    && u["messages"]
                        .as_array()
                        .is_some_and(|all| all.iter().any(|m| m["content"] == "written before"))
            })
            .await;
    }
}
