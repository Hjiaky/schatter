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

fn xdotool(args: &[&str]) {
    let status = Command::new("xdotool")
        .args(args)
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
            call.send_voice(&self.encoder.encode(&pcm).unwrap(), FRAME as u32);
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
        // cue points: from the head spot, as it happens, straight into the
        // corner pocket. With sounds off, nothing is heard.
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
    bot.call
        .as_ref()
        .unwrap()
        .start_screen(false)
        .await
        .unwrap();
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
    screenshot("4-watching-red");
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
    // The screen is 1600 × 1000 and is sent no larger than 1280 × 720.
    assert_eq!((last.width, last.height), (1152, 720));
    // What is on it is the program's own window: the left column has the
    // colour of its panel.
    let at = |x: u32, y: u32| {
        let i = ((y * last.width + x) * 4) as usize;
        (last.bgra[i + 2], last.bgra[i + 1], last.bgra[i])
    };
    let panel = at(200 * 1152 / 1600, 600 * 720 / 1000);
    assert!(
        close(panel, (0x16, 0x18, 0x1c), 14),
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
            "Olivia invites you to a game of pool (2 players).",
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
