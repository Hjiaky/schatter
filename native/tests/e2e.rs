//! The program as a person uses it, from the outside: a real server, the
//! real binary in a window on a (virtual) display, keys pressed into it,
//! and a second participant made of the core, who checks what arrives
//! and plays pool against it with the game host the program uses.
//!
//! It needs a display with a window manager and `xdotool`, so it is not
//! part of `cargo test`: run `./e2e.sh`, which sets those up.

use std::collections::HashMap;
use std::io::BufRead;
use std::net::SocketAddr;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use clap::Parser;
use schatter_audio::{FRAME, MonoDecoder, VoiceEncoder, purity};
use schatter_core::voice::{Call, Source, TrackId, TrackKind, VideoCodec, VoiceEvent};
use schatter_core::wire::{Action, ChannelKind, Frame, Message};
use schatter_core::{Event, Identity, Options, Session, State};
use schatter_game::{GameHandle, Inlet, Input, Link, POOL, POOL_SHA256, Setup, input};
use schatter_server::Server;
use schatter_server::config::Config;
use schatter_video::{Decoder, Encoder, Picture};

/// A server that can be stopped and started again on the same port.
struct TestServer {
    addr: SocketAddr,
    dir: std::path::PathBuf,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    done: Option<tokio::task::JoinHandle<()>>,
}

impl TestServer {
    async fn start(dir: std::path::PathBuf, port: u16) -> (Self, Option<String>) {
        let args = [
            "schatter".to_owned(),
            format!("--listen=127.0.0.1:{port}"),
            "--voice-port=0".to_owned(),
            "--voice-ip=127.0.0.1".to_owned(),
            format!("--data-dir={}", dir.display()),
            "--guest-mode=off".to_owned(),
        ];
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
                dir,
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

    fn url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

/// The program under test, and what it prints with `--trace`.
struct App {
    child: Child,
    lines: Receiver<String>,
    seen: Vec<String>,
    /// What Rune's debug build said is wrong with what was shown (a
    /// control a screen reader cannot name): each fails the test at its
    /// end, as in the look test.
    faults: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    errors: Option<std::thread::JoinHandle<()>>,
}

/// A line of Rune's debug build that names a fault of the view.
fn view_fault(line: &str) -> bool {
    line.contains("has no name a screen reader can say")
        || line.contains("a growth stack must be the last")
}

impl App {
    fn start(args: &[&str], dir: &std::path::Path) -> Self {
        Self::start_scaled(args, dir, None)
    }

    /// Started with the waits between tries at a server that is not there
    /// cut to `scale` of what they are (`SCHATTER_RETRY_SCALE`): the tries
    /// and their number are the same, so that giving up is seen in seconds.
    fn start_scaled(args: &[&str], dir: &std::path::Path, scale: Option<&str>) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_schatter-native"));
        if let Some(scale) = scale {
            command.env("SCHATTER_RETRY_SCALE", scale);
        }
        let mut child = command
            .args(args)
            .arg("--trace")
            .env("SCHATTER_NATIVE_DIR", dir)
            // No sound card here: the microphone is a tone of 1000 Hz, and
            // what would be played is measured instead.
            .env("SCHATTER_AUDIO", "tone:1000")
            // A steady tone is no voice: the voice gate starts switched
            // off, so that the tone arrives as it was made. It is turned on
            // (Ctrl+G) to see that it then sends none of it.
            .env("SCHATTER_GATE", "off")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the program starts");
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let faults = std::sync::Arc::<std::sync::Mutex<Vec<String>>>::default();
        let heard = faults.clone();
        // Passed on as it comes.
        let errors = std::thread::spawn(move || {
            for line in std::io::BufReader::new(stderr)
                .lines()
                .map_while(Result::ok)
            {
                eprintln!("{line}");
                if view_fault(&line) {
                    heard.lock().unwrap().push(line);
                }
            }
        });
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
            faults,
            errors: Some(errors),
        }
    }

    /// Waits for a line of the trace that `fits`, among those not yet
    /// asked about and those to come. The bot is kept running meanwhile.
    async fn expect(&mut self, bot: &mut Bot, what: &str, fits: impl Fn(&str) -> bool) -> String {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            while let Ok(line) = self.lines.try_recv() {
                println!("  app: {line}");
                self.seen.push(line);
            }
            if let Some(at) = self.seen.iter().position(|l| fits(l)) {
                return self.seen.remove(at);
            }
            assert!(Instant::now() < deadline, "the program never said: {what}");
            bot.run(Duration::from_millis(100)).await;
        }
    }

    /// Whether a line that `fits` was printed, without waiting for one.
    fn saw(&mut self, fits: impl Fn(&str) -> bool) -> Option<String> {
        while let Ok(line) = self.lines.try_recv() {
            println!("  app: {line}");
            self.seen.push(line);
        }
        let at = self.seen.iter().position(|l| fits(l))?;
        Some(self.seen.remove(at))
    }

    /// What was printed since the last call, kept from `expect` too.
    fn take(&mut self) -> Vec<String> {
        while let Ok(line) = self.lines.try_recv() {
            self.seen.push(line);
        }
        std::mem::take(&mut self.seen)
    }

    /// Forgets what was printed so far, so that the next `expect` is
    /// about what happens from now on.
    fn forget(&mut self) {
        while let Ok(line) = self.lines.try_recv() {
            println!("  app: {line}");
        }
        self.seen.clear();
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // What it said last is read before it is judged (a moment at most:
        // a helper it started may hold the pipe open).
        if let Some(errors) = self.errors.take() {
            let until = Instant::now() + Duration::from_secs(2);
            while !errors.is_finished() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let faults = self.faults.lock().unwrap();
        if !std::thread::panicking() {
            assert!(
                faults.is_empty(),
                "faults of the view:\n{}",
                faults.join("\n")
            );
        }
    }
}

fn click(x: u32, y: u32) {
    xdotool(&["mousemove", &x.to_string(), &y.to_string()]);
    std::thread::sleep(Duration::from_millis(150));
    xdotool(&["click", "1"]);
}

