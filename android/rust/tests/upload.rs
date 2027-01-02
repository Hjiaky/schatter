//! Files sent to a real server, over a line that breaks where a test says so.

mod common;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{App, TestServer, server, server_with};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;

/// What becomes of the next piece of an upload.
#[derive(Clone, Copy, PartialEq)]
enum Fate {
    Pass,
    /// It breaks off on the way in.
    Cut,
    /// It arrives, and its answer is lost.
    Unanswered,
    /// Every connection breaks, the WebSocket too.
    CutAll,
    /// Nothing more is heard of it.
    Hang,
}

/// Stands between the app and a server.
struct Line {
    url: String,
    fates: Arc<Mutex<VecDeque<Fate>>>,
}

async fn line(server: &TestServer) -> Line {
    let to = server.url.strip_prefix("http://").unwrap().to_owned();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let fates = Arc::new(Mutex::new(VecDeque::new()));
    let (all, _) = broadcast::channel::<()>(4);
    let plan = fates.clone();
    tokio::spawn(async move {
        while let Ok((mut from, _)) = listener.accept().await {
            let (to, plan, all) = (to.clone(), plan.clone(), all.clone());
            tokio::spawn(async move {
                let mut cut = all.subscribe();
                let mut first = vec![0; 16 * 1024];
                let n = from.read(&mut first).await.unwrap_or(0);
                let mut server = TcpStream::connect(to).await.unwrap();
                let fate = match first.starts_with(b"PUT ") {
                    true => plan.lock().unwrap().pop_front().unwrap_or(Fate::Pass),
                    false => Fate::Pass,
                };
                if fate == Fate::CutAll {
                    let _ = all.send(());
                    return;
                }
                server.write_all(&first[..n]).await.unwrap();
                match fate {
                    Fate::Cut => return,
                    Fate::Hang => return std::future::pending().await,
                    Fate::Unanswered => {
                        let (mut from, _keep) = from.split();
                        let (mut answer, mut server) = server.split();
                        let pass = tokio::io::copy(&mut from, &mut server);
                        let mut heard = [0; 1];
                        tokio::select! {
                            _ = pass => {}
                            _ = answer.read(&mut heard) => {}
                        }
                        return;
                    }
                    _ => {}
                }
                tokio::select! {
                    _ = copy_bidirectional(&mut from, &mut server) => {}
                    _ = cut.recv() => {}
                }
            });
        }
    });
    Line { url, fates }
}

impl Line {
    fn plan(&self, fates: &[Fate]) {
        self.fates.lock().unwrap().extend(fates);
    }

    /// As [`App::join`], over this line.
    async fn join(&self, app: &mut App, server: &TestServer) -> String {
        let over = TestServer {
            url: self.url.clone(),
            claim: server.claim.clone(),
            app: server.app.clone(),
            dir: tempfile::tempdir().unwrap(),
        };
        app.join(&over, ("claim", &over.claim)).await
    }
}

/// Bytes that are not the same twice.
fn noise(len: usize, seed: u64) -> Vec<u8> {
    let mut x = seed | 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 32) as u8
        })
        .collect()
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn start(app: &App, url: &str, channel: &str, id: &str, path: &Path) {
    app.send(
        json!({ "area": "upload", "t": "start", "server": url, "channel": channel,
        "id": id, "path": path, "strip": true }),
    );
}

async fn end(app: &mut App, id: &str) -> Value {
    app.wait(id, |u| {
        u["area"] == "upload" && u["id"] == id && (u["t"] == "done" || u["t"] == "failed")
    })
    .await
}

/// What the server keeps under `hash`.
fn kept(server: &TestServer, hash: &str) -> Vec<u8> {
    let files = server.dir.path().join("files");
    std::fs::read(files.join(&hash[..2]).join(hash)).unwrap()
}

