//! The key to talk while another program is in front, from the outside: a
//! real server, the real program in a call, a terminal in front of it, and
//! a listener made of the core who counts what arrives. On X11, where the
//! key is looked at and the terminal gets it all the same; and as on
//! Wayland, with a stand-in for the desktop's portal.
//!
//! It needs a display with a window manager, `xdotool`, `xterm`,
//! `setxkbmap` and a session bus of its own, so it is not part of `cargo
//! test`: run `./e2e.sh`. Linux only.
#![cfg(target_os = "linux")]

use std::collections::HashMap;
use std::io::BufRead as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use clap::Parser as _;
use schatter_core::voice::{Call, VoiceEvent};
use schatter_core::wire::{Action, ChannelKind, Frame};
use schatter_core::{Event, Identity, Options, Session};
use schatter_server::Server;
use schatter_server::config::Config;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

const SECOND: Duration = Duration::from_secs(1);

fn xdotool(args: &[&str]) {
    let status = Command::new("xdotool").args(args).status();
    assert!(status.expect("xdotool runs").success(), "xdotool {args:?}");
}

fn layout(args: &[&str]) {
    let status = Command::new("setxkbmap").args(args).status();
    assert!(status.expect("setxkbmap runs").success());
}

/// To the first or the second of two layouts, as the desktop's switch does.
fn switch_layout(second: bool) {
    use x11rb::protocol::xkb::{ConnectionExt as _, Group};
    let (conn, _) = x11rb::connect(None).unwrap();
    conn.xkb_use_extension(1, 0).unwrap().reply().unwrap();
    let group = if second { Group::M2 } else { Group::M1 };
    let (none, core) = (0u16, 0x100);
    conn.xkb_latch_lock_state(
        core,
        0u8.into(),
        0u8.into(),
        true,
        group,
        0u8.into(),
        false,
        none,
    )
    .unwrap()
    .check()
    .unwrap();
}

fn screenshot(name: &str) {
    if let Ok(dir) = std::env::var("E2E_SHOTS") {
        std::thread::sleep(Duration::from_millis(400));
        let _ = Command::new("import")
            .args(["-window", "root", &format!("{dir}/elsewhere-{name}.png")])
            .status();
    }
}

struct Program(Child);

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A terminal that writes down what is typed into it: the game.
struct Game {
    _program: Program,
    typed: PathBuf,
}

impl Game {
    fn start(dir: &Path) -> Self {
        let typed = dir.join("typed");
        let child = Command::new("xterm")
            .args([
                "-T",
                "The game",
                "-geometry",
                "60x10+100+100",
                "-e",
                "sh",
                "-c",
            ])
            .arg(format!("stty raw -echo; cat > '{}'", typed.display()))
            .spawn()
            .expect("xterm runs");
        Self {
            _program: Program(child),
            typed,
        }
    }

    fn typed(&self) -> String {
        std::fs::read_to_string(&self.typed).unwrap_or_default()
    }

    fn to_front(&self) {
        xdotool(&[
            "search",
            "--sync",
            "--name",
            "^The game$",
            "windowactivate",
            "--sync",
        ]);
    }
}

struct App {
    _program: Program,
    lines: Receiver<String>,
}

impl App {
    fn start(args: &[&str], dir: &Path, session: &str) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_schatter-native"))
            .args(args)
            .arg("--trace")
            .env("SCHATTER_NATIVE_DIR", dir)
            .env("SCHATTER_AUDIO", "tone:1000")
            .env("SCHATTER_GATE", "off")
            .env("XDG_SESSION_TYPE", session)
            .env_remove("WAYLAND_DISPLAY")
            .stdout(Stdio::piped())
            .spawn()
            .expect("the program starts");
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout)
                .lines()
                .map_while(Result::ok)
            {
                println!("  app: {line}");
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            _program: Program(child),
            lines,
        }
    }

    fn to_front(&self) {
        xdotool(&["search", "--name", "Schatter$", "windowactivate", "--sync"]);
    }
}

/// Everything of a test: Olivia, who owns the server and listens in the
/// call, and Mo, who is the program, in it too.
struct Room {
    session: Session,
    call: Call,
    app: App,
    lounge: String,
    /// The frames of sound that came from Mo.
    frames: usize,
    scratch: PathBuf,
}

