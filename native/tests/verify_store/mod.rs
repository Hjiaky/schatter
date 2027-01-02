//! Verification 04 (docs/review/verify-04-native-store.md): R12-1, R12-2
//! and R12-4 of docs/review/12-native-net.md, reproduced against the real
//! `net` thread and `Store`.
//!
//! `native/` has no library target, so these cannot be an integration
//! test: `src/main.rs` includes this file under `cfg(test)`. Each test
//! asserts what should hold; fix-08 fixed them all, so they run with
//! `cargo test`:
//!
//! ```text
//! cargo test --bin schatter-native verify_store -- --nocapture
//! ```

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clap::Parser;
use schatter_gate::Settings;
use schatter_server::config::Config;
use tokio::sync::mpsc;

use crate::fetch::{Progress, Upload};
use crate::net::{Cmd, ConnStatus, Update, started};
use crate::stage::Stage;
use crate::store::{Saved, Store};

fn scratch(what: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("schatter-verify04-{what}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A real server with its data in `dir`, and the claim token.
async fn server(dir: &std::path::Path, extra: &[&str]) -> (String, Option<String>) {
    let mut args = vec![
        "schatter".to_owned(),
        "--listen=127.0.0.1:0".to_owned(),
        "--voice-port=0".to_owned(),
        "--voice-ip=127.0.0.1".to_owned(),
        format!("--data-dir={}", dir.display()),
        "--guest-mode=off".to_owned(),
    ];
    args.extend(extra.iter().map(|s| (*s).to_owned()));
    let server = schatter_server::Server::bind(Config::parse_from(args))
        .await
        .unwrap();
    let url = format!("http://{}", server.addr);
    let claim = server.claim_token.clone();
    tokio::spawn(async move {
        let _ = server.serve(std::future::pending::<()>()).await;
    });
    (url, claim)
}

async fn until<T>(
    updates: &mut mpsc::Receiver<Update>,
    what: &str,
    secs: u64,
    mut pick: impl FnMut(Update) -> Option<T>,
) -> Option<T> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(left, updates.recv()).await {
            Ok(Some(update)) => {
                if let Some(found) = pick(update) {
                    return Some(found);
                }
            }
            _ => {
                eprintln!("never came: {what}");
                return None;
            }
        }
    }
}

async fn online(
    updates: &mut mpsc::Receiver<Update>,
    want: &str,
) -> Option<Box<schatter_core::wire::Ready>> {
    until(updates, &format!("{want} online"), 20, |u| match u {
        Update::Online { server, ready } if server == want => Some(ready),
        _ => None,
    })
    .await
}

fn worker(store: &Arc<Store>) -> (mpsc::UnboundedSender<Cmd>, mpsc::Receiver<Update>) {
    let identity = store.identity("Mo").unwrap();
    // SAFETY: every test of this binary that sets it sets it to this.
    unsafe { std::env::set_var("SCHATTER_AUDIO", "null") };
    started(
        identity,
        store.clone(),
        Stage::default(),
        crate::film::Players::default(),
        Settings::default(),
        false,
    )
}

fn connect(cmds: &mpsc::UnboundedSender<Cmd>, address: &str, claim: Option<String>) {
    cmds.send(Cmd::Connect {
        address: address.to_owned(),
        invite: None,
        claim,
        who: None,
    })
    .unwrap();
}

// ------------------------------------------------------------------ R12-1

