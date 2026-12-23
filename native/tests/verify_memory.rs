//! Verification of review finding R15-1 (`docs/review/15-native-ui.md`,
//! `docs/review/verify-08-native-memory.md`): the window's picture cache
//! held 400 pictures by count, not by bytes, and thrashed once more than
//! 400 were wanted at once. It now holds 400 and 256 MB, a thumbnail made
//! no larger than its box of 400 × 300 points at the window's density
//! (here, on Xvfb, 1: 300 × 300 for these), and fetches none in a circle.
//!
//! A real server, members made of the core who post messages with files
//! whose thumbnails are tiny PNGs of 960 × 960 (a few kB each, all within
//! what the server takes), and the real binary in a window on a virtual
//! display that opens the channel. The program talks to the server through
//! a proxy here that counts `GET /f/…/thumb`; its memory is read from
//! `/proc`.
//!
//! Needs a display with a window manager: run `./verify_memory.sh`.

use std::io::{BufRead, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use clap::Parser;
use schatter_core::http::{self, Limits};
use schatter_core::wire::{Action, ChannelKind, Frame, Request};
use schatter_core::{Event, Identity, Options, Session};
use schatter_server::Server;
use schatter_server::config::Config;
use sha2::{Digest, Sha256};

const PICTURE_CACHE: usize = 400;
/// Files a message may carry (`server/src/proto.rs` `FILES_PER_MSG`).
const PER_MESSAGE: usize = 10;
/// Members who post: each has its own budget of uploads (60 at once, then
/// two a second), so that 840 uploads take seconds, not minutes.
const POSTERS: usize = 8;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A PNG of 960 × 960 in one colour, made unique by `n`: some 4 kB that
/// decode to 3.7 MB of RGBA, which the program keeps at the size it draws
/// it (300 × 300 at a scale of 1, 360 kB).
fn thumb(n: u32) -> Vec<u8> {
    let mut image = image::RgbaImage::from_pixel(960, 960, image::Rgba([40, 90, 160, 255]));
    image.put_pixel(n % 960, n / 960 % 960, image::Rgba([n as u8, 1, 2, 255]));
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    png
}

async fn upload(session: &mut Session, address: &str, channel: &str, data: &[u8]) -> String {
    let id = schatter_core::new_id().unwrap();
    let hash = hex(&Sha256::digest(data));
    // A member's uploads are on a budget (60 at once, then two a second):
    // past it the server says to slow down, and the poster waits.
    let mut tries = 0;
    let url = 'ticket: loop {
        session
            .request(Request::FileBegin {
                id: id.clone(),
                channel: channel.to_owned(),
                size: data.len() as u64,
                sha256: hash.clone(),
            })
            .await
            .unwrap();
        loop {
            match tokio::time::timeout(Duration::from_secs(30), session.next()).await {
                Ok(Some(Event::Frame(Frame::FileTicket { id: got, url }))) if got == id => {
                    break 'ticket url;
                }
                Ok(Some(Event::Frame(Frame::Error { message, .. })))
                    if message.contains("Slow down") && tries < 60 =>
                {
                    tries += 1;
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    continue 'ticket;
                }
                Ok(Some(Event::Frame(Frame::Error { message, .. }))) => {
                    panic!("upload refused: {message}")
                }
                Ok(Some(Event::Closed(c))) => panic!("closed: {c:?}"),
                Ok(Some(_)) => {}
                _ => panic!("no ticket"),
            }
        }
    };
    let path = &url[url.find("/api/upload/").unwrap()..];
    let answer = http::put(
        address,
        &format!("{path}?at=0"),
        "application/octet-stream",
        data,
        &Limits::new(4096, Duration::from_secs(60)),
    )
    .await
    .unwrap_or_else(|e| panic!("upload of {} bytes: {e}", data.len()));
    assert_eq!(answer.status, 201, "the upload went through");
    hash
}