impl Room {
    async fn open(name: &str, settings: &str, session_type: &str) -> Self {
        let scratch =
            std::env::temp_dir().join(format!("schatter-elsewhere-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&scratch);
        let app_dir = scratch.join("app");
        std::fs::create_dir_all(&app_dir).unwrap();
        std::fs::write(app_dir.join("settings.json"), settings).unwrap();
        let server = Server::bind(Config::parse_from([
            "schatter".to_owned(),
            "--listen=127.0.0.1:0".to_owned(),
            "--voice-port=0".to_owned(),
            "--voice-ip=127.0.0.1".to_owned(),
            format!("--data-dir={}", scratch.join("server").display()),
            "--guest-mode=off".to_owned(),
        ]))
        .await
        .unwrap();
        let url = format!("http://{}", server.addr);
        let mut options = Options::new(&url);
        options.claim = server.claim_token.clone();
        tokio::spawn(server.serve(std::future::pending()));
        let olivia = Identity::generate("Olivia").unwrap();
        let (mut session, ready) = Session::connect(&olivia, &options).await.unwrap();
        let lounge = ready
            .channels
            .iter()
            .find(|c| c.kind == ChannelKind::Voice)
            .unwrap()
            .id
            .clone();
        session
            .act(&Action::InviteCreate {
                max_uses: None,
                expires_in: None,
            })
            .await
            .unwrap();
        let invite = loop {
            if let Some(Event::Frame(Frame::Invite { code })) = session.next().await {
                break code;
            }
        };
        let app = App::start(
            &["--address", &url, "--invite", &invite, "--name", "Mo"],
            &app_dir,
            session_type,
        );
        let call = Call::join(&session.handle(), &lounge).await.unwrap();
        let mut room = Self {
            session,
            call,
            app,
            lounge,
            frames: 0,
            scratch,
        };
        room.expect("TRACE ready members=2").await;
        room.run(SECOND).await;
        xdotool(&["key", "ctrl+j"]);
        room.expect("TRACE voice connected").await;
        room
    }

    async fn run(&mut self, time: Duration) {
        let end = tokio::time::Instant::now() + time;
        loop {
            tokio::select! {
                _ = tokio::time::sleep_until(end) => return,
                event = self.session.next() => if let Some(Event::Frame(frame)) = event {
                    self.call.signal(&frame);
                },
                event = self.call.next() => match event {
                    Some(VoiceEvent::Audio { .. }) => self.frames += 1,
                    Some(_) => {}
                    None => return tokio::time::sleep_until(end).await,
                },
            }
        }
    }

    /// Waits for a line of the trace that begins so.
    async fn expect(&mut self, line: &str) -> String {
        let deadline = Instant::now() + 20 * SECOND;
        loop {
            while let Ok(said) = self.app.lines.try_recv() {
                if said.starts_with(line) {
                    return said;
                }
            }
            assert!(Instant::now() < deadline, "the program never said: {line}");
            self.run(Duration::from_millis(20)).await;
        }
    }

    /// How many frames of sound come from Mo in half a second (25 when he
    /// talks), a moment after now.
    async fn heard(&mut self) -> usize {
        self.run(Duration::from_millis(400)).await;
        let before = self.frames;
        self.run(SECOND / 2).await;
        self.frames - before
    }

    async fn talks(&mut self, why: &str) {
        let heard = self.heard().await;
        assert!(heard >= 15, "{why}: only {heard} frames in half a second");
    }

    async fn is_silent(&mut self, why: &str) {
        let heard = self.heard().await;
        assert_eq!(heard, 0, "{why}: frames in half a second");
        let mut said = self.app.lines.try_iter();
        assert!(
            !said.any(|l| l == "TRACE talk elsewhere true"),
            "{why}: it talked"
        );
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.scratch);
    }
}

/// A desktop's locker whose screen is locked, and which has said so already.
struct Locker;

#[zbus::interface(name = "org.mate.ScreenSaver")]
impl Locker {
    fn get_active(&self) -> bool {
        true
    }
}

const HELD: &str = "TRACE talk elsewhere true";
const LET_GO: &str = "TRACE talk elsewhere false";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a display with a window manager, xdotool, xterm and a session bus: run ./e2e.sh"]
async fn the_key_talks_while_a_terminal_is_in_front_and_the_terminal_gets_it() {
    layout(&["us"]);
    let bus = zbus::blocking::Connection::session().expect("a session bus: run ./e2e.sh");
    let mut room = Room::open(
        "x11",
        r#"{"push_to_talk":true,"ptt_elsewhere":true,"ptt_key":"z","theme":"moss-dark"}"#,
        "x11",
    )
    .await;
    room.is_silent("nothing is held").await;

    let game = Game::start(&room.scratch);
    game.to_front();
    room.expect("TRACE elsewhere Some(Look)").await;
    room.expect("TRACE elsewhere Heard(None)").await;
    room.is_silent("in the game, no key held").await;

    // Another key is not the key.
    xdotool(&["keydown", "x"]);
    room.is_silent("another key").await;
    xdotool(&["keyup", "x"]);
    assert!(game.typed().contains('x'));

    // Held in the game: heard by the others, and typed in the game.
    xdotool(&["keydown", "z"]);
    room.expect(HELD).await;
    room.talks("the key held in the game").await;
    screenshot("1-talking");
    assert!(game.typed().contains('z'), "the game got the key");
    xdotool(&["keyup", "z"]);
    room.expect(LET_GO).await;
    room.is_silent("the key let go").await;

    // Held while the window comes to the front: let go, and it stays so.
    xdotool(&["keydown", "z"]);
    room.expect(HELD).await;
    room.app.to_front();
    room.expect(LET_GO).await;
    room.expect("TRACE elsewhere None").await;
    room.is_silent("still held, the window in front").await;
    // And back into the game with it held on: it has to be pressed anew.
    game.to_front();
    room.expect("TRACE elsewhere Some(Look)").await;
    room.is_silent("held since before the game was in front")
        .await;
    xdotool(&["keyup", "z"]);
    room.run(SECOND / 5).await;
    xdotool(&["keydown", "z"]);
    room.expect(HELD).await;

    // The screen is locked while it is held, and unlocked again.
    let lock = |on: bool| {
        bus.emit_signal(
            None::<&str>,
            "/org/freedesktop/ScreenSaver",
            "org.freedesktop.ScreenSaver",
            "ActiveChanged",
            &(on,),
        )
        .unwrap();
    };
    lock(true);
    room.expect(LET_GO).await;
    room.is_silent("the screen is locked").await;
    lock(false);
    room.is_silent("held since before the screen was locked")
        .await;
    xdotool(&["keyup", "z"]);
    room.run(SECOND / 5).await;

    // Locked before anyone looked at the key: the desktop's locker is asked.
    let locker = zbus::blocking::connection::Builder::session()
        .unwrap()
        .serve_at("/org/mate/ScreenSaver", Locker)
        .unwrap()
        .name("org.mate.ScreenSaver")
        .unwrap()
        .build()
        .unwrap();
    room.app.to_front();
    room.expect("TRACE elsewhere None").await;
    game.to_front();
    room.expect("TRACE elsewhere Some(Look)").await;
    room.run(SECOND / 2).await;
    xdotool(&["keydown", "z"]);
    room.is_silent("the screen was locked before anyone listened")
        .await;
    xdotool(&["keyup", "z"]);
    drop(locker);
    lock(false);
    room.run(SECOND / 5).await;
    xdotool(&["keydown", "z"]);
    room.expect(HELD).await;
    xdotool(&["keyup", "z"]);
    room.expect(LET_GO).await;

    // Another layout: the key is the one that types a z there, between T
    // and U on a German keyboard (its number is 29; 52 is what was z).
    layout(&["de"]);
    room.run(SECOND / 5).await;
    xdotool(&["keydown", "52"]);
    room.is_silent("the key that types y now").await;
    xdotool(&["keyup", "52"]);
    xdotool(&["keydown", "29"]);
    room.expect(HELD).await;
    xdotool(&["keyup", "29"]);
    room.expect(LET_GO).await;
    // Two layouts to switch between, first the American one, then the
    // German: the key follows the switch.
    layout(&["-layout", "us,de"]);
    for (second, other, key) in [(false, "29", "52"), (true, "52", "29")] {
        switch_layout(second);
        room.run(SECOND / 5).await;
        xdotool(&["keydown", other]);
        room.is_silent("the other layout's key").await;
        xdotool(&["keyup", other]);
        xdotool(&["keydown", key]);
        room.expect(HELD).await;
        xdotool(&["keyup", key]);
        room.expect(LET_GO).await;
    }
    layout(&["-layout", "us"]);
    room.run(SECOND / 5).await;

    // The call ends while the key is held, and nothing looks at it then.
    room.run(SECOND / 5).await;
    xdotool(&["keydown", "z"]);
    room.expect(HELD).await;
    let id = room.lounge.clone();
    room.session
        .act(&Action::ChannelDelete { id })
        .await
        .unwrap();
    room.expect("TRACE voice left").await;
    room.expect("TRACE elsewhere None").await;
    xdotool(&["keyup", "z"]);
}

/// What a session bus says of itself, and what was asked of the portal.
#[derive(Default)]
struct Asked {
    app: Option<String>,
    /// Who asked, the shortcut's name, and the key wished for.
    bound: Option<(String, String, String)>,
    session: Option<OwnedObjectPath>,
}

struct Shortcuts(Arc<Mutex<Asked>>);
struct Registry(Arc<Mutex<Asked>>);

type Dict = HashMap<String, OwnedValue>;

/// Where a question's answer comes from, as the portal's documents say.
fn question(sender: &str, options: &Dict, kind: &str, token: &str) -> OwnedObjectPath {
    let token = <&str>::try_from(&options[token]).unwrap();
    let sender = sender.trim_start_matches(':').replace('.', "_");
    OwnedObjectPath::try_from(format!(
        "/org/freedesktop/portal/desktop/{kind}/{sender}/{token}"
    ))
    .unwrap()
}

#[zbus::interface(name = "org.freedesktop.host.portal.Registry")]
impl Registry {
    fn register(&self, app_id: String, _options: Dict) {
        self.0.lock().unwrap().app = Some(app_id);
    }
}

#[zbus::interface(name = "org.freedesktop.portal.GlobalShortcuts")]
impl Shortcuts {
    /// Answers before it says where the answer comes from, as may happen.
    async fn create_session(
        &self,
        options: Dict,
        #[zbus(header)] header: zbus::message::Header<'_>,
        #[zbus(connection)] bus: &zbus::Connection,
    ) -> OwnedObjectPath {
        let sender = header.sender().unwrap().to_string();
        let session = question(&sender, &options, "session", "session_handle_token");
        let request = question(&sender, &options, "request", "handle_token");
        let results = HashMap::from([("session_handle", Value::from(session.as_str()))]);
        self.0.lock().unwrap().session = Some(session.clone());
        bus.emit_signal(
            Some(sender.as_str()),
            &request,
            "org.freedesktop.portal.Request",
            "Response",
            &(0u32, results),
        )
        .await
        .unwrap();
        request
    }