/// A server whose `ready` names it with 300 KiB. The operator of a server
/// decides what its stored name is; the honest server's own checks on a
/// rename are not in the way of one that is not honest, so the name is put
/// into its database before it starts.
#[tokio::test(flavor = "multi_thread")]
async fn r12_1_a_long_server_name_does_not_lock_out_every_server() {
    let dir = scratch("r12-1");
    let (honest, honest_claim) = server(&dir.join("honest"), &[]).await;
    let hostile_dir = dir.join("hostile");
    std::fs::create_dir_all(&hostile_dir).unwrap();
    {
        let db = schatter_server::db::Db::open(&hostile_dir.join("schatter.db")).unwrap();
        db.set_meta("server_name", &"N".repeat(300 * 1024)).unwrap();
    }
    let (hostile, hostile_claim) = server(&hostile_dir, &[]).await;
    let me = dir.join("me");

    // First run: the honest server, then once the hostile one.
    let honest_id;
    {
        let store = Arc::new(Store::at(&me).unwrap());
        let (cmds, mut updates) = worker(&store);
        connect(&cmds, &honest, honest_claim);
        let ready = online(&mut updates, &honest).await.expect("honest online");
        honest_id = ready.server.id.clone();
        connect(&cmds, &hostile, hostile_claim);
        // The core refuses a `ready` whose server name is over
        // `wire::MAX_NAME` (fix-07), so this server never comes online and
        // nothing of it is kept. What follows still has to hold.
        assert!(
            online(&mut updates, &hostile).await.is_none(),
            "a server name over MAX_NAME was let through"
        );
        drop(cmds);
        drop(updates);
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let file = me.join("server.json");
    let text = std::fs::read_to_string(&file).unwrap();
    eprintln!(
        "R12-1: server.json after the first run: {} bytes (MAX_FILE is {}); honest key in it: {}",
        text.len(),
        256 * 1024,
        text.contains(&honest_id)
    );

    // Second run, as a new start of the program.
    let store = Arc::new(Store::at(&me).unwrap());
    eprintln!("R12-1: second start: list() = {:?}", store.list());
    eprintln!("R12-1: second start: active() = {:?}", store.active());
    eprintln!(
        "R12-1: second start: pin(honest) = {:?}",
        store.pin(&honest)
    );
    let (cmds, mut updates) = worker(&store);
    connect(&cmds, &honest, None);
    let status = until(&mut updates, "honest status", 20, |u| match u {
        Update::Online { server, .. } if server == honest => Some("online".to_owned()),
        Update::Status {
            server,
            status: ConnStatus::Failed { why, .. },
        } if server == honest => Some(format!("failed: {why}")),
        _ => None,
    })
    .await;
    eprintln!("R12-1: second start: connecting to the honest server: {status:?}");
    let after = std::fs::read_to_string(&file).unwrap();
    eprintln!(
        "R12-1: server.json after the second run: {} bytes, honest key still in it: {}",
        after.len(),
        after.contains(&honest_id)
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        status.as_deref(),
        Some("online"),
        "the honest server is refused"
    );
}

/// The store alone: a name of 1 MiB saved, then the other servers.
#[test]
fn r12_1_store_saves_what_it_cannot_read_back() {
    let dir = scratch("r12-1-store");
    let store = Store::at(&dir).unwrap();
    let a = Saved {
        address: "https://a.example.org".into(),
        server_id: "a".repeat(64),
        name: "A".into(),
        by_key: false,
    };
    let b = Saved {
        address: "https://b.example.org".into(),
        server_id: "b".repeat(64),
        name: "B".repeat(1 << 20),
        by_key: false,
    };
    store.save_server(&a).unwrap();
    let saved = store.save_server(&b);
    eprintln!("R12-1 store: save_server(1 MiB name) = {saved:?}");
    eprintln!("R12-1 store: list() = {:?}", store.list().len());
    eprintln!("R12-1 store: pin(a) = {:?}", store.pin(&a.address));
    eprintln!(
        "R12-1 store: save_server(a) again = {:?}",
        store.save_server(&a)
    );
    // fix-08: read before the directory is removed, not after.
    let pinned = store.pin(&a.address);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(pinned, Ok(Some(a.server_id.clone())));
}

// ------------------------------------------------------------------ R12-2

/// A proxy in front of a real server that sends every `file_ticket` frame
/// `copies` times, and holds every `PUT` (counting them) so that each
/// upload task stays alive with what it holds.
struct Proxy {
    addr: String,
    puts: Arc<AtomicUsize>,
}

fn proxy(upstream: &str, copies: usize) -> Proxy {
    let upstream = upstream.trim_start_matches("http://").to_owned();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = format!("http://{}", listener.local_addr().unwrap());
    let puts = Arc::new(AtomicUsize::new(0));
    let held: Arc<Mutex<Vec<TcpStream>>> = Arc::default();
    let counted = puts.clone();
    std::thread::spawn(move || {
        for client in listener.incoming().flatten() {
            let (upstream, puts, held) = (upstream.clone(), counted.clone(), held.clone());
            std::thread::spawn(move || {
                let _ = relay(client, &upstream, copies, &puts, &held);
            });
        }
    });
    Proxy { addr, puts }
}

fn head(stream: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte)? == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        head.push(byte[0]);
    }
    Ok(head)
}

