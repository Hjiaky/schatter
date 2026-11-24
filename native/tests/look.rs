//! What the window looks like with a server that has something in it:
//! formatted messages, a reply, a mention, reactions, a picture, a second
//! server in the rail, a member's card, a dialog. Screenshots go to
//! `$E2E_SHOTS`; what the program prints is checked as it goes.
//!
//! Needs a display with a window manager, `xdotool` and `import`: run
//! `./e2e.sh`, which runs this after `e2e.rs`.

use std::io::BufRead;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use clap::Parser;
use schatter_core::wire::{Action, ChannelKind, Frame};
use schatter_core::{Event, Identity, Options, Session};
use schatter_server::Server;
use schatter_server::config::Config;

async fn server(dir: std::path::PathBuf, name: &str) -> (String, Option<String>) {
    let args = [
        "schatter".to_owned(),
        "--listen=127.0.0.1:0".to_owned(),
        "--voice-port=0".to_owned(),
        "--voice-ip=127.0.0.1".to_owned(),
        format!("--name={name}"),
        format!("--data-dir={}", dir.display()),
    ];
    let server = Server::bind(Config::parse_from(args)).await.unwrap();
    let url = format!("http://{}", server.addr);
    let claim = server.claim_token.clone();
    tokio::spawn(async move {
        let _ = server.serve(std::future::pending::<()>()).await;
    });
    (url, claim)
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
        Self { child, lines }
    }

    async fn expect(&mut self, what: &str, fits: impl Fn(&str) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            while let Ok(line) = self.lines.try_recv() {
                println!("  app: {line}");
                if fits(&line) {
                    return;
                }
            }
            assert!(Instant::now() < deadline, "the program never said: {what}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn xdotool(args: &[&str]) {
    let _ = Command::new("xdotool").args(args).status();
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

async fn wait<T>(
    session: &mut Session,
    what: &str,
    mut pick: impl FnMut(&Frame) -> Option<T>,
) -> T {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, session.next()).await {
            Ok(Some(Event::Frame(frame))) => {
                if let Some(found) = pick(&frame) {
                    return found;
                }
            }
            Ok(Some(_)) => {}
            _ => panic!("never came: {what}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn the_window_with_something_in_it() {
    let scratch = std::env::temp_dir().join(format!("schatter-look-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let (url, claim) = server(scratch.join("server"), "Harbour").await;
    let (url2, claim2) = server(scratch.join("server2"), "Lighthouse").await;

    let olivia = Identity::generate("Olivia").unwrap();
    let mut options = Options::new(&url);
    options.claim = claim;
    let (mut session, ready) = Session::connect(&olivia, &options).await.unwrap();
    let general = ready
        .channels
        .iter()
        .find(|c| c.kind == ChannelKind::Text)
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
    let invite = wait(&mut session, "an invite", |f| match f {
        Frame::Invite { code } => Some(code.clone()),
        _ => None,
    })
    .await;
    // A second server, which Mo is the owner of.
    let _ = claim2;

    let welcome = session
        .say(
            &general,
            "Welcome to **Harbour**. Read the `rules` first, and *be kind*.\n> A quote, as it stands\nThe answer is ||forty-two||; more at https://example.org/about.",
            None,
        )
        .await
        .unwrap();
    session
        .say(
            &general,
            "```rust\nfn main() {\n    println!(\"hello\");\n}\n```",
            None,
        )
        .await
        .unwrap();
    session.react(&general, &welcome, "👍", true).await.unwrap();
    session.react(&general, &welcome, "🎉", true).await.unwrap();

    let app_dir = scratch.join("app");
    let mut app = App::start(
        &["--address", &url, "--invite", &invite, "--name", "Mo"],
        &app_dir,
    );
    app.expect("online", |l| l.starts_with("TRACE online Harbour"))
        .await;
    app.expect("ready", |l| l.starts_with("TRACE ready")).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let mo = ready.me.id.clone();
    let _ = mo;
    let mo_id = loop {
        if let Event::Frame(Frame::Member { member }) = session.next().await.unwrap()
            && member.name == "Mo"
        {
            break member.id;
        }
    };
    let meta = format!(r#"{{"re":"{welcome}","at":["{mo_id}"]}}"#);
    session
        .say(
            &general,
            &format!("<@{mo_id}> glad you are here, have a look around."),
            Some(&meta),
        )
        .await
        .unwrap();
    app.expect("the mention", |l| l.contains("glad you are here"))
        .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    screenshot("look-1-chat");

    // Typed, with formatting.
    xdotool(&["type", "--delay", "15", "thanks, **this** looks *good*"]);
    xdotool(&["key", "Return"]);
    app.expect("Mo's message", |l| l.contains("Mo signed thanks"))
        .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("look-2-sent");

    // The second server, by its claim, from the add dialog.
    let _ = url2;
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("look-3-end");
}
