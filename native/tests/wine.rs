//! The Windows build as a person uses it, under Wine: the program built for
//! `x86_64-pc-windows-gnu`, started with `wine` beside a real server, driven
//! with keys and clicks on its window and read by what it prints with
//! `--trace`, as `e2e.rs` does with the Linux build. Its sound goes through
//! WASAPI into a PipeWire room whose speakers play into its microphone, its
//! screen is captured with GDI, its dialogs are Wine's own. Beside it: a
//! participant made of the core, who checks what arrives, and the Linux
//! build on a display of its own, who talks, watches and shares.
//!
//! Not part of `cargo test`: `windows-use.sh` sets up Wine, the displays,
//! the tray, the sound and the installers, and runs these.
#![cfg(target_os = "linux")]

use std::collections::HashMap;
use std::io::{BufRead, Read};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use clap::Parser;
use schatter_audio::{FRAME, MonoDecoder, VoiceEncoder, purity};
use schatter_core::voice::{Call, Source, TrackId, TrackKind, VoiceEvent};
use schatter_core::wire::{Action, ChannelKind, Frame, Request};
use schatter_core::{Event, Identity, Options, Session};
use schatter_server::Server;
use schatter_server::config::Config;
use schatter_video::Decoder;
use sha2::{Digest, Sha256};

/// Wine and the debug build are slow to start and to answer.
const PATIENCE: Duration = Duration::from_secs(60);

/// What `windows-use.sh` hands over.
fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set: run ./windows-use.sh"))
}

/// A Linux path as the Windows program reaches it (Wine's drive Z:).
fn windows_path(path: &Path) -> String {
    format!("Z:{}", path.display()).replace('/', "\\")
}

/// A package as a server hands it out, and beside it the signature of the
/// key a debug build is told to take for the release key.
fn hand_out(dir: &std::path::Path, file: &str, version: &str, key: &Identity) {
    let data = std::fs::read(dir.join(file)).unwrap();
    let sha256 = sha256(&data);
    let text = format!(
        "schatter-native-v1\n{file}\n{version}\n{}\n{sha256}",
        data.len()
    );
    std::fs::write(dir.join(format!("{file}.sig")), key.sign(&text)).unwrap();
}

fn sha256(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

struct TestServer {
    addr: SocketAddr,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    done: Option<tokio::task::JoinHandle<()>>,
}

impl TestServer {
    async fn start(dir: &Path, more: &[String]) -> (Self, Option<String>) {
        let mut args = vec![
            "schatter".to_owned(),
            "--listen=127.0.0.1:0".to_owned(),
            "--voice-port=0".to_owned(),
            "--voice-ip=127.0.0.1".to_owned(),
            format!("--data-dir={}", dir.display()),
            "--guest-mode=off".to_owned(),
        ];
        args.extend(more.iter().cloned());
        let server = Server::bind(Config::parse_from(args)).await.unwrap();
        let addr = server.addr;
        let claim = server.claim_token.clone();
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let done = tokio::spawn(async move {
            let _ = server
                .serve(async {
                    let _ = stopped.await;
                })
                .await;
        });
        (
            Self {
                addr,
                stop: Some(stop),
                done: Some(done),
            },
            claim,
        )
    }

    async fn stop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(done) = self.done.take() {
            let _ = tokio::time::timeout(Duration::from_secs(10), done).await;
        }
    }
}

/// A program under test, and what it prints with `--trace`.
struct App {
    child: Child,
    lines: Receiver<String>,
    seen: Vec<String>,
    name: &'static str,
}

impl App {
    fn start(name: &'static str, mut command: Command) -> Self {
        let mut child = command
            .arg("--trace")
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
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
        Self {
            child,
            lines,
            seen: Vec::new(),
            name,
        }
    }

    fn take_lines(&mut self) {
        while let Ok(line) = self.lines.try_recv() {
            if !line.starts_with("TRACE drawn") && !line.starts_with("TRACE link ") {
                println!("  {}: {line}", self.name);
            }
            self.seen.push(line);
        }
    }

    /// Waits for a line that `fits`, among those not yet asked about and
    /// those to come, keeping the bot running meanwhile.
    async fn expect(&mut self, bot: &mut Bot, what: &str, fits: impl Fn(&str) -> bool) -> String {
        let deadline = Instant::now() + PATIENCE;
        loop {
            self.take_lines();
            if let Some(at) = self.seen.iter().position(|l| fits(l)) {
                return self.seen.remove(at);
            }
            assert!(
                Instant::now() < deadline,
                "{} never said: {what}",
                self.name
            );
            bot.run(Duration::from_millis(100)).await;
        }
    }