fn relay(
    mut client: TcpStream,
    upstream: &str,
    copies: usize,
    puts: &AtomicUsize,
    held: &Mutex<Vec<TcpStream>>,
) -> std::io::Result<()> {
    let request = head(&mut client)?;
    if request.starts_with(b"PUT /api/upload/") {
        puts.fetch_add(1, Ordering::SeqCst);
        held.lock().unwrap().push(client);
        return Ok(());
    }
    let websocket = String::from_utf8_lossy(&request)
        .to_ascii_lowercase()
        .contains("upgrade: websocket");
    let mut server = TcpStream::connect(upstream)?;
    server.write_all(&request)?;
    let (mut c_in, mut s_out) = (client.try_clone()?, server.try_clone()?);
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut c_in, &mut s_out);
    });
    if !websocket {
        let _ = std::io::copy(&mut server, &mut client);
        return Ok(());
    }
    let response = head(&mut server)?;
    client.write_all(&response)?;
    loop {
        let mut frame = vec![0u8; 2];
        server.read_exact(&mut frame)?;
        let masked = frame[1] & 0x80 != 0;
        let mut len = u64::from(frame[1] & 0x7f);
        if len == 126 {
            let mut ext = [0u8; 2];
            server.read_exact(&mut ext)?;
            frame.extend_from_slice(&ext);
            len = u64::from(u16::from_be_bytes(ext));
        } else if len == 127 {
            let mut ext = [0u8; 8];
            server.read_exact(&mut ext)?;
            frame.extend_from_slice(&ext);
            len = u64::from_be_bytes(ext);
        }
        if masked {
            let mut mask = [0u8; 4];
            server.read_exact(&mut mask)?;
            frame.extend_from_slice(&mask);
        }
        let start = frame.len();
        frame.resize(start + len as usize, 0);
        server.read_exact(&mut frame[start..])?;
        let text = frame[0] & 0x0f == 1;
        let ticket = text && frame[start..].windows(13).any(|w| w == b"\"file_ticket\"");
        for _ in 0..if ticket { copies } else { 1 } {
            client.write_all(&frame)?;
        }
    }
}

fn rss_mb() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    status
        .lines()
        .find_map(|l| l.strip_prefix("VmRSS:"))
        .and_then(|v| v.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
        .map_or(0, |kb| kb / 1024)
}