/// One poster: `messages` messages of [`PER_MESSAGE`] files each, every
/// file a byte of its own with a thumbnail of its own.
async fn post(address: String, invite: String, channel: String, who: usize, messages: usize) {
    let me = Identity::generate(&format!("Poster{who}")).unwrap();
    let mut options = Options::new(&address);
    options.invite = Some(invite);
    let (mut session, _) = Session::connect(&me, &options).await.unwrap();
    for m in 0..messages {
        let mut files = Vec::new();
        for f in 0..PER_MESSAGE {
            let n = ((who * 1000 + m * PER_MESSAGE + f) as u32) + 1;
            let data = format!("file {n}").into_bytes();
            let h = upload(&mut session, &address, &channel, &data).await;
            let t = upload(&mut session, &address, &channel, &thumb(n)).await;
            files.push(serde_json::json!({
                "h": h, "n": format!("p{n}.png"), "s": data.len(),
                "m": "image/png", "w": 960, "ht": 960, "t": t,
            }));
        }
        let meta = serde_json::json!({ "files": files }).to_string();
        session.say(&channel, "", Some(&meta)).await.unwrap();
    }
}

/// A proxy in front of the server that counts the thumbnails asked for.
fn counting_proxy(server: SocketAddr) -> (SocketAddr, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let thumbs = Arc::new(AtomicUsize::new(0));
    let count = thumbs.clone();
    std::thread::spawn(move || {
        for client in listener.incoming().map_while(Result::ok) {
            let Ok(upstream) = TcpStream::connect(server) else {
                continue;
            };
            let (mut c_read, mut u_write) =
                (client.try_clone().unwrap(), upstream.try_clone().unwrap());
            let (mut u_read, mut c_write) = (upstream, client);
            let count = count.clone();
            std::thread::spawn(move || {
                let mut buf = vec![0u8; 64 * 1024];
                let mut carry: Vec<u8> = Vec::new();
                while let Ok(n) = c_read.read(&mut buf) {
                    if n == 0 || u_write.write_all(&buf[..n]).is_err() {
                        break;
                    }
                    carry.extend_from_slice(&buf[..n]);
                    // Request lines, as they cross: `GET /f/<hash>/thumb?k=`.
                    let text = String::from_utf8_lossy(&carry).into_owned();
                    let hits = text.matches("/thumb?k=").count();
                    count.fetch_add(hits, Ordering::Relaxed);
                    let keep = carry.len().min(200);
                    let tail = carry.split_off(carry.len() - keep);
                    carry = if hits > 0 { Vec::new() } else { tail };
                }
                let _ = u_write.shutdown(std::net::Shutdown::Both);
            });
            std::thread::spawn(move || {
                let _ = std::io::copy(&mut u_read, &mut c_write);
                let _ = c_write.shutdown(std::net::Shutdown::Both);
            });
        }
    });
    (addr, thumbs)
}

/// What of the program is in memory (`VmRSS`), or of that what is its own
/// (`RssAnon`: not the pages of its code and libraries, which a debug
/// build and lavapipe's LLVM have 150 MB more of once the window draws).
fn rss_mb(pid: u32) -> u64 {
    status_mb(pid, "VmRSS:")
}

fn anon_mb(pid: u32) -> u64 {
    status_mb(pid, "RssAnon:")
}