    /// Answers after a while, as when the desktop asks the person.
    async fn bind_shortcuts(
        &self,
        _session: OwnedObjectPath,
        shortcuts: Vec<(String, Dict)>,
        _parent: String,
        options: Dict,
        #[zbus(header)] header: zbus::message::Header<'_>,
        #[zbus(connection)] bus: &zbus::Connection,
    ) -> OwnedObjectPath {
        let sender = header.sender().unwrap().to_string();
        let request = question(&sender, &options, "request", "handle_token");
        let (id, about) = &shortcuts[0];
        let wish = <&str>::try_from(&about["preferred_trigger"]).unwrap();
        self.0.lock().unwrap().bound = Some((sender.clone(), id.clone(), wish.to_owned()));
        let given = vec![(
            id.clone(),
            HashMap::from([
                ("description", Value::from("Push to talk")),
                ("trigger_description", Value::from("F9 (the desktop's own)")),
            ]),
        )];
        let (bus, to) = (bus.clone(), request.clone());
        std::thread::spawn(move || {
            std::thread::sleep(SECOND / 2);
            zbus::blocking::Connection::from(bus)
                .emit_signal(
                    Some(sender.as_str()),
                    &to,
                    "org.freedesktop.portal.Request",
                    "Response",
                    &(0u32, HashMap::from([("shortcuts", Value::from(given))])),
                )
                .unwrap();
        });
        request
    }

    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        1
    }
}

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";