async fn r12_2(copies: usize) -> (usize, u64, u64) {
    let dir = scratch(&format!("r12-2-{copies}"));
    let (url, claim) = server(&dir.join("server"), &["--max-upload-mb=200"]).await;
    let proxy = proxy(&url, copies);
    let store = Arc::new(Store::at(&dir.join("me")).unwrap());
    let (cmds, mut updates) = worker(&store);
    connect(&cmds, &proxy.addr, claim);
    let address = crate::store::canonical(&proxy.addr).unwrap();
    let ready = online(&mut updates, &address).await.expect("online");
    let channel = ready
        .channels
        .iter()
        .find(|c| c.kind == schatter_core::wire::ChannelKind::Text)
        .unwrap()
        .id
        .clone();
    let path = dir.join("big.bin");
    let size = 100usize << 20;
    std::fs::write(
        &path,
        (0..size).map(|i| (i * 7 % 251) as u8).collect::<Vec<u8>>(),
    )
    .unwrap();
    let before = rss_mb();
    cmds.send(Cmd::Upload(Upload {
        local: 1,
        server: address,
        channel,
        path,
        strip_location: false,
    }))
    .unwrap();
    // Until as many uploads are under way as there were tickets, or a while.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    while proxy.puts.load(Ordering::SeqCst) < copies && tokio::time::Instant::now() < deadline {
        while let Ok(u) = updates.try_recv() {
            if let Update::Upload {
                progress: Progress::Failed(why),
                ..
            } = u
            {
                eprintln!("R12-2: upload failed: {why}");
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // Let the last copies settle.
    tokio::time::sleep(Duration::from_secs(2)).await;
    let (puts, after) = (proxy.puts.load(Ordering::SeqCst), rss_mb());
    eprintln!(
        "R12-2: {copies} ticket frame(s) for one 100 MiB file: {puts} upload task(s) under way, RSS {before} MiB -> {after} MiB (+{} MiB)",
        after.saturating_sub(before)
    );
    drop(cmds);
    let _ = std::fs::remove_dir_all(&dir);
    (puts, before, after)
}

#[tokio::test(flavor = "multi_thread")]
async fn r12_2_repeated_tickets_start_one_upload() {
    let (puts, before, after) = r12_2(16).await;
    assert_eq!(puts, 1, "one ticket was asked for; {puts} uploads started");
    assert!(
        after.saturating_sub(before) < 400,
        "memory grew by {} MiB",
        after - before
    );
}

/// The baseline: the honest single ticket.
#[tokio::test(flavor = "multi_thread")]
async fn r12_2_baseline_one_ticket() {
    let (puts, _, _) = r12_2(1).await;
    assert_eq!(puts, 1);
}

// ------------------------------------------------------------------ R12-4

/// The window's thread (`set_active`) and the `net` thread (`save_server`)
/// at once, as `ui.rs:917` and `net.rs:1200` do on one `Arc<Store>`.
#[test]
fn r12_4_two_threads_lose_neither_pins_nor_the_file() {
    let dir = scratch("r12-4");
    let store = Arc::new(Store::at(&dir).unwrap());
    let rounds = 2000;
    let window = {
        let store = store.clone();
        std::thread::spawn(move || {
            let mut errors = Vec::new();
            for i in 0..rounds {
                let address = if i % 2 == 0 {
                    "https://a.org"
                } else {
                    "https://b.org"
                };
                if let Err(e) = store.set_active(address) {
                    errors.push(e);
                }
            }
            errors
        })
    };
    // 40 servers reached for the first time (MAX_KNOWN is 64, MAX_LIST 32:
    // the keys are all kept), one every few writes of the window.
    let mut errors = Vec::new();
    for i in 0..40 {
        let saved = Saved {
            address: format!("https://s{i}.example.org"),
            server_id: format!("{i:064}"),
            name: format!("S{i}"),
            by_key: false,
        };
        if let Err(e) = store.save_server(&saved) {
            errors.push(e);
        }
        std::thread::sleep(Duration::from_micros(500));
    }
    let window_errors = window.join().unwrap();
    let lost: Vec<usize> = (0..40)
        .filter(|i| {
            store
                .pin(&format!("https://s{i}.example.org"))
                .ok()
                .flatten()
                .is_none()
        })
        .collect();
    let readable = store.pin("https://s0.example.org").is_ok();
    eprintln!(
        "R12-4: save_server errors: {} {:?}",
        errors.len(),
        errors.first()
    );
    eprintln!(
        "R12-4: set_active errors: {} {:?}",
        window_errors.len(),
        window_errors.first()
    );
    eprintln!(
        "R12-4: file readable at the end: {readable}; pins lost: {} of 40 {lost:?}",
        lost.len()
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(errors.is_empty() && window_errors.is_empty() && lost.is_empty() && readable);
}

/// Whether the shared `server.tmp` can leave `server.json` unparseable:
/// two writers of different lengths into one inode, and a reader.
#[test]
fn r12_4_a_shared_temporary_file_can_tear_server_json() {
    let dir = scratch("r12-4-torn");
    let store = Arc::new(Store::at(&dir).unwrap());
    let mut torn_at_end = 0;
    let mut kinds = std::collections::BTreeMap::<String, usize>::new();
    for round in 0..20 {
        let _ = std::fs::remove_file(dir.join("server.json"));
        let writer = |long: bool| {
            let store = store.clone();
            std::thread::spawn(move || {
                let mut errors = Vec::new();
                for i in 0..300 {
                    let saved = Saved {
                        by_key: false,
                        address: format!("https://{}.org", if long { "long" } else { "s" }),
                        server_id: format!("{i:064}"),
                        name: if long {
                            "L".repeat(2000 + i)
                        } else {
                            "S".into()
                        },
                    };
                    if let Err(e) = store.save_server(&saved) {
                        errors.push(e);
                    }
                }
                errors
            })
        };
        let (a, b) = (writer(true), writer(false));
        for e in a.join().unwrap().into_iter().chain(b.join().unwrap()) {
            let kind = if e.contains("not readable") {
                "not readable (torn JSON)"
            } else if e.contains("No such file") {
                "rename: No such file"
            } else {
                "other"
            };
            *kinds.entry(kind.to_owned()).or_default() += 1;
        }
        if store.pin("https://s.org").is_err() {
            torn_at_end += 1;
            if round == 0 || torn_at_end == 1 {
                let text = std::fs::read_to_string(dir.join("server.json")).unwrap_or_default();
                eprintln!(
                    "R12-4 torn: tail of the file left: {:?}",
                    &text[text.len().saturating_sub(80)..]
                );
            }
        }
    }
    eprintln!("R12-4 torn: errors seen by the writers: {kinds:?}");
    eprintln!("R12-4 torn: rounds of 20 that ended with server.json unreadable: {torn_at_end}");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(kinds.is_empty() && torn_at_end == 0);
}
