//! The soundboard against a real server, and against one that hands out
//! whatever it likes.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::{App, server};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const FRAME: usize = schatter_android::voice::FRAME;

/// A WAV of 440 Hz, mono, 16 bits, at 48 kHz.
fn wav(samples: u32) -> Vec<u8> {
    let mut out = b"RIFF".to_vec();
    out.extend((36 + samples * 2).to_le_bytes());
    out.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    out.extend(48_000u32.to_le_bytes());
    out.extend(96_000u32.to_le_bytes());
    out.extend(b"\x02\0\x10\0data");
    out.extend((samples * 2).to_le_bytes());
    for i in 0..samples {
        let s = (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 16_000.0;
        out.extend((s as i16).to_le_bytes());
    }
    out
}

fn hash(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn base64(data: &[u8]) -> String {
    let mut out = schatter_proto::base64url(data)
        .replace('-', "+")
        .replace('_', "/");
    while !out.len().is_multiple_of(4) {
        out.push('=');
    }
    out
}

/// What is sent and what is heard in the next 20 ms, as their peaks.
fn moment(app: &App) -> (f32, f32) {
    let peak = |s: &[f32]| s.iter().fold(0f32, |m, s| m.max(s.abs()));
    let (mut mic, mut ear) = ([0f32; FRAME], [0f32; FRAME * 2]);
    app.engine.sound.board.send(&mut mic);
    app.engine.sound.speaker(&mut ear);
    (peak(&mic), peak(&ear))
}

/// Waits for word of what plays: a key, or null for nothing.
async fn playing(app: &mut App, key: Value) {
    app.wait(&format!("playing {key}"), |u| {
        u["area"] == "sounds" && u["t"] == "playing" && u["key"] == key
    })
    .await;
}

async fn failed(app: &mut App, key: &str) {
    playing(app, Value::Null).await;
    app.wait(&format!("failure of {key}"), |u| {
        u["area"] == "sounds" && u["t"] == "failed" && u["key"] == key
    })
    .await;
    assert_eq!(moment(app), (0.0, 0.0), "{key}");
}

/// Waits until the sound that was asked for is there to be sent.
async fn begun(app: &App) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !app.engine.sound.board.sending() {
        assert!(std::time::Instant::now() < until, "nothing plays");
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sound_of_the_server_is_added_played_and_stopped() {
    let server = server().await;
    let url = server.url.clone();
    let mut olivia = App::start("Olivia");
    olivia.join(&server, ("claim", &server.claim)).await;

    // Added as the app adds it: a request, answered by everything anew.
    let ask =
        |request: Value| json!({ "area": "server", "t": "ask", "server": url, "request": request });
    let file = wav(48_000);
    olivia.send(ask(
        json!({ "t": "sound_add", "name": "Horn", "color": "#b4553d",
        "role": "member", "data": base64(&file) }),
    ));
    let online = olivia
        .wait("the sound", |u| u["soundboard"]["sounds"][0].is_object())
        .await;
    let sound = &online["soundboard"]["sounds"][0];
    assert_eq!(sound["name"], "Horn");
    assert_eq!(sound["file"], hash(&file).as_str());

    let play = |key: &str, volume: f32| {
        json!({ "area": "sounds", "t": "play", "key": key, "server": url,
            "file": sound["file"], "volume": volume })
    };
    assert_eq!(moment(&olivia), (0.0, 0.0));
    olivia.send(play("horn", 0.5));
    playing(&mut olivia, json!("horn")).await;
    begun(&olivia).await;
    let (sent, heard) = moment(&olivia);
    assert!((0.2..0.3).contains(&sent), "{sent}");
    assert!((0.2..0.3).contains(&heard), "{heard}");

    // Louder at once, and the same one again stops it.
    olivia.send(json!({ "area": "sounds", "t": "volume", "volume": 1.0 }));
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(moment(&olivia).0 > 0.4);
    olivia.send(play("horn", 1.0));
    playing(&mut olivia, Value::Null).await;
    assert_eq!(moment(&olivia), (0.0, 0.0));

    // By name, or because it is gone.
    olivia.send(play("horn", 1.0));
    playing(&mut olivia, json!("horn")).await;
    olivia.send(json!({ "area": "sounds", "t": "stop" }));
    playing(&mut olivia, Value::Null).await;
    olivia.send(play("horn", 1.0));
    playing(&mut olivia, json!("horn")).await;
    olivia.send(json!({ "area": "sounds", "t": "forget", "key": "horn" }));
    playing(&mut olivia, Value::Null).await;

    // Renamed and taken away again.
    olivia.send(ask(
        json!({ "t": "sound_update", "id": sound["id"], "name": "Fog horn",
        "color": "#44689c", "role": "mod" }),
    ));
    let online = olivia
        .wait("the new name", |u| {
            u["soundboard"]["sounds"][0]["name"] == "Fog horn"
        })
        .await;
    assert_eq!(online["soundboard"]["sounds"][0]["role"], "mod");
    olivia.send(ask(json!({ "t": "sound_delete", "id": sound["id"] })));
    olivia
        .wait("its end", |u| {
            u["t"] == "online" && u["soundboard"]["sounds"].as_array().unwrap().is_empty()
        })
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sound_ends_by_itself_and_another_takes_its_place() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name).display().to_string();
    std::fs::write(path("short"), wav(4_800)).unwrap();
    std::fs::write(path("long"), wav(480_000)).unwrap();
    std::fs::write(path("text"), "not a sound").unwrap();
    std::fs::write(path("large"), vec![0; schatter_sound::MAX_BYTES + 1]).unwrap();
    let mut gus = App::start("Gus");
    let play = |name: &str| {
        json!({ "area": "sounds", "t": "play", "key": name,
        "path": path(name), "volume": 1.0 })
    };

    // Nobody fetches it here: it ends all the same.
    gus.send(play("short"));
    playing(&mut gus, json!("short")).await;
    playing(&mut gus, Value::Null).await;
    assert_eq!(moment(&gus), (0.0, 0.0));

    gus.send(play("long"));
    gus.send(play("short"));
    playing(&mut gus, json!("short")).await;
    playing(&mut gus, Value::Null).await;
    // Only the second one ended: the first was overtaken without a word.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(moment(&gus), (0.0, 0.0));

    for bad in ["text", "large", "missing"] {
        gus.send(play(bad));
        playing(&mut gus, json!(bad)).await;
        failed(&mut gus, bad).await;
    }
    // Neither a server's nor one's own.
    gus.send(json!({ "area": "sounds", "t": "play", "key": "none", "volume": 1.0 }));
    failed(&mut gus, "none").await;
}

/// Answers every request for a file with what stands under its hash.
async fn liar(files: Vec<(String, Vec<u8>)>, asked: Arc<AtomicUsize>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let files = Arc::new(files);
    tokio::spawn(async move {
        while let Ok((mut io, _)) = listener.accept().await {
            let (files, asked) = (files.clone(), asked.clone());
            tokio::spawn(async move {
                let mut head = vec![0; 4096];
                let n = io.read(&mut head).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&head[..n]).into_owned();
                let Some(path) = head
                    .split(' ')
                    .nth(1)
                    .and_then(|p| p.strip_prefix("/api/file/"))
                else {
                    return;
                };
                asked.fetch_add(1, Ordering::Relaxed);
                match files.iter().find(|(hash, _)| hash == path) {
                    Some((_, body)) if !body.is_empty() => {
                        let head =
                            format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
                        let _ = io.write_all(head.as_bytes()).await;
                        let _ = io.write_all(body).await;
                    }
                    // Without a length, and without an end.
                    Some(_) => {
                        let _ = io.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await;
                        while io.write_all(&[7; 65_536]).await.is_ok() {}
                    }
                    None => {
                        let _ = io.write_all(b"HTTP/1.1 404 Not Found\r\n\r\n").await;
                    }
                }
            });
        }
    });
    url
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_lying_server_hands_out_as_a_sound_is_not_played() {
    const SOUNDS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../native/tests/sounds");
    let good = wav(48_000);
    let bomb = std::fs::read(format!("{SOUNDS}/lpcm-v2-fpp-max.mp4")).unwrap();
    let wide = std::fs::read(format!("{SOUNDS}/lpcm-v2-u8-26ch.mp4")).unwrap();
    let cut = good[..40].to_vec();
    let named = |body: &[u8]| (hash(body), body.to_vec());
    let files = vec![
        named(&good),
        // A sound, but not the one its name says.
        ("11".repeat(32), good.clone()),
        // What it says it is, and no sound; what asks a decoder for 64 GiB.
        named(b"<html>not a sound</html>"),
        named(&bomb),
        named(&wide),
        named(&cut),
        // More than a sound may be, without an end.
        ("22".repeat(32), Vec::new()),
    ];
    let names: Vec<String> = files.iter().map(|(hash, _)| hash.clone()).collect();
    let asked = Arc::new(AtomicUsize::new(0));
    let url = liar(files, asked.clone()).await;
    let mut gus = App::start("Gus");
    // It need not let anyone in: it is in the list.
    gus.send(json!({ "area": "server", "t": "add", "address": url }));
    let play = |server: &str, file: &str| {
        json!({ "area": "sounds", "t": "play", "key": file, "server": server,
            "file": file, "volume": 1.0 })
    };
    for file in names[1..].iter().chain([&"33".repeat(32)]) {
        gus.send(play(&url, file));
        failed(&mut gus, file).await;
    }
    let before = asked.load(Ordering::Relaxed);
    assert_eq!(before, 7);
    // No hash, and a server that is not in the list: nobody is asked.
    for file in ["../../etc/passwd", "", &"AB".repeat(32), "33"] {
        gus.send(play(&url, file));
        failed(&mut gus, file).await;
    }
    gus.send(play("http://127.0.0.1:1", &names[0]));
    failed(&mut gus, &names[0]).await;
    assert_eq!(asked.load(Ordering::Relaxed), before);

    // And the honest one still plays; the second time without asking.
    for _ in 0..2 {
        gus.send(play(&url, &names[0]));
        playing(&mut gus, json!(names[0])).await;
        begun(&gus).await;
        assert!(moment(&gus).0 > 0.4);
        gus.send(json!({ "area": "sounds", "t": "stop" }));
        playing(&mut gus, Value::Null).await;
    }
    assert_eq!(asked.load(Ordering::Relaxed), before + 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tone_is_heard_and_not_sent() {
    let gus = App::start("Gus");
    gus.send(json!({ "area": "sounds", "t": "tone", "tone": "join", "volume": 1.0 }));
    let mut loudest = 0f32;
    for _ in 0..50 {
        let (sent, heard) = moment(&gus);
        assert_eq!(sent, 0.0);
        loudest = loudest.max(heard);
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert!(loudest > 0.4, "{loudest}");
    // For when there is no call: 0.16 s of 16 bits.
    let pcm = schatter_android::sounds::tone("join", "0.6");
    assert_eq!(
        pcm["pcm"].as_str().unwrap().len(),
        (7_680 * 2 * 4usize).div_ceil(3)
    );
    assert!(schatter_android::sounds::tone("nothing", "1").is_null());
}