    /// The same without a bot.
    async fn expect_alone(&mut self, what: &str, fits: impl Fn(&str) -> bool) -> String {
        let deadline = Instant::now() + PATIENCE;
        loop {
            self.take_lines();
            if let Some(at) = self.seen.iter().position(|l| fits(l)) {
                return self.seen.remove(at);
            }
            assert!(
                Instant::now() < deadline,
                "{} never said: {what}",
                self.name
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    fn forget(&mut self) {
        self.take_lines();
        self.seen.clear();
    }

    fn ended(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(Some(_)))
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `xdotool` on one display.
fn xdo(display: &str, args: &[&str]) -> String {
    let out = Command::new("xdotool")
        .args(args)
        .env("DISPLAY", display)
        .output()
        .expect("xdotool is installed");
    assert!(out.status.success(), "xdotool {args:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// The Windows program's window, once it shows.
fn window_of(display: &str) -> String {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let out = Command::new("xdotool")
            .args(["search", "--onlyvisible", "--name", "^Schatter$"])
            .env("DISPLAY", display)
            .output()
            .expect("xdotool is installed");
        if let Some(id) = String::from_utf8_lossy(&out.stdout).lines().next() {
            return id.to_owned();
        }
        assert!(Instant::now() < deadline, "no window on {display}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// A click at `x`, `y` of the window's inside.
fn click_in(display: &str, window: &str, x: u32, y: u32) {
    xdo(
        display,
        &[
            "mousemove",
            "--window",
            window,
            &x.to_string(),
            &y.to_string(),
        ],
    );
    std::thread::sleep(Duration::from_millis(150));
    xdo(display, &["click", "1"]);
}

fn keys(display: &str, keys: &str) {
    xdo(display, &["key", keys]);
}

fn typed(display: &str, text: &str) {
    xdo(display, &["type", "--delay", "20", text]);
}

fn screenshot(display: &str, name: &str) {
    if let Ok(dir) = std::env::var("WINE_SHOTS") {
        let _ = Command::new("import")
            .args(["-window", "root"])
            .arg(Path::new(&dir).join(format!("{name}.png")))
            .env("DISPLAY", display)
            .status();
    }
}

/// A tone of `hz` played into the room for `seconds`, as another program
/// on the computer would.
fn play_into_room(hz: f32, seconds: u32) -> Child {
    let pcm: Vec<u8> = (0..48_000 * seconds)
        .flat_map(|i| {
            (((i as f32 * hz * std::f32::consts::TAU / 48_000.0).sin() * 12_000.0) as i16)
                .to_le_bytes()
        })
        .collect();
    let mut child = Command::new("pacat")
        .args([
            "--raw",
            "--format=s16le",
            "--rate=48000",
            "--channels=1",
            "-d",
            "room",
        ])
        .stdin(Stdio::piped())
        .spawn()
        .expect("pacat");
    let mut stdin = child.stdin.take().unwrap();
    std::thread::spawn(move || {
        use std::io::Write;
        let _ = stdin.write_all(&pcm);
    });
    child
}

/// What the room's speakers play, for `seconds`: 48 kHz, mono.
fn record_room(seconds: f32) -> Vec<f32> {
    let mut child = Command::new("parec")
        .args([
            "-d",
            "room.monitor",
            "--raw",
            "--format=float32le",
            "--rate=48000",
            "--channels=1",
            "--latency-msec=20",
        ])
        .stdout(Stdio::piped())
        .spawn()
        .expect("parec");
    let want = (48_000.0 * seconds) as usize * 4;
    let mut bytes = vec![0u8; want];
    let read = child.stdout.take().unwrap().read_exact(&mut bytes);
    let _ = child.kill();
    let _ = child.wait();
    read.expect("the room's sound");
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect()
}

/// The share of the 20 ms frames of `pcm` that are a clean tone of `hz`:
/// what is played may be held up or filled in, which turns the phase, so
/// a whole second is no one sine.
fn clean_share(pcm: &[f32], hz: f32) -> f32 {
    let frames = pcm.as_chunks::<FRAME>().0;
    let all = frames.len().max(1);
    let clean = frames.iter().filter(|f| purity(&f[..], hz) > 0.8).count();
    clean as f32 / all as f32
}

/// How many of these Opus frames decode to a clean tone of `hz`.
fn clean_frames(frames: &[Arc<[u8]>], hz: f32) -> usize {
    let mut decoder = MonoDecoder::new();
    frames
        .iter()
        .filter_map(|f| decoder.decode(f))
        .filter(|pcm| purity(pcm, hz) > 0.8)
        .count()
}

/// `TRACE heard <id8> <level>`: the level, where it is of `who`.
fn heard_level(line: &str, who: &str) -> Option<f32> {
    line.strip_prefix(&format!("TRACE heard {who} "))?
        .parse()
        .ok()
}

/// The participant made of the core: a voice of 600 Hz while it talks,
/// and what arrives from the others.
struct Bot {
    session: Session,
    frames: Vec<Frame>,
    call: Option<Call>,
    connected: bool,
    encoder: VoiceEncoder,
    phase: f32,
    talking: bool,
    spoken: u64,
    tracks: HashMap<TrackId, (TrackKind, Source)>,
    audio: HashMap<TrackId, Vec<Arc<[u8]>>>,
    video: HashMap<TrackId, Vec<Arc<[u8]>>>,
}

const BOT_TONE: f32 = 600.0;

impl Bot {
    fn new(session: Session) -> Self {
        Self {
            session,
            frames: Vec::new(),
            call: None,
            connected: false,
            encoder: VoiceEncoder::new().unwrap(),
            phase: 0.0,
            talking: false,
            spoken: 0,
            tracks: HashMap::new(),
            audio: HashMap::new(),
            video: HashMap::new(),
        }
    }

    async fn run(&mut self, time: Duration) {
        let end = tokio::time::Instant::now() + time;
        let mut tick = tokio::time::interval(Duration::from_millis(20));
        loop {
            tokio::select! {
                _ = tokio::time::sleep_until(end) => return,
                event = self.session.next() => match event {
                    Some(Event::Frame(frame)) => {
                        if !self.call.as_ref().is_some_and(|call| call.signal(&frame)) {
                            self.frames.push(frame);
                        }
                    }
                    Some(Event::Closed(_)) | None => {
                        tokio::time::sleep_until(end).await;
                        return;
                    }
                    Some(_) => {}
                },
                event = next_voice(&mut self.call) => match event {
                    Some(VoiceEvent::Connected) => self.connected = true,
                    Some(VoiceEvent::Track { track, kind, source }) => {
                        self.tracks.insert(track, (kind, source));
                    }
                    Some(VoiceEvent::TrackEnded { track }) => {
                        self.tracks.remove(&track);
                    }
                    Some(VoiceEvent::Audio { track, data, .. }) => {
                        self.audio.entry(track).or_default().push(data);
                    }
                    Some(VoiceEvent::Video { track, data, .. }) => {
                        self.video.entry(track).or_default().push(data);
                    }
                    Some(VoiceEvent::Closed(_)) | None => {
                        self.call = None;
                        self.connected = false;
                    }
                    Some(_) => {}
                },
                _ = tick.tick() => self.speak(),
            }
        }
    }

    fn speak(&mut self) {
        let Some(call) = &self.call else { return };
        if !self.connected || !self.talking {
            return;
        }
        let step = std::f32::consts::TAU * BOT_TONE / 48_000.0;
        let pcm: Vec<f32> = (0..FRAME)
            .map(|_| {
                let s = 0.3 * self.phase.sin();
                self.phase = (self.phase + step) % std::f32::consts::TAU;
                s
            })
            .collect();
        let frame = self.encoder.encode(&pcm).unwrap();
        call.send_voice_at(&frame, FRAME as u32, self.spoken);
        self.spoken += FRAME as u64;
    }

    async fn until(&mut self, what: &str, mut done: impl FnMut(&mut Bot) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !done(self) {
            assert!(Instant::now() < deadline, "the bot never saw: {what}");
            self.run(Duration::from_millis(100)).await;
        }
    }

    async fn wait<T>(&mut self, what: &str, mut pick: impl FnMut(&Frame) -> Option<T>) -> T {
        let mut found = None;
        self.until(what, |bot| {
            let at = bot.frames.iter().position(|f| {
                found = pick(f);
                found.is_some()
            });
            at.map(|at| bot.frames.remove(at)).is_some()
        })
        .await;
        found.unwrap()
    }

    /// A second of what the room's speakers play, recorded while the bot
    /// goes on talking.
    async fn record_room(&mut self) -> Vec<f32> {
        let recording = std::thread::spawn(|| record_room(1.0));
        while !recording.is_finished() {
            self.run(Duration::from_millis(50)).await;
        }
        recording.join().expect("the room's sound")
    }

    fn track(&self, kind: TrackKind, source: &Source) -> Option<TrackId> {
        self.tracks
            .iter()
            .find(|(_, (k, s))| *k == kind && s == source)
            .map(|(id, _)| *id)
    }

    /// Puts `body` on the server for `channel`, and says its hash.
    async fn upload(&mut self, url: &str, channel: &str, body: &[u8]) -> String {
        let hash = sha256(body);
        self.session
            .request(Request::FileBegin {
                id: schatter_core::new_id().unwrap(),
                channel: channel.to_owned(),
                size: body.len() as u64,
                sha256: hash.clone(),
            })
            .await
            .unwrap();
        let ticket = self
            .wait("a ticket", |f| match f {
                Frame::FileTicket { url, .. } => Some(url.clone()),
                _ => None,
            })
            .await;
        let put = schatter_core::http::put(
            url,
            &format!("{ticket}?at=0"),
            "application/octet-stream",
            body,
            &schatter_core::http::Limits::new(1 << 20, Duration::from_secs(20)),
        )
        .await
        .unwrap();
        assert_eq!(put.status, 201);
        hash
    }
}

async fn next_voice(call: &mut Option<Call>) -> Option<VoiceEvent> {
    match call {
        Some(call) => call.next().await,
        None => std::future::pending().await,
    }
}

/// The Windows program under Wine, as `windows-use.sh` set it up.
fn windows_program(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("wine");
    command
        .arg(var("WINE_PROGRAM"))
        .args(args)
        .env("SCHATTER_NATIVE_DIR", windows_path(dir))
        // A steady tone is no voice: the gate lets the microphone through
        // as it is, as in `e2e.rs`.
        .env("SCHATTER_GATE", "off")
        .env("DISPLAY", var("WINE_DISPLAY"));
    command
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Wine, two displays, a tray and a PipeWire room: run ./windows-use.sh"]
async fn the_windows_build_in_use() {
    let wine = var("WINE_DISPLAY");
    let linux = var("WINE_LINUX_DISPLAY");
    let scratch = PathBuf::from(var("WINE_SCRATCH"));

    let server_dir = scratch.join("server");
    let (mut server, claim) = TestServer::start(&server_dir, &[]).await;
    let url = format!("http://{}", server.addr);

    // Olivia, made of the core, owns the server and invites the others.
    let olivia = Identity::generate("Olivia").unwrap();
    let mut options = Options::new(&url);
    options.claim = claim;
    let (session, ready) = Session::connect(&olivia, &options).await.unwrap();
    let channel = |kind: ChannelKind| {
        ready
            .channels
            .iter()
            .find(|c| c.kind == kind)
            .unwrap()
            .id
            .clone()
    };
    let (general, lounge) = (channel(ChannelKind::Text), channel(ChannelKind::Voice));
    let mut bot = Bot::new(session);
    bot.session
        .act(&Action::InviteCreate {
            max_uses: None,
            expires_in: None,
        })
        .await
        .unwrap();
    let invite = bot
        .wait("the invite", |f| match f {
            Frame::Invite { code } => Some(code.clone()),
            _ => None,
        })
        .await;

    // ---- a name, and the server
    let mo_dir = scratch.join("mo");
    std::fs::create_dir_all(&mo_dir).unwrap();
    let mut mo = App::start(
        "mo",
        windows_program(&mo_dir, &["--address", &url, "--invite", &invite]),
    );
    let window = window_of(&wine);
    let mo_id = mo
        .expect(&mut bot, "its identity", |l| {
            l.starts_with("TRACE identity ")
        })
        .await
        .rsplit(' ')
        .next()
        .unwrap()
        .to_owned();
    // The welcome screen's field has the keys.
    bot.run(Duration::from_secs(2)).await;
    typed(&wine, "Mo");
    keys(&wine, "Return");
    mo.expect(&mut bot, "being online", |l| l.starts_with("TRACE online"))
        .await;
    mo.expect(&mut bot, "the server's state", |l| {
        l.starts_with("TRACE ready members=2")
    })
    .await;
    let mo8 = mo_id[..8].to_owned();
    let olivia8 = olivia.id()[..8].to_owned();
    screenshot(&wine, "wine-1-online");

    // ---- messages, both ways
    bot.session
        .say(&general, "hello from the core", None)
        .await
        .unwrap();
    mo.expect(&mut bot, "Olivia's message", |l| {
        l == "TRACE message general Olivia signed hello from the core"
    })
    .await;
    typed(&wine, "hello from Windows");
    keys(&wine, "Return");
    let typed_back = bot
        .wait("Mo's message", |f| match f {
            Frame::Message { m } if m.author == mo_id => Some(m.clone()),
            _ => None,
        })
        .await;
    assert_eq!(typed_back.content, "hello from Windows");
    assert!(typed_back.verified, "the program signs what it sends");

    // ---- a file attached through Wine's Open dialog
    let attached: Vec<u8> = (0..50_000u32).map(|i| (i * 13 % 251) as u8).collect();
    let attach_path = scratch.join("attach.bin");
    std::fs::write(&attach_path, &attached).unwrap();
    click_in(&wine, &window, 377, 810);
    // The dialog opens with the keys in its field for the name.
    bot.run(Duration::from_secs(4)).await;
    screenshot(&wine, "wine-2-open-dialog");
    typed(&wine, &windows_path(&attach_path));
    keys(&wine, "Return");
    bot.run(Duration::from_secs(3)).await;
    click_in(&wine, &window, 700, 810);
    typed(&wine, "a file from Windows");
    keys(&wine, "Return");
    let with_file = bot
        .wait("Mo's message with the file", |f| match f {
            Frame::Message { m } if m.author == mo_id && !m.files.is_empty() => Some(m.clone()),
            _ => None,
        })
        .await;
    assert_eq!(with_file.files[0].n, "attach.bin");
    assert_eq!(
        with_file.files[0].h,
        sha256(&attached),
        "the file arrived whole"
    );

    // ---- a file fetched and saved through Wine's Save dialog, which
    // starts in the person's Downloads folder
    let body = b"the harbour opens at six\n".repeat(40);
    let hash = bot.upload(&url, &general, &body).await;
    let meta = format!(
        r#"{{"files":[{{"h":"{hash}","n":"harbour.txt","s":{},"m":"text/plain"}}]}}"#,
        body.len()
    );
    bot.session.say(&general, "", Some(&meta)).await.unwrap();
    mo.expect(&mut bot, "Olivia's file", |l| {
        l.starts_with("TRACE message general Olivia signed")
    })
    .await;
    bot.run(Duration::from_secs(2)).await;
    screenshot(&wine, "wine-3-file");
    // The download button beside the file's name and size.
    click_in(&wine, &window, 586, 749);
    bot.run(Duration::from_secs(4)).await;
    screenshot(&wine, "wine-4-save-dialog");
    // Its name is there already; the folder is the dialog's own.
    keys(&wine, "Return");
    mo.expect(&mut bot, "the file saved", |l| {
        l == "TRACE notice (info) harbour.txt is saved."
    })
    .await;
    let downloads = PathBuf::from(var("WINE_DOWNLOADS")).join("harbour.txt");
    assert_eq!(
        std::fs::read(&downloads).expect("saved in Downloads"),
        body,
        "the file saved is the file sent"
    );
    let _ = std::fs::remove_file(&downloads);

    // ---- the settings, and the microphone tested there through WASAPI
    keys(&wine, "ctrl+comma");
    mo.expect(&mut bot, "the settings", |l| l == "TRACE dialog settings")
        .await;
    bot.run(Duration::from_secs(1)).await;
    click_in(&wine, &window, 399, 206);
    bot.run(Duration::from_secs(1)).await;
    screenshot(&wine, "wine-5-settings-voice");
    let mut tone = play_into_room(440.0, 6);
    click_in(&wine, &window, 631, 360);
    let level = mo
        .expect(&mut bot, "the microphone's level", |l| {
            l.strip_prefix("TRACE mic ")
                .and_then(|l| l.split(' ').next())
                .and_then(|db| db.parse::<f32>().ok())
                .is_some_and(|db| db > -40.0)
        })
        .await;
    println!("  a tone of 440 Hz in the room: {level}");
    click_in(&wine, &window, 631, 360);
    let _ = tone.kill();
    let _ = tone.wait();
    keys(&wine, "Escape");
    mo.expect(&mut bot, "the settings closed", |l| {
        l == "TRACE dialog closed"
    })
    .await;

    // ---- voice: Olivia, Mo and the Linux build in one channel
    bot.call = Some(Call::join(&bot.session.handle(), &lounge).await.unwrap());
    bot.until("its own voice connection", |bot| bot.connected)
        .await;
    keys(&wine, "ctrl+j");
    mo.expect(&mut bot, "voice connected", |l| {
        l == "TRACE voice connected"
    })
    .await;
    // Mo hears Olivia, and what Mo plays reaches the room's speakers
    // through WASAPI: 600 Hz is there, alone.
    bot.talking = true;
    mo.forget();
    mo.expect(&mut bot, "hearing Olivia", |l| {
        heard_level(l, &olivia8).is_some_and(|level| level > 0.05)
    })
    .await;
    // Past the tone a joining plays.
    bot.run(Duration::from_secs(1)).await;
    let olivia_in_room = clean_share(&bot.record_room().await, BOT_TONE);
    println!("  Olivia in the room: {olivia_in_room:.2} of it a clean 600 Hz");
    assert!(
        olivia_in_room > 0.5,
        "WASAPI did not play Olivia into the room"
    );
    bot.talking = false;

    // The Linux build joins; Mo hears it, and plays it into the room.
    let lin_dir = scratch.join("lin");
    std::fs::create_dir_all(&lin_dir).unwrap();
    let mut lin_command = Command::new(env!("CARGO_BIN_EXE_schatter-native"));
    lin_command
        .args(["--address", &url, "--invite", &invite, "--name", "Lin"])
        .env("SCHATTER_NATIVE_DIR", &lin_dir)
        .env("SCHATTER_AUDIO", "tone:1000")
        .env("SCHATTER_GATE", "off")
        .env("DISPLAY", &linux);
    let mut lin = App::start("lin", lin_command);
    let lin_id = lin
        .expect(&mut bot, "Lin's identity", |l| {
            l.starts_with("TRACE identity ")
        })
        .await
        .rsplit(' ')
        .next()
        .unwrap()
        .to_owned();
    let lin8 = lin_id[..8].to_owned();
    lin.expect(&mut bot, "Lin online", |l| l.starts_with("TRACE ready"))
        .await;
    bot.run(Duration::from_secs(2)).await;
    keys(&linux, "ctrl+j");
    lin.expect(&mut bot, "Lin in voice", |l| l == "TRACE voice connected")
        .await;
    mo.forget();
    mo.expect(&mut bot, "hearing Lin", |l| {
        heard_level(l, &lin8).is_some_and(|level| level > 0.05)
    })
    .await;
    // Past the tone a joining plays.
    bot.run(Duration::from_secs(1)).await;
    // Lin's stream is a clean tone only part of the time, as it reaches
    // Olivia too (about half its frames, here): the room is held to what
    // Lin sends meanwhile, where Olivia's voice alone came out whole.
    let lin_voice = Source::Voice(lin_id.clone());
    let frames_of_lin = |bot: &Bot| {
        bot.track(TrackKind::Audio, &lin_voice)
            .and_then(|t| bot.audio.get(&t))
            .map_or(0, Vec::len)
    };
    let before = frames_of_lin(&bot);
    let lin_in_room = clean_share(&bot.record_room().await, 1000.0);
    let track = bot.track(TrackKind::Audio, &lin_voice).unwrap();
    let sent = &bot.audio[&track][before..];
    let lin_sent = clean_frames(sent, 1000.0) as f32 / sent.len().max(1) as f32;
    println!(
        "  Lin in the room: {lin_in_room:.2} of it a clean 1000 Hz; \
         {lin_sent:.2} of what Lin sent meanwhile"
    );
    assert!(
        lin_in_room > 0.2 && lin_in_room >= lin_sent * 0.6,
        "WASAPI did not play Lin into the room"
    );
    // Lin is muted; a tone of 440 Hz in the room goes through WASAPI's
    // microphone to Olivia, and to Lin.
    keys(&linux, "ctrl+m");
    lin.expect(&mut bot, "Lin muted", |l| {
        l.starts_with("TRACE speaking false")
    })
    .await;
    bot.run(Duration::from_secs(1)).await;
    let mo_voice = Source::Voice(mo_id.clone());
    let before = bot
        .track(TrackKind::Audio, &mo_voice)
        .and_then(|t| bot.audio.get(&t))
        .map_or(0, Vec::len);
    let mut tone = play_into_room(440.0, 8);
    bot.until("Mo's microphone, a clean 440 Hz", |bot| {
        bot.track(TrackKind::Audio, &mo_voice)
            .and_then(|t| bot.audio.get(&t))
            .is_some_and(|frames| {
                frames.len() > before && clean_frames(&frames[before..], 440.0) >= 50
            })
    })
    .await;
    lin.forget();
    lin.expect(&mut bot, "Lin hearing Mo", |l| {
        heard_level(l, &mo8).is_some_and(|level| level > 0.05)
    })
    .await;
    let _ = tone.kill();
    let _ = tone.wait();
    keys(&linux, "ctrl+m");
    screenshot(&wine, "wine-6-voice");

    // ---- Mo's screen, captured with GDI, watched by Olivia and Lin
    keys(&wine, "ctrl+shift+s");
    mo.expect(&mut bot, "sharing", |l| l == "TRACE sharing on")
        .await;
    bot.wait("Mo sharing", |f| match f {
        Frame::VoiceState { state } if state.user == mo_id && state.screen => Some(()),
        _ => None,
    })
    .await;
    bot.call
        .as_ref()
        .unwrap()
        .watch(&mo_id, true)
        .await
        .unwrap();
    let mo_screen = Source::Screen(mo_id.clone());
    bot.until("pictures of Mo's screen", |bot| {
        bot.track(TrackKind::Video, &mo_screen)
            .and_then(|t| bot.video.get(&t))
            .is_some_and(|frames| frames.len() >= 10)
    })
    .await;
    let track = bot.track(TrackKind::Video, &mo_screen).unwrap();
    let mut decoder = Decoder::new().unwrap();
    let pictures: Vec<_> = bot.video[&track]
        .iter()
        .filter_map(|f| decoder.decode(f).ok().flatten())
        .collect();
    let last = pictures.last().expect("a picture of Mo's screen decodes");
    assert_eq!(
        (last.width, last.height),
        (1600, 1000),
        "the whole screen, as it is"
    );
    let colours: std::collections::HashSet<_> = last
        .bgra
        .as_chunks::<4>()
        .0
        .iter()
        .step_by(97)
        .map(|p| (p[0] >> 4, p[1] >> 4, p[2] >> 4))
        .collect();
    assert!(
        colours.len() > 8,
        "the screen came out as {} colours",
        colours.len()
    );
    keys(&linux, "ctrl+shift+w");
    lin.expect(&mut bot, "Lin watching Mo", |l| {
        l.starts_with(&format!("TRACE screen {mo8} 1600x1000"))
    })
    .await;
    keys(&wine, "ctrl+shift+s");
    mo.expect(&mut bot, "sharing off", |l| l == "TRACE sharing off")
        .await;

    // ---- Lin's screen, watched in the Windows build
    keys(&linux, "ctrl+shift+s");
    lin.expect(&mut bot, "Lin sharing", |l| l == "TRACE sharing on")
        .await;
    mo.expect(&mut bot, "Lin's share", |l| {
        l.starts_with("TRACE voicestate Lin in=true screen=true")
    })
    .await;
    keys(&wine, "ctrl+shift+w");
    mo.expect(&mut bot, "pictures of Lin's screen", |l| {
        l.starts_with(&format!("TRACE screen {lin8} 1600x1000 pictures="))
            && !l.contains("pictures=0 ")
    })
    .await;
    screenshot(&wine, "wine-7-watching-linux");
    keys(&linux, "ctrl+shift+s");
    lin.expect(&mut bot, "Lin stopped sharing", |l| {
        l == "TRACE sharing off"
    })
    .await;
    keys(&wine, "ctrl+shift+j");
    drop(lin);

    // ---- a game of pool at the window: two games in lockstep
    keys(&wine, "ctrl+shift+p");
    mo.expect(&mut bot, "a game of pool", |l| {
        l == "TRACE game started pool hot-seat"
    })
    .await;
    mo.expect(&mut bot, "someone's turn", |l| {
        l.starts_with("TRACE game turn seat=")
    })
    .await;
    for _ in 0..8 {
        keys(&wine, "Up");
    }
    keys(&wine, "space");
    let mut hashes = Vec::new();
    for seat in 0..2 {
        let line = mo
            .expect(&mut bot, "the table after the shot", |l| {
                l.starts_with(&format!("TRACE game log seat={seat} settled 1 "))
            })
            .await;
        hashes.push(line.rsplit(' ').next().unwrap().to_owned());
    }
    assert_eq!(hashes[0], hashes[1], "the two games differ");
    screenshot(&wine, "wine-8-pool");
    keys(&wine, "ctrl+shift+p");
    mo.expect(&mut bot, "the game closed", |l| l == "TRACE game closed")
        .await;

    // ---- closed to the tray, and shown again from it
    xdo(
        &wine,
        &["windowactivate", "--sync", &window, "key", "alt+F4"],
    );
    mo.expect(&mut bot, "closed to the tray", |l| {
        l == "TRACE closed to the tray"
    })
    .await;
    assert!(!mo.ended(), "closing the window ended the program");
    let tray = xdo(&wine, &["search", "--class", "stalonetray"]);
    let tray = tray.lines().next().expect("the tray").to_owned();
    // The first icon in the tray (stalonetray's icons are 24 points).
    click_in(&wine, &tray, 12, 12);
    mo.expect(&mut bot, "shown from the tray", |l| l == "TRACE tray shows")
        .await;
    window_of(&wine);

    // ---- a second start on the same directory
    let mut second = App::start("second", windows_program(&mo_dir, &[]));
    let said = second
        .expect(&mut bot, "the second start's first word", |l| {
            l == "TRACE second" || l.starts_with("TRACE identity ")
        })
        .await;
    if said == "TRACE second" {
        mo.expect(&mut bot, "the first start told", |l| l == "TRACE reopened")
            .await;
    } else {
        // Wine 9 makes a second "first instance" of a named pipe where
        // Windows refuses it, and Rune's single instance rests on that
        // refusal. Only where the probe finds exactly that is it skipped.
        let probe = Command::new("wine")
            .arg(var("WINE_PIPE_PROBE"))
            .output()
            .expect("the probe");
        let found = String::from_utf8_lossy(&probe.stdout).trim().to_owned();
        assert_eq!(
            found, "made",
            "a second start ran beside the first, on a system that keeps the first pipe"
        );
        println!(
            "SKIPPED: the hand-over to the first start: Wine makes a second \
             FILE_FLAG_FIRST_PIPE_INSTANCE pipe of one name, which Windows refuses"
        );
    }
    drop(second);

    drop(mo);
    server.stop().await;
}

/// The program updating itself: the installed copy is offered a newer
/// version by a server over HTTPS, loads it, and on Restart hands it to
/// the installer (`/S --updated`), which waits for it to end, writes over
/// it and starts the new one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Wine, a display and the installers: run ./windows-use.sh"]
async fn an_update_through_the_installer() {
    let wine = var("WINE_DISPLAY");
    let scratch = PathBuf::from(var("WINE_SCRATCH"));
    let installed = PathBuf::from(var("WINE_INSTALLED"));
    let server_dir = scratch.join("update-server");
    let desktop = server_dir.join("desktop");
    std::fs::create_dir_all(&desktop).unwrap();
    let file = "schatter-native-9.9.9-windows-x86_64-setup.exe";
    std::fs::copy(var("WINE_SETUP_NEWER"), desktop.join(file)).unwrap();
    let releases = Identity::generate("Releases").unwrap();
    hand_out(&desktop, file, "9.9.9", &releases);
    let (mut server, _) = TestServer::start(
        &server_dir,
        &[
            format!("--tls-cert={}", var("WINE_TLS_CERT")),
            format!("--tls-key={}", var("WINE_TLS_KEY")),
            "--open".to_owned(),
        ],
    )
    .await;
    let url = format!("https://localhost:{}", server.addr.port());

    let dir = scratch.join("updating");
    std::fs::create_dir_all(&dir).unwrap();
    let mut command = Command::new("wine");
    command
        .arg(&installed)
        .args(["--address", &url, "--name", "Up"])
        .env("SCHATTER_NATIVE_DIR", windows_path(&dir))
        .env("SCHATTER_AUDIO", "null")
        .env("SCHATTER_TEST_RELEASE_KEY", releases.id())
        .env("DISPLAY", &wine);
    let mut up = App::start("installed", command);
    up.expect_alone("the server's offer", |l| {
        l.starts_with("TRACE offer 9.9.9 https://localhost:")
    })
    .await;
    let window = window_of(&wine);
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot(&wine, "wine-9-offer");
    // Update, in the card that floats at the top, left of Dismiss.
    click_in(&wine, &window, 776, 45);
    up.expect_alone("loading", |l| l == "TRACE update loading 9.9.9")
        .await;
    up.expect_alone("loaded and checked", |l| l == "TRACE update ready")
        .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot(&wine, "wine-10-loaded");
    // Restart now, where Update was.
    click_in(&wine, &window, 1044, 21);
    up.expect_alone("the installer started", |l| l == "TRACE update installed")
        .await;
    let deadline = Instant::now() + PATIENCE;
    while !up.ended() {
        assert!(Instant::now() < deadline, "the program did not end");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    // The installer writes the new version over it and starts it: the
    // registry says 9.9.9, and a window is there again.
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let out = Command::new("wine")
            .args([
                "reg",
                "query",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\SchatterNative",
                "/v",
                "DisplayVersion",
            ])
            .output()
            .expect("wine reg");
        if String::from_utf8_lossy(&out.stdout).contains("9.9.9") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the installer did not install 9.9.9"
        );
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    window_of(&wine);
    // What was loaded is removed by the new start.
    let loaded = dir.join("update").join("schatter-native-update.exe");
    while loaded.exists() {
        assert!(
            Instant::now() < deadline,
            "the new start left what was loaded"
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    println!("  the installer put 9.9.9 in place and started it");
    screenshot(&wine, "wine-11-updated");
    server.stop().await;
}
