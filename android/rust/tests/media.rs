//! Pictures and files, from the real server and from one that lies.

mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{App, TestServer, server};
use schatter_core::http::{self, Limits};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream};

/// A picture of one pixel.
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

fn sha(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn read(update: &Value) -> Vec<u8> {
    let path = update["path"]
        .as_str()
        .unwrap_or_else(|| panic!("{update}"));
    std::fs::read(path).unwrap()
}

fn file(server: &str, id: &str, hash: &str) -> Value {
    json!({ "area": "media", "t": "file", "server": server, "id": id, "hash": hash })
}

async fn told(app: &mut App, id: &str) -> Value {
    app.wait(id, |u| u["area"] == "media" && u["id"] == id)
        .await
}

/// Sends a file and a message with it.
async fn send_file(app: &mut App, server: &str, channel: &str, data: &[u8]) -> String {
    let hash = sha(data);
    app.send(
        json!({ "area": "server", "t": "ask", "server": server, "request": {
        "t": "file_begin", "id": "0123456789abcdef", "channel": channel,
        "size": data.len(), "sha256": hash } }),
    );
    let ticket = app
        .wait("ticket", |u| u["frame"]["t"] == "file_ticket")
        .await;
    let url = format!("{}?at=0", ticket["frame"]["url"].as_str().unwrap());
    let limits = Limits::new(1024, Duration::from_secs(5));
    let sent = http::put(server, &url, "application/octet-stream", data, &limits).await;
    assert_eq!(sent.unwrap().status, 201);
    let meta = json!({ "files": [{ "h": hash, "n": "a b.bin", "s": data.len(),
        "m": "application/octet-stream" }] });
    app.send(
        json!({ "area": "chat", "t": "say", "server": server, "channel": channel,
        "content": "", "meta": meta.to_string() }),
    );
    app.wait("message", |u| {
        u["t"] == "came" && u["message"]["files"][0]["h"] == hash.as_str()
    })
    .await;
    hash
}

#[tokio::test(flavor = "multi_thread")]
async fn pictures_and_files_come_from_the_server_and_then_from_the_phone() {
    let server = server().await;
    let url = server.url.clone();
    let mut olivia = App::start("Olivia");
    let general = olivia.join(&server, ("claim", &server.claim)).await;

    olivia.send(json!({ "area": "server", "t": "ask", "server": url,
        "request": { "t": "set_avatar", "data": PNG } }));
    let state = olivia
        .wait("avatar", |u| {
            u["t"] == "state" && u["me"]["avatar"].is_string()
        })
        .await;
    let hash = state["me"]["avatar"].as_str().unwrap();
    olivia.send(json!({ "area": "media", "t": "picture", "server": url,
        "kind": "avatar", "hash": hash }));
    let got = olivia.wait("picture", |u| u["t"] == "picture").await;
    assert_eq!(
        (&got["kind"], &got["hash"]),
        (&json!("avatar"), &json!(hash))
    );
    assert_eq!(sha(&read(&got)), hash);

    let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let hash = send_file(&mut olivia, &url, &general, &data).await;
    olivia.send(file(&url, "one", &hash));
    let first = told(&mut olivia, "one").await;
    assert_eq!(read(&first), data);
    // Its place is made of hashes alone, in the folder of the app.
    let path = PathBuf::from(first["path"].as_str().unwrap());
    assert_eq!(path.file_name().unwrap().to_str(), Some(hash.as_str()));
    let folder = path.parent().unwrap();
    assert_eq!(
        folder.file_name().unwrap().to_str(),
        Some(sha(url.as_bytes()).as_str())
    );

    // What the server does not have is said not to be there.
    olivia.send(file(&url, "none", &"ab".repeat(32)));
    let none = told(&mut olivia, "none").await;
    assert_eq!(none["why"], "core.file.notLoaded");
    assert!(none["path"].is_null());

    // Gone from the list, nothing of the server stays on the phone.
    olivia.send(json!({ "area": "server", "t": "remove", "server": url }));
    olivia.wait("removal", |u| u["t"] == "removed").await;
    for _ in 0..100 {
        if !folder.exists() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the files of the server are still there");
}

// ---------------------------------------------------------- one that lies

type Answers = dyn Fn(&str, usize) -> Vec<u8> + Send + Sync;

/// Stands in front of a real server, so that one can log in, and answers
/// what is asked for beside the WebSocket itself: with what `answer` makes
/// of the path and of how often it was asked before, and then silence, with
/// the connection left open.
struct Liar {
    url: String,
    asked: Arc<Mutex<Vec<String>>>,
    /// Connections open now, and the most there were.
    open: Arc<AtomicUsize>,
    most: Arc<AtomicUsize>,
}

impl Liar {
    async fn before(server: &TestServer, answer: Arc<Answers>) -> Liar {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let liar = Liar {
            url: format!("http://{}", listener.local_addr().unwrap()),
            asked: Arc::default(),
            open: Arc::default(),
            most: Arc::default(),
        };
        let behind = server.url.trim_start_matches("http://").to_owned();
        let (asked, open, most) = (liar.asked.clone(), liar.open.clone(), liar.most.clone());
        tokio::spawn(async move {
            while let Ok((mut io, _)) = listener.accept().await {
                let (behind, answer) = (behind.clone(), answer.clone());
                let (asked, open, most) = (asked.clone(), open.clone(), most.clone());
                tokio::spawn(async move {
                    let mut head = Vec::new();
                    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                        if io.read_buf(&mut head).await.unwrap_or(0) == 0 {
                            return;
                        }
                    }
                    let text = String::from_utf8(head.clone()).unwrap();
                    let path = text.split(' ').nth(1).unwrap().to_owned();
                    if path.starts_with("/ws") {
                        let mut real = TcpStream::connect(behind).await.unwrap();
                        real.write_all(&head).await.unwrap();
                        let _ = copy_bidirectional(&mut io, &mut real).await;
                        return;
                    }
                    most.fetch_max(open.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                    let before = {
                        let mut asked = asked.lock().unwrap();
                        asked.push(path.clone());
                        asked.iter().filter(|p| **p == path).count() - 1
                    };
                    let _ = io.write_all(&answer(&path, before)).await;
                    // Until the client has had enough.
                    let mut rest = Vec::new();
                    let _ = io.read_to_end(&mut rest).await;
                    open.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        liar
    }

    fn times(&self, hash: &str) -> usize {
        let asked = self.asked.lock().unwrap();
        asked.iter().filter(|p| p.contains(hash)).count()
    }
}

fn ok(body: &[u8]) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(body);
    out
}

/// Someone who has logged in through a server that answers so.
async fn lied_to(
    answer: impl Fn(&str, usize) -> Vec<u8> + Send + Sync + 'static,
) -> (App, Liar, TestServer) {
    let mut real = server().await;
    let liar = Liar::before(&real, Arc::new(answer)).await;
    real.url = liar.url.clone();
    let mut app = App::start("Olivia");
    app.join(&real, ("claim", &real.claim)).await;
    (app, liar, real)
}

/// What lies in the cache, by name.
fn kept(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .flat_map(|e| match e.path().is_dir() {
            true => kept(&e.path()),
            false => vec![e.file_name().to_string_lossy().into_owned()],
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_not_what_was_signed_is_not_taken() {
    let good = sha(b"good");
    let hashes: Vec<String> = (0..6u8).map(|i| sha(&[i])).collect();
    let of = hashes.clone();
    let (mut app, liar, _real) = lied_to(move |path, _| {
        let is = |i: usize| path.contains(&of[i]);
        if is(0) {
            ok(b"something else")
        } else if is(1) {
            // Endless, and it does not say so.
            let mut out = b"HTTP/1.1 200 OK\r\n\r\n".to_vec();
            out.resize(3 << 20, b'x');
            out
        } else if is(2) {
            format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", u64::MAX).into_bytes()
        } else if is(3) {
            b"HTTP/1.1 302 Found\r\nLocation: http://example.com/\r\nContent-Length: 0\r\n\r\n"
                .to_vec()
        } else if is(4) {
            b"\x00\xff nonsense\r\n\r\n".to_vec()
        } else if is(5) {
            // The right bytes, said to have failed.
            b"HTTP/1.1 500 No\r\nContent-Length: 1\r\n\r\n\x05".to_vec()
        } else {
            ok(b"good")
        }
    })
    .await;
    let not = ["Signed", "Checked", "Checked", "Loaded", "Loaded", "Loaded"];
    for (hash, not) in hashes.iter().zip(not) {
        let mut cmd = file(&liar.url, hash, hash);
        cmd["thumb"] = json!(true);
        app.send(cmd);
        let got = told(&mut app, hash).await;
        assert!(got["path"].is_null());
        assert_eq!(got["why"], format!("core.file.not{not}"), "{hash}");
        app.send(json!({ "area": "media", "t": "picture", "server": liar.url,
            "kind": "card", "hash": hash }));
        let got = app
            .wait("picture", |u| {
                u["t"] == "picture" && u["hash"] == hash.as_str()
            })
            .await;
        assert!(got["path"].is_null());
    }
    // Longer than its sender signed: not theirs, however it goes on.
    let mut cmd = file(&liar.url, "long", &good);
    cmd["size"] = json!(3);
    app.send(cmd);
    assert_eq!(told(&mut app, "long").await["why"], "core.file.notSigned");
    let mut cmd = file(&liar.url, "huge", &good);
    cmd["size"] = json!(u64::MAX);
    app.send(cmd);
    assert_eq!(told(&mut app, "huge").await["why"], "core.file.notChecked");
    assert_eq!(kept(app.cache()), Vec::<String>::new());

    // It still gives what it is honest about.
    app.send(file(&liar.url, "good", &good));
    assert_eq!(read(&told(&mut app, "good").await), b"good");
    assert_eq!(kept(app.cache()), [good]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_name_that_is_a_path_leads_nowhere() {
    let (mut app, liar, _real) = lied_to(|_, _| ok(b"x")).await;
    let long = "a".repeat(100_000);
    for bad in [
        "",
        "..",
        "../../../etc/passwd",
        "/etc/passwd",
        "a?k=\r\nHost: x",
        &long,
    ] {
        app.send(file(&liar.url, "bad", bad));
        assert_eq!(told(&mut app, "bad").await["why"], "core.file.notLoaded");
        app.send(json!({ "area": "media", "t": "picture", "server": liar.url,
            "kind": "icon", "hash": bad }));
        let got = app.wait("picture", |u| u["t"] == "picture").await;
        assert!(got["path"].is_null());
    }
    // Neither a kind nor a server that is made up.
    let hash = sha(b"x");
    for (server, kind) in [
        (liar.url.as_str(), "../icon"),
        ("http://127.0.0.1:1", "icon"),
    ] {
        app.send(json!({ "area": "media", "t": "picture", "server": server,
            "kind": kind, "hash": hash }));
        let got = app.wait("picture", |u| u["t"] == "picture").await;
        assert!(got["path"].is_null());
    }
    app.send(file("http://127.0.0.1:1", "else", &hash));
    assert_eq!(
        told(&mut app, "else").await["why"],
        "core.conn.notConnected"
    );
    assert!(liar.asked.lock().unwrap().is_empty());
    assert!(kept(app.cache()).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn asked_for_twice_it_is_fetched_once_and_a_failure_is_remembered() {
    let good = sha(b"good");
    let of = good.clone();
    let (mut app, liar, _real) = lied_to(move |path, before| match path.contains(&of) {
        // Slowed down twice, as a server does with many at once.
        true if before < 2 => {
            b"HTTP/1.1 429 Too Many\r\nRetry-After: 1\r\nContent-Length: 0\r\n\r\n".to_vec()
        }
        true => ok(b"good"),
        false => ok(b"bad"),
    })
    .await;
    for id in ["a", "b", "c"] {
        app.send(file(&liar.url, id, &good));
    }
    for id in ["a", "b", "c"] {
        assert_eq!(read(&told(&mut app, id).await), b"good");
    }
    assert_eq!(liar.times(&good), 3);
    app.send(file(&liar.url, "d", &good));
    assert_eq!(read(&told(&mut app, "d").await), b"good");
    assert_eq!(liar.times(&good), 3);

    let bad = sha(b"never");
    let mut cmd = file(&liar.url, "thumb", &bad);
    cmd["thumb"] = json!(true);
    for _ in 0..3 {
        app.send(cmd.clone());
        let got = told(&mut app, "thumb").await;
        assert_eq!(got["why"], "core.file.notSigned");
    }
    assert_eq!(liar.times(&bad), 1);
    // The person asks for a file again by hand: tried again.
    for _ in 0..2 {
        app.send(file(&liar.url, "file", &bad));
        told(&mut app, "file").await;
    }
    assert_eq!(liar.times(&bad), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_server_holds_up_only_itself_and_can_be_left() {
    let (mut app, slow, _real) =
        lied_to(|_, _| b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nx".to_vec()).await;
    let other = server().await;
    app.join(&other, ("claim", &other.claim)).await;

    // More than may wait: the last are refused at once, not queued.
    for i in 0..140u8 {
        app.send(file(&slow.url, &format!("slow{i}"), &sha(&[i])));
    }
    assert_eq!(
        told(&mut app, "slow139").await["why"],
        "core.file.notLoaded"
    );
    // The other server answers meanwhile.
    app.send(file(&other.url, "other", &sha(b"x")));
    assert_eq!(told(&mut app, "other").await["why"], "core.file.notLoaded");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(slow.most.load(Ordering::SeqCst), 2);

    // Cancelled, the connections end and nothing half stays. Those that wait
    // go first: a place that is free before is rightly the next one's.
    let asked = slow.asked.lock().unwrap().clone();
    let waits = |i: &u8| !asked.iter().any(|path| path.contains(&sha(&[*i])));
    let (waiting, running): (Vec<u8>, Vec<u8>) = (0..140).partition(waits);
    assert_eq!(running.len(), 2);
    for i in waiting.into_iter().chain(running) {
        app.send(json!({ "area": "media", "t": "cancel", "id": format!("slow{i}") }));
    }
    for _ in 0..100 {
        if slow.open.load(Ordering::SeqCst) == 0 && kept(app.cache()).is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(slow.open.load(Ordering::SeqCst), 0);
    assert!(kept(app.cache()).is_empty());
    // None that was cancelled while it waited is asked for.
    assert_eq!(*slow.asked.lock().unwrap(), asked);
}