fn portal(asked: &Arc<Mutex<Asked>>) -> zbus::blocking::Connection {
    zbus::blocking::connection::Builder::session()
        .expect("a session bus: run ./e2e.sh")
        .serve_at(PATH, Shortcuts(asked.clone()))
        .unwrap()
        .serve_at(PATH, Registry(asked.clone()))
        .unwrap()
        .name(PORTAL)
        .unwrap()
        .build()
        .unwrap()
}

/// The portal, or someone else on the bus, says what a key does.
fn says(from: &zbus::blocking::Connection, asked: &Mutex<Asked>, what: &str, id: Option<&str>) {
    let asked = asked.lock().unwrap();
    let (to, bound, _) = asked.bound.as_ref().unwrap();
    let nothing: HashMap<&str, Value<'_>> = HashMap::new();
    from.emit_signal(
        Some(to.as_str()),
        PATH,
        "org.freedesktop.portal.GlobalShortcuts",
        what,
        &(
            asked.session.as_ref().unwrap(),
            id.unwrap_or(bound),
            7u64,
            nothing,
        ),
    )
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a display with a window manager, xdotool, xterm and a session bus: run ./e2e.sh"]
async fn the_key_talks_as_a_wayland_desktop_says() {
    let asked: Arc<Mutex<Asked>> = Arc::default();
    let desktop = portal(&asked);
    let mut room = Room::open(
        "portal",
        r#"{"push_to_talk":true,"ptt_elsewhere":true,"ptt_key":"`","theme":"moss-dark"}"#,
        "wayland",
    )
    .await;
    room.expect("TRACE elsewhere Heard(Some(\"F9 (the desktop's own)\"))")
        .await;
    {
        let asked = asked.lock().unwrap();
        assert_eq!(asked.app.as_deref(), Some("schatter-native"));
        let (_, id, wish) = asked.bound.as_ref().unwrap();
        assert_eq!((id.as_str(), wish.as_str()), ("talk-`", "grave"));
    }
    room.is_silent("bound, not pressed").await;
    // The settings say which key the desktop took.
    xdotool(&["key", "ctrl+comma"]);
    room.expect("TRACE dialog settings").await;
    room.run(SECOND / 2).await;
    xdotool(&["mousemove", "495", "271", "click", "1"]);
    room.run(SECOND + SECOND / 2).await;
    screenshot("2-portal-settings");
    xdotool(&["key", "Escape"]);
    room.run(SECOND / 2).await;

    says(&desktop, &asked, "Activated", None);
    room.expect(HELD).await;
    // Longer than a key counts as held that is not said to be.
    room.run(2 * SECOND).await;
    room.talks("the key held").await;
    says(&desktop, &asked, "Deactivated", None);
    room.expect(LET_GO).await;
    room.is_silent("let go").await;

    // Another shortcut's, and someone else's on the bus who says the same.
    says(&desktop, &asked, "Activated", Some("mute"));
    let stranger = zbus::blocking::Connection::session().unwrap();
    says(&stranger, &asked, "Activated", None);
    room.is_silent("not from the portal, or not for this key")
        .await;

    // The window left, the screen locked: let go, though the desktop said
    // nothing of the key.
    says(&desktop, &asked, "Activated", None);
    room.expect(HELD).await;
    let game = Game::start(&room.scratch);
    game.to_front();
    room.expect(LET_GO).await;
    room.is_silent("held as the window was left").await;
    says(&desktop, &asked, "Activated", None);
    room.expect(HELD).await;
    let lock = |on: bool| {
        stranger
            .emit_signal(
                None::<&str>,
                "/org/gnome/ScreenSaver",
                "org.gnome.ScreenSaver",
                "ActiveChanged",
                &(on,),
            )
            .unwrap();
    };
    lock(true);
    room.expect(LET_GO).await;
    says(&desktop, &asked, "Activated", None);
    room.is_silent("the screen is locked").await;
    lock(false);
    room.run(SECOND / 5).await;

    // The portal goes away with the key held, and comes back.
    says(&desktop, &asked, "Activated", None);
    room.expect(HELD).await;
    asked.lock().unwrap().bound = None;
    desktop.close().unwrap();
    room.expect(LET_GO).await;
    let desktop = portal(&asked);
    room.expect("TRACE elsewhere Heard").await;
    says(&desktop, &asked, "Activated", None);
    room.expect(HELD).await;

    // The desktop takes the key back: said so, and not asked again.
    let (to, session) = {
        let asked = asked.lock().unwrap();
        (
            asked.bound.as_ref().unwrap().0.clone(),
            asked.session.clone().unwrap(),
        )
    };
    asked.lock().unwrap().bound = None;
    desktop
        .emit_signal(
            Some(to.as_str()),
            &session,
            "org.freedesktop.portal.Session",
            "Closed",
            &(HashMap::<&str, Value<'_>>::new(),),
        )
        .unwrap();
    room.expect(LET_GO).await;
    room.expect("TRACE elsewhere Refused").await;
    room.run(2 * SECOND).await;
    assert!(asked.lock().unwrap().bound.is_none(), "asked again");
}