/// Waits until the server holds nothing of an upload that did not end.
async fn nothing_left(server: &TestServer) {
    let tmp = server.dir.path().join("files/tmp");
    for _ in 0..100 {
        if std::fs::read_dir(&tmp).unwrap().next().is_none() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("something of an upload is left");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_large_file_arrives_whole_and_goes_into_a_message() {
    let server = server().await;
    let url = server.url.clone();
    let mut olivia = App::start("Olivia");
    let general = olivia.join(&server, ("claim", &server.claim)).await;
    let dir = tempfile::tempdir().unwrap();
    let bytes = noise(5_000_001, 1);
    let path = write(dir.path(), "film.bin", &bytes);
    let mut small = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x04\0\0\0\x03\x08\x02\0\0\0".to_vec();
    small.resize(3000, 1);
    let thumb = write(dir.path(), "thumb", &small);
    olivia.send(
        json!({ "area": "upload", "t": "start", "server": url, "channel": general,
        "id": "a", "path": path, "thumb": thumb }),
    );
    let done = end(&mut olivia, "a").await;
    assert_eq!(done["t"], "done", "{done}");
    assert_eq!(done["size"], 5_000_001);
    let (hash, t) = (
        done["hash"].as_str().unwrap(),
        done["thumb"].as_str().unwrap(),
    );
    assert!(kept(&server, hash) == bytes && kept(&server, t) == small);

    // Told on the way, never backwards, and the thumbnail is part of it.
    let mut last = 0;
    while last < 5_003_001 {
        let p = olivia.wait("progress", |u| u["t"] == "progress").await;
        assert_eq!(p["size"], 5_003_001);
        assert!(p["sent"].as_u64().unwrap() > last);
        last = p["sent"].as_u64().unwrap();
    }

    olivia.send(json!({ "area": "chat", "t": "open", "server": url, "channel": general }));
    let meta = json!({ "files": [{ "h": hash, "n": "film.bin", "s": 5_000_001,
        "m": "application/octet-stream", "w": 4, "ht": 3, "t": t }] });
    olivia.send(
        json!({ "area": "chat", "t": "say", "server": url, "channel": general,
        "content": "", "meta": meta.to_string() }),
    );
    let log = olivia
        .wait("message", |u| {
            u["t"] == "log" && u["messages"][0]["files"][0]["h"] == hash
        })
        .await;
    assert_eq!(log["messages"][0]["verified"], true);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_photo_goes_without_its_place() {
    let server = server().await;
    let url = server.url.clone();
    let mut olivia = App::start("Olivia");
    let general = olivia.join(&server, ("claim", &server.claim)).await;
    let dir = tempfile::tempdir().unwrap();
    let mut photo = b"\xff\xd8\xff\xe1\0\x11http://GPS N 53\xff\xda\0\x03\x01pixels".to_vec();
    photo.extend_from_slice(b"\xff\x00more\xff\xd9behind it a film with GPS");
    let path = write(dir.path(), "photo.jpg", &photo);
    start(&olivia, &url, &general, "a", &path);
    let done = end(&mut olivia, "a").await;
    let sent = kept(&server, done["hash"].as_str().unwrap());
    assert_eq!(
        sent,
        b"\xff\xd8\xff\xda\0\x03\x01pixels\xff\x00more\xff\xd9"
    );
    assert_eq!(done["size"], sent.len());
    // What was made for it is gone; the app's copy is the app's.
    let left: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
    assert_eq!(left.len(), 1);
    assert_eq!(std::fs::read(&path).unwrap(), photo);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_broken_line_does_not_lose_an_upload() {
    let server = server().await;
    let line = line(&server).await;
    let mut olivia = App::start("Olivia");
    let general = line.join(&mut olivia, &server).await;
    let dir = tempfile::tempdir().unwrap();

    // A piece breaks off, another arrives without a word: the server says where it is.
    let bytes = noise(2_000_000, 3);
    let path = write(dir.path(), "one", &bytes);
    line.plan(&[Fate::Pass, Fate::Cut, Fate::Unanswered]);
    start(&olivia, &line.url, &general, "one", &path);
    let done = end(&mut olivia, "one").await;
    assert_eq!(done["t"], "done", "{done}");
    assert!(kept(&server, done["hash"].as_str().unwrap()) == bytes);

    // Everything breaks: the server lets go of the upload, and it is begun
    // anew over the next connection.
    let bytes = noise(2_000_000, 4);
    let path = write(dir.path(), "two", &bytes);
    line.plan(&[Fate::Pass, Fate::Pass, Fate::CutAll]);
    start(&olivia, &line.url, &general, "two", &path);
    let done = end(&mut olivia, "two").await;
    assert_eq!(done["t"], "done", "{done}");
    assert!(kept(&server, done["hash"].as_str().unwrap()) == bytes);
    nothing_left(&server).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_upload_leaves_nothing_and_gives_its_turn_back() {
    let server = server().await;
    let line = line(&server).await;
    let mut olivia = App::start("Olivia");
    let general = line.join(&mut olivia, &server).await;
    let dir = tempfile::tempdir().unwrap();
    // More than the server has tickets for: two run, the rest wait.
    line.plan(&[Fate::Pass, Fate::Pass, Fate::Hang, Fate::Hang]);
    for i in 0..6 {
        let path = write(dir.path(), &format!("{i}"), &noise(2_000_000, 10 + i));
        start(&olivia, &line.url, &general, &format!("up{i}"), &path);
    }
    for _ in 0..2 {
        olivia.wait("progress", |u| u["t"] == "progress").await;
    }
    for i in 0..6 {
        olivia.send(json!({ "area": "upload", "t": "cancel", "id": format!("up{i}") }));
    }
    nothing_left(&server).await;
    line.fates.lock().unwrap().clear();
    // All four tickets are there again.
    for i in 0..4 {
        let path = write(dir.path(), &format!("again{i}"), &noise(600_000, 20 + i));
        start(&olivia, &line.url, &general, &format!("again{i}"), &path);
    }
    for i in 0..4 {
        let id = format!("again{i}");
        // Nothing is said of the cancelled ones.
        let ended = olivia
            .wait("end", |u| u["t"] == "done" || u["t"] == "failed")
            .await;
        assert_eq!(ended["t"], "done", "{id}: {ended}");
        assert!(ended["id"].as_str().unwrap().starts_with("again"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_server_does_not_take_is_said() {
    let server = server_with(&["--max-upload-mb=3", "--storage-member-mb=1"]).await;
    let url = server.url.clone();
    let mut olivia = App::start("Olivia");
    let general = olivia.join(&server, ("claim", &server.claim)).await;
    let dir = tempfile::tempdir().unwrap();
    let why = async |app: &mut App, channel: &str, id: &str, path: &Path| {
        start(app, &url, channel, id, path);
        end(app, id).await
    };
    let large = write(dir.path(), "large", &noise(3_000_001, 5));
    let said = why(&mut olivia, &general, "a", &large).await;
    assert_eq!(said["why"], "core.file.tooLarge");
    assert_eq!(said["values"]["limit"], "3");
    let empty = write(dir.path(), "empty", b"");
    let said = why(&mut olivia, &general, "b", &empty).await;
    assert_eq!(said["why"], "core.file.empty");
    let said = why(&mut olivia, &general, "c", &dir.path().join("none")).await;
    assert_eq!(said["why"], "chat.upload.failed");
    // The member's share is full, and what is no channel is none: the server's own words.
    let share = write(dir.path(), "share", &noise(1_500_000, 6));
    let said = why(&mut olivia, &general, "d", &share).await;
    assert!(
        said["why"]
            .as_str()
            .unwrap()
            .contains("as much as one member may"),
        "{said}"
    );
    let small = write(dir.path(), "small", b"small");
    let said = why(&mut olivia, &"0".repeat(24), "e", &small).await;
    assert_eq!(said["t"], "failed");
    assert!(!said["why"].as_str().unwrap().is_empty());
    // An encrypted channel takes no files yet, and nothing waits for it.
    let said = why(&mut olivia, &"0".repeat(32), "g", &small).await;
    assert_eq!(said["why"], "encrypted.noFiles");
    // And after all that one goes through.
    assert_eq!(why(&mut olivia, &general, "f", &small).await["t"], "done");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_without_uploads_is_not_asked() {
    let server = server_with(&["--no-uploads"]).await;
    let mut olivia = App::start("Olivia");
    let general = olivia.join(&server, ("claim", &server.claim)).await;
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "small", b"small");
    start(&olivia, &server.url, &general, "a", &path);
    let said = end(&mut olivia, "a").await;
    assert_eq!(said["why"], "core.file.noUploads");
}
