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
}

impl App {
    fn start(args: &[&str], dir: &std::path::Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_schatter-native"))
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
    }
}

fn click(x: u32, y: u32) {
    xdotool(&["mousemove", &x.to_string(), &y.to_string()]);
    std::thread::sleep(Duration::from_millis(150));
    xdotool(&["click", "1"]);
}

fn xdotool(args: &[&str]) {
    let status = Command::new("xdotool")
        .args(args)
        // It reads what it types in the locale's encoding: UTF-8, for
        // more than ASCII.
        .env("LC_ALL", "C.UTF-8")
        .status()
        .expect("xdotool is installed");
    assert!(status.success(), "xdotool {args:?}");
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
        self.start_module(me, users, Arc::from(POOL));
    }

    /// The same with another module: an app's bytes, as the program has
    /// them in its folder.
    fn start_module(&mut self, me: &Identity, users: &[String], wasm: Arc<[u8]>) {
        let seats: Vec<String> = users.iter().take(2).cloned().collect();
        let seat = seats.iter().position(|u| u == me.id()).unwrap() as u32;
        let (tx, sealed) = tokio::sync::mpsc::unbounded_channel();
        let setup = Setup {
            blob: None,
            wasm,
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
    // Pool in the apps folder, as a person who copied it there has it:
    // the same bytes as the pool compiled in, so it is read and listed
    // once, as the built-in game, and every game of pool below is that
    // one (an invitation names the same hash).
    std::fs::create_dir_all(app_dir.join("apps")).unwrap();
    std::fs::write(app_dir.join("apps").join("billiards.wasm"), POOL).unwrap();
    std::fs::write(app_dir.join("apps").join("readme.txt"), b"not a module").unwrap();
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
    app.expect(&mut bot, "the apps folder read", |l| {
        l == "TRACE apps listed 1 left-out=0"
    })
    .await;
    app.expect(
        &mut bot,
        "pool from the folder listed as the built-in",
        |l| l == "TRACE apps in the menu 0",
    )
    .await;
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
    screenshot("2-text");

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
    let eph = bot
        .session
        .ephemeral(&general, "the door code is 4711", &[file], 60)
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
    click(495, 288);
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
    screenshot("2e-clean-up");
    // Echo cancellation off and on again, as the web client's settings
    // have it; the automatic level on and off again.
    for on in [false, true] {
        click(664, 306);
        app.expect(&mut bot, "echo cancellation switched", |l| {
            l == format!("TRACE echo-cancellation {on}")
        })
        .await;
    }
    for on in [true, false] {
        click(664, 350);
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
    bot.run(Duration::from_millis(400)).await;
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
    app.forget();
    xdotool(&["key", "ctrl+shift+w"]);
    let line = app
        .expect(&mut bot, "pictures of her screen", |l| {
            l.starts_with(&format!("TRACE screen {olivia8} 640x360"))
                && centre_of(l).is_some_and(|c| close(c, (220, 40, 40), 30))
        })
        .await;
    println!("  red arrived: {line}");
    // It comes with sound: the tile has a volume, and it can be muted.
    app.expect(&mut bot, "the sound of her screen", |l| {
        l == format!("TRACE screen-sound {olivia8} true")
    })
    .await;
    std::thread::sleep(Duration::from_millis(500));
    screenshot("4-watching-red");
    click(1119, 577);
    app.expect(&mut bot, "her screen muted", |l| {
        l == format!("TRACE screen-volume {olivia8} 0.0")
    })
    .await;
    click(1151, 577);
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
    let mut twin_call = Call::join(&twin_session.handle(), &second).await.unwrap();
    app.forget();
    app.expect(&mut bot, "being moved out", |l| {
        l == "TRACE voice closed moved"
    })
    .await;
    app.expect(&mut bot, "being told why", |l| {
        l == "TRACE notice Voice was taken over by another of your devices."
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

    drop(app);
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
    shots(app, bot, 1).await;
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

/// Shots at the table the program (at `seat`) and the bot (at the other)
/// play at, from whoever is to shoot, until each has shot at least once:
/// the same hash on both sides after every one.
async fn shots(app: &mut App, bot: &mut Bot, seat: u32) {
    let turn = format!("TRACE game turn seat={seat}");
    let mut shooters = Vec::new();
    for shot in 1..=6u32 {
        let deadline = Instant::now() + Duration::from_secs(20);
        let program = loop {
            if bot.to_shoot() {
                break false;
            }
            if app.saw(|l| l == turn).is_some() {
                break true;
            }
            assert!(
                Instant::now() < deadline,
                "nobody's turn before shot {shot}"
            );
            bot.run(Duration::from_millis(100)).await;
        };
        shooters.push(program);
        // The window draws what the game thread drew a moment later.
        bot.run(Duration::from_millis(300)).await;
        if program {
            for _ in 0..8 {
                xdotool(&["key", "Up"]);
            }
            xdotool(&["key", "space"]);
        } else {
            bot.shoot();
        }
        let line = app
            .expect(bot, "the program's table after the shot", |l| {
                l.starts_with(&format!("TRACE game log seat={seat} settled {shot} "))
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
        println!(
            "  shot {shot} by {}: both at {theirs}",
            if program { "the program" } else { "the bot" }
        );
        if shot >= 3 && shooters.contains(&true) && shooters.contains(&false) {
            break;
        }
    }
    assert!(
        shooters.contains(&true) && shooters.contains(&false),
        "{shooters:?}"
    );
}

/// `wasm` with a custom section `schatter-app` holding `json` at its end:
/// still a valid module, with what it says about itself, and a hash of
/// its own.
fn with_about(wasm: &[u8], json: &str) -> Vec<u8> {
    fn leb(mut n: usize, out: &mut Vec<u8>) {
        loop {
            let byte = (n & 0x7f) as u8;
            n >>= 7;
            if n == 0 {
                out.push(byte);
                return;
            }
            out.push(byte | 0x80);
        }
    }
    let name = b"schatter-app";
    let mut body = Vec::new();
    leb(name.len(), &mut body);
    body.extend_from_slice(name);
    body.extend_from_slice(json.as_bytes());
    let mut out = wasm.to_vec();
    out.push(0);
    leb(body.len(), &mut out);
    out.extend_from_slice(&body);
    out
}

/// The notepad, as `games/notepad/build.sh` made it.
const NOTEPAD: &[u8] = include_bytes!("../crates/game/modules/notepad.wasm");

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Where things are in the window on the test's display, as it lays them
/// out at 1600 × 1000: the Games button in the channel's header, and the
/// rows of its menu.
const GAMES_BUTTON: (u32, u32) = (1203, 105);
/// The menu grows under the row picked: Pool first, then Billiards (with
/// the words its changed file says about itself), then the notepad,
/// which opens at its row and expands nothing.
const MENU_BILLIARDS: (u32, u32) = (940, 395);
const MENU_NOTEPAD_BILLIARDS_PICKED: (u32, u32) = (940, 455);
const MENU_NOTEPAD_PICKED: (u32, u32) = (940, 348);

/// Apps that are not built in, from the program's folder: Billiards (pool's
/// logic, with words of its own, so another hash) listed under "Your apps",
/// invited to over a real server and played against the bot with the same
/// bytes; an invitation to it refused once its file changed on the disk;
/// and the notepad alone, which keeps what was typed beside its file and
/// shows it when opened again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn apps_from_the_folder() {
    let scratch = std::env::temp_dir().join(format!("schatter-e2e-apps-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let (mut server, claim) = TestServer::start(scratch.join("server"), port).await;

    // Olivia, made of the core, owns the server, switches tables on and
    // invites Mo.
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
    let mut bot = Bot::new(session, ready);
    bot.session.act(&Action::Tables { on: true }).await.unwrap();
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

    // Mo is the program, with two apps in its folder that are no game it
    // ships: Billiards, which is pool with a custom section at its end,
    // and the notepad.
    let app_dir = scratch.join("app");
    let apps = app_dir.join("apps");
    std::fs::create_dir_all(&apps).unwrap();
    std::fs::write(app_dir.join("settings.json"), r#"{"theme":"moss-dark"}"#).unwrap();
    let billiards = with_about(POOL, r#"{"v":1,"name":"Billiards","seats":[2,2]}"#);
    let billiards_sha = sha256_hex(&billiards);
    assert_ne!(billiards_sha, POOL_SHA256.trim());
    assert_eq!(
        schatter_game::manifest::read(&billiards).map(|a| (a.name, a.min, a.max)),
        Some(("Billiards".to_owned(), 2, 2))
    );
    let billiards_path = apps.join("billiards.wasm");
    std::fs::write(&billiards_path, &billiards).unwrap();
    let notepad_path = apps.join("notepad.wasm");
    std::fs::write(&notepad_path, NOTEPAD).unwrap();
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
    app.expect(&mut bot, "the apps folder read", |l| {
        l == "TRACE apps listed 2 left-out=0"
    })
    .await;
    app.expect(&mut bot, "both under \"Your apps\"", |l| {
        l == "TRACE apps in the menu 2"
    })
    .await;
    let mo = app
        .expect(&mut bot, "its identity", |l| {
            l.starts_with("TRACE identity ")
        })
        .await
        .rsplit(' ')
        .next()
        .unwrap()
        .to_owned();
    app.expect(&mut bot, "the server's state", |l| {
        l.starts_with("TRACE ready members=2")
    })
    .await;
    app.expect(&mut bot, "tables on", |l| l == "TRACE tables on")
        .await;
    bot.run(Duration::from_millis(500)).await;
    screenshot("apps-1-online");

    // ---- Billiards, picked in the Games menu and invited to with its
    // key: the invitation names the app's own hash
    click(GAMES_BUTTON.0, GAMES_BUTTON.1);
    app.expect(&mut bot, "the folder read as the menu opens", |l| {
        l == "TRACE apps listed 2 left-out=0"
    })
    .await;
    bot.run(Duration::from_millis(500)).await;
    screenshot("apps-2-menu");
    click(MENU_BILLIARDS.0, MENU_BILLIARDS.1);
    bot.run(Duration::from_millis(500)).await;
    screenshot("apps-3-billiards-picked");
    xdotool(&["key", "Escape"]);
    bot.run(Duration::from_millis(300)).await;
    xdotool(&["key", "ctrl+shift+o"]);
    let invitation = bot
        .wait("Mo's invitation to Billiards", |f| match f {
            Frame::Message { m } if m.author == mo && m.meta.is_some() => Some(m.clone()),
            _ => None,
        })
        .await;
    assert!(invitation.verified);
    let meta: serde_json::Value =
        serde_json::from_str(invitation.meta.as_deref().unwrap()).unwrap();
    let game = &meta["game"];
    assert_eq!(game["name"], "Billiards");
    assert_eq!(game["wasm"], billiards_sha.as_str());
    assert_eq!(game["channel"], general.as_str());
    assert_eq!(game["seats"], 2);
    let table = game["table"].as_str().unwrap().to_owned();
    bot.session.table_join(&table, &general).await.unwrap();
    bot.table = Some(table.clone());
    let users = bot
        .wait("both at Mo's table", |f| match f {
            Frame::Table { id, users, .. } if *id == table && users.len() == 2 => {
                Some(users.clone())
            }
            _ => None,
        })
        .await;
    assert_eq!(users, [mo.as_str(), olivia.id()]);
    // The bot plays the same bytes with the same host.
    bot.start_module(&olivia, &users, Arc::from(billiards.as_slice()));
    let started = format!(
        "TRACE game started app:{} table seat=0",
        billiards_path.display()
    );
    app.expect(&mut bot, "Billiards at Mo's table", |l| l == started)
        .await;
    shots(&mut app, &mut bot, 0).await;
    screenshot("apps-4-billiards-played");
    // Mo closes it: he gets up, and Olivia is told.
    xdotool(&["key", "ctrl+shift+o"]);
    app.expect(&mut bot, "the game closed", |l| l == "TRACE game closed")
        .await;
    bot.wait("Mo gone from the table", |f| match f {
        Frame::Table { id, users, .. } if *id == table && users.len() == 1 => Some(()),
        _ => None,
    })
    .await;
    bot.session.table_leave(&table).await.unwrap();
    bot.game = None;
    bot.table = None;

    // ---- an invitation to Billiards from Olivia, after the program's
    // file changed since it was listed: it names the hash that was
    // listed, the file has another now, and the program does not join
    let changed = with_about(
        POOL,
        r#"{"v":1,"name":"Billiards","seats":[2,2],"about":"changed"}"#,
    );
    std::fs::write(&billiards_path, &changed).unwrap();
    let table = format!("e2eapps{:025x}", std::process::id());
    bot.session.table_join(&table, &general).await.unwrap();
    bot.table = Some(table.clone());
    let meta = serde_json::json!({"game": {"v": 1, "name": "Billiards",
        "wasm": billiards_sha, "table": table, "channel": general, "seats": 2}})
    .to_string();
    bot.session
        .say(
            &general,
            "Olivia invites you to a game of Billiards (2 players).",
            Some(&meta),
        )
        .await
        .unwrap();
    app.expect(&mut bot, "the invitation", |l| {
        l == format!("TRACE invitation billiards from Olivia table={table}")
    })
    .await;
    bot.run(Duration::from_millis(300)).await;
    app.forget();
    xdotool(&["key", "ctrl+shift+g"]);
    app.expect(&mut bot, "joining refused", |l| {
        l.starts_with("TRACE notice The app's file changed since it was listed")
    })
    .await;
    bot.run(Duration::from_millis(500)).await;
    screenshot("apps-5-changed-file");
    let said = app.take();
    assert!(
        !said
            .iter()
            .any(|l| l.starts_with("TRACE table join") || l.starts_with("TRACE game started")),
        "it joined with a file that changed: {said:?}"
    );
    // Nobody sat down by Olivia, and the program goes on.
    assert!(
        !bot.frames.iter().any(|f| matches!(f,
            Frame::Table { id, users, .. } if *id == table && users.len() > 1)),
        "the program sat down at the table"
    );
    xdotool(&["type", "--delay", "20", "not joined"]);
    xdotool(&["key", "Return"]);
    bot.wait("a message after the refusal", |f| match f {
        Frame::Message { m } if m.author == mo && m.content == "not joined" => Some(()),
        _ => None,
    })
    .await;
    bot.session.table_leave(&table).await.unwrap();
    bot.table = None;

    // ---- the notepad alone: one seat, so it opens from its row at once
    click(GAMES_BUTTON.0, GAMES_BUTTON.1);
    app.expect(&mut bot, "the folder read again", |l| {
        l.starts_with("TRACE apps listed 2 ")
    })
    .await;
    bot.run(Duration::from_millis(500)).await;
    screenshot("apps-6-menu-billiards-picked");
    let notepad_id = format!("app:{}", notepad_path.display());
    click(
        MENU_NOTEPAD_BILLIARDS_PICKED.0,
        MENU_NOTEPAD_BILLIARDS_PICKED.1,
    );
    app.expect(&mut bot, "the notepad's file read", |l| {
        l == format!("TRACE app opening {notepad_id}")
    })
    .await;
    app.expect(&mut bot, "the notepad open", |l| {
        l == format!("TRACE game started {notepad_id} alone")
    })
    .await;
    bot.run(Duration::from_millis(500)).await;
    // Letters, a space and an umlaut, typed into its panel.
    let typed = "Hallo Welt ä";
    xdotool(&["type", "--delay", "60", typed]);
    app.expect(&mut bot, "what was typed, drawn", |l| {
        l.starts_with("TRACE game text ") && l.contains(typed)
    })
    .await;
    // Kept once the page has been quiet for 1.5 s.
    bot.run(Duration::from_millis(2_500)).await;
    screenshot("apps-7-notepad");
    xdotool(&["key", "ctrl+shift+p"]);
    app.expect(&mut bot, "the notepad closed", |l| l == "TRACE game closed")
        .await;
    let data = std::fs::read(apps.join("notepad.data")).expect("the notepad kept its page");
    assert_eq!(String::from_utf8_lossy(&data), typed);
    // Opened again, it shows what it kept.
    app.forget();
    click(GAMES_BUTTON.0, GAMES_BUTTON.1);
    bot.run(Duration::from_millis(800)).await;
    screenshot("apps-8-menu-notepad-picked");
    click(MENU_NOTEPAD_PICKED.0, MENU_NOTEPAD_PICKED.1);
    app.expect(&mut bot, "the notepad open again", |l| {
        l == format!("TRACE game started {notepad_id} alone")
    })
    .await;
    app.expect(&mut bot, "what it kept, drawn", |l| {
        l.starts_with("TRACE game text ") && l.contains(typed)
    })
    .await;
    screenshot("apps-9-notepad-again");
    xdotool(&["key", "ctrl+shift+p"]);
    app.expect(&mut bot, "the notepad closed again", |l| {
        l == "TRACE game closed"
    })
    .await;

    drop(app);
    server.stop().await;
    let _ = std::fs::remove_dir_all(&scratch);
}