fn status_mb(pid: u32, field: &str) -> u64 {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    status
        .lines()
        .find_map(|l| l.strip_prefix(field))
        .and_then(|v| v.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
        .unwrap_or(0)
        / 1024
}

struct App {
    child: Child,
    lines: Receiver<String>,
}

impl App {
    fn start(args: &[&str], dir: &std::path::Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_schatter-native"))
            .args(args)
            .arg("--trace")
            .env("SCHATTER_NATIVE_DIR", dir)
            .env("SCHATTER_AUDIO", "null")
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("the program starts");
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout)
                .lines()
                .map_while(Result::ok)
            {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Self { child, lines }
    }

    fn expect(&mut self, what: &str, fits: impl Fn(&str) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while Instant::now() < deadline {
            if let Ok(line) = self.lines.recv_timeout(Duration::from_millis(200))
                && fits(&line)
            {
                return;
            }
        }
        panic!("the program never said: {what}");
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Measured {
    pictures: usize,
    /// Thumbnails asked for while the channel was opened and quiet.
    quiet_fetches: usize,
    /// Thumbnails asked for while one message a second came in.
    busy_fetches: usize,
    rss_before: u64,
    rss_peak: u64,
    anon_before: u64,
    anon_peak: u64,
}

/// The server on `port`, with its limits per address (120 new connections
/// a minute, 64 at once) or without them (as behind a reverse proxy).
async fn serve(
    port: u16,
    data: &std::path::Path,
    limits: bool,
) -> (SocketAddr, Option<String>, tokio::sync::oneshot::Sender<()>) {
    let mut args = vec![
        "schatter".to_owned(),
        format!("--listen=127.0.0.1:{port}"),
        "--voice-port=0".to_owned(),
        "--voice-ip=127.0.0.1".to_owned(),
        format!("--data-dir={}", data.display()),
        "--guest-mode=off".to_owned(),
    ];
    if !limits {
        args.push("--max-connects-per-minute=0".into());
        args.push("--max-connections-per-ip=0".into());
    }
    let server = Server::bind(Config::parse_from(args)).await.unwrap();
    let addr = server.addr;
    let claim = server.claim_token.clone();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(async move {
        let _ = server
            .serve(async {
                let _ = stopped.await;
            })
            .await;
    });
    (addr, claim, stop)
}

/// `pictures` thumbnails in the channel the program opens: how many it
/// fetches and how much memory it holds.
async fn measure(pictures: usize, limits: bool) -> Measured {
    assert_eq!(pictures % (PER_MESSAGE * POSTERS), 0);
    let scratch = std::env::temp_dir().join(format!(
        "schatter-verify-mem-{}-{pictures}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let data = scratch.join("server");
    // Posting: the limits per address off, as the posters all come from
    // here.
    let (addr, claim, stop) = serve(port, &data, false).await;
    let url = format!("http://{addr}");

    let olivia = Identity::generate("Olivia").unwrap();
    let mut options = Options::new(&url);
    options.claim = claim;
    let (mut owner, ready) = Session::connect(&olivia, &options).await.unwrap();
    let general = ready
        .channels
        .iter()
        .find(|c| c.kind == ChannelKind::Text)
        .unwrap()
        .id
        .clone();
    owner
        .act(&Action::InviteCreate {
            max_uses: None,
            expires_in: None,
        })
        .await
        .unwrap();
    let invite = loop {
        match owner.next().await {
            Some(Event::Frame(Frame::Invite { code })) => break code,
            Some(_) => {}
            None => panic!("no invite"),
        }
    };

    // The pictures, posted.
    let started = Instant::now();
    let messages = pictures / PER_MESSAGE / POSTERS;
    let posting: Vec<_> = (0..POSTERS)
        .map(|who| {
            tokio::spawn(post(
                url.clone(),
                invite.clone(),
                general.clone(),
                who,
                messages,
            ))
        })
        .collect();
    for p in posting {
        p.await.unwrap();
    }
    println!("{pictures} thumbnails posted in {:?}", started.elapsed());
    drop(owner);
    stop.send(()).unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    // The program's server: as it is run.
    let (addr, _, _stop) = serve(port, &data, limits).await;
    let options = Options::new(&url);
    let (mut owner, _) = Session::connect(&olivia, &options).await.unwrap();

    // The program, through the counting proxy.
    let (proxy, thumbs) = counting_proxy(addr);
    let app_dir = scratch.join("app");
    std::fs::create_dir_all(&app_dir).unwrap();
    let mut app = App::start(
        &[
            "--address",
            &format!("http://{proxy}"),
            "--invite",
            &invite,
            "--name",
            "Mo",
        ],
        &app_dir,
    );
    let pid = app.child.id();
    app.expect("being online", |l| l.starts_with("TRACE online"));
    let rss_before = rss_mb(pid);
    let anon_before = anon_mb(pid);
    let mut rss_peak = rss_before;
    let mut anon_peak = anon_before;
    let mut sample = |phase: &str, at: Duration| {
        let (rss, anon) = (rss_mb(pid), anon_mb(pid));
        rss_peak = rss_peak.max(rss);
        anon_peak = anon_peak.max(anon);
        println!(
            "  {phase} t={:>4.1}s thumb GETs={:>5} rss={rss} MB anon={anon} MB",
            at.as_secs_f32(),
            thumbs.load(Ordering::Relaxed)
        );
    };

    // Quiet: the channel is open, nothing happens in it.
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(20) {
        tokio::time::sleep(Duration::from_secs(2)).await;
        sample("quiet", t0.elapsed());
    }
    let quiet_fetches = thumbs.load(Ordering::Relaxed);

    // Busy: one message a second in the open channel.
    let t1 = Instant::now();
    let mut n = 0;
    while t1.elapsed() < Duration::from_secs(30) {
        n += 1;
        owner
            .say(&general, &format!("line {n}"), None)
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
        while let Ok(Some(_)) = tokio::time::timeout(Duration::from_millis(1), owner.next()).await {
        }
        if n % 3 == 0 {
            sample("busy ", t1.elapsed());
        }
    }
    let busy_fetches = thumbs.load(Ordering::Relaxed) - quiet_fetches;
    drop(app);
    let _ = std::fs::remove_dir_all(&scratch);
    let m = Measured {
        pictures,
        quiet_fetches,
        busy_fetches,
        rss_before,
        rss_peak,
        anon_before,
        anon_peak,
    };
    println!(
        "RESULT limits={limits} pictures={} quiet_fetches={} busy_fetches={} rss_before={} MB rss_peak={} MB anon_before={} MB anon_peak={} MB",
        m.pictures,
        m.quiet_fetches,
        m.busy_fetches,
        m.rss_before,
        m.rss_peak,
        m.anon_before,
        m.anon_peak
    );
    m
}

/// Below the cache's 400: every thumbnail is fetched once, and messages
/// that come later fetch none again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a display with a window manager: ./verify_memory.sh"]
async fn r15_1_control_fewer_pictures_than_the_cache_holds() {
    let m = measure(PICTURE_CACHE - PER_MESSAGE * POSTERS, false).await;
    assert!(m.quiet_fetches <= m.pictures + 8, "each once");
    assert!(m.busy_fetches <= 8, "none again");
}

fn more_than_the_cache_holds(m: &Measured) {
    assert!(
        m.busy_fetches <= 8,
        "thumbnails fetched again while messages came in: {}",
        m.busy_fetches
    );
    // A byte budget (256 MB for all pictures) leaves room for the
    // program itself.
    assert!(
        m.rss_peak.saturating_sub(m.rss_before) < 400,
        "pictures held: {} MB more",
        m.rss_peak - m.rss_before
    );
    // Of its own memory: 400 thumbnails at 360 kB are 144 MB.
    assert!(
        m.anon_peak.saturating_sub(m.anon_before) < 256,
        "pictures held: {} MB more of its own",
        m.anon_peak - m.anon_before
    );
}

/// Above it, against a server without limits per address (behind a
/// reverse proxy): the rows ask for the 400 newest once, and the next
/// rows, as messages come, for none again; the pictures held are bounded
/// by bytes as well as by count.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a display with a window manager: ./verify_memory.sh"]
async fn r15_1_more_pictures_than_the_cache_holds() {
    more_than_the_cache_holds(&measure(PICTURE_CACHE + PER_MESSAGE * POSTERS, false).await);
}

/// The same against a server reached directly, which takes 120 new
/// connections a minute from one address.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a display with a window manager: ./verify_memory.sh"]
async fn r15_1_more_pictures_than_the_cache_holds_server_limits() {
    more_than_the_cache_holds(&measure(PICTURE_CACHE + PER_MESSAGE * POSTERS, true).await);
}