/// Waits until a pixel of the square at `x`, `y` of `size` on the screen
/// `fits`.
fn until_shown(what: &str, x: u32, y: u32, size: u32, fits: impl Fn((u8, u8, u8)) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let out = Command::new("import")
            .args(["-window", "root", "-crop"])
            .arg(format!("{size}x{size}+{x}+{y}"))
            .args(["-depth", "8", "txt:-"])
            .output()
            .expect("ImageMagick is installed");
        // Lines like "3,4: (74,85,63)  #4A553F  srgb(74,85,63)".
        let shown = String::from_utf8_lossy(&out.stdout).lines().any(|line| {
            let Some(rgb) = line.split_once('(').and_then(|(_, r)| r.split_once(')')) else {
                return false;
            };
            let c: Vec<u8> = rgb
                .0
                .split(',')
                .filter_map(|v| v.trim().parse().ok())
                .collect();
            c.len() >= 3 && fits((c[0], c[1], c[2]))
        });
        if shown {
            return;
        }
        assert!(Instant::now() < deadline, "the window never showed: {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn xdotool(args: &[&str]) {
    let status = Command::new("xdotool")
        .args(args)
        .status()
        .expect("xdotool is installed");
    assert!(status.success(), "xdotool {args:?}");
}

/// The button on a tile that takes its screen out into a window.
const APART: (u32, u32) = (1152, 161);

/// The id of the window whose title is like `name`.
fn window_named(name: &str) -> Option<String> {
    let out = Command::new("xdotool")
        .args(["search", "--onlyvisible", "--name", name])
        .output()
        .ok()?;
    let ids = String::from_utf8(out.stdout).ok()?;
    ids.lines().next().map(str::to_owned)
}

/// How large the window `id` is.
fn size_of(id: &str) -> (u32, u32) {
    let out = Command::new("xdotool")
        .args(["getwindowgeometry", "--shell", id])
        .output()
        .expect("xdotool is installed");
    let out = String::from_utf8_lossy(&out.stdout).into_owned();
    let of = |name: &str| {
        out.lines()
            .find_map(|l| l.strip_prefix(name)?.parse().ok())
            .unwrap_or(0)
    };
    (of("WIDTH="), of("HEIGHT="))
}

fn screenshot(name: &str) {
    if let Some(dir) = std::env::var_os("E2E_SHOTS") {
        let path = std::path::Path::new(&dir).join(format!("{name}.png"));
        let _ = Command::new("import")
            .args(["-window", "root"])
            .arg(path)
            .status();
    }
}

/// The second participant: the core, an Opus tone for a voice, and
/// pictures of one colour for a screen.
struct Bot {
    session: Session,
    state: State,
    frames: Vec<Frame>,
    call: Option<Call>,
    connected: bool,
    encoder: VoiceEncoder,
    phase: f32,
    talking: bool,
    tracks: HashMap<TrackId, (TrackKind, Source)>,
    audio: HashMap<TrackId, Vec<Arc<[u8]>>>,
    video: HashMap<TrackId, Vec<Arc<[u8]>>>,
    /// What this bot shows as its screen, if it shares one.
    screen: Option<(Encoder, [u8; 3])>,
    screen_ready: bool,
    keyframe: bool,
    ticks: u32,
    /// A bad network on the way from this bot: frames lost, the rest held
    /// back and let go in bursts. Each frame keeps its place in time.
    rough: bool,
    seed: u32,
    held: std::collections::VecDeque<(Vec<u8>, u64)>,
    spoken: u64,
    /// The table it sits at, and the game there once two sit at it.
    table: Option<String>,
    game: Option<BotGame>,
}

/// The bot's game: the same host and module as the program's.
struct BotGame {
    handle: GameHandle,
    inlet: Inlet,
    sealed: tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>,
    seat: u32,
    /// What its game said, in order: "settled <n> <hash>" and the like.
    logs: Vec<String>,
}

/// What the bot's game sends, to be sent on its session.
struct ToSession(tokio::sync::mpsc::UnboundedSender<Vec<u8>>);

impl Link for ToSession {
    fn send(&mut self, _from: &str, sealed: Vec<u8>) {
        let _ = self.0.send(sealed);
    }
}

async fn next_sealed(game: &mut Option<BotGame>) -> Option<Vec<u8>> {
    match game {
        Some(game) => game.sealed.recv().await,
        None => std::future::pending().await,
    }
}

const BOT_TONE: f32 = 600.0;
const SHARE: (u32, u32) = (640, 360);

impl Bot {
    fn new(session: Session, ready: schatter_core::wire::Ready) -> Self {
        Self {
            session,
            state: State::new(ready),
            frames: Vec::new(),
            call: None,
            connected: false,
            encoder: VoiceEncoder::new().unwrap(),
            phase: 0.0,
            talking: true,
            tracks: HashMap::new(),
            audio: HashMap::new(),
            video: HashMap::new(),
            screen: None,
            screen_ready: false,
            keyframe: true,
            ticks: 0,
            table: None,
            game: None,
            rough: false,
            seed: 12_345,
            held: std::collections::VecDeque::new(),
            spoken: 0,
        }
    }

    /// Starts its game at the table once two sit there, as the program
    /// does: the first two are the seats.
    fn start_game(&mut self, me: &Identity, users: &[String]) {
        let seats: Vec<String> = users.iter().take(2).cloned().collect();
        let seat = seats.iter().position(|u| u == me.id()).unwrap() as u32;
        let (tx, sealed) = tokio::sync::mpsc::unbounded_channel();
        let setup = Setup {
            wasm: Arc::from(POOL),
            server: self.session.server_id().to_owned(),
            table: self.table.clone().unwrap(),
            seats,
            locals: vec![(seat, me.clone())],
        };
        let handle = GameHandle::spawn(setup, move |_| Box::new(ToSession(tx)));
        self.game = Some(BotGame {
            inlet: handle.inlet(),
            handle,
            sealed,
            seat,
            logs: Vec::new(),
        });
    }

    /// Whether its game waits for it to shoot.
    fn to_shoot(&self) -> bool {
        self.game
            .as_ref()
            .and_then(|g| g.handle.newest())
            .is_some_and(|p| p.your_turn)
    }

    /// A shot at full power, with keys, as a person would.
    fn shoot(&self) {
        let game = self.game.as_ref().unwrap();
        let key = |key| Input {
            kind: input::KEY,
            x: 0,
            y: 0,
            key,
        };
        for _ in 0..8 {
            game.handle.input(key(input::UP_KEY));
        }
        game.handle.input(key(input::SPACE));
    }

    /// The hash its game said after shot `n`.
    fn settled(&self, n: u32) -> Option<String> {
        let prefix = format!("settled {n} ");
        self.game
            .as_ref()?
            .logs
            .iter()
            .find_map(|l| l.strip_prefix(&prefix).map(str::to_owned))
    }

    async fn run(&mut self, time: Duration) {
        let end = tokio::time::Instant::now() + time;
        let mut tick = tokio::time::interval(Duration::from_millis(20));
        loop {
            tokio::select! {
                _ = tokio::time::sleep_until(end) => return,
                event = self.session.next() => match event {
                    // What arrives at the table goes to its game.
                    Some(Event::Frame(Frame::TableData { id, from, bytes, .. })) => {
                        if self.table.as_deref() == Some(id.as_str())
                            && let Some(game) = &self.game
                        {
                            game.inlet.deliver(&from, bytes);
                        }
                    }
                    Some(Event::Frame(frame)) => {
                        if !self.call.as_ref().is_some_and(|call| call.signal(&frame)) {
                            self.state.apply(&frame);
                            self.frames.push(frame);
                        }
                    }
                    Some(Event::Closed(_)) | None => {
                        // The server was stopped under it; the test says when.
                        tokio::time::sleep_until(end).await;
                        return;
                    }
                    Some(other) => panic!("{other:?}"),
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
                    Some(VoiceEvent::ScreenReady { .. }) => {
                        self.screen_ready = true;
                        self.keyframe = true;
                    }
                    Some(VoiceEvent::ScreenEnded) => self.screen_ready = false,
                    Some(VoiceEvent::KeyframeWanted) => self.keyframe = true,
                    // Cameras have a test of their own (`camera.rs`).
                    Some(
                        VoiceEvent::CameraReady { .. }
                        | VoiceEvent::CameraEnded
                        | VoiceEvent::CameraKeyframeWanted
                        | VoiceEvent::SmallKeyframeWanted { .. },
                    ) => {}
                    // What the connection carries is the program's to follow.
                    Some(VoiceEvent::Estimate(_) | VoiceEvent::Link(_)) => {}
                    Some(VoiceEvent::Closed(_)) | None => {
                        self.call = None;
                        self.connected = false;
                    }
                },
                Some(sealed) = next_sealed(&mut self.game) => {
                    if let Some(table) = &self.table {
                        self.session.table_send(table, &sealed).await.unwrap();
                    }
                }
                _ = tick.tick() => {
                    self.produce();
                    if let Some(game) = &mut self.game {
                        for event in game.handle.events() {
                            if let schatter_game::Event::Log { text, .. } = event {
                                println!("  bot game: {text}");
                                game.logs.push(text);
                            } else {
                                println!("  bot game: {event:?}");
                            }
                        }
                    }
                }
            }
        }
    }

    fn produce(&mut self) {
        let Some(call) = &self.call else { return };
        if !self.connected {
            return;
        }
        self.ticks += 1;
        if self.talking {
            let step = std::f32::consts::TAU * BOT_TONE / 48_000.0;
            let pcm: Vec<f32> = (0..FRAME)
                .map(|_| {
                    let s = 0.3 * self.phase.sin();
                    self.phase = (self.phase + step) % std::f32::consts::TAU;
                    s
                })
                .collect();
            let frame = self.encoder.encode(&pcm).unwrap();
            let at = self.spoken;
            self.spoken += FRAME as u64;
            if self.rough {
                self.seed = self
                    .seed
                    .wrapping_mul(1_664_525)
                    .wrapping_add(1_013_904_223);
                let roll = self.seed >> 24;
                // One frame in ten lost; the rest let go one to five at a
                // time, up to 100 ms late.
                if roll >= 26 {
                    self.held.push_back((frame.clone(), at));
                }
                if self.held.len() > (roll % 5) as usize {
                    for (frame, at) in self.held.drain(..) {
                        call.send_voice_at(&frame, FRAME as u32, at);
                    }
                }
            } else {
                call.send_voice_at(&frame, FRAME as u32, at);
            }
            // The same, as the sound of the screen while it is shared.
            if self.screen_ready && self.screen.is_some() {
                call.send_screen_audio(&frame, FRAME as u32);
            }
        }
        // Ten pictures a second, each all of one colour.
        if self.screen_ready
            && self.ticks.is_multiple_of(5)
            && let Some((encoder, [r, g, b])) = &mut self.screen
        {
            let picture = Picture {
                width: SHARE.0,
                height: SHARE.1,
                bgra: [*b, *g, *r, 255].repeat((SHARE.0 * SHARE.1) as usize),
            };
            let frame = encoder
                .encode(&picture, std::mem::take(&mut self.keyframe))
                .unwrap();
            if !frame.is_empty() {
                call.send_screen_video(VideoCodec::H264, &frame);
            }
        }
    }

    /// Runs until `done` holds.
    async fn until(&mut self, what: &str, mut done: impl FnMut(&mut Bot) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done(self) {
            assert!(Instant::now() < deadline, "the bot never saw: {what}");
            self.run(Duration::from_millis(100)).await;
        }
    }

    /// The first frame for which `pick` gives something, taken out.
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

    fn track(&self, kind: TrackKind, source: &Source) -> Option<TrackId> {
        self.tracks
            .iter()
            .find(|(_, (k, s))| *k == kind && s == source)
            .map(|(id, _)| *id)
    }
}

async fn next_voice(call: &mut Option<Call>) -> Option<VoiceEvent> {
    match call {
        Some(call) => call.next().await,
        None => std::future::pending().await,
    }
}

/// `seconds` of a tone of `hz` as a WAV: 48 kHz, mono, 16 bits.
fn wav_of(hz: f32, seconds: u32) -> Vec<u8> {
    let pcm: Vec<u8> = (0..48_000 * seconds)
        .flat_map(|i| {
            (((i as f32 * hz * std::f32::consts::TAU / 48_000.0).sin() * 16_000.0) as i16)
                .to_le_bytes()
        })
        .collect();
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&48_000u32.to_le_bytes());
    out.extend_from_slice(&96_000u32.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(&pcm);
    out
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

fn close(a: (u8, u8, u8), b: (u8, u8, u8), by: i32) -> bool {
    let d = |x: u8, y: u8| (i32::from(x) - i32::from(y)).abs();
    d(a.0, b.0) <= by && d(a.1, b.1) <= by && d(a.2, b.2) <= by
}

/// `centre=#rrggbb` of a trace line.
fn centre_of(line: &str) -> Option<(u8, u8, u8)> {
    let hex = line.split("centre=#").nth(1)?.get(..6)?;
    let n = u32::from_str_radix(hex, 16).ok()?;
    Some(((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn the_program_from_the_outside() {
    let scratch = std::env::temp_dir().join(format!("schatter-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();

    // A port that is free now and can be bound again after a restart.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let (mut server, claim) = TestServer::start(scratch.join("server"), port).await;

    // Olivia, made of the core, owns the server and invites Mo.
    let olivia = Identity::generate("Olivia").unwrap();
    let mut options = Options::new(&server.url());
    options.claim = claim;
    let (session, ready) = Session::connect(&olivia, &options).await.unwrap();
    let general = ready
        .channels
        .iter()
        .find(|c| c.kind == ChannelKind::Text)
        .unwrap()
        .id
        .clone();
    let lounge = ready
        .channels
        .iter()
        .find(|c| c.kind == ChannelKind::Voice)
        .unwrap()
        .id
        .clone();
    let mut bot = Bot::new(session, ready);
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

    // Mo is the program.
    let app_dir = scratch.join("app");
    // The theme the colours below are measured in, whatever the display
    // says of light and dark.
    std::fs::create_dir_all(&app_dir).unwrap();
    // In a PipeWire session (`share-sound.sh`), the screen is shared with
    // its sound.
    let with_sound = std::env::var_os("SCHATTER_E2E_SOUND").is_some();
    std::fs::write(
        app_dir.join("settings.json"),
        format!(
            r#"{{"theme":"moss-dark","global_mute":"ctrl+alt+KeyM","share_sound":{with_sound}}}"#
        ),
    )
    .unwrap();
    let mut app = App::start(
        &[
            "--address",
            &server.url(),
            "--invite",
            &invite,
            "--name",
            "Mo",
        ],
        &app_dir,
    );
    let mo = app
        .expect(&mut bot, "its identity", |l| {
            l.starts_with("TRACE identity ")
        })
        .await
        .rsplit(' ')
        .next()
        .unwrap()
        .to_owned();
    app.expect(&mut bot, "being online", |l| l.starts_with("TRACE online"))
        .await;
    app.expect(&mut bot, "the server's state", |l| {
        l.starts_with("TRACE ready members=2")
    })
    .await;
    screenshot("1-online");

    // ---- text, both ways, signed
    bot.session
        .say(&general, "hello from the core", None)
        .await
        .unwrap();
    app.expect(&mut bot, "Olivia's message", |l| {
        l == "TRACE message general Olivia signed hello from the core"
    })
    .await;
    // Typed into the window; the line to write in has the focus.
    xdotool(&["type", "--delay", "20", "hello from the window"]);
    xdotool(&["key", "Return"]);
    let typed: Message = bot
        .wait("Mo's message", |f| match f {
            Frame::Message { m } if m.author == mo => Some(m.clone()),
            _ => None,
        })
        .await;
    assert_eq!(typed.content, "hello from the window");
    assert!(typed.verified, "the program signs what it sends");
    app.expect(&mut bot, "its own message back", |l| {
        l == "TRACE message general Mo signed hello from the window"
    })
    .await;
    // Typing is doing something: the one server connected, which keeps
    // presence, was told so, once.
    app.expect(&mut bot, "being active", |l| l == "TRACE active 1")
        .await;
    assert!(
        app.saw(|l| l.starts_with("TRACE active")).is_none(),
        "told of being active more than once in half a minute"
    );
    screenshot("2-text");
    // The line's own menu, which the program draws where the desktop has
    // none (Linux): from the Menu key, Cut takes what is chosen away, and
    // Paste, the one entry that can be pressed then, puts it back.
    app.forget();
    xdotool(&["type", "--delay", "20", "cut and pasted"]);
    xdotool(&["key", "ctrl+a"]);
    xdotool(&["key", "Menu"]);
    app.expect(&mut bot, "the line's menu", |l| l == "TRACE field menu")
        .await;
    std::thread::sleep(Duration::from_millis(300));
    screenshot("2b-field-menu");
    xdotool(&["key", "Return"]);
    std::thread::sleep(Duration::from_millis(300));
    xdotool(&["key", "Menu"]);
    app.expect(&mut bot, "the line's menu again", |l| {
        l == "TRACE field menu"
    })
    .await;
    std::thread::sleep(Duration::from_millis(300));
    xdotool(&["key", "Return"]);
    std::thread::sleep(Duration::from_millis(300));
    xdotool(&["key", "Return"]);
    let pasted: Message = bot
        .wait("the message cut and pasted", |f| match f {
            Frame::Message { m } if m.author == mo => Some(m.clone()),
            _ => None,
        })
        .await;
    assert_eq!(pasted.content, "cut and pasted");
    // Text to select, as on the web: dragged across, the last message
    // stays selected (the line to write in does not take the keys back
    // from it), Ctrl+C copies its text, without whose it was or when
    // though all of it is taken, and pasted into the line it is sent
    // again.
    std::thread::sleep(Duration::from_millis(1500));
    xdotool(&["mousemove", "497", "839"]);
    std::thread::sleep(Duration::from_millis(200));
    xdotool(&["mousedown", "1"]);
    for x in (505..=705).step_by(10) {
        xdotool(&["mousemove", &x.to_string(), "839"]);
        std::thread::sleep(Duration::from_millis(20));
    }
    xdotool(&["mouseup", "1"]);
    std::thread::sleep(Duration::from_millis(300));
    screenshot("2c-selected");
    xdotool(&["key", "ctrl+c"]);
    std::thread::sleep(Duration::from_millis(300));
    click(800, 887);
    std::thread::sleep(Duration::from_millis(300));
    xdotool(&["key", "ctrl+v"]);
    std::thread::sleep(Duration::from_millis(300));
    xdotool(&["key", "Return"]);
    let copied: Message = bot
        .wait("the message copied", |f| match f {
            Frame::Message { m } if m.author == mo => Some(m.clone()),
            _ => None,
        })
        .await;
    assert_eq!(copied.content, "cut and pasted");
    // A right click on a message opens its menu at the pointer; its
    // "Copy text" takes what it says, sent here again.
    std::thread::sleep(Duration::from_millis(1500));
    xdotool(&["mousemove", "600", "839"]);
    std::thread::sleep(Duration::from_millis(200));
    xdotool(&["click", "3"]);
    let menu = format!("TRACE message menu {}", copied.id);
    app.expect(&mut bot, "the message's menu", |l| l == menu)
        .await;
    std::thread::sleep(Duration::from_millis(400));
    screenshot("2d-message-menu");
    click(650, 624);
    app.expect(&mut bot, "the message's text copied", |l| {
        l == "TRACE copied message"
    })
    .await;
    click(800, 887);
    std::thread::sleep(Duration::from_millis(300));
    xdotool(&["key", "ctrl+v"]);
    std::thread::sleep(Duration::from_millis(300));
    xdotool(&["key", "Return"]);
    let again: Message = bot
        .wait("the message's text sent again", |f| match f {
            Frame::Message { m } if m.author == mo => Some(m.clone()),
            _ => None,
        })
        .await;
    assert_eq!(again.content, copied.content);
    // Selected, its menu copies what is selected.
    std::thread::sleep(Duration::from_millis(1500));
    xdotool(&["mousemove", "497", "839"]);
    std::thread::sleep(Duration::from_millis(200));
    xdotool(&["mousedown", "1"]);
    for x in (505..=545).step_by(10) {
        xdotool(&["mousemove", &x.to_string(), "839"]);
        std::thread::sleep(Duration::from_millis(20));
    }
    xdotool(&["mouseup", "1"]);
    std::thread::sleep(Duration::from_millis(300));
    xdotool(&["click", "3"]);
    let menu = format!("TRACE message menu {} selection", again.id);
    app.expect(&mut bot, "the selection's menu", |l| l == menu)
        .await;
    std::thread::sleep(Duration::from_millis(400));
    screenshot("2e-selection-menu");
    click(579, 624);
    app.expect(&mut bot, "the selection copied", |l| {
        l == "TRACE copied selection"
    })
    .await;
    click(800, 887);
    std::thread::sleep(Duration::from_millis(300));
    xdotool(&["key", "ctrl+v"]);
    std::thread::sleep(Duration::from_millis(300));
    xdotool(&["key", "Return"]);
    let part: Message = bot
        .wait("the selection sent", |f| match f {
            Frame::Message { m } if m.author == mo => Some(m.clone()),
            _ => None,
        })
        .await;
    assert!(
        part.content.starts_with("cut")
            && part.content.len() < again.content.len()
            && again.content.starts_with(&part.content),
        "a part of {:?} copied as {:?}",
        again.content,
        part.content
    );
    std::thread::sleep(Duration::from_millis(300));
    // And on a channel, its own.
    xdotool(&["mousemove", "230", "191"]);
    std::thread::sleep(Duration::from_millis(200));
    xdotool(&["click", "3"]);
    app.expect(&mut bot, "the channel's menu", |l| {
        l.starts_with("TRACE channel menu ")
    })
    .await;
    std::thread::sleep(Duration::from_millis(400));
    screenshot("2f-channel-menu");
    click(286, 217);
    click(800, 887);
    std::thread::sleep(Duration::from_millis(300));
    xdotool(&["key", "ctrl+v"]);
    std::thread::sleep(Duration::from_millis(300));
    xdotool(&["key", "Return"]);
    let named: Message = bot
        .wait("the channel's name sent", |f| match f {
            Frame::Message { m } if m.author == mo => Some(m.clone()),
            _ => None,
        })
        .await;
    assert_eq!(named.content, "#general");
    // The keys open it too: the Menu key on the row that has them.
    // Shift+F6 goes to a pane (a landmark, as the web's `<nav>`, `<main>`
    // and `<aside>`: here the members), and Tab on through the servers
    // to the channels; a menu opened on the way is closed again.
    xdotool(&["key", "Escape"]);
    std::thread::sleep(Duration::from_millis(300));
    click(800, 887);
    std::thread::sleep(Duration::from_millis(500));
    xdotool(&["key", "shift+F6"]);
    std::thread::sleep(Duration::from_millis(500));
    app.take();
    let mut reached = false;
    for _ in 0..20 {
        xdotool(&["key", "Tab"]);
        std::thread::sleep(Duration::from_millis(100));
        xdotool(&["key", "Menu"]);
        bot.run(Duration::from_millis(400)).await;
        let said = app.take();
        for l in said.iter().filter(|l| !l.starts_with("TRACE drawn")) {
            println!("  app (keys): {l}");
        }
        if said.iter().any(|l| l.starts_with("TRACE channel menu ")) {
            reached = true;
            break;
        }
        // Another menu (a server's): closed, and on.
        if said.iter().any(|l| l == "TRACE menu opened") {
            xdotool(&["key", "Escape"]);
            bot.run(Duration::from_millis(600)).await;
        }
    }
    assert!(reached, "no channel's row took the Menu key");
    std::thread::sleep(Duration::from_millis(300));
    screenshot("2f-channel-menu-key");
    xdotool(&["key", "Escape"]);
    // The keys go back to the row a frame after the menu is gone.
    bot.run(Duration::from_millis(1000)).await;
    app.expect(&mut bot, "the menu closed, the keys back on the row", |l| {
        l == "TRACE menu closed keys=back"
    })
    .await;
    // Closed, the keys are back on the row: Shift+F10 opens it again.
    // On the CI's virtual display (after the shell's test) the key comes
    // with Alt held as well ("TRACE key Function(10) shift=true
    // alt=true"), and Alt+Shift+F10 is not the menu's key: there the Menu
    // key shows the keys are back.
    xdotool(&["key", "shift+F10"]);
    bot.run(Duration::from_millis(1500)).await;
    if app.saw(|l| l.starts_with("TRACE channel menu ")).is_none() {
        let modifiers = Command::new("xmodmap").arg("-pm").output();
        if let Ok(o) = modifiers {
            println!(
                "  modifiers: {}",
                String::from_utf8_lossy(&o.stdout).replace('\n', " | ")
            );
        }
        let layout = Command::new("xmodmap").arg("-pke").output();
        let f10 = layout
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .filter(|l| l.contains(" F10"))
                    .collect::<Vec<_>>()
                    .join("; ")
            })
            .unwrap_or_default();
        println!("  Shift+F10 opened no menu on this display; its F10: {f10}");
        xdotool(&["key", "Menu"]);
        app.expect(&mut bot, "the channel's menu again by the Menu key", |l| {
            l.starts_with("TRACE channel menu ")
        })
        .await;
    }
    std::thread::sleep(Duration::from_millis(300));
    xdotool(&["key", "Escape"]);
    std::thread::sleep(Duration::from_millis(300));
    // On a link, the menu has the link's entries too.
    click(800, 887);
    xdotool(&["type", "--delay", "20", "see https://example.org"]);
    xdotool(&["key", "Return"]);
    let linked: Message = bot
        .wait("the link sent", |f| match f {
            Frame::Message { m } if m.author == mo => Some(m.clone()),
            _ => None,
        })
        .await;
    std::thread::sleep(Duration::from_millis(1500));
    xdotool(&["mousemove", "580", "839"]);
    std::thread::sleep(Duration::from_millis(200));
    xdotool(&["click", "3"]);
    let menu = format!("TRACE message menu {} link", linked.id);
    app.expect(&mut bot, "the link's menu", |l| l == menu).await;
    std::thread::sleep(Duration::from_millis(400));
    screenshot("2g-link-menu");
    xdotool(&["key", "Escape"]);
    std::thread::sleep(Duration::from_millis(300));
    // A channel with something unread is marked read from its menu.
    bot.session
        .say(&lounge, "in the lounge", None)
        .await
        .unwrap();
    app.expect(&mut bot, "a message in the lounge", |l| {
        l == "TRACE message Lounge Olivia signed in the lounge"
    })
    .await;
    xdotool(&["mousemove", "230", "275"]);
    std::thread::sleep(Duration::from_millis(200));
    xdotool(&["click", "3"]);
    let menu = format!("TRACE channel menu {lounge}");
    app.expect(&mut bot, "the lounge's menu", |l| l == menu)
        .await;
    std::thread::sleep(Duration::from_millis(400));
    screenshot("2h-unread-menu");
    // Below the entry that opens what is written there.
    click(286, 337);
    let read = format!("TRACE read {lounge}");
    app.expect(&mut bot, "the lounge marked read", |l| l == read)
        .await;
    // A picture, pasted and sent, has a menu of its own: it opens in
    // the viewer from there.
    let png = std::env::temp_dir().join(format!("e2e-menu-{}.png", std::process::id()));
    let made = Command::new("convert")
        .args(["-size", "120x80", "xc:#c04040"])
        .arg(&png)
        .status()
        .expect("ImageMagick is installed");
    assert!(made.success());
    let held = Command::new("xclip")
        .args(["-selection", "clipboard", "-t", "image/png", "-i"])
        .arg(&png)
        .status()
        .expect("xclip is installed");
    assert!(held.success());
    std::thread::sleep(Duration::from_millis(300));
    click(800, 887);
    std::thread::sleep(Duration::from_millis(300));
    xdotool(&["key", "ctrl+v"]);
    std::thread::sleep(Duration::from_millis(800));
    xdotool(&["key", "Return"]);
    let pictured: Message = bot
        .wait("the picture sent", |f| match f {
            Frame::Message { m } if m.author == mo && !m.files.is_empty() => Some(m.clone()),
            _ => None,
        })
        .await;
    let _ = std::fs::remove_file(&png);
    // It is drawn (red), not "not read": its thumbnail is asked for once
    // the server holds the message, not while it waits.
    until_shown("the picture sent", 520, 790, 40, |(r, g, b)| {
        r > 150 && g < 110 && b < 110
    });
    screenshot("2i-picture");
    xdotool(&["mousemove", "550", "800"]);
    std::thread::sleep(Duration::from_millis(200));
    xdotool(&["click", "3"]);
    let menu = format!("TRACE message menu {} picture", pictured.id);
    app.expect(&mut bot, "the picture's menu", |l| l == menu)
        .await;
    std::thread::sleep(Duration::from_millis(400));
    screenshot("2j-picture-menu");
    click(611, 585);
    app.expect(&mut bot, "the picture in the viewer", |l| {
        l == "TRACE viewer 0 of 1"
    })
    .await;
    std::thread::sleep(Duration::from_millis(400));
    xdotool(&["key", "Escape"]);
    std::thread::sleep(Duration::from_millis(300));

    // ---- pool for two at this window: two games on the game thread, in
    // lockstep, each saying the hash of its table after every shot
    xdotool(&["key", "ctrl+shift+p"]);
    app.expect(&mut bot, "a game of pool", |l| {
        l == "TRACE game started pool hot-seat"
    })
    .await;
    for shot in 1..=2 {
        let turn = app
            .expect(&mut bot, "someone's turn", |l| {
                l.starts_with("TRACE game turn seat=")
            })
            .await;
        // The window draws what the game thread drew a moment later.
        bot.run(Duration::from_millis(500)).await;
        screenshot(&format!("8-pool-shot-{shot}"));
        // The second shot without sound.
        if shot == 2 {
            xdotool(&["key", "ctrl+shift+k"]);
            app.expect(&mut bot, "game sounds off", |l| {
                l == "TRACE game sounds off"
            })
            .await;
        }
        // Full power for the break, then the pointer's aim as it is.
        for _ in 0..8 {
            xdotool(&["key", "Up"]);
        }
        xdotool(&["key", "space"]);
        // The cue is heard as the shot is played, loud at full power, and
        // then the break's klack. The second shot goes where that player's
        // cue points: off a cushion, as it happens, into the corner
        // pocket. With sounds off, nothing is heard.
        let off = if shot == 2 { " off" } else { "" };
        let cue = format!("TRACE game sound cue 1000{off}");
        app.expect(&mut bot, "the cue's sound", |l| l == cue).await;
        app.expect(&mut bot, "what the cue ball met", |l| {
            let met = if shot == 1 {
                l.starts_with("TRACE game sound ball ")
            } else {
                l.starts_with("TRACE game sound ") && !l.starts_with("TRACE game sound cue ")
            };
            met && l.ends_with(off)
        })
        .await;
        let mut hashes = Vec::new();
        for seat in 0..2 {
            let line = app
                .expect(&mut bot, "the table after the shot", |l| {
                    l.starts_with(&format!("TRACE game log seat={seat} settled {shot} "))
                })
                .await;
            hashes.push(line.rsplit(' ').next().unwrap().to_owned());
        }
        assert_eq!(hashes[0], hashes[1], "the two games differ after {turn}");
    }
    bot.run(Duration::from_millis(500)).await;
    screenshot("9-pool-after-two-shots");
    xdotool(&["key", "ctrl+shift+k"]);
    app.expect(&mut bot, "game sounds on", |l| l == "TRACE game sounds on")
        .await;
    xdotool(&["key", "ctrl+shift+p"]);
    app.expect(&mut bot, "the game closed", |l| l == "TRACE game closed")
        .await;
    // The line to write in has the focus again.
    xdotool(&["type", "--delay", "20", "back from pool"]);
    xdotool(&["key", "Return"]);
    bot.wait("a message after the game", |f| match f {
        Frame::Message { m } if m.author == mo && m.content == "back from pool" => Some(()),
        _ => None,
    })
    .await;

    // ---- pool over the server
    pool_at_a_table(&mut app, &mut bot, &olivia, &mo, &general).await;
    // ---- an ephemeral message both ways, with a file in pieces, kept by
    // nobody
    let data: Vec<u8> = (0..300 * 1024u32).map(|i| (i * 7 % 251) as u8).collect();
    let file = schatter_core::ephemeral::File {
        name: "key.bin".into(),
        size: data.len() as u64,
        hash: schatter_core::ephemeral::hash(&data),
        mime: "application/octet-stream".into(),
        spoiler: false,
    };
    let eph = schatter_core::new_id().unwrap();
    let packed = bot
        .session
        .pack(&general, &eph, &[file], vec![data.clone().into()])
        .unwrap();
    bot.session
        .ephemeral_as(&eph, &general, "the door code is 4711", &packed, 60)
        .await
        .unwrap();
    let relay = bot
        .wait("the ephemeral message sent", |f| match f {
            Frame::EphSent { id, to, relay } if *id == eph => Some(*relay && *to == 1),
            _ => None,
        })
        .await;
    assert!(relay, "it went to Mo, and its file is awaited");
    for (at, piece) in data.chunks(192 * 1024).enumerate() {
        bot.session
            .eph_piece(&eph, 0, (at * 192 * 1024) as u64, piece)
            .await
            .unwrap();
        bot.wait("the piece passed on", |f| {
            matches!(f, Frame::EphAck { id } if *id == eph).then_some(())
        })
        .await;
    }
    app.expect(&mut bot, "Olivia's ephemeral message", |l| {
        l == "TRACE eph Olivia the door code is 4711 files=true"
    })
    .await;
    app.expect(&mut bot, "its file, whole and as signed", |l| {
        l == format!("TRACE eph-file key.bin {}", data.len())
    })
    .await;
    xdotool(&["key", "ctrl+e"]);
    app.expect(&mut bot, "writing ephemerally", |l| {
        l == "TRACE ephemeral true"
    })
    .await;
    xdotool(&["type", "--delay", "20", "a secret from the window"]);
    xdotool(&["key", "Return"]);
    let back = bot
        .wait("Mo's ephemeral message", |f| match f {
            Frame::Eph { e } if e.author == mo => Some(e.clone()),
            _ => None,
        })
        .await;
    assert_eq!(back.content, "a secret from the window");
    app.expect(&mut bot, "it reached Olivia", |l| {
        l == "TRACE eph-sent 1 relay=false"
    })
    .await;
    std::thread::sleep(Duration::from_millis(500));
    screenshot("2a-ephemeral");
    xdotool(&["key", "ctrl+e"]);
    app.expect(&mut bot, "writing as usual again", |l| {
        l == "TRACE ephemeral false"
    })
    .await;
    // Neither lies anywhere in the server's data directory.
    fn holds(dir: &std::path::Path, needle: &[u8]) -> bool {
        std::fs::read_dir(dir).unwrap().flatten().any(|e| {
            let path = e.path();
            if path.is_dir() {
                holds(&path, needle)
            } else {
                std::fs::read(&path).is_ok_and(|b| b.windows(needle.len()).any(|w| w == needle))
            }
        })
    }
    assert!(!holds(&server.dir, b"door code is 4711"));
    assert!(!holds(&server.dir, b"a secret from the window"));
    assert!(!holds(&server.dir, &data[1000..1064]));

    // ---- the microphone tested in the settings, outside a call
    xdotool(&["key", "ctrl+comma"]);
    app.expect(&mut bot, "the settings", |l| l == "TRACE dialog settings")
        .await;
    std::thread::sleep(Duration::from_millis(500));
    screenshot("2b-settings");
    // The Voice page (the dialog is as tall as a dialog may be: the
    // profile is longer than the least height of a page).
    click(495, 271);
    std::thread::sleep(Duration::from_millis(500));
    screenshot("2c-voice");
    click(731, 443);
    let heard = app
        .expect(&mut bot, "the microphone's level", |l| {
            // The first may come before any sound has.
            l.starts_with("TRACE mic ") && !l.starts_with("TRACE mic -100 ")
        })
        .await;
    // The test's tone is loud, and the gate is off: all of it goes through.
    let db: f32 = heard.split(' ').nth(2).unwrap().parse().unwrap();
    assert!(db > -30.0 && heard.ends_with("open=true"), "{heard}");
    std::thread::sleep(Duration::from_millis(500));
    screenshot("2d-mic-test");
    // Further down: how the sound is cleaned up.
    xdotool(&["mousemove", "890", "600"]);
    for _ in 0..10 {
        xdotool(&["click", "5"]);
    }
    std::thread::sleep(Duration::from_millis(500));
    // The wheel's turns are taken one by one; on a busy machine the last
    // may come after half a second. Its box, ticked, where the page ends
    // (the hint under the tones makes the page 63 pixels longer).
    until_shown(
        "the settings scrolled to their end",
        656,
        225,
        16,
        |(r, g, b)| g >= r + 20 && g >= b + 30,
    );
    screenshot("2e-clean-up");
    // Echo cancellation off and on again, as the web client's settings
    // have it; the automatic level on and off again.
    for on in [false, true] {
        click(664, 243);
        app.expect(&mut bot, "echo cancellation switched", |l| {
            l == format!("TRACE echo-cancellation {on}")
        })
        .await;
    }
    for on in [true, false] {
        click(664, 287);
        app.expect(&mut bot, "the automatic level switched", |l| {
            l.starts_with("TRACE gate ") && l.contains(&format!("level: {on}"))
        })
        .await;
    }
    xdotool(&["key", "Escape"]);

    // ---- voice, both ways
    bot.call = Some(Call::join(&bot.session.handle(), &lounge).await.unwrap());
    bot.until("its own voice connection", |bot| bot.connected)
        .await;
    xdotool(&["key", "ctrl+j"]);
    app.expect(&mut bot, "voice connected", |l| {
        l == "TRACE voice connected"
    })
    .await;
    let mo_voice = Source::Voice(mo.clone());
    bot.until("Mo's voice", |bot| {
        bot.track(TrackKind::Audio, &mo_voice)
            .and_then(|t| bot.audio.get(&t))
            .is_some_and(|frames| frames.len() >= 75)
    })
    .await;
    let track = bot.track(TrackKind::Audio, &mo_voice).unwrap();
    let heard = &bot.audio[&track];
    // The program's microphone is a tone of 1000 Hz: that is what arrives.
    let clean = clean_frames(heard, 1000.0);
    assert!(
        clean * 10 >= heard.len() * 8,
        "{clean} of {} frames are Mo's tone",
        heard.len()
    );
    // Lengths are not encrypted, so they say nothing of what is in a frame.
    let lengths: std::collections::BTreeSet<usize> = heard.iter().map(|f| f.len()).collect();
    assert_eq!(lengths.len(), 1, "frames of different lengths: {lengths:?}");
    // And the program hears Olivia: her voice is loud, and it is played.
    let olivia8 = &olivia.id()[..8];
    app.forget();
    app.expect(&mut bot, "hearing Olivia", |l| {
        l.strip_prefix(&format!("TRACE heard {olivia8} "))
            .and_then(|level| level.parse::<f32>().ok())
            .is_some_and(|level| level > 0.05)
    })
    .await;
    app.expect(&mut bot, "playing her", |l| {
        l.strip_prefix("TRACE playback ")
            .and_then(|level| level.parse::<f32>().ok())
            .is_some_and(|level| level > 0.05)
    })
    .await;
    screenshot("3-voice");
    // A right click on someone in the channel opens their menu, a click
    // their card (with their volume).
    app.forget();
    xdotool(&["mousemove", "253", "341"]);
    xdotool(&["click", "3"]);
    app.expect(&mut bot, "Olivia's menu", |l| {
        l == "TRACE person menu Olivia"
    })
    .await;
    std::thread::sleep(Duration::from_millis(300));
    xdotool(&["key", "Escape"]);
    std::thread::sleep(Duration::from_millis(300));
    xdotool(&["click", "1"]);
    app.expect(&mut bot, "Olivia's card", |l| l == "TRACE card Olivia")
        .await;
    std::thread::sleep(Duration::from_millis(400));
    screenshot("3b-occupant-card");
    xdotool(&["key", "Escape"]);
    std::thread::sleep(Duration::from_millis(300));

    // Muted, nothing of Mo arrives, and everyone is told.
    xdotool(&["key", "ctrl+m"]);
    bot.wait("Mo muted", |f| match f {
        Frame::VoiceState { state } if state.user == mo && state.muted => Some(()),
        _ => None,
    })
    .await;
    bot.run(Duration::from_millis(300)).await;
    let before = bot.audio[&track].len();
    bot.run(Duration::from_secs(1)).await;
    assert!(
        bot.audio[&track].len() <= before + 2,
        "sound from someone who is muted"
    );
    xdotool(&["key", "ctrl+m"]);
    bot.until("Mo's voice again", |bot| {
        bot.audio[&track].len() > before + 25
    })
    .await;

    // The key for muting works while another program is in front.
    let mut other = std::process::Command::new("xterm")
        .args(["-title", "another program"])
        .spawn()
        .expect("xterm");
    std::thread::sleep(Duration::from_secs(2));
    xdotool(&[
        "search",
        "--sync",
        "--class",
        "xterm",
        "windowactivate",
        "--sync",
    ]);
    let front = std::process::Command::new("xdotool")
        .args(["getactivewindow", "getwindowname"])
        .output()
        .unwrap();
    let front = String::from_utf8_lossy(&front.stdout).trim().to_owned();
    assert!(
        !front.is_empty() && !front.contains("Schatter"),
        "another program is in front, not {front:?}"
    );
    xdotool(&["key", "ctrl+alt+m"]);
    bot.wait("Mo muted from another program", |f| match f {
        Frame::VoiceState { state } if state.user == mo && state.muted => Some(()),
        _ => None,
    })
    .await;
    xdotool(&["key", "ctrl+alt+m"]);
    bot.wait("Mo unmuted from another program", |f| match f {
        Frame::VoiceState { state } if state.user == mo && !state.muted => Some(()),
        _ => None,
    })
    .await;
    let _ = other.kill();
    let _ = other.wait();
    xdotool(&["search", "--name", "^Schatter$", "windowactivate", "--sync"]);
    std::thread::sleep(Duration::from_millis(500));
    let before = bot.audio[&track].len();
    bot.until("Mo's voice after the other program", |bot| {
        bot.audio[&track].len() > before + 25
    })
    .await;

    // A long call over a bad network: Olivia's voice comes to the program
    // with a frame in ten lost and the rest up to 100 ms late, in bursts.
    // Every second the program has to play her, and send its own.
    if let Some(minutes) = std::env::var("SCHATTER_E2E_ROUGH_MINUTES")
        .ok()
        .and_then(|m| m.parse::<u64>().ok())
    {
        bot.rough = true;
        app.take();
        // `seconds` counts what the program said of her level.
        let (mut seconds, mut heard_in) = (0u32, 0u32);
        let (mut quiet_out, mut each) = (0u32, 0u32);
        for second in 0..minutes * 60 {
            let before = bot.audio[&track].len();
            bot.run(Duration::from_secs(1)).await;
            let sent = bot.audio[&track].len() - before;
            let lines = app.take();
            // The program says how loud she is about once a second: each
            // time, she has to be there.
            for level in lines
                .iter()
                .filter_map(|l| l.strip_prefix(&format!("TRACE heard {olivia8} ")))
                .filter_map(|v| v.parse::<f32>().ok())
            {
                seconds += 1;
                if level > 0.02 {
                    heard_in += 1;
                }
            }
            assert!(
                !lines.iter().any(|l| l.starts_with("TRACE voice closed")),
                "the call ended at {second} s"
            );
            each += 1;
            if sent < 40 {
                quiet_out += 1;
            }
            if second % 60 == 59 {
                println!(
                    "  {} min: Olivia heard {heard_in} of {seconds} times; Mo short in {quiet_out} s",
                    (second + 1) / 60
                );
            }
        }
        bot.rough = false;
        assert!(
            heard_in * 100 >= seconds * 95,
            "Olivia heard {heard_in} of {seconds} times"
        );
        assert!(
            seconds as u64 >= minutes * 50,
            "the program said her level {seconds} times"
        );
        assert!(
            quiet_out * 100 <= each * 2,
            "Mo's voice short in {quiet_out} of {each} s"
        );
    }

    // The voice gate "when I speak": a steady tone is not a voice, and
    // nothing of it is sent. Back to "always", it is sent again.
    app.forget();
    xdotool(&["key", "ctrl+g"]);
    app.expect(&mut bot, "the gate on", |l| {
        l.starts_with("TRACE gate ") && l.contains("Voice")
    })
    .await;
    // The tone that said the microphone is on again is taken out of it, as
    // an echo would be, and for that moment this one is not steady: the
    // gate takes some two seconds to know it for what it is again.
    bot.run(Duration::from_secs(3)).await;
    let before = bot.audio[&track].len();
    bot.run(Duration::from_secs(2)).await;
    assert!(
        bot.audio[&track].len() <= before + 2,
        "the gate sent {} frames of a tone",
        bot.audio[&track].len() - before
    );
    xdotool(&["key", "ctrl+g"]);
    app.expect(&mut bot, "the gate off", |l| {
        l.starts_with("TRACE gate ") && l.contains("Always")
    })
    .await;
    bot.until("Mo's voice once more", |bot| {
        bot.audio[&track].len() > before + 25
    })
    .await;

    // ---- watching a screen
    bot.screen = Some((
        Encoder::new(SHARE.0, SHARE.1, 10.0, 600_000).unwrap(),
        [220, 40, 40],
    ));
    bot.call.as_ref().unwrap().start_screen(true).await.unwrap();
    bot.until("the slots for its screen", |bot| bot.screen_ready)
        .await;
    app.expect(&mut bot, "Olivia sharing", |l| {
        l.starts_with("TRACE voicestate Olivia in=true screen=true")
    })
    .await;
    // What she calls it is shown with her name; this client sets none itself.
    bot.call
        .as_ref()
        .unwrap()
        .set_screen_title("Factorio")
        .await
        .unwrap();
    app.expect(&mut bot, "what Olivia's share is called", |l| {
        l.starts_with("TRACE voicestate Olivia in=true screen=true")
            && l.ends_with("title=Some(\"Factorio\")")
    })
    .await;
    app.forget();
    xdotool(&["key", "ctrl+shift+w"]);
    let line = app
        .expect(&mut bot, "pictures of her screen", |l| {
            l.starts_with(&format!("TRACE screen {olivia8} 640x360"))
                && centre_of(l).is_some_and(|c| close(c, (220, 40, 40), 30))
        })
        .await;
    println!("  red arrived: {line}");
    // Made at the tile's size, never larger than the screen, and only as
    // often as the window draws (`stage.rs`): what was made is said too.
    let made = app
        .expect(&mut bot, "what was made of her screen", |l| {
            l.strip_prefix(&format!("TRACE made {olivia8} "))
                .and_then(|rest| rest.split(' ').find_map(|p| p.strip_prefix("size=")))
                .and_then(|size| size.split_once('x'))
                .and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)))
                .is_some_and(|(w, h)| w > 0 && h > 0 && w <= 640 && h <= 360)
        })
        .await;
    println!("  made: {made}");
    // It comes with sound: the tile has a volume, and it can be muted.
    app.expect(&mut bot, "the sound of her screen", |l| {
        l == format!("TRACE screen-sound {olivia8} true")
    })
    .await;
    std::thread::sleep(Duration::from_millis(500));
    screenshot("4-watching-red");
    // (At the foot of the tile, which is as high as the picture is.)
    click(1119, 559);
    app.expect(&mut bot, "her screen muted", |l| {
        l == format!("TRACE screen-volume {olivia8} 0.0")
    })
    .await;
    click(1151, 559);
    app.expect(&mut bot, "her screen softer, and heard again", |l| {
        l == format!("TRACE screen-volume {olivia8} 0.9")
    })
    .await;
    // The picture changes: what is on screen follows.
    bot.screen.as_mut().unwrap().1 = [40, 60, 220];
    app.expect(&mut bot, "the picture turning blue", |l| {
        l.starts_with(&format!("TRACE screen {olivia8} 640x360"))
            && centre_of(l).is_some_and(|c| close(c, (40, 60, 220), 30))
    })
    .await;
    screenshot("5-watching-blue");
    // Taken out into a window of its own: gone from this one, made as large
    // as that window is, at whatever size that is given.
    let made = |l: &str| -> Option<(u32, u32)> {
        let rest = l.strip_prefix(&format!("TRACE made {olivia8} "))?;
        let size = rest.split(' ').find_map(|p| p.strip_prefix("size="))?;
        let (w, h) = size.split_once('x')?;
        Some((w.parse().ok()?, h.parse().ok()?))
    };
    xdotool(&["mousemove", "900", "400"]);
    std::thread::sleep(Duration::from_millis(300));
    screenshot("5a-tile-controls");
    click(APART.0, APART.1);
    app.expect(&mut bot, "her screen in a window of its own", |l| {
        l == format!("TRACE apart {olivia8} open")
    })
    .await;
    std::thread::sleep(Duration::from_millis(1500));
    screenshot("5a-apart");
    let apart = window_named("^Olivia.*Schatter$").expect("the window of her screen");
    for (width, height, most) in [("420", "500", (420, 237)), ("900", "240", (427, 240))] {
        xdotool(&["windowsize", &apart, width, height]);
        std::thread::sleep(Duration::from_millis(700));
        app.forget();
        let line = app
            .expect(&mut bot, "her screen made at the window's size", |l| {
                made(l).is_some_and(|(w, h)| w.abs_diff(most.0) <= 2 && h.abs_diff(most.1) <= 2)
            })
            .await;
        println!("  {width}x{height}: {line}");
    }
    screenshot("5a-apart-small");
    // A double click fills the screen with it, Escape goes back.
    xdotool(&["mousemove", "--window", &apart, "450", "120"]);
    std::thread::sleep(Duration::from_millis(300));
    app.forget();
    xdotool(&["click", "--repeat", "2", "--delay", "80", "1"]);
    // Made no larger than it was sent.
    app.expect(&mut bot, "her screen filling the screen", |l| {
        made(l).is_some_and(|size| size == (640, 360))
    })
    .await;
    assert_eq!(size_of(&apart), (1600, 1000), "the full screen's size");
    screenshot("5a-apart-full");
    app.forget();
    xdotool(&["key", "Escape"]);
    app.expect(&mut bot, "her screen in its window again", |l| {
        made(l).is_some_and(|(w, h)| w.abs_diff(427) <= 2 && h.abs_diff(240) <= 2)
    })
    .await;
    // Closed, it stands in the program's window again.
    xdotool(&["windowfocus", "--sync", &apart]);
    xdotool(&["key", "alt+F4"]);
    app.expect(&mut bot, "her screen back in the window", |l| {
        l == format!("TRACE apart {olivia8} closed")
    })
    .await;
    app.forget();
    app.expect(&mut bot, "her screen drawn here again", |l| {
        made(l).is_some_and(|(w, h)| (w, h) == (640, 360))
    })
    .await;
    std::thread::sleep(Duration::from_millis(500));
    screenshot("5a-back");
    // A double click on it fills the screen with it; Escape goes back.
    xdotool(&["mousemove", "900", "400"]);
    xdotool(&["click", "--repeat", "2", "--delay", "80", "1"]);
    app.expect(&mut bot, "her screen filling the screen", |l| {
        l == "TRACE stage full true"
    })
    .await;
    std::thread::sleep(Duration::from_millis(2500));
    screenshot("5b-full-screen");
    xdotool(&["key", "Escape"]);
    app.expect(&mut bot, "the window again", |l| {
        l == "TRACE stage full false"
    })
    .await;
    std::thread::sleep(Duration::from_millis(500));
    // She stops; the program stops watching by itself.
    bot.call.as_ref().unwrap().stop_screen().await.unwrap();
    bot.screen = None;
    app.expect(&mut bot, "the share ending", |l| {
        l.starts_with("TRACE voicestate Olivia in=true screen=false")
    })
    .await;

    // ---- sharing its own screen
    xdotool(&["key", "ctrl+shift+s"]);
    app.expect(&mut bot, "sharing", |l| l == "TRACE sharing on")
        .await;
    bot.wait("Mo sharing", |f| match f {
        Frame::VoiceState { state } if state.user == mo && state.screen => Some(()),
        _ => None,
    })
    .await;
    bot.call.as_ref().unwrap().watch(&mo, true).await.unwrap();
    let mo_screen = Source::Screen(mo.clone());
    bot.until("pictures of Mo's screen", |bot| {
        bot.track(TrackKind::Video, &mo_screen)
            .and_then(|t| bot.video.get(&t))
            .is_some_and(|frames| frames.len() >= 15)
    })
    .await;
    if with_sound {
        // Another program plays 700 Hz: the other side hears it as the
        // sound of Mo's screen.
        let wav = app_dir.join("tone.wav");
        std::fs::write(&wav, wav_of(700.0, 6)).unwrap();
        let mut player = Command::new("pw-play").arg(&wav).spawn().expect("pw-play");
        bot.until("the sound of Mo's screen, a clean 700 Hz", |bot| {
            bot.track(TrackKind::Audio, &mo_screen)
                .and_then(|t| bot.audio.get(&t))
                .is_some_and(|frames| clean_frames(frames, 700.0) >= 25)
        })
        .await;
        let _ = player.kill();
        let _ = player.wait();
        println!("  the screen's sound arrived as a clean 700 Hz");
        // As long whatever plays; a byte while nothing does.
        let track = bot.track(TrackKind::Audio, &mo_screen).unwrap();
        let lengths: std::collections::BTreeSet<usize> =
            (bot.audio[&track].iter().map(|f| f.len()).filter(|n| *n > 1)).collect();
        assert_eq!(lengths.len(), 1, "frames of different lengths: {lengths:?}");
    }
    let track = bot.track(TrackKind::Video, &mo_screen).unwrap();
    let mut decoder = Decoder::new().unwrap();
    let pictures: Vec<Picture> = bot.video[&track]
        .iter()
        .filter_map(|f| decoder.decode(f).ok().flatten())
        .collect();
    assert!(
        pictures.len() >= 10,
        "{} of {} frames decoded",
        pictures.len(),
        bot.video[&track].len()
    );
    let last = pictures.last().unwrap();
    // The screen is 1600 × 1000 and is sent as it is: the web client's
    // default is no larger than 1920 × 1080.
    assert_eq!((last.width, last.height), (1600, 1000));
    // What is on it is the program's own window: the left column has the
    // colour of its panel, above the voice panel at its foot.
    let at = |x: u32, y: u32| {
        let i = ((y * last.width + x) * 4) as usize;
        (last.bgra[i + 2], last.bgra[i + 1], last.bgra[i])
    };
    let panel = at(200, 400);
    assert!(
        close(panel, (0x20, 0x1f, 0x1c), 14),
        "the panel came out as {panel:?}"
    );
    screenshot("6-sharing");
    xdotool(&["key", "ctrl+shift+s"]);
    app.expect(&mut bot, "sharing off", |l| l == "TRACE sharing off")
        .await;
    bot.wait("Mo not sharing", |f| match f {
        Frame::VoiceState { state } if state.user == mo && !state.screen => Some(()),
        _ => None,
    })
    .await;

    // ---- from one voice channel to another, without a gap
    bot.session
        .act(&Action::ChannelCreate {
            name: "Second".into(),
            kind: ChannelKind::Voice,
            view: None,
        })
        .await
        .unwrap();
    app.expect(&mut bot, "the new channel", |l| {
        l == "TRACE ready members=2 channels=3"
    })
    .await;
    let second = bot
        .state
        .channels
        .iter()
        .find(|c| c.name == "Second")
        .unwrap()
        .id
        .clone();
    app.forget();
    bot.frames.clear();
    let asked = Instant::now();
    xdotool(&["key", "ctrl+shift+j"]);
    app.expect(&mut bot, "voice in the other channel", |l| {
        l == "TRACE voice connected"
    })
    .await;
    assert!(
        asked.elapsed() < Duration::from_secs(8),
        "changing the channel took {:?}",
        asked.elapsed()
    );
    bot.until("Mo in the other channel", |bot| {
        bot.state
            .voice
            .get(&mo)
            .is_some_and(|v| v.channel.as_deref() == Some(second.as_str()))
    })
    .await;

    // ---- the same person joins from another device: this one lets go
    let twin =
        Identity::import(&std::fs::read_to_string(app_dir.join("identity.json")).unwrap()).unwrap();
    assert_eq!(twin.id(), mo);
    let (twin_session, _) = Session::connect(&twin, &Options::new(&server.url()))
        .await
        .unwrap();
    // Before the other joins: it is said as soon as that is done.
    app.forget();
    let mut twin_call = Call::join(&twin_session.handle(), &second).await.unwrap();
    app.expect(&mut bot, "being moved out", |l| {
        l == "TRACE voice closed moved"
    })
    .await;
    app.expect(&mut bot, "being told why", |l| {
        l == "TRACE voice-error false Voice was taken over by another of your devices."
    })
    .await;
    // It must not take the call back: for three seconds the other device
    // keeps it, and this one stays out.
    let kept = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            match twin_call.next().await {
                Some(VoiceEvent::Closed(why)) => break why,
                None => break "ended".into(),
                Some(_) => {}
            }
        }
    })
    .await;
    assert!(
        kept.is_err(),
        "the other device lost the call again: {kept:?}"
    );
    bot.run(Duration::from_millis(200)).await;
    assert!(
        !app.lines.try_iter().any(|l| l == "TRACE voice connected"),
        "it joined again by itself"
    );
    twin_call.leave().await;
    drop(twin_session);

    // ---- a join the server refuses is not tried again and again
    let in_an_hour = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
        + 3_600_000;
    bot.session
        .act(&Action::Timeout {
            user: mo.clone(),
            until: Some(in_an_hour),
            reason: None,
        })
        .await
        .unwrap();
    bot.until("Mo timed out", |bot| {
        bot.state
            .members
            .get(&mo)
            .is_some_and(|m| m.muted_until.is_some())
    })
    .await;
    app.forget();
    xdotool(&["key", "ctrl+j"]);
    app.expect(&mut bot, "the refusal", |l| l.starts_with("TRACE error "))
        .await;
    // Said until it is put away, not as a notice of a few seconds.
    app.expect(&mut bot, "the refusal kept in the sidebar", |l| {
        l.starts_with("TRACE voice-error false ")
    })
    .await;
    bot.run(Duration::from_secs(3)).await;
    assert!(
        !app.lines.try_iter().any(|l| l == "TRACE voice connected"),
        "in voice although the server said no"
    );
    assert!(
        !bot.state.voice.contains_key(&mo),
        "the server has Mo in voice"
    );
    bot.session
        .act(&Action::Timeout {
            user: mo.clone(),
            until: None,
            reason: None,
        })
        .await
        .unwrap();
    bot.until("the timeout lifted", |bot| {
        bot.state
            .members
            .get(&mo)
            .is_some_and(|m| m.muted_until.is_none())
    })
    .await;
    // Asked again by the person, it works again.
    app.forget();
    xdotool(&["key", "ctrl+j"]);
    app.expect(&mut bot, "voice again", |l| l == "TRACE voice connected")
        .await;
    bot.until("Mo in the lounge", |bot| {
        bot.state
            .voice
            .get(&mo)
            .is_some_and(|v| v.channel.as_deref() == Some(lounge.as_str()))
    })
    .await;

    // ---- a message the server does not take: Mo wrote too much, elsewhere
    app.forget();
    let (twin_session, _) = Session::connect(&twin, &Options::new(&server.url()))
        .await
        .unwrap();
    click(800, 887);
    xdotool(&["type", "--delay", "20", "said into the void"]);
    for _ in 0..20 {
        twin_session.say(&second, "too much", None).await.unwrap();
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    xdotool(&["key", "Return"]);
    app.expect(&mut bot, "the message refused", |l| {
        l.starts_with("TRACE error rate_limited")
    })
    .await;
    drop(twin_session);
    screenshot("7-not-sent");

    // ---- the server goes away and comes back
    app.forget();
    drop(bot);
    server.stop().await;
    app_expect_alone(&mut app, "noticing", |l| l.starts_with("TRACE closed")).await;
    let (mut server, _) = TestServer::start(server.dir.clone(), port).await;
    app_expect_alone(&mut app, "being online again", |l| {
        l.starts_with("TRACE online")
    })
    .await;
    // What the server did not take waits to be sent again.
    app_expect_alone(&mut app, "what was not sent", |l| l == "TRACE unsent 1").await;
    // It is in voice again without being asked, and what it knew is there.
    app_expect_alone(&mut app, "voice again", |l| l == "TRACE voice connected").await;
    let (session, ready) = Session::connect(&olivia, &Options::new(&server.url()))
        .await
        .unwrap();
    assert!(
        ready
            .voice
            .iter()
            .any(|v| v.user == mo && v.channel.as_deref() == Some(lounge.as_str()))
    );
    let mut bot = Bot::new(session, ready);
    bot.session
        .say(&general, "are you still there?", None)
        .await
        .unwrap();
    app.expect(&mut bot, "a message after the restart", |l| {
        l == "TRACE message general Olivia signed are you still there?"
    })
    .await;
    screenshot("7-after-restart");
    click(799, 842);
    let again: Message = bot
        .wait("what is sent again", |f| match f {
            Frame::Message { m } if m.author == mo && m.channel == general => Some(m.clone()),
            _ => None,
        })
        .await;
    assert_eq!(again.content, "said into the void");

    // ---- the next start goes where the last one went, as the same person
    drop(app);
    let mut app = App::start(&[], &app_dir);
    let again = app
        .expect(&mut bot, "its identity", |l| {
            l.starts_with("TRACE identity ")
        })
        .await;
    assert!(again.ends_with(&mo), "another identity after a restart");
    app.expect(&mut bot, "being online without being told where", |l| {
        l.starts_with("TRACE online")
    })
    .await;

    // ---- how a connection ends and is said to have ended, as on the web
    // Mo is in a call and is kicked: the call ends with a word that stays
    // until it is put away, the state of the server says why, and nothing
    // tries to connect again by itself.
    bot.run(Duration::from_secs(1)).await;
    let in_call = |bot: &mut Bot| {
        bot.state
            .voice
            .get(&mo)
            .is_some_and(|v| v.channel.as_deref() == Some(lounge.as_str()))
    };
    if !in_call(&mut bot) {
        xdotool(&["key", "ctrl+j"]);
        bot.until("Mo in a call to be kicked out of", |bot| in_call(bot))
            .await;
    }
    app.forget();
    bot.session
        .act(&Action::Kick {
            user: mo.clone(),
            reason: Some("Out you go.".into()),
        })
        .await
        .unwrap();
    app.expect(&mut bot, "being told why", |l| {
        l.starts_with("TRACE status refused ") && l.contains("Out you go.")
    })
    .await;
    app.expect(&mut bot, "the call's end said", |l| {
        l.starts_with("TRACE voice-error false ")
    })
    .await;
    bot.run(Duration::from_secs(4)).await;
    assert!(
        app.saw(|l| l.starts_with("TRACE status connecting")
            || l.starts_with("TRACE status reconnecting")
            || l.starts_with("TRACE status offline")
            || l.starts_with("TRACE online"))
            .is_none(),
        "someone who was kicked is connected again by itself"
    );
    screenshot("8-kicked");
    drop(app);

    // A server that cannot be reached is tried eight times, each wait
    // longer (cut here), and then every few minutes only.
    let nobody = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let lost_dir = scratch.join("lost");
    let mut lost = App::start_scaled(
        &[
            "--address",
            &format!("http://127.0.0.1:{nobody}"),
            "--name",
            "Mo",
        ],
        &lost_dir,
        Some("0.01"),
    );
    for tries in 2..=8 {
        app_expect_alone(&mut lost, "a wait before the next try", |l| {
            l == format!("TRACE status offline {tries}")
        })
        .await;
    }
    app_expect_alone(&mut lost, "being given up on", |l| {
        l == "TRACE status unreachable"
    })
    .await;
    screenshot("9-unreachable");
    lost.forget();
    // Cut like the others, some three seconds; a quick attempt would have
    // come within a third of one.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(
        lost.saw(|l| l.starts_with("TRACE status")).is_none(),
        "tried again at once after giving up"
    );
    for said in ["TRACE status connecting", "TRACE status unreachable"] {
        app_expect_alone(&mut lost, "an attempt now and then", |l| l == said).await;
    }
    drop(lost);

    // An invite the server does not take is called invalid; none given is
    // asked for.
    for (invite, said) in [
        (Some("bogus-invite"), "TRACE status invite invalid"),
        (None, "TRACE status invite needed"),
    ] {
        let dir = scratch.join(format!("invite-{}", invite.is_some()));
        let url = server.url();
        let mut args = vec!["--address", url.as_str(), "--name", "Jo"];
        if let Some(invite) = invite {
            args.extend(["--invite", invite]);
        }
        let mut asked = App::start(&args, &dir);
        app_expect_alone(&mut asked, "the invite said to be wanted", |l| l == said).await;
        drop(asked);
    }

    // An identity file that cannot be read is put aside as it is and a new
    // one made, as the web client does: the program starts, says so in a
    // dialog, and never ends over it.
    let broken_dir = scratch.join("broken");
    std::fs::create_dir_all(&broken_dir).unwrap();
    std::fs::write(broken_dir.join("identity.json"), "this is not an identity").unwrap();
    let mut broken = App::start(&["--name", "Mo"], &broken_dir);
    app_expect_alone(&mut broken, "the unreadable identity said", |l| {
        l.starts_with("TRACE set aside identity.unreadable.")
    })
    .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(
        broken.child.try_wait().unwrap().is_none(),
        "the program ended over an identity file that cannot be read"
    );
    screenshot("10-identity-unreadable");
    let aside: Vec<_> = std::fs::read_dir(&broken_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("identity.unreadable.")
        })
        .collect();
    assert_eq!(aside.len(), 1, "the file is put aside");
    assert_eq!(
        std::fs::read_to_string(aside[0].path()).unwrap(),
        "this is not an identity",
        "as it was"
    );
    let kept = std::fs::read_to_string(broken_dir.join("identity.json")).unwrap();
    assert!(
        kept.contains("schatter-identity"),
        "a new identity is kept: {kept}"
    );
    drop(broken);

    server.stop().await;
    let _ = std::fs::remove_dir_all(&scratch);
}

