//! Bots, from the outside: the program is the owner, a bot made of the core
//! joins. It is marked as one from the menu of its row, its commands are
//! pressed and typed, and what arrives at the bot is read there: exactly
//! what stood on the button, signed, once. Run by `./e2e.sh`.

use std::io::BufRead as _;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use clap::Parser as _;
use schatter_core::wire::{ChannelKind, Frame, Message, commands_meta};
use schatter_core::{Event, Identity, Options, Session};
use schatter_server::Server;
use schatter_server::config::Config;

fn xdotool(args: &[&str]) {
    let status = Command::new("xdotool")
        .args(args)
        .status()
        .expect("xdotool runs");
    assert!(status.success(), "xdotool {args:?}");
}

fn press(x: u32, y: u32, button: &str) {
    xdotool(&["mousemove", &x.to_string(), &y.to_string()]);
    std::thread::sleep(Duration::from_millis(200));
    xdotool(&["click", button]);
}

fn screenshot(name: &str) {
    if let Ok(dir) = std::env::var("E2E_SHOTS") {
        std::thread::sleep(Duration::from_millis(400));
        let _ = Command::new("import")
            .args(["-window", "root", &format!("{dir}/bots-{name}.png")])
            .status();
    }
}

struct App {
    child: Child,
    lines: Receiver<String>,
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl App {
    fn start(args: &[&str], dir: &std::path::Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_schatter-native"))
            .args(args)
            .arg("--trace")
            .env("SCHATTER_NATIVE_DIR", dir)
            .env("SCHATTER_AUDIO", "null")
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
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Self { child, lines }
    }

    async fn expect(&self, what: &str, fits: impl Fn(&str) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            while let Ok(line) = self.lines.try_recv() {
                println!("  app: {line}");
                if fits(&line) {
                    return;
                }
            }
            assert!(Instant::now() < deadline, "the program never said: {what}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

/// The next message of someone else that reaches the bot within `within`.
async fn heard(relay: &mut Session, me: &str, within: Duration) -> Option<Message> {
    tokio::time::timeout(within, async {
        loop {
            match relay.next().await {
                Some(Event::Frame(Frame::Message { m })) if m.author != me => return m,
                Some(_) => {}
                None => panic!("the bot's connection ended"),
            }
        }
    })
    .await
    .ok()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn a_bot_is_marked_and_its_commands_say_what_is_on_them() {
    let scratch = std::env::temp_dir().join(format!("schatter-bots-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let app_dir = scratch.join("app");
    std::fs::create_dir_all(&app_dir).unwrap();
    std::fs::write(
        app_dir.join("settings.json"),
        r#"{"theme":"moss-dark","guests_open":true}"#,
    )
    .unwrap();
    let server = Server::bind(Config::parse_from([
        "schatter",
        "--listen=127.0.0.1:0",
        "--voice-port=0",
        "--voice-ip=127.0.0.1",
        "--name=Harbour",
        "--guest-mode=off",
        "--open",
        &format!("--data-dir={}", scratch.join("server").display()),
    ]))
    .await
    .unwrap();
    let url = format!("http://{}", server.addr);
    let claim = server.claim_token.clone().unwrap();
    tokio::spawn(async move {
        let _ = server.serve(std::future::pending::<()>()).await;
    });

    let app = App::start(
        &["--address", &url, "--claim", &claim, "--name", "Olivia"],
        &app_dir,
    );
    app.expect("its state", |l| l.starts_with("TRACE ready members=1"))
        .await;
    let robo = Identity::generate("Relay").unwrap();
    let (mut relay, ready) = Session::connect(&robo, &Options::new(&url)).await.unwrap();
    let general = ready
        .channels
        .iter()
        .find(|c| c.kind == ChannelKind::Text)
        .unwrap()
        .id
        .clone();
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("1-a-person");

    // Marked from the menu of its row; it learns so itself.
    press(ROW.0, ROW.1, "3");
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("2-menu");
    press(MARK.0, MARK.1, "1");
    let marked = async {
        loop {
            if let Some(Event::Frame(Frame::Member { member })) = relay.next().await
                && member.id == robo.id()
                && member.bot
            {
                return;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(5), marked)
        .await
        .expect("the member was not marked as a bot");

    let meta = commands_meta(&["/status", "/nodes", "/mute 1h", "/help"]).unwrap();
    relay
        .say(
            &general,
            "**Connected.** 3 nodes in range, last `T-Deck Plus` 2 min ago.",
            Some(&meta),
        )
        .await
        .unwrap();
    app.expect("the bot's message", |l| {
        l.starts_with("TRACE message general Relay signed")
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("3-commands");

    // A double click on a button is one press of it, and what stands in
    // the line stays there.
    xdotool(&["type", "--delay", "20", "a draft"]);
    xdotool(&["mousemove", &COMMAND.0.to_string(), &COMMAND.1.to_string()]);
    tokio::time::sleep(Duration::from_millis(200)).await;
    xdotool(&["click", "--repeat", "2", "--delay", "80", "1"]);
    let second = Duration::from_secs(5);
    let pressed = heard(&mut relay, robo.id(), second).await.expect("a press");
    assert_eq!(pressed.content, "/nodes");
    assert!(pressed.verified && pressed.meta.is_none());
    let again = heard(&mut relay, robo.id(), Duration::from_secs(1)).await;
    assert!(again.is_none(), "a double click pressed twice: {again:?}");
    screenshot("4-pressed");

    // Typing lists them; a press there writes the command, Return sends it.
    press(LINE.0, LINE.1, "1");
    xdotool(&["key", "ctrl+a"]);
    xdotool(&["type", "--delay", "20", "/m"]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("5-typing");
    press(LISTED.0, LISTED.1, "1");
    app.expect("the command written", |l| {
        l == "TRACE command written /mute 1h"
    })
    .await;
    let early = heard(&mut relay, robo.id(), Duration::from_secs(1)).await;
    assert!(early.is_none(), "writing a command sent it: {early:?}");
    xdotool(&["key", "Return"]);
    let typed = heard(&mut relay, robo.id(), second).await.expect("typed");
    assert_eq!(typed.content, "/mute 1h");

    tokio::time::sleep(Duration::from_secs(2)).await;
    screenshot("6-sent");

    // Its card says what it is.
    press(ROW.0, ROW.1, "1");
    app.expect("its card", |l| l == "TRACE card Relay").await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("7-card");
    drop(app);
    let _ = std::fs::remove_dir_all(&scratch);
}

/// Where things are in the window, which `openbox` puts in the middle of a
/// screen of 1600 by 1000.
const ROW: (u32, u32) = (1390, 905);
/// In the menu of a server without cases, as a new one is: with them one can
/// be given there, and this stands a row higher.
const MARK: (u32, u32) = (1350, 771);
const COMMAND: (u32, u32) = (600, 831);
const LINE: (u32, u32) = (800, 887);
const LISTED: (u32, u32) = (480, 846);