/// `App::expect` while no bot is connected.
async fn app_expect_alone(app: &mut App, what: &str, fits: impl Fn(&str) -> bool) -> String {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        while let Ok(line) = app.lines.try_recv() {
            println!("  app: {line}");
            app.seen.push(line);
        }
        if let Some(at) = app.seen.iter().position(|l| fits(l)) {
            return app.seen.remove(at);
        }
        assert!(Instant::now() < deadline, "the program never said: {what}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Pool between the program and the bot over the server: tables on, an
/// invitation from the bot that the program joins from the channel, shots
/// from both until each has shot, the same hash on both sides after every
/// one; tables switched off by the owner mid-game, which the program says
/// and survives; and an invitation from the program that the bot reads and
/// joins.
async fn pool_at_a_table(app: &mut App, bot: &mut Bot, olivia: &Identity, mo: &str, general: &str) {
    app.forget();
    bot.session.act(&Action::Tables { on: true }).await.unwrap();
    app.expect(bot, "tables on", |l| l == "TRACE tables on")
        .await;

    // Olivia sits down at a table and invites the channel.
    let table = format!("e2etable{:024x}", std::process::id());
    bot.session.table_join(&table, general).await.unwrap();
    bot.table = Some(table.clone());
    bot.wait("Olivia at her table", |f| match f {
        Frame::Table { id, users, .. } if *id == table && users.len() == 1 => Some(()),
        _ => None,
    })
    .await;
    let meta = serde_json::json!({"game": {"v": 1, "name": "Pool", "wasm": POOL_SHA256.trim(),
        "table": table, "channel": general, "seats": 2}})
    .to_string();
    bot.session
        .say(
            general,
            "Olivia invites you to a game of Pool (2 players).",
            Some(&meta),
        )
        .await
        .unwrap();
    app.expect(bot, "the invitation", |l| {
        l == format!("TRACE invitation pool from Olivia table={table}")
    })
    .await;
    bot.run(Duration::from_millis(300)).await;
    screenshot("10-invitation");

    // Mo joins from it; both games start, Olivia's at seat 0.
    xdotool(&["key", "ctrl+shift+g"]);
    app.expect(bot, "the game at the table", |l| {
        l == "TRACE game started pool table seat=1"
    })
    .await;
    let users = bot
        .wait("both at the table", |f| match f {
            Frame::Table { id, users, .. } if *id == table && users.len() == 2 => {
                Some(users.clone())
            }
            _ => None,
        })
        .await;
    assert_eq!(users, [olivia.id(), mo]);
    bot.start_game(olivia, &users);
    assert_eq!(bot.game.as_ref().unwrap().seat, 0);

    // Shots, from whoever is to shoot, until each has shot at least once.
    let mut shooters = Vec::new();
    for shot in 1..=6u32 {
        let deadline = Instant::now() + Duration::from_secs(20);
        let whose = loop {
            if bot.to_shoot() {
                break 0;
            }
            if app.saw(|l| l == "TRACE game turn seat=1").is_some() {
                break 1;
            }
            assert!(
                Instant::now() < deadline,
                "nobody's turn before shot {shot}"
            );
            bot.run(Duration::from_millis(100)).await;
        };
        shooters.push(whose);
        // The window draws what the game thread drew a moment later.
        bot.run(Duration::from_millis(300)).await;
        if whose == 0 {
            bot.shoot();
        } else {
            for _ in 0..8 {
                xdotool(&["key", "Up"]);
            }
            xdotool(&["key", "space"]);
        }
        let line = app
            .expect(bot, "the program's table after the shot", |l| {
                l.starts_with(&format!("TRACE game log seat=1 settled {shot} "))
            })
            .await;
        let theirs = line.rsplit(' ').next().unwrap().to_owned();
        bot.until("the bot's table after the shot", |bot| {
            bot.settled(shot).is_some()
        })
        .await;
        assert_eq!(
            bot.settled(shot).unwrap(),
            theirs,
            "the games differ after shot {shot}"
        );
        println!("  shot {shot} by seat {whose}: both at {theirs}");
        if shot >= 3 && shooters.contains(&0) && shooters.contains(&1) {
            break;
        }
    }
    assert!(
        shooters.contains(&0) && shooters.contains(&1),
        "{shooters:?}"
    );
    screenshot("11-pool-over-the-server");

    // The owner switches tables off mid-game: the program says so, and
    // goes on as before.
    app.forget();
    bot.session
        .act(&Action::Tables { on: false })
        .await
        .unwrap();
    app.expect(bot, "the game ended", |l| {
        l.starts_with("TRACE game ended Games were switched off")
    })
    .await;
    app.expect(bot, "tables off", |l| l == "TRACE tables off")
        .await;
    bot.wait("the table over for Olivia", |f| match f {
        Frame::Table { id, users, .. } if *id == table && users.is_empty() => Some(()),
        _ => None,
    })
    .await;
    bot.game = None;
    bot.table = None;
    bot.run(Duration::from_millis(300)).await;
    screenshot("12-tables-off");
    // Inviting is refused here, in the window, and nothing is sent.
    xdotool(&["key", "ctrl+shift+o"]);
    app.expect(bot, "the game closed", |l| l == "TRACE game closed")
        .await;
    xdotool(&["key", "ctrl+shift+o"]);
    bot.run(Duration::from_millis(500)).await;
    assert!(
        app.saw(|l| l.starts_with("TRACE table invite")).is_none(),
        "it invited to a game while tables are off"
    );
    xdotool(&["type", "--delay", "20", "still here"]);
    xdotool(&["key", "Return"]);
    bot.wait("a message after tables went off", |f| match f {
        Frame::Message { m } if m.author == mo && m.content == "still here" => Some(()),
        _ => None,
    })
    .await;

    // On again: the program invites, and the bot joins from what it read.
    bot.session.act(&Action::Tables { on: true }).await.unwrap();
    app.expect(bot, "tables on again", |l| l == "TRACE tables on")
        .await;
    xdotool(&["key", "ctrl+shift+o"]);
    // He sits at his table alone, and the program says who it waits for.
    app.expect(bot, "Mo waiting at his table", |l| {
        l == "TRACE waiting pool 1 of 2"
    })
    .await;
    let invitation = bot
        .wait("Mo's invitation", |f| match f {
            Frame::Message { m } if m.author == mo && m.meta.is_some() => Some(m.clone()),
            _ => None,
        })
        .await;
    assert!(invitation.verified);
    let meta: serde_json::Value =
        serde_json::from_str(invitation.meta.as_deref().unwrap()).unwrap();
    let game = &meta["game"];
    assert_eq!(game["name"], "Pool");
    assert_eq!(game["wasm"], POOL_SHA256.trim());
    assert_eq!(game["channel"], general);
    assert_eq!(game["seats"], 2);
    let table = game["table"].as_str().unwrap().to_owned();
    bot.session.table_join(&table, general).await.unwrap();
    bot.table = Some(table.clone());
    let users = bot
        .wait("both at Mo's table", |f| match f {
            Frame::Table { id, users, .. } if *id == table && users.len() == 2 => {
                Some(users.clone())
            }
            _ => None,
        })
        .await;
    assert_eq!(users, [mo, olivia.id()]);
    bot.start_game(olivia, &users);
    app.expect(bot, "the program's game at its own table", |l| {
        l == "TRACE game started pool table seat=0"
    })
    .await;
    // Mo breaks.
    app.expect(bot, "Mo to break", |l| l == "TRACE game turn seat=0")
        .await;
    bot.run(Duration::from_millis(300)).await;
    for _ in 0..8 {
        xdotool(&["key", "Up"]);
    }
    xdotool(&["key", "space"]);
    let line = app
        .expect(bot, "the break settled", |l| {
            l.starts_with("TRACE game log seat=0 settled 1 ")
        })
        .await;
    bot.until("the bot's table after the break", |bot| {
        bot.settled(1).is_some()
    })
    .await;
    assert_eq!(bot.settled(1).unwrap(), line.rsplit(' ').next().unwrap());
    // Mo closes the game: he gets up, and Olivia is told.
    xdotool(&["key", "ctrl+shift+o"]);
    app.expect(bot, "the game closed", |l| l == "TRACE game closed")
        .await;
    bot.wait("Mo gone from the table", |f| match f {
        Frame::Table { id, users, .. } if *id == table && users.len() == 1 => Some(()),
        _ => None,
    })
    .await;
    bot.session.table_leave(&table).await.unwrap();
    bot.game = None;
    bot.table = None;
}
