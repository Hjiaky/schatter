//! What the window looks like with a server that has something in it:
//! formatted messages, a reply, a mention, reactions, a picture, a second
//! server in the rail, a member's card, a dialog. Screenshots go to
//! `$E2E_SHOTS`; what the program prints is checked as it goes.
//! `LOOK_THEME` names the theme it is shown in, where not the system's.
//!
//! Needs a display with a window manager, `xdotool` and `import`: run
//! `./e2e.sh`, which runs this after `e2e.rs`.

use std::io::BufRead;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use base64::Engine;
use clap::Parser;
use schatter_core::wire::{Action, ChannelKind, Frame, Request, Role};
use schatter_core::{Event, Identity, Options, Session};
use schatter_server::Server;
use schatter_server::config::Config;
use sha2::{Digest, Sha256};

async fn server(dir: std::path::PathBuf, name: &str) -> (String, Option<String>) {
    server_with(dir, name, "off").await
}

async fn server_with(
    dir: std::path::PathBuf,
    name: &str,
    guest_mode: &str,
) -> (String, Option<String>) {
    let args = [
        "schatter".to_owned(),
        "--listen=127.0.0.1:0".to_owned(),
        "--voice-port=0".to_owned(),
        "--voice-ip=127.0.0.1".to_owned(),
        format!("--name={name}"),
        format!("--data-dir={}", dir.display()),
        format!("--guest-mode={guest_mode}"),
    ];
    let server = Server::bind(Config::parse_from(args)).await.unwrap();
    let url = format!("http://{}", server.addr);
    let claim = server.claim_token.clone();
    tokio::spawn(async move {
        let _ = server.serve(std::future::pending::<()>()).await;
    });
    (url, claim)
}

/// Cases on, which a new server has off: asked for by its owner, whose
/// program keeps its identity in `app` and is not running.
async fn cases_on(url: &str, app: &std::path::Path) {
    let owner =
        Identity::import(&std::fs::read_to_string(app.join("identity.json")).unwrap()).unwrap();
    let (mut session, _) = Session::connect(&owner, &Options::new(url)).await.unwrap();
    session
        .act(&Action::Cases {
            on: Some(true),
            group: None,
        })
        .await
        .unwrap();
    wait(&mut session, "cases on", |f| match f {
        Frame::Server { server } if server.features.iter().any(|x| x == "cases") => Some(()),
        _ => None,
    })
    .await;
}

struct App {
    child: Child,
    lines: Receiver<String>,
    /// What Rune's debug build said is wrong with what was shown: a
    /// control a screen reader cannot name, a growth stack with something
    /// after it. Each is a fault of the view, and fails the test at its end.
    faults: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    errors: Option<std::thread::JoinHandle<()>>,
}

/// What signs releases in these tests; the program is told its public half.
static RELEASES: std::sync::LazyLock<Identity> =
    std::sync::LazyLock::new(|| Identity::generate("Releases").unwrap());

/// The version of a package nobody signed, which Harbour lists: no offer.
const UNSIGNED: &str = "9.5.0";

/// A package as a server hands it out, and beside it the signature of the
/// key a debug build is told to take for the release key.
fn hand_out(dir: &std::path::Path, file: &str, version: &str, key: &Identity) {
    let data = std::fs::read(dir.join(file)).unwrap();
    let sha256: String = Sha256::digest(&data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let text = format!(
        "schatter-native-v1\n{file}\n{version}\n{}\n{sha256}",
        data.len()
    );
    std::fs::write(dir.join(format!("{file}.sig")), key.sign(&text)).unwrap();
}

/// A line of Rune's debug build that names a fault of the view.
fn view_fault(line: &str) -> bool {
    line.contains("has no name a screen reader can say")
        || line.contains("a growth stack must be the last")
}

impl App {
    fn start(args: &[&str], dir: &std::path::Path) -> Self {
        // `LOOK_APP` runs the steps that allow it on another build (one from
        // before a change, to measure it against).
        let program = std::env::var_os("LOOK_APP")
            .unwrap_or_else(|| env!("CARGO_BIN_EXE_schatter-native").into());
        let mut child = Command::new(program)
            .args(args)
            .arg("--trace")
            .env("SCHATTER_NATIVE_DIR", dir)
            .env("SCHATTER_AUDIO", "null")
            .env("SCHATTER_TEST_RELEASE_KEY", RELEASES.id())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the program starts");
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let faults = std::sync::Arc::<std::sync::Mutex<Vec<String>>>::default();
        let heard = faults.clone();
        // Passed on as it comes; another build (`LOOK_APP`) is not held to it.
        let judged = std::env::var_os("LOOK_APP").is_none();
        let errors = std::thread::spawn(move || {
            for line in std::io::BufReader::new(stderr)
                .lines()
                .map_while(Result::ok)
            {
                eprintln!("{line}");
                if judged && view_fault(&line) {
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
            faults,
            errors: Some(errors),
        }
    }

    /// What the program said so far (it is given a moment first) holds no
    /// line that `never` names.
    async fn said_nothing(&mut self, what: &str, never: impl Fn(&str) -> bool) {
        tokio::time::sleep(Duration::from_millis(800)).await;
        while let Ok(line) = self.lines.try_recv() {
            println!("  app: {line}");
            assert!(!never(&line), "{what}: {line}");
        }
    }

    async fn expect(&mut self, what: &str, fits: impl Fn(&str) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            while let Ok(line) = self.lines.try_recv() {
                println!("  app: {line}");
                // Whoever runs a server cannot offer what is not signed.
                let unsigned = format!("TRACE offer {UNSIGNED}");
                assert!(!line.starts_with(&unsigned), "{line}");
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

/// One window on the display at a time: the clicks are where it is.
static ONE_WINDOW: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn the_window_with_something_in_it() {
    let _alone = ONE_WINDOW.lock().await;
    let scratch = std::env::temp_dir().join(format!("schatter-look-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    // Harbour lists a newer version nobody signed; Lighthouse hands out
    // one that the release key did.
    let package = |server: &str, version: &str| {
        let dir = scratch.join(server).join("desktop");
        let file = format!("schatter-native-{version}-x86_64.AppImage");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(&file), b"not really a program").unwrap();
        (dir, file)
    };
    package("server", UNSIGNED);
    let (dir, file) = package("server2", "9.0.0");
    hand_out(&dir, &file, "9.0.0", &RELEASES);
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
    // Another theme than the system's, to look at it: `LOOK_THEME=glass`.
    if let Ok(theme) = std::env::var("LOOK_THEME") {
        std::fs::create_dir_all(&app_dir).unwrap();
        std::fs::write(
            app_dir.join("settings.json"),
            serde_json::json!({ "theme": theme }).to_string(),
        )
        .unwrap();
    }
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
    // Who reacted is asked of the server for the messages on screen, and
    // the answer, which the core checked, is kept (it may come before the
    // mention does, or after).
    let asked = std::cell::Cell::new(false);
    app.expect("the mention", |l| {
        if l.starts_with("TRACE reacted ") {
            asked.set(true);
        }
        l.contains("glad you are here")
    })
    .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    if !asked.get() {
        app.expect("who reacted", |l| l.starts_with("TRACE reacted "))
            .await;
    }
    screenshot("look-1-chat");

    // Pointed at, a reaction names who gave it.
    xdotool(&["mousemove", "566", "646"]);
    tokio::time::sleep(Duration::from_secs(2)).await;
    screenshot("look-1b-who-reacted");
    // A click on a message's author, and on a mention, opens that person's
    // card, as in the list of members.
    click(516, 541);
    app.expect("Olivia's card", |l| l == "TRACE card Olivia")
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-1c-card-of-author");
    xdotool(&["key", "Escape"]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    click(515, 839);
    app.expect("Mo's card", |l| l == "TRACE card Mo").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-1d-card-of-mention");
    xdotool(&["key", "Escape"]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    click(800, 887);

    // Typed, with formatting.
    xdotool(&["type", "--delay", "15", "thanks, **this** looks *good*"]);
    xdotool(&["key", "Return"]);
    app.expect("Mo's message", |l| l.contains("Mo signed thanks"))
        .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("look-2-sent");

    // Up in the empty line edits the last message of one's own.
    xdotool(&["key", "Up"]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-3-editing");
    xdotool(&["key", "End"]);
    xdotool(&["type", "--delay", "15", " indeed"]);
    xdotool(&["key", "Return"]);
    app.expect("the edit", |l| {
        l.starts_with("TRACE edited") && l.ends_with("good* indeed")
    })
    .await;

    // A reaction, by its chip.
    tokio::time::sleep(Duration::from_millis(500)).await;
    xdotool(&["mousemove", "566", "579"]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-3b-before-click");
    click(566, 579);
    // Whichever of the two the server lists first is under the pointer.
    app.expect("a reaction", |l| {
        l.starts_with("TRACE reaction") && l.ends_with(" true Mo")
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-4-reacted");

    // Several lines, with Shift+Enter: a code block.
    xdotool(&["type", "--delay", "10", "two lines:"]);
    for line in ["```", "let x = 1;", "```"] {
        xdotool(&["key", "shift+Return"]);
        xdotool(&["type", "--delay", "10", line]);
    }
    tokio::time::sleep(Duration::from_millis(400)).await;
    screenshot("look-4b-lines");
    xdotool(&["key", "Return"]);
    app.expect("the lines", |l| {
        l.contains("Mo signed two lines: ``` let x = 1; ```")
    })
    .await;

    // Tab and Shift+Tab stay inside a dialog: a hundred presses each way
    // (the settings have more stops than a few, and a ring of them to go
    // round) and the keys are never anywhere but in it.
    xdotool(&["key", "ctrl+comma"]);
    app.expect("the settings, for the Tab", |l| {
        l == "TRACE dialog settings"
    })
    .await;
    app.expect("the keys in the dialog", |l| {
        l == "TRACE dialog-focus settings true"
    })
    .await;
    for key in ["Tab", "shift+Tab"] {
        let mut args = vec!["key", "--delay", "15"];
        args.extend(std::iter::repeat_n(key, 100));
        xdotool(&args);
    }
    app.said_nothing("the keys left the dialog", |l| {
        l == "TRACE dialog-focus settings false"
    })
    .await;
    xdotool(&["key", "Escape"]);
    app.expect("the dialog closed", |l| l == "TRACE dialog closed")
        .await;

    // The settings.
    xdotool(&["key", "ctrl+comma"]);
    app.expect("the settings", |l| l == "TRACE dialog settings")
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-5-settings");
    // Its pages, with the keys: a click gives them to the list of pages,
    // where the arrows, Home and End move and show.
    let key = |name: &str| {
        xdotool(&["key", name]);
        std::thread::sleep(Duration::from_millis(120));
    };
    click(547, 251);
    app.expect("the page clicked", |l| {
        l == "TRACE settings tab settings.tab.profile"
    })
    .await;
    key("Down");
    app.expect("the voice page", |l| {
        l == "TRACE settings tab settings.tab.voice"
    })
    .await;
    key("End");
    app.expect("the last page", |l| {
        l == "TRACE settings tab settings.tab.about"
    })
    .await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    screenshot("look-5a-about");
    key("Home");
    app.expect("the first page", |l| {
        l == "TRACE settings tab settings.tab.profile"
    })
    .await;
    // Voice, camera, screen, messages. The camera's page alone opens no
    // camera: that takes a press on it.
    for page in ["voice", "camera", "screen", "messages"] {
        key("Down");
        if page != "messages" {
            app.expect(page, |l| {
                assert!(!l.starts_with("TRACE camera looked at"), "{l}");
                l == format!("TRACE settings tab settings.tab.{page}")
            })
            .await;
        }
    }
    app.expect("the messages page", |l| {
        l == "TRACE settings tab settings.tab.messages"
    })
    .await;
    // Notifications are off, so what they say cannot be switched and is
    // passed over: the fifth stop is "when someone starts sharing".
    for _ in 0..5 {
        key("Tab");
    }
    key("space");
    app.expect("the blink for a share", |l| {
        l == "TRACE setting set-blink-stream"
    })
    .await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    screenshot("look-5b-messages");
    for _ in 0..5 {
        key("shift+Tab");
    }
    key("Down");
    app.expect("the look page", |l| {
        l == "TRACE settings tab settings.tab.look"
    })
    .await;
    // The language, the system's theme and the twelve themes, an accent
    // of one's own and the term explained in it, and then the quick
    // picks: red is the first.
    for _ in 0..17 {
        key("Tab");
    }
    tokio::time::sleep(Duration::from_millis(400)).await;
    // The explanation of the accent term opened when the keys reached it,
    // and was let go of when they moved on.
    app.expect("the term opened by the keys", |l| {
        l == "TRACE term accent-term focused"
    })
    .await;
    app.expect("the term let go of", |l| {
        l == "TRACE term accent-term let go"
    })
    .await;
    screenshot("look-5c-picks");
    key("Return");
    app.expect("an accent picked", |l| l == "TRACE accent 27 0.2")
        .await;
    // Past the other seven picks, the colour's slider: three degrees on.
    for _ in 0..8 {
        key("Tab");
    }
    for _ in 0..3 {
        key("Right");
    }
    app.expect("the hue moved", |l| l == "TRACE accent 30 0.2")
        .await;
    // The strength's slider, the faces, and less motion.
    for _ in 0..3 {
        key("Tab");
    }
    key("space");
    app.expect("less motion", |l| l == "TRACE less motion true")
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-5d-look");
    let kept: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(app_dir.join("settings.json")).unwrap())
            .unwrap();
    assert_eq!(kept["attention"]["stream"], true, "{kept}");
    assert_eq!(kept["attention"]["join"], true, "{kept}");
    assert_eq!(kept["less_motion"], true, "{kept}");
    assert_eq!(kept["accent"]["hue"], 30.0, "{kept}");
    assert!(
        (kept["accent"]["chroma"].as_f64().unwrap() - 0.2).abs() < 1e-6,
        "{kept}"
    );
    xdotool(&["key", "Escape"]);

    // A member's card, once the settings are gone.
    tokio::time::sleep(Duration::from_millis(500)).await;
    click(1347, 140);
    tokio::time::sleep(Duration::from_millis(800)).await;
    screenshot("look-6-card");
    // "Poke" in it opens a line for why; Enter sends it, signed, to Olivia.
    // (Under the key, on a line of its own, "owner": it does not fit beside.)
    click(1155, 363);
    tokio::time::sleep(Duration::from_millis(400)).await;
    xdotool(&["type", "--delay", "10", "Are you there?"]);
    tokio::time::sleep(Duration::from_millis(400)).await;
    screenshot("look-6b-poke");
    xdotool(&["key", "Return"]);
    app.expect("the poke sent", |l| {
        l == "TRACE poke to Olivia Are you there?"
    })
    .await;
    wait(&mut session, "the poke", |f| match f {
        Frame::Poke { from, text, .. } if *from == mo_id && text == "Are you there?" => Some(()),
        _ => None,
    })
    .await;
    app.expect("the poke delivered", |l| {
        l == "TRACE notice (info) You poked Olivia."
    })
    .await;
    xdotool(&["key", "Escape"]);

    // The second server, by its claim, from the dialog for adding one.
    // Under the direct messages and a rule, the first server, then the button.
    click(131, 211);
    app.expect("the dialog", |l| l == "TRACE dialog add-server")
        .await;
    // One field, as on the web: the address, and the claim in its link.
    xdotool(&[
        "type",
        "--delay",
        "10",
        &format!("{url2}/#claim={}", claim2.unwrap()),
    ]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    screenshot("look-7-add");
    xdotool(&["key", "Return"]);
    app.expect("the second server", |l| {
        l.starts_with("TRACE online Lighthouse")
    })
    .await;
    app.expect("the offer of a newer version", |l| {
        l == format!("TRACE offer 9.0.0 {url2}/desktop/schatter-native-9.0.0-x86_64.AppImage")
    })
    .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("look-8-two-servers");
    // Dismissed, it is not offered again, also not after a restart.
    click(957, 131);
    app.expect("the offer noticed", |l| l == "TRACE noticed 9.0.0")
        .await;
    // The trace line comes before the file is written and synced: it is
    // waited for.
    let mut settings = String::new();
    for _ in 0..50 {
        settings = std::fs::read_to_string(app_dir.join("settings.json")).unwrap();
        if settings.contains("\"9.0.0\"") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(settings.contains("\"9.0.0\""), "{settings}");

    // Its menu: Mo owns it.
    click(300, 104);
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-9-menu");
    xdotool(&["key", "Escape"]);
    // Again, and with the keys from there: the fifth entry (after
    // invite, files and the two new channels, past a line) is the
    // server's settings, Return opens them, and Return in the name's
    // field saves the name and closes them.
    tokio::time::sleep(Duration::from_millis(300)).await;
    click(300, 104);
    tokio::time::sleep(Duration::from_millis(500)).await;
    for _ in 0..4 {
        xdotool(&["key", "Down"]);
        std::thread::sleep(Duration::from_millis(120));
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    screenshot("look-9b-menu-keys");
    xdotool(&["key", "Return"]);
    app.expect("the server's settings", |l| {
        l == "TRACE dialog server-settings"
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    xdotool(&["key", "ctrl+a"]);
    xdotool(&["type", "--delay", "10", "Beacon"]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    screenshot("look-9c-server-settings");
    xdotool(&["key", "Return"]);
    app.expect("the server renamed", |l| l == "TRACE server name Beacon")
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await;

    // Files: Mo is made a moderator of Harbour, Ines puts a file there,
    // and Mo makes a folder in the file browser and moves the file into it.
    let ines = Identity::generate("Ines").unwrap();
    let mut options = Options::new(&url);
    options.invite = Some(invite.clone());
    let (mut ines_session, _) = Session::connect(&ines, &options).await.unwrap();
    session
        .act(&Action::Role {
            user: mo_id.clone(),
            role: Role::Mod,
        })
        .await
        .unwrap();
    let body = b"A map of the harbour, drawn by hand.";
    let hash: String = Sha256::digest(body)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    ines_session
        .request(Request::FileBegin {
            id: schatter_core::new_id().unwrap(),
            channel: general.clone(),
            size: body.len() as u64,
            sha256: hash.clone(),
        })
        .await
        .unwrap();
    let ticket = wait(&mut ines_session, "a ticket", |f| match f {
        Frame::FileTicket { url, .. } => Some(url.clone()),
        _ => None,
    })
    .await;
    let put = schatter_core::http::put(
        &url,
        &format!("{ticket}?at=0"),
        "application/octet-stream",
        body,
        &schatter_core::http::Limits::new(4096, Duration::from_secs(20)),
    )
    .await
    .unwrap();
    assert_eq!(put.status, 201);
    let meta = format!(
        r#"{{"files":[{{"h":"{hash}","n":"harbour.txt","s":{},"m":"text/plain"}}]}}"#,
        body.len()
    );
    ines_session.say(&general, "", Some(&meta)).await.unwrap();
    click(131, 168);
    app.expect("the file", |l| l.contains("Ines signed")).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    xdotool(&["mousemove", "230", "192"]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-10-hover");
    // In the channel's menu, below its name to copy.
    xdotool(&["click", "3"]);
    app.expect("the channel's menu", |l| {
        l.starts_with("TRACE channel menu ")
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-10b-menu");
    click(286, 254);
    app.expect("the file browser", |l| l == "TRACE dialog files")
        .await;
    app.expect("the file", |l| l == "TRACE files /harbour.txt")
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-11-files");
    // New folder, after Upload at the end of the bar.
    click(1181, 291);
    tokio::time::sleep(Duration::from_millis(400)).await;
    xdotool(&["type", "--delay", "10", "maps"]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    screenshot("look-12-new-folder");
    xdotool(&["key", "Return"]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-13-in-folder");
    // Left empty, the folder goes; a file is moved into a new one instead.
    click(473, 328);
    tokio::time::sleep(Duration::from_millis(500)).await;
    // The file's menu, and "Move to" in it.
    click(1218, 373);
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-13b-file-menu");
    click(1130, 491);
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-14-move");
    click(678, 416);
    tokio::time::sleep(Duration::from_millis(400)).await;
    xdotool(&["type", "--delay", "10", "maps"]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    screenshot("look-14b-move-folder");
    xdotool(&["key", "Return"]);
    app.expect("the file, moved", |l| l == "TRACE files /maps/harbour.txt")
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-15-moved");
    xdotool(&["key", "Escape"]);

    // The soundboard: Olivia puts a sound on the server, makes Mo an
    // admin, and Mo joins voice and changes it.
    session
        .act(&Action::Role {
            user: mo_id.clone(),
            role: Role::Admin,
        })
        .await
        .unwrap();
    session
        .request(Request::SoundAdd {
            name: "Bell".into(),
            color: None,
            role: Role::Member,
            data: base64::engine::general_purpose::STANDARD.encode(wav()),
        })
        .await
        .unwrap();
    xdotool(&["key", "ctrl+j"]);
    app.expect("voice", |l| l == "TRACE voice connected").await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("look-16-voice");
    // A click asks what kind of share it is, under a line that says what
    // will be shared, before anything is.
    click(340, 849);
    tokio::time::sleep(Duration::from_millis(600)).await;
    screenshot("look-16a-share-start");
    xdotool(&["key", "Escape"]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    // What a share shows is chosen with a right click on its button.
    xdotool(&["mousemove", "340", "849"]);
    std::thread::sleep(Duration::from_millis(150));
    xdotool(&["click", "3"]);
    tokio::time::sleep(Duration::from_millis(600)).await;
    screenshot("look-16b-share-menu");
    // The menu hangs above the button: the note on sharing a window (a
    // window is offered here) stands under the targets and lifts them.
    click(447, 493);
    app.expect("what is shared chosen", |l| {
        l == "TRACE share target screen"
    })
    .await;
    // Text or a game is asked in the same place.
    click(447, 701);
    app.expect("a game chosen", |l| l == "TRACE share kind motion")
        .await;
    click(447, 665);
    app.expect("text chosen", |l| l == "TRACE share kind detail")
        .await;
    xdotool(&["key", "Escape"]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    click(269, 849);
    tokio::time::sleep(Duration::from_millis(800)).await;
    screenshot("look-17-board");
    // Edit, at the top of the board beside the voice panel.
    click(698, 599);
    // Under load the board takes a while to turn to changing its sounds:
    // a pad pressed before that plays.
    tokio::time::sleep(Duration::from_millis(1200)).await;
    click(478, 834);
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-17b-pad");
    xdotool(&["key", "End"]);
    xdotool(&["type", "--delay", "10", " ring"]);
    xdotool(&["key", "Return"]);
    app.expect("the sound renamed", |l| {
        l == "TRACE sounds Bell ring:Member:-"
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-18-sound-editor");
    click(583, 544);
    app.expect("the sound in blue", |l| {
        l == "TRACE sounds Bell ring:Member:#44689c"
    })
    .await;
    click(604, 793);
    app.expect("the sound for moderators", |l| {
        l == "TRACE sounds Bell ring:Mod:#44689c"
    })
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    screenshot("look-19-sound-changed");
    // Delete asks first, in place; the second Delete deletes.
    click(736, 834);
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-19b-sound-delete-ask");
    click(DELETE_SOUND.0, DELETE_SOUND.1);
    app.expect("the sound gone", |l| l.trim_end() == "TRACE sounds")
        .await;

    // Games, all behind the button in the channel's header: Mo, an admin,
    // is told tables are off and switches them on from there.
    xdotool(&["key", "Escape"]);
    let games = || click(1204, 104);
    games();
    tokio::time::sleep(Duration::from_millis(600)).await;
    screenshot("look-20-games");
    click(1010, 233);
    app.expect("tables on", |l| l == "TRACE tables on").await;
    // Now it invites the channel, and plays at this window.
    games();
    tokio::time::sleep(Duration::from_millis(600)).await;
    screenshot("look-21-games-on");
    // Under the game picked stand what it is ("Eight-ball for two."), then
    // "Invite this channel" and "Play at this window" (`games_menu`).
    click(1057, 281);
    app.expect("a game from the button", |l| {
        l == "TRACE game started pool hot-seat"
    })
    .await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    screenshot("look-21b-game");
    // With a game on, the button offers its sounds and closing it; the
    // game stands above the messages, where a watched screen would.
    games();
    tokio::time::sleep(Duration::from_millis(600)).await;
    screenshot("look-22-game-menu");
    click(1057, 175);
    app.expect("its sounds off", |l| l == "TRACE game sounds off")
        .await;
    games();
    tokio::time::sleep(Duration::from_millis(400)).await;
    click(1057, 211);
    app.expect("the game closed", |l| l == "TRACE game closed")
        .await;

    // Olivia pokes Mo: said at the top of the window, whatever is looked at.
    session.poke(&mo_id, "Tea is ready").await.unwrap();
    app.expect("the poke", |l| l == "TRACE poke from Olivia Tea is ready")
        .await;
    wait(&mut session, "the poke delivered", |f| {
        matches!(f, Frame::Poked { .. }).then_some(())
    })
    .await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    screenshot("look-23-poke");

    // Olivia writes to Mo directly: it counts on the direct messages in
    // the rail and goes on the list behind the bell, with the poke.
    session
        .request(Request::DmOpen {
            user: mo_id.clone(),
        })
        .await
        .unwrap();
    let dm = wait(&mut session, "the conversation", |f| match f {
        Frame::Dm { dm } => Some(dm.channel.clone()),
        _ => None,
    })
    .await;
    session
        .say(&dm, "Do you have a minute?", None)
        .await
        .unwrap();
    app.expect("the direct message", |l| {
        l.contains("Olivia signed Do you have a minute?")
    })
    .await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    screenshot("look-24-dm-waiting");
    // The bell, left of the Games button.
    click(1164, 104);
    app.expect("the list", |l| l == "TRACE inbox 2 of 2").await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    screenshot("look-25-inbox");
    // The newest, the direct message, opens the conversation.
    click(1000, 190);
    app.expect("the entry opened", |l| l == "TRACE inbox opened Dm")
        .await;
    tokio::time::sleep(Duration::from_millis(2000)).await;
    screenshot("look-26-dm");
    // Kept, for this identity.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let kept = std::fs::read_to_string(app_dir.join("inbox.json")).unwrap();
    assert!(kept.contains("Do you have a minute?"), "{kept}");
    // Put away from its row, and back with the next message. (The one
    // server's direct messages have no head under the column's title.)
    xdotool(&["mousemove", "300", "157"]);
    tokio::time::sleep(Duration::from_millis(600)).await;
    screenshot("look-26b-dm-row");
    click(390, 157);
    app.expect("archived", |l| l == "TRACE dm Olivia archived=true")
        .await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    screenshot("look-27-archived");
    session
        .say(&dm, "Never mind, found it.", None)
        .await
        .unwrap();
    app.expect("the next message", |l| {
        l.contains("Olivia signed Never mind")
    })
    .await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    screenshot("look-28-back");
    // The server again, from the rail: its channels.
    click(131, 168);
    // #general again, where the pictures below are sent.
    app.expect("the server's channel", |l| {
        l == format!("TRACE channel {general}")
    })
    .await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    screenshot("look-29-server-again");

    // Two pictures in one message, each with its thumbnail: shown small,
    // and opened large in the viewer, which zooms and steps to the next.
    let mut files = Vec::new();
    for (i, (w, h, colour)) in [(600, 400, [200, 60, 40]), (300, 500, [40, 90, 200])]
        .into_iter()
        .enumerate()
    {
        let whole = png(w, h, colour);
        let thumb = png(w / 4, h / 4, colour);
        let hash = upload(&mut session, &url, &general, &whole).await;
        let thumb = upload(&mut session, &url, &general, &thumb).await;
        files.push(format!(
            r#"{{"h":"{hash}","n":"picture-{i}.png","s":{},"m":"image/png","t":"{thumb}","w":{w},"ht":{h}}}"#,
            whole.len()
        ));
    }
    let meta = format!(r#"{{"files":[{}]}}"#, files.join(","));
    session
        .say(&general, "two pictures", Some(&meta))
        .await
        .unwrap();
    app.expect("the pictures", |l| l.contains("Olivia signed two pictures"))
        .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    screenshot("look-30-pictures");
    click(PICTURE.0, PICTURE.1);
    app.expect("the viewer", |l| l == "TRACE viewer 0 of 2")
        .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    screenshot("look-31-viewer");
    // The first fits at its own size: one step in is 125 %.
    xdotool(&["key", "plus"]);
    app.expect("zoomed in", |l| l == "TRACE viewer 0 125").await;
    xdotool(&["key", "Right"]);
    app.expect("the next picture", |l| l == "TRACE viewer 1 100")
        .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("look-32-viewer-next");
    xdotool(&["key", "Escape"]);
    app.expect("the viewer closed", |l| l == "TRACE dialog closed")
        .await;

    // What is written in the voice channel Mo is in: the first entry of its
    // menu opens it, as one click on its row does, with who is there around the fire above it.
    let lounge = ready
        .channels
        .iter()
        .find(|c| c.kind == ChannelKind::Voice)
        .unwrap()
        .id
        .clone();
    tokio::time::sleep(Duration::from_millis(500)).await;
    xdotool(&[
        "mousemove",
        &LOUNGE.0.to_string(),
        &LOUNGE.1.to_string(),
        "click",
        "3",
    ]);
    app.expect("the lounge's menu", |l| {
        l == format!("TRACE channel menu {lounge}")
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("look-33-voice-menu");
    click(LOUNGE.0 + 56, LOUNGE.1 + 26);
    app.expect("the lounge's chat", |l| {
        l == format!("TRACE channel {lounge}")
    })
    .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("look-33-voice-chat");
    xdotool(&["type", "--delay", "15", "hello from the lounge"]);
    xdotool(&["key", "Return"]);
    wait(&mut session, "Mo's message in the lounge", |f| match f {
        Frame::Message { m } if m.channel == lounge && m.content == "hello from the lounge" => {
            Some(())
        }
        _ => None,
    })
    .await;
    session.say(&lounge, "and hello back", None).await.unwrap();
    app.expect("the answer", |l| l.contains("Olivia signed and hello back"))
        .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("look-34-voice-chat-answer");
}

/// Where the first picture of the message with two stands, and the row of
/// the voice channel, in the window as `e2e.sh` makes it.
const PICTURE: (u32, u32) = (500, 700);
const LOUNGE: (u32, u32) = (230, 275);

/// A picture of one colour, as a PNG.
fn png(w: u32, h: u32, [r, g, b]: [u8; 3]) -> Vec<u8> {
    let picture = image::RgbImage::from_pixel(w, h, image::Rgb([r, g, b]));
    let mut out = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// Puts `body` on the server for `channel`, and gives its hash.
async fn upload(session: &mut Session, url: &str, channel: &str, body: &[u8]) -> String {
    let hash: String = Sha256::digest(body)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    session
        .request(Request::FileBegin {
            id: schatter_core::new_id().unwrap(),
            channel: channel.to_owned(),
            size: body.len() as u64,
            sha256: hash.clone(),
        })
        .await
        .unwrap();
    let ticket = wait(session, "a ticket", |f| match f {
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

/// The collection: the owner gives Mo cases, Mo is told so, opens one,
/// and puts what was in it on the card. What the window draws of it is in
/// the screenshots; what it does, in what it prints.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn the_collection() {
    let _alone = ONE_WINDOW.lock().await;
    let scratch = std::env::temp_dir().join(format!("schatter-cases-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let (url, claim) = server(scratch.join("server"), "Harbour").await;
    let olivia = Identity::generate("Olivia").unwrap();
    let mut options = Options::new(&url);
    options.claim = claim;
    let (mut session, _) = Session::connect(&olivia, &options).await.unwrap();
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
    let mut app = App::start(
        &["--address", &url, "--invite", &invite, "--name", "Mo"],
        &scratch.join("app"),
    );
    app.expect("no cases yet", |l| l.starts_with("TRACE cases n=0 "))
        .await;
    let mo = wait(&mut session, "Mo", |f| match f {
        Frame::Member { member } if member.name == "Mo" => Some(member.id.clone()),
        _ => None,
    })
    .await;
    tokio::time::sleep(Duration::from_secs(1)).await;

    // Three cases from the owner, who switches them on first (a new server
    // has them off): said at the top of the window.
    session
        .act(&Action::Cases {
            on: Some(true),
            group: None,
        })
        .await
        .unwrap();
    session
        .act(&Action::CaseGift {
            user: mo.clone(),
            n: 3,
        })
        .await
        .unwrap();
    app.expect("the news", |l| l == "TRACE case news 3 gift")
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("cases-1-news");

    // "Show collection" in the news opens it.
    click(NEWS_SHOW.0, NEWS_SHOW.1);
    app.expect("the collection", |l| l == "TRACE dialog collection")
        .await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    screenshot("cases-2-collection");

    // Opened: the server's answer starts the strip, which stops on it.
    click(OPEN_CASE.0, OPEN_CASE.1);
    app.expect("asked", |l| l == "TRACE case asked").await;
    app.expect("what was in it", |l| l.starts_with("TRACE case opened "))
        .await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    screenshot("cases-3-rolling");
    app.expect("what was in it, shown", |l| {
        l.starts_with("TRACE case shown ")
    })
    .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    screenshot("cases-4-reveal");

    // Put on the card, as everyone on the server sees it.
    click(WEAR.0, WEAR.1);
    app.expect("worn", |l| l.starts_with("TRACE case wear "))
        .await;
    app.expect("on the card", |l| {
        l.starts_with("TRACE cases n=2 ") && l.contains(" items=1 ") && !l.ends_with("worn=-")
    })
    .await;
    wait(&mut session, "Mo's card", |f| match f {
        Frame::Member { member } if member.id == mo && member.skin.is_some() => Some(()),
        _ => None,
    })
    .await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    screenshot("cases-5-worn");
}

/// A case opened and left open, with a gold item worn: what moves over the
/// pictures (the foil, the stars, the gloss under the pointer) moves, and
/// what that costs the processor while nothing else happens is printed
/// (`LOOK_APP` measures another build the same way; the steps that read
/// what only this build says are left out then).
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn a_case_open_and_idle() {
    let _alone = ONE_WINDOW.lock().await;
    let other = std::env::var_os("LOOK_APP").is_some();
    let scratch = std::env::temp_dir().join(format!("schatter-idle-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let (url, claim) = server(scratch.join("server"), "Harbour").await;
    let olivia = Identity::generate("Olivia").unwrap();
    let mut options = Options::new(&url);
    options.claim = claim;
    let (mut session, _) = Session::connect(&olivia, &options).await.unwrap();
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
    let mut app = App::start(
        &["--address", &url, "--invite", &invite, "--name", "Mo"],
        &scratch.join("app"),
    );
    let mo = wait(&mut session, "Mo", |f| match f {
        Frame::Member { member } if member.name == "Mo" => Some(member.id.clone()),
        _ => None,
    })
    .await;
    app.expect("in", |l| l.starts_with("TRACE cases n=0 "))
        .await;
    drop(app);
    // A gold item, worn: written where the server keeps it, and told to
    // the program when it connects again.
    let db = scratch.join("server").join("schatter.db");
    let wrote = Command::new("python3")
        .arg("-c")
        .arg(
            "import sqlite3,sys\n\
             c=sqlite3.connect(sys.argv[1])\n\
             c.execute(\"INSERT INTO items (id,user,tier,seed,heat,at) VALUES ('g0ld',?,4,3735928559,731,0)\",(sys.argv[2],))\n\
             c.execute(\"UPDATE users SET worn='g0ld' WHERE id=?\",(sys.argv[2],))\n\
             c.commit()",
        )
        .arg(&db)
        .arg(&mo)
        .status()
        .unwrap();
    assert!(wrote.success());
    let mut app = App::start(&[], &scratch.join("app"));
    app.expect("the gold item", |l| {
        l.starts_with("TRACE cases n=0 ") && l.contains(" items=1 ") && l.ends_with("worn=g0ld")
    })
    .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    session
        .act(&Action::Cases {
            on: Some(true),
            group: None,
        })
        .await
        .unwrap();
    session
        .act(&Action::CaseGift {
            user: mo.clone(),
            n: 1,
        })
        .await
        .unwrap();
    app.expect("the news", |l| l == "TRACE case news 1 gift")
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    click(NEWS_SHOW.0, NEWS_SHOW.1);
    app.expect("the collection", |l| l == "TRACE dialog collection")
        .await;
    if !other {
        // The card's band, gold: its foil drifts and its stars twinkle.
        app.expect("it moves", |l| {
            l.strip_prefix("TRACE sheen ")
                .and_then(|n| n.parse::<usize>().ok())
                .is_some_and(|n| n >= 1)
        })
        .await;
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    screenshot("cases-6-held");
    click(OPEN_HELD.0, OPEN_HELD.1);
    app.expect("what was in it", |l| l.starts_with("TRACE case opened "))
        .await;
    if !other {
        // The tiles had their pictures when they reached the mark: those
        // that pass slowly at the end all, the rest nearly all (each is
        // made small first, `RELEASE.md` says what a release build has).
        app.expect("the strip's pictures", |l| {
            let Some(rest) = l.strip_prefix("TRACE case strip ") else {
                return false;
            };
            let numbers: Vec<u32> = rest
                .split(|c: char| !c.is_ascii_digit())
                .filter_map(|n| n.parse().ok())
                .collect();
            matches!(numbers[..], [pictured, seen, last, last_seen]
                if seen > 0 && pictured * 4 >= seen * 3 && last_seen > 0 && last == last_seen)
        })
        .await;
    }
    app.expect("shown", |l| l.starts_with("TRACE case shown "))
        .await;
    // The pointer off every picture, and a moment for what still settles.
    xdotool(&["mousemove", "5", "990"]);
    tokio::time::sleep(Duration::from_secs(3)).await;
    screenshot("cases-7-idle");
    let pid = app.child.id();
    let cpu = |pid: u32| -> f64 {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        let after = stat.rsplit_once(')').map_or("", |(_, rest)| rest);
        let fields: Vec<&str> = after.split_whitespace().collect();
        let ticks = |i: usize| {
            fields
                .get(i)
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(0.0)
        };
        // utime and stime, the 14th and 15th fields of the line.
        (ticks(11) + ticks(12)) / 100.0
    };
    let measure = |what: &'static str| async move {
        let (began, at) = (cpu(pid), Instant::now());
        tokio::time::sleep(Duration::from_secs(20)).await;
        let used = (cpu(pid) - began) / at.elapsed().as_secs_f64() * 100.0;
        println!("MEASURED {what}: {used:.1} % of a core");
    };
    measure("a case open and idle").await;
    if !other {
        // The pointer on the card's band: the gloss follows it, with no
        // more than the live values set.
        xdotool(&[
            "mousemove",
            &MINE_CARD.0.to_string(),
            &MINE_CARD.1.to_string(),
        ]);
        tokio::time::sleep(Duration::from_millis(300)).await;
        xdotool(&[
            "mousemove",
            &(MINE_CARD.0 + 60).to_string(),
            &MINE_CARD.1.to_string(),
        ]);
        tokio::time::sleep(Duration::from_millis(500)).await;
        screenshot("cases-8-gloss");
    }
    // Closed: nothing moves, nothing is woken for it.
    xdotool(&["mousemove", "5", "990"]);
    xdotool(&["key", "Escape"]);
    app.expect("closed", |l| l == "TRACE dialog closed").await;
    if !other {
        app.expect("nothing moves", |l| l == "TRACE sheen 0").await;
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    measure("no case open").await;
}

/// Delete in the question a sound's Delete asks, at the board's foot.
const DELETE_SOUND: (u32, u32) = (672, 842);

/// The pictures on the shelf stay while cases are opened, one after
/// another: an opening asks for some seventy of its own, and what is kept
/// of them must not push out those that are on screen (reported from use,
/// 2026-12-25: every one of them flickered).
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn the_shelf_keeps_its_pictures_while_cases_are_opened() {
    let _alone = ONE_WINDOW.lock().await;
    let scratch = std::env::temp_dir().join(format!("schatter-shelf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let (url, claim) = server(scratch.join("server"), "Harbour").await;
    let claim = claim.unwrap();
    let mut app = App::start(
        &["--address", &url, "--claim", &claim, "--name", "Mo"],
        &scratch.join("app"),
    );
    app.expect("in", |l| l.starts_with("TRACE cases n=")).await;
    drop(app);
    cases_on(&url, &scratch.join("app")).await;
    let wrote = Command::new("python3")
        .arg("-c")
        .arg(
            "import sqlite3,sys\n\
             c=sqlite3.connect(sys.argv[1])\n\
             u=c.execute('SELECT id FROM users').fetchone()[0]\n\
             c.executemany('INSERT INTO items (id,user,tier,seed,heat,at) VALUES (?,?,?,?,?,?)',\n\
             [('it%03d'%i,u,i%4,7919*(i+1),(i*37)%1000,i) for i in range(160)])\n\
             c.execute('UPDATE users SET cases=5')\n\
             c.commit()",
        )
        .arg(scratch.join("server").join("schatter.db"))
        .status()
        .unwrap();
    assert!(wrote.success());
    let mut app = App::start(&[], &scratch.join("app"));
    app.expect("the items", |l| {
        l.starts_with("TRACE cases n=") && l.contains(" items=160 ")
    })
    .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    click(392, 905);
    app.expect("the collection", |l| l == "TRACE dialog collection")
        .await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    screenshot("shelf-0");
    // The rows of the shelf that are whole on screen, where its pictures
    // are: how many of its points are the ground a picture not made yet
    // leaves (`surface_rail`), told by the picture before the opening.
    let shot = scratch.join("shelf.png");
    let look_at = |area: &str| {
        let done = Command::new("import")
            .args(["-window", "root", "-crop", area, "+repage"])
            .arg(&shot)
            .status()
            .unwrap();
        assert!(done.success());
        image::open(&shot).unwrap().to_rgb8()
    };
    let look = || look_at("870x155+202+554");
    let before = look();
    click(OPEN_CASE.0, OPEN_CASE.1);
    let began = Instant::now();
    let mut looks = 0;
    // What was in it comes to the front of the shelf after some seven
    // seconds: until then nothing on the shelf changes.
    while began.elapsed() < Duration::from_secs(5) {
        let now = look();
        looks += 1;
        let other = before
            .pixels()
            .zip(now.pixels())
            .filter(|(a, b)| a.0.iter().zip(b.0).any(|(a, b)| a.abs_diff(b) > 12))
            .count();
        assert!(
            other * 50 < (now.width() * now.height()) as usize,
            "{other} points of the shelf are others {} ms after the case was opened",
            began.elapsed().as_millis()
        );
    }
    assert!(looks > 10, "looked {looks} times");
    app.expect("what was in it", |l| l.starts_with("TRACE case opened "))
        .await;
    screenshot("shelf-1");

    // At the very bottom of the shelf an item is picked: it is shown beside
    // the shelf, which stays where it is.
    xdotool(&["mousemove", "638", "740"]);
    xdotool(&["click", "--repeat", "60", "--delay", "20", "5"]);
    tokio::time::sleep(Duration::from_secs(2)).await;
    let (shelf, beside) = ("870x700+202+170", "300x90+1096+175");
    let (before, was) = (look_at(shelf), look_at(beside));
    click(FIRST_TILE.0, 840);
    xdotool(&["mousemove", "5", "990"]);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let (after, is) = (look_at(shelf), look_at(beside));
    screenshot("shelf-2-bottom");
    let others = |a: &image::RgbImage, b: &image::RgbImage| {
        let other = a
            .pixels()
            .zip(b.pixels())
            .filter(|(a, b)| a.0.iter().zip(b.0).any(|(a, b)| a.abs_diff(b) > 12))
            .count();
        other as f32 / (a.width() * a.height()) as f32
    };
    // The tile picked is another, and it alone.
    let (moved, shown) = (others(&before, &after), others(&was, &is));
    assert!(moved > 0.001, "nothing was picked");
    assert!(moved < 0.04, "the shelf moved: {moved} of it is another");
    assert!(shown > 0.3, "what was picked is not beside it: {shown}");
    drop(app);
    let _ = std::fs::remove_dir_all(&scratch);
}

/// The number after `name=` in a line of the trace.
fn traced(line: &str, name: &str) -> Option<u64> {
    let rest = line.split(&format!(" {name}=")).nth(1)?;
    rest.split(' ').next()?.parse().ok()
}

/// Ten items become one: picked by hand and filled in, refused once (one of
/// them went behind the program's back) and fused then; Escape leaves the
/// crucible and not the collection; and a crucible that is full and at rest
/// draws nothing. How often the window was drawn while it ran is printed,
/// beside the same of a case being opened.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn ten_items_are_fused_into_one() {
    let _alone = ONE_WINDOW.lock().await;
    let scratch = std::env::temp_dir().join(format!("schatter-fuse-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let (url, claim) = server(scratch.join("server"), "Harbour").await;
    let claim = claim.unwrap();
    // In a light theme, whatever the system's is: the crucible is told from
    // what is round it by how dark it is.
    let app_dir = scratch.join("app");
    std::fs::create_dir_all(&app_dir).unwrap();
    std::fs::write(app_dir.join("settings.json"), r#"{"theme":"moss-light"}"#).unwrap();
    let mut app = App::start(
        &["--address", &url, "--claim", &claim, "--name", "Mo"],
        &scratch.join("app"),
    );
    app.expect("in", |l| l.starts_with("TRACE cases n=")).await;
    drop(app);
    cases_on(&url, &scratch.join("app")).await;
    let db = scratch.join("server").join("schatter.db");
    let sql = |script: &str| {
        let done = Command::new("python3")
            .arg("-c")
            .arg(format!(
                "import sqlite3,sys\n\
                 c=sqlite3.connect(sys.argv[1],timeout=5)\n\
                 u=c.execute('SELECT id FROM users').fetchone()[0]\n\
                 {script}\n\
                 c.commit()"
            ))
            .arg(&db)
            .status()
            .unwrap();
        assert!(done.success());
    };
    // Thirty of the third tier, whose first is worn: ids as the server's.
    sql(
        "c.executemany('INSERT INTO items (id,user,tier,seed,heat,at) VALUES (?,?,?,?,?,?)',\n\
         [('%016x'%i,u,2,7919*(i+1),(i*37)%1000,i) for i in range(30)])\n\
         c.execute('UPDATE users SET cases=1, worn=?',('%016x'%0,))",
    );
    let mut app = App::start(&[], &scratch.join("app"));
    app.expect("the items", |l| {
        l.starts_with("TRACE cases n=1 ") && l.contains(" items=30 ")
    })
    .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    click(392, 905);
    app.expect("the collection", |l| l == "TRACE dialog collection")
        .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    click(FUSE_START.0, FUSE_START.1);
    app.expect("the crucible", |l| l == "TRACE fuse 2").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("fuse-0-empty");

    // The first tile is worn and is not taken; the second is, and back.
    click(FIRST_TILE.0, FIRST_TILE.1);
    click(FIRST_TILE.0 + TILES, FIRST_TILE.1);
    app.expect("one piece", |l| {
        assert_ne!(l, "TRACE fuse pieces 2", "the item on the card was taken");
        l == "TRACE fuse pieces 1"
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    click(FIRST_SEAT.0, FIRST_SEAT.1);
    app.expect("taken out", |l| l == "TRACE fuse pieces 0")
        .await;
    for n in 1..=3 {
        click(FIRST_TILE.0 + TILES * n, FIRST_TILE.1);
        app.expect("a piece", |l| l == format!("TRACE fuse pieces {n}"))
            .await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("fuse-1-three");
    click(FUSE_FILL.0, FUSE_FILL.1);
    app.expect("all ten", |l| l == "TRACE fuse pieces 10").await;

    // Full and at rest: nothing is drawn for it.
    tokio::time::sleep(Duration::from_secs(2)).await;
    let mut frames = Vec::new();
    let count = async |app: &mut App, what: &str| {
        let mut last = 0;
        while let Ok(line) = app.lines.try_recv() {
            println!("  app: {line}");
            last = traced(&line, "frames").unwrap_or(last);
        }
        println!("frames, {what}: {last}");
        last
    };
    frames.push(count(&mut app, "full").await);
    tokio::time::sleep(Duration::from_secs(3)).await;
    let still = count(&mut app, "after three seconds").await;
    assert!(
        still <= frames[0] + 2,
        "a crucible at rest is drawn: {} and then {still}",
        frames[0]
    );
    screenshot("fuse-2-full");

    // No place is left: an eleventh is told so, and not taken. Taken out by
    // the keyboard, the next piece has the focus.
    xdotool(&["mousemove", "638", "740"]);
    xdotool(&["click", "--repeat", "6", "5"]);
    tokio::time::sleep(Duration::from_millis(900)).await;
    click(FIRST_TILE.0 + TILES, FIRST_TILE.1 + 30);
    app.expect("full", |l| {
        assert!(!l.starts_with("TRACE fuse pieces 11"));
        l == "TRACE fuse is full"
    })
    .await;
    // From the tier that is fused back to the last of the pieces.
    click(FUSE_BLUE.0, FUSE_BLUE.1);
    xdotool(&["key", "shift+Tab"]);
    for n in [9, 8] {
        xdotool(&["key", "Return"]);
        app.expect("taken out by the keyboard", |l| {
            l == format!("TRACE fuse pieces {n}")
        })
        .await;
    }
    screenshot("fuse-2-keyboard");
    click(FUSE_FILL.0, FUSE_FILL.1);
    app.expect("all ten again", |l| l == "TRACE fuse pieces 10")
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await;

    // One of the ten is somebody else's: refused, and all of them stay.
    sql("c.execute(\"UPDATE items SET user='nobody' WHERE id=?\",('%016x'%4,))");
    click(FUSE_DO.0, FUSE_DO.1);
    app.expect("refused", |l| l == "TRACE fuse refused not_found")
        .await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    screenshot("fuse-3-refused");
    sql("c.execute(\"UPDATE items SET user=? WHERE id=?\",(u,'%016x'%4))");

    click(FUSE_DO.0, FUSE_DO.1);
    app.expect("answered", |l| l.starts_with("TRACE fuse answered 3 "))
        .await;
    let began = Instant::now();
    for n in 0..12 {
        screenshot(&format!("fuse-4-{n:02}"));
        tokio::time::sleep(Duration::from_millis(120)).await;
    }
    app.expect("shown", |l| l == "TRACE fuse shown 3").await;
    println!("shown after {:?}", began.elapsed());
    tokio::time::sleep(Duration::from_secs(3)).await;
    screenshot("fuse-5-made");
    // On the card from there.
    click(FUSE_DO.0, FUSE_WEAR_Y);
    app.expect("worn", |l| l.starts_with("TRACE case wear "))
        .await;
    app.expect("on the card", |l| {
        l.starts_with("TRACE cases n=1 ")
            && l.contains(" items=21 ")
            && !l.ends_with(&"0".repeat(16))
    })
    .await;
    // More of them; Escape leaves the crucible, and the collection only then.
    // A double click: its second press falls on what took the button's place
    // ("Fill up" here), and does nothing there.
    xdotool(&[
        "mousemove",
        &FUSE_MORE.0.to_string(),
        &FUSE_WEAR_Y.to_string(),
    ]);
    std::thread::sleep(Duration::from_millis(150));
    xdotool(&["click", "--repeat", "2", "--delay", "120", "1"]);
    app.expect("the crucible again", |l| l == "TRACE fuse 2")
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    while let Ok(line) = app.lines.try_recv() {
        println!("  app: {line}");
        assert!(
            line != "TRACE fuse left" && !line.starts_with("TRACE fuse pieces"),
            "the second press of a double click did something: {line}"
        );
    }
    // In a low window the crucible goes by with the shelf, and is fetched
    // when something happens in it: dark, as it is then in every theme.
    xdotool(&["key", "Return"]);
    app.expect("filled by the keyboard", |l| l == "TRACE fuse pieces 10")
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let shot = scratch.join("low.png");
    let dark = || {
        let _ = Command::new("import")
            .args(["-window", "root", "-crop", "870x400+202+170", "+repage"])
            .arg(&shot)
            .status();
        let now = image::open(&shot).unwrap().to_rgb8();
        now.pixels().filter(|p| p.0.iter().all(|c| *c < 70)).count() as f32
            / (now.width() * now.height()) as f32
    };
    xdotool(&["getactivewindow", "windowsize", "--sync", "1400", "560"]);
    tokio::time::sleep(Duration::from_secs(1)).await;
    xdotool(&["mousemove", "640", "400"]);
    xdotool(&["click", "5"]);
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("fuse-6-low");
    let before = dark();
    click(FUSE_DO.0, 302);
    app.expect("answered again", |l| {
        l.starts_with("TRACE fuse answered 3 ")
    })
    .await;
    tokio::time::sleep(Duration::from_millis(900)).await;
    let run = dark();
    screenshot("fuse-7-low-run");
    app.expect("shown again", |l| l == "TRACE fuse shown 3")
        .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let made = dark();
    screenshot("fuse-8-low-made");
    println!("dark: {before} before, {run} while it runs, {made} after");
    // What glows in it is not dark: with half of it in view it were 0.17.
    assert!(before < 0.05, "the crucible was in view already");
    // What came of it lights it, so less of it is dark then.
    assert!(run > 0.25 && made > 0.2, "the crucible is out of view");
    xdotool(&["getactivewindow", "windowsize", "--sync", "1400", "862"]);
    tokio::time::sleep(Duration::from_secs(1)).await;
    xdotool(&["key", "Escape"]);
    app.expect("closed from what came of it", |l| {
        l == "TRACE dialog closed"
    })
    .await;
    click(392, 905);
    app.expect("the collection again", |l| l == "TRACE dialog collection")
        .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    click(FUSE_START.0, FUSE_START.1);
    app.expect("the crucible once more", |l| l == "TRACE fuse 2")
        .await;
    xdotool(&["key", "Escape"]);
    app.expect("left", |l| {
        assert_ne!(l, "TRACE dialog closed");
        l == "TRACE fuse left"
    })
    .await;
    // The keyboard goes on from the button that led in.
    xdotool(&["key", "Return"]);
    app.expect("in again by the keyboard", |l| l == "TRACE fuse 2")
        .await;
    xdotool(&["key", "Escape"]);
    app.expect("left again", |l| l == "TRACE fuse left").await;
    xdotool(&["key", "Escape"]);
    app.expect("closed", |l| l == "TRACE dialog closed").await;
    drop(app);
    let _ = std::fs::remove_dir_all(&scratch);
}

/// The crucible in the collection: "Fuse…", the first tile of its shelf and
/// its first place, and its buttons (in English, on the machine's language
/// as the other tests).
const FUSE_START: (u32, u32) = (1045, 541);
const FIRST_TILE: (u32, u32) = (274, 636);
/// From one tile of it to the next.
const TILES: u32 = 146;
const FIRST_SEAT: (u32, u32) = (708, 200);
const FUSE_DO: (u32, u32) = (255, 543);
const FUSE_BLUE: (u32, u32) = (747, 458);
const FUSE_FILL: (u32, u32) = (362, 543);
/// What came of it is acted on where it was fused: nothing has moved.
const FUSE_WEAR_Y: u32 = 543;
const FUSE_MORE: (u32, u32) = (380, 543);

/// "Show collection" in the news of cases, under its words, which do not
/// leave it room beside them.
const NEWS_SHOW: (u32, u32) = (826, 160);
const OPEN_CASE: (u32, u32) = (264, 397);
const WEAR: (u32, u32) = (1188, 384);
/// With an item held: the button that opens a case, and the card in the
/// right-hand column once a case was opened.
const OPEN_HELD: (u32, u32) = (264, 397);
const MINE_CARD: (u32, u32) = (1180, 521);

/// Half a second of a tone, as a WAV: a sound for the soundboard.
fn wav() -> Vec<u8> {
    let rate = 48_000u32;
    let pcm: Vec<u8> = (0..rate / 2)
        .flat_map(|i| {
            (((i as f32 * 880.0 * std::f32::consts::TAU / rate as f32).sin() * 8000.0) as i16)
                .to_le_bytes()
        })
        .collect();
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(&pcm);
    out
}

fn click(x: u32, y: u32) {
    xdotool(&["mousemove", &x.to_string(), &y.to_string()]);
    std::thread::sleep(Duration::from_millis(150));
    xdotool(&["click", "1"]);
}

/// Where the chat's buttons are, in the window as it opens (and, for the
/// last two, after it is made narrower from the right and below).
const PLAY: (u32, u32) = (685, 826);
const PRESENT: (u32, u32) = (960, 843);
const MEMBERS_BUTTON: (u32, u32) = (970, 106);
const NAV_BUTTON: (u32, u32) = (134, 106);

/// The chat in its details: two people of one name, the way back to the
/// present, the layout of a narrow window, a
/// word that is not a mention, a sound played in the chat. Where the
/// clicks are is fixed, in the window as `e2e.sh` makes it.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn the_chat_in_detail() {
    let _alone = ONE_WINDOW.lock().await;
    let scratch = std::env::temp_dir().join(format!("schatter-chat-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let (url, claim) = server(scratch.join("server"), "Quay").await;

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

    // Two people of one name, and enough said for the list to scroll.
    let mut twins = Vec::new();
    for _ in 0..2 {
        let ines = Identity::generate("Ines").unwrap();
        let mut options = Options::new(&url);
        options.invite = Some(invite.clone());
        let (s, _) = Session::connect(&ines, &options).await.unwrap();
        s.say(&general, "I am Ines", None).await.unwrap();
        twins.push(s);
    }
    // A member may say eight things at once and two in a second after.
    for i in 0..24 {
        session
            .say(&general, &format!("line {i}"), None)
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(600)).await;
    }
    // A sound, half a second of a tone, put there by Olivia.
    let tone = wav();
    let hash = upload(&mut session, &url, &general, &tone).await;
    let meta = serde_json::json!({ "files": [{
        "h": hash, "n": "tone.wav", "s": tone.len(), "m": "audio/wav",
    }] })
    .to_string();
    session.say(&general, "", Some(&meta)).await.unwrap();

    let app_dir = scratch.join("app");
    std::fs::create_dir_all(&app_dir).unwrap();
    std::fs::write(app_dir.join("settings.json"), r#"{"push_to_talk":true}"#).unwrap();
    let mut app = App::start(
        &["--address", &url, "--invite", &invite, "--name", "Mo"],
        &app_dir,
    );
    app.expect("online", |l| l.starts_with("TRACE online Quay"))
        .await;
    app.expect("ready", |l| l.starts_with("TRACE ready")).await;
    app.expect("the twins", |l| l == "TRACE namesakes 2").await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    screenshot("chat-1-twins");

    // The key to talk is a backtick, as it is at first: in the line to
    // write in it writes and opens no microphone; where nothing is written
    // it talks for as long as it is held.
    xdotool(&["key", "grave"]);
    app.said_nothing("a backtick in a message opened the microphone", |l| {
        l.starts_with("TRACE talk")
    })
    .await;
    xdotool(&["key", "BackSpace"]);
    xdotool(&["key", "Tab"]);
    xdotool(&["keydown", "grave"]);
    app.expect("the key to talk", |l| l == "TRACE talk true")
        .await;
    xdotool(&["keyup", "grave"]);
    app.expect("the key let go", |l| l == "TRACE talk false")
        .await;
    xdotool(&["key", "shift+Tab"]);

    // A sound is played from its tile; it ends by itself.
    click(PLAY.0, PLAY.1);
    app.expect("the sound checked", |l| l == "TRACE play checking")
        .await;
    app.expect("the sound playing", |l| l == "TRACE play playing")
        .await;
    screenshot("chat-2-playing");
    app.expect("the sound over", |l| l == "TRACE play done")
        .await;

    // Scrolled up, the way back to the present is offered; it leads there.
    xdotool(&["mousemove", "800", "400"]);
    xdotool(&["click", "--repeat", "12", "--delay", "30", "4"]);
    app.expect("scrolled away", |l| l == "TRACE away true")
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("chat-3-away");
    click(PRESENT.0, PRESENT.1);
    tokio::time::sleep(Duration::from_secs(2)).await;
    screenshot("chat-3b-after");
    app.expect("back at the end", |l| l == "TRACE away false")
        .await;

    // `@everyone` typed is only a word: nobody is pinged by it.
    click(800, 887);
    xdotool(&["type", "--delay", "15", "hello @everyone"]);
    xdotool(&["key", "Return"]);
    let said = wait(&mut session, "Mo's message", |f| match f {
        Frame::Message { m } if m.content == "hello @everyone" => Some(m.clone()),
        _ => None,
    })
    .await;
    assert!(
        said.meta.as_deref().is_none_or(|m| !m.contains("\"all\"")),
        "a typed word reaches everyone: {:?}",
        said.meta
    );

    // A narrow window folds the panels away; a button opens them, over it.
    let resize = |w: &str, h: &str| {
        xdotool(&["search", "--name", "^Schatter$", "windowsize", w, h]);
    };
    resize("900", "800");
    app.expect("narrow members", |l| l == "TRACE layout narrow-members")
        .await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    screenshot("chat-5-narrow-members");
    click(MEMBERS_BUTTON.0, MEMBERS_BUTTON.1);
    app.expect("the members over the window", |l| {
        l == "TRACE drawer members"
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("chat-6-members-over");
    xdotool(&["key", "Escape"]);
    app.expect("closed", |l| l == "TRACE drawer none").await;
    resize("700", "800");
    app.expect("narrow", |l| l == "TRACE layout narrow-nav")
        .await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    screenshot("chat-7-narrow");
    click(NAV_BUTTON.0, NAV_BUTTON.1);
    app.expect("the navigation over the window", |l| {
        l == "TRACE drawer nav"
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("chat-8-nav-over");
    xdotool(&["key", "Escape"]);
    app.expect("closed again", |l| l == "TRACE drawer none")
        .await;
    resize("1600", "1000");
    app.expect("wide again", |l| l == "TRACE layout wide").await;
}

/// Where the film's play button and the button that shows it large are,
/// in the window as it opens (`e2e.sh`).
const FILM_PLAY: (u32, u32) = (685, 826);
const FILM_PAUSE: (u32, u32) = (516, 778);
const FILM_LARGE: (u32, u32) = (796, 778);
/// The button of the menu of speeds, and in the menu, half and twice the
/// speed.
const FILM_MORE: (u32, u32) = (764, 778);
const FILM_HALF: (u32, u32) = (700, 516);
const FILM_TWICE: (u32, u32) = (700, 732);

/// A film in the chat: played in its message, its pictures seen to move
/// on (the trace counts what was shown), slower and faster from its menu
/// of speeds, its controls gone while nothing moves over it, paused and
/// played on, shown large with the window full screen and the keys of a
/// browser's player, and over by itself.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn a_film_in_the_chat() {
    let _alone = ONE_WINDOW.lock().await;
    let scratch = std::env::temp_dir().join(format!("schatter-film-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let (url, claim) = server(scratch.join("server"), "Reel").await;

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
    // Six seconds of a test picture with a tone, H.264 and AAC in MP4.
    let film = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/films/look.mp4")).unwrap();
    let hash = upload(&mut session, &url, &general, &film).await;
    let meta = serde_json::json!({ "files": [{
        "h": hash, "n": "reel.mp4", "s": film.len(), "m": "video/mp4",
    }] })
    .to_string();
    session.say(&general, "", Some(&meta)).await.unwrap();

    let mut app = App::start(
        &["--address", &url, "--invite", &invite, "--name", "Mo"],
        &scratch.join("app"),
    );
    app.expect("online", |l| l.starts_with("TRACE online Reel"))
        .await;
    app.expect("ready", |l| l.starts_with("TRACE ready")).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    screenshot("film-1-tile");

    click(FILM_PLAY.0, FILM_PLAY.1);
    // (The film's thread and the window print each on their own: the
    // order of their lines is not fixed.)
    app.expect("read and playing", |l| l == "TRACE play playing")
        .await;
    // The pictures move on: counted once a second, more each time.
    let count = |l: &str| {
        l.strip_prefix("TRACE film pictures ")
            .and_then(|rest| rest.split(' ').next())
            .and_then(|n| n.parse::<u64>().ok())
    };
    let mut seen = Vec::new();
    while seen.len() < 2 {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let line = app.lines.recv_timeout(Duration::from_millis(100));
            if let Ok(line) = line {
                println!("  app: {line}");
                if let Some(n) = count(&line) {
                    seen.push(n);
                    break;
                }
            }
            assert!(Instant::now() < deadline, "no pictures counted");
        }
    }
    assert!(
        seen[1] > seen[0] && seen[0] > 0,
        "the pictures stand: {seen:?}"
    );
    screenshot("film-2-playing");

    // Slower, from the menu of speeds: half the speed, the sound with it.
    click(FILM_MORE.0, FILM_MORE.1);
    tokio::time::sleep(Duration::from_millis(600)).await;
    screenshot("film-3-speeds");
    click(FILM_HALF.0, FILM_HALF.1);
    app.expect("slower", |l| l == "TRACE film rate 0.5").await;
    // Nothing moves over it: its controls go, as a browser's do; they
    // come back with the pointer.
    xdotool(&["mousemove", "690", "700"]);
    app.expect("controls gone", |l| l == "TRACE film controls hidden")
        .await;
    screenshot("film-4-bare");
    xdotool(&["mousemove", "700", "705"]);
    app.expect("controls back", |l| l == "TRACE film controls shown")
        .await;
    // Paused, and played on; paused again.
    click(FILM_PAUSE.0, FILM_PAUSE.1);
    app.expect("paused", |l| l == "TRACE play paused").await;
    click(FILM_PAUSE.0, FILM_PAUSE.1);
    app.expect("played on", |l| l == "TRACE play playing").await;
    click(FILM_PAUSE.0, FILM_PAUSE.1);
    app.expect("paused again", |l| l == "TRACE play paused")
        .await;
    // Shown large, the window full screen; a browser's keys there: Space
    // plays on and pauses, F goes back.
    click(FILM_LARGE.0, FILM_LARGE.1);
    app.expect("large", |l| l == "TRACE dialog film").await;
    app.expect("full screen", |l| l == "TRACE film full screen")
        .await;
    tokio::time::sleep(Duration::from_millis(3000)).await;
    screenshot("film-5-large");
    xdotool(&["key", "space"]);
    app.expect("on by a key", |l| l == "TRACE play playing")
        .await;
    xdotool(&["key", "space"]);
    app.expect("paused by a key", |l| l == "TRACE play paused")
        .await;
    xdotool(&["key", "f"]);
    app.expect("back", |l| l == "TRACE dialog closed").await;
    app.expect("a window again", |l| l == "TRACE film window")
        .await;
    tokio::time::sleep(Duration::from_millis(3000)).await;
    // Large again, and closed with Escape; then on at twice the speed to
    // its end.
    click(FILM_LARGE.0, FILM_LARGE.1);
    app.expect("large again", |l| l == "TRACE dialog film")
        .await;
    tokio::time::sleep(Duration::from_millis(3000)).await;
    xdotool(&["key", "Escape"]);
    app.expect("closed", |l| l == "TRACE dialog closed").await;
    app.expect("a window", |l| l == "TRACE film window").await;
    tokio::time::sleep(Duration::from_millis(3000)).await;
    // Set while it stands: little of it is left, and playing it would be
    // over before a slow machine has the menu open.
    click(FILM_MORE.0, FILM_MORE.1);
    tokio::time::sleep(Duration::from_millis(600)).await;
    click(FILM_TWICE.0, FILM_TWICE.1);
    app.expect("faster", |l| l == "TRACE film rate 2").await;
    click(FILM_PAUSE.0, FILM_PAUSE.1);
    app.expect("on", |l| l == "TRACE play playing").await;
    app.expect("over", |l| l == "TRACE play done").await;
    screenshot("film-6-over");
}

/// The play button on the tile of a sound, the message's last file.
const SOUND_PLAY: (u32, u32) = (685, 826);

/// A sound whose sender's system knew no type for it: its name says what
/// it is, so that it has a play button and plays, the download still on
/// the tile beside its player.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn a_sound_without_a_type_in_the_chat() {
    let _alone = ONE_WINDOW.lock().await;
    let scratch = std::env::temp_dir().join(format!("schatter-sound-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let (url, claim) = server(scratch.join("server"), "Reel").await;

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
    let sound = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/films/tone.flac"
    ))
    .unwrap();
    let hash = upload(&mut session, &url, &general, &sound).await;
    let meta = serde_json::json!({ "files": [{
        "h": hash, "n": "tone.flac", "s": sound.len(), "m": "application/octet-stream",
    }] })
    .to_string();
    session.say(&general, "", Some(&meta)).await.unwrap();

    let mut app = App::start(
        &["--address", &url, "--invite", &invite, "--name", "Mo"],
        &scratch.join("app"),
    );
    app.expect("online", |l| l.starts_with("TRACE online Reel"))
        .await;
    app.expect("ready", |l| l.starts_with("TRACE ready")).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    screenshot("sound-1-tile");
    click(SOUND_PLAY.0, SOUND_PLAY.1);
    app.expect("playing", |l| l == "TRACE play playing").await;
    screenshot("sound-2-playing");
    app.expect("over", |l| l == "TRACE play done").await;
}

/// The play button on the tile of a film in an ephemeral message, and the
/// one of its player that shows it large.
const EPH_PLAY: (u32, u32) = (685, 826);
const EPH_LARGE: (u32, u32) = (796, 778);

/// A film in an ephemeral message: played from the bytes that came, large
/// too, and over with its message when that has had its time, the large
/// view closed and the window a window again.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn a_film_in_an_ephemeral_message() {
    let _alone = ONE_WINDOW.lock().await;
    let scratch = std::env::temp_dir().join(format!("schatter-ephfilm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let (url, claim) = server(scratch.join("server"), "Reel").await;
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
    let mut app = App::start(
        &["--address", &url, "--invite", &invite, "--name", "Mo"],
        &scratch.join("app"),
    );
    app.expect("online", |l| l.starts_with("TRACE online Reel"))
        .await;
    app.expect("ready", |l| l.starts_with("TRACE ready")).await;

    // Sent without a type: played by its name, as in any message.
    let film = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/films/look.mp4")).unwrap();
    let file = schatter_core::ephemeral::File {
        name: "reel.mp4".into(),
        size: film.len() as u64,
        hash: schatter_core::ephemeral::hash(&film),
        mime: "application/octet-stream".into(),
        spoiler: false,
    };
    let eph = schatter_core::new_id().unwrap();
    let packed = session
        .pack(&general, &eph, &[file], vec![Arc::new(film.clone())])
        .unwrap();
    session
        .ephemeral_as(&eph, &general, "", &packed, 25)
        .await
        .unwrap();
    wait(&mut session, "it sent", |f| {
        matches!(f, Frame::EphSent { id, relay: true, .. } if *id == eph).then_some(())
    })
    .await;
    session.eph_piece(&eph, 0, 0, &film).await.unwrap();
    app.expect("the film whole", |l| {
        l == format!("TRACE eph-file reel.mp4 {}", film.len())
    })
    .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("eph-1-tile");
    click(EPH_PLAY.0, EPH_PLAY.1);
    app.expect("playing", |l| l == "TRACE play playing").await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("eph-2-playing");
    click(EPH_LARGE.0, EPH_LARGE.1);
    app.expect("large", |l| l == "TRACE dialog film").await;
    app.expect("full screen", |l| l == "TRACE film full screen")
        .await;
    // The view closes and the player ends with the message, each saying so
    // on its own: in either order.
    let (window, over) = (std::cell::Cell::new(false), std::cell::Cell::new(false));
    app.expect("a window again, and over with its message", |l| {
        window.set(window.get() || l == "TRACE film window");
        over.set(over.get() || l == "TRACE play stopped");
        window.get() && over.get()
    })
    .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("eph-3-gone");
}

/// Cards: the picture behind one's own, decided here before and brought
/// to the server when it says who Mo is; a card that opens when the
/// pointer rests on someone, with its arrow, and goes when it leaves; the
/// card of someone who is no longer a member, from an old message; the
/// profile with the card's band.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn the_cards() {
    let _alone = ONE_WINDOW.lock().await;
    let scratch = std::env::temp_dir().join(format!("schatter-cards-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let (url, claim) = server(scratch.join("server"), "Harbour").await;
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
    // Ren says something and leaves: the message stays, Ren does not.
    let ren = Identity::generate("Ren").unwrap();
    let mut options = Options::new(&url);
    options.invite = Some(invite.clone());
    let (ren_session, _) = Session::connect(&ren, &options).await.unwrap();
    ren_session
        .say(&general, "I was here once, and then I went.", None)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    ren_session.act(&Action::Leave).await.unwrap();
    wait(&mut session, "Ren gone", |f| match f {
        Frame::Member { member } if member.id == ren.id() && member.gone => Some(()),
        _ => None,
    })
    .await;

    // A picture behind the card was chosen here before (as the desktop's
    // folder keeps it): the server is brought to it.
    let app_dir = scratch.join("app");
    std::fs::create_dir_all(&app_dir).unwrap();
    let mut band = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(600, 200, |x, y| {
        image::Rgb([(40 + x / 4) as u8, (90 + y / 3) as u8, 160])
    }))
    .write_to(
        &mut std::io::Cursor::new(&mut band),
        image::ImageFormat::Png,
    )
    .unwrap();
    std::fs::write(app_dir.join("card"), &band).unwrap();
    let band_hash: String = Sha256::digest(&band)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let mut app = App::start(
        &["--address", &url, "--invite", &invite, "--name", "Mo"],
        &app_dir,
    );
    app.expect("online", |l| l.starts_with("TRACE online Harbour"))
        .await;
    app.expect("the card sent", |l| l == "TRACE card sent")
        .await;
    let mo = wait(&mut session, "Mo's card", |f| match f {
        Frame::Member { member } if member.name == "Mo" => {
            (member.card.as_deref() == Some(band_hash.as_str())).then(|| member.id.clone())
        }
        _ => None,
    })
    .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    screenshot("cards-1-start");

    // The pointer rests on Olivia in the list: her card opens beside the
    // row, an arrow pointing at it; it goes when the pointer leaves.
    xdotool(&["mousemove", "1350", "141"]);
    app.expect("Olivia's card on a rest", |l| l == "TRACE card rest Olivia")
        .await;
    tokio::time::sleep(Duration::from_millis(1000)).await;
    screenshot("cards-2-rest");
    xdotool(&["mousemove", "800", "400"]);
    app.expect("gone with the pointer", |l| l == "TRACE card passed")
        .await;
    // Passing over the row opens nothing.
    xdotool(&["mousemove", "1350", "141"]);
    tokio::time::sleep(Duration::from_millis(150)).await;
    xdotool(&["mousemove", "800", "400"]);
    tokio::time::sleep(Duration::from_millis(600)).await;

    // Ren left: the name on the old message opens a card that says so.
    click(509, 814);
    app.expect("Ren's card", |l| l == "TRACE card Ren").await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    screenshot("cards-3-gone");
    xdotool(&["key", "Escape"]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    // A press opens it to stay; the pointer leaving does not close it.
    click(1350, 141);
    app.expect("Olivia's card, asked for", |l| l == "TRACE card Olivia")
        .await;
    xdotool(&["mousemove", "800", "600"]);
    tokio::time::sleep(Duration::from_millis(800)).await;
    screenshot("cards-3b-asked");
    let mut passed = false;
    while let Ok(line) = app.lines.try_recv() {
        passed |= line == "TRACE card passed";
    }
    assert!(!passed, "a card asked for stays when the pointer goes");
    // The button beside the short key copies the whole one, and says so.
    click(1229, 258);
    app.expect("the key copied", |l| l == "TRACE copied key")
        .await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    screenshot("cards-3c-copied");
    // Whether the check is on the card: its disc is light where the card
    // is dark.
    let shot = scratch.join("check.png");
    let checked = || {
        let done = Command::new("import")
            .args(["-window", "root", "-crop", "18x18+1238+225", "+repage"])
            .arg(&shot)
            .status()
            .unwrap();
        assert!(done.success());
        let seen = image::open(&shot).unwrap().to_rgb8();
        seen.pixels().filter(|p| p.0[1] > 120).count() > 120
    };
    assert!(!checked(), "no contact yet");
    let copied = Command::new("xclip")
        .args(["-selection", "clipboard", "-o"])
        .output()
        .expect("xclip is installed");
    assert_eq!(String::from_utf8(copied.stdout).unwrap(), olivia.id());
    xdotool(&["key", "Escape"]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    // Saved as a contact, by the fourth entry of her menu: kept here by her
    // key, with the name of now, and her card has the check.
    xdotool(&["mousemove", "1350", "141", "click", "3"]);
    app.expect("Olivia's menu", |l| l == "TRACE person menu Olivia")
        .await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    xdotool(&["key", "Home", "Down", "Down", "Down"]);
    screenshot("cards-3d-contact-menu");
    xdotool(&["key", "Return"]);
    app.expect("a contact", |l| l == "TRACE contacts 1").await;
    let kept: serde_json::Value =
        serde_json::from_slice(&std::fs::read(app_dir.join("contacts.json")).unwrap()).unwrap();
    assert_eq!(kept, serde_json::json!({ (olivia.id()): "Olivia" }));
    click(1350, 141);
    app.expect("the contact's card", |l| l == "TRACE card Olivia")
        .await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    screenshot("cards-3e-contact");
    assert!(checked(), "a contact's card has the check");
    // She takes another name: a line under it says what she was saved as,
    // and the key, with its button, stands a line lower.
    session
        .request(Request::SetName {
            name: "Livia".into(),
        })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(1000)).await;
    screenshot("cards-3f-renamed");
    assert!(checked(), "the check goes by the key and not by the name");
    click(1229, 280);
    app.expect("the key copied, a line lower", |l| l == "TRACE copied key")
        .await;
    xdotool(&["key", "Escape"]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    // The same entry lets go of her.
    xdotool(&["mousemove", "1350", "141", "click", "3"]);
    app.expect("Livia's menu", |l| l == "TRACE person menu Livia")
        .await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    xdotool(&["key", "Home", "Down", "Down", "Down", "Return"]);
    app.expect("no contact", |l| l == "TRACE contacts 0").await;
    assert_eq!(
        std::fs::read_to_string(app_dir.join("contacts.json")).unwrap(),
        "{}"
    );
    click(1350, 141);
    app.expect("the card", |l| l == "TRACE card Livia").await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(!checked(), "let go of, she has no check");
    xdotool(&["key", "Escape"]);
    tokio::time::sleep(Duration::from_millis(300)).await;

    // The profile: the band of the card, with what changes and removes it.
    xdotool(&["key", "ctrl+comma"]);
    app.expect("the settings", |l| l == "TRACE dialog settings")
        .await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    screenshot("cards-4-profile");
    xdotool(&["key", "Escape"]);

    // The server's picture, as its settings show it: Olivia gives Harbour
    // one, and hands it over to Mo.
    let mut icon = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(200, 100, |x, _| {
        image::Rgb([200, (x + 30) as u8, 60])
    }))
    .write_to(
        &mut std::io::Cursor::new(&mut icon),
        image::ImageFormat::Png,
    )
    .unwrap();
    session
        .request(Request::SetIcon {
            data: Some(base64::engine::general_purpose::STANDARD.encode(&icon)),
        })
        .await
        .unwrap();
    session
        .act(&Action::Role {
            user: mo,
            role: Role::Owner,
        })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(2)).await;
    click(300, 104);
    tokio::time::sleep(Duration::from_millis(500)).await;
    // The server's settings: the fifth entry, below the line after the
    // new channels.
    click(233, 304);
    app.expect("the server's settings", |l| {
        l == "TRACE dialog server-settings"
    })
    .await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    screenshot("cards-5-server-picture");
}

/// Someone who only has an invite: the lobby's chat is all there is, what
/// they write arrives, and once they are a member the rest opens up. Then,
/// as the owner, the switch for all of it and who sees a channel.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn a_guest_in_the_lobby_who_becomes_a_member() {
    let _alone = ONE_WINDOW.lock().await;
    let scratch = std::env::temp_dir().join(format!("schatter-guest-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let (url, claim) = server_with(scratch.join("server"), "Harbour", "on").await;
    let olivia = Identity::generate("Olivia").unwrap();
    let mut options = Options::new(&url);
    options.claim = claim;
    let (mut session, ready) = Session::connect(&olivia, &options).await.unwrap();
    let lobby = ready.channels.iter().find(|c| c.guests).unwrap().id.clone();
    let before = session
        .say(&lobby, "said before Mo came", None)
        .await
        .unwrap();
    wait(&mut session, "the first message", |f| match f {
        Frame::Message { m } if m.id == before => Some(()),
        _ => None,
    })
    .await;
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
    let mut app = App::start(
        &["--address", &url, "--invite", &invite, "--name", "Mo"],
        &scratch.join("app"),
    );
    // One channel: the others are not there for a guest.
    app.expect("a guest's channels", |l| {
        l == "TRACE ready members=2 channels=1"
    })
    .await;
    let mo = wait(&mut session, "Mo", |f| match f {
        Frame::Member { member } if member.name == "Mo" => Some(member.id.clone()),
        _ => None,
    })
    .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    // The lobby's chat is open already.
    xdotool(&["type", "--delay", "15", "hello from the lobby"]);
    xdotool(&["key", "Return"]);
    wait(&mut session, "what the guest wrote", |f| match f {
        Frame::Message { m } if m.author == mo && m.channel == lobby => Some(()),
        _ => None,
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("guest-1-lobby");

    session
        .act(&Action::Role {
            user: mo.clone(),
            role: Role::Regular,
        })
        .await
        .unwrap();
    app.expect("a member's channels", |l| {
        l == "TRACE ready members=2 channels=3"
    })
    .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("guest-2-member");

    // Mo owns the server now, and looks at what the owner sets.
    session
        .act(&Action::Role {
            user: mo,
            role: Role::Owner,
        })
        .await
        .unwrap();
    app.expect("the owner's channels", |l| l.starts_with("TRACE ready"))
        .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("guest-3-owner");
    // The server has a list of its own for who sees a channel, and a file
    // lies in one: put there by Olivia, who is an admin now.
    let set_view = |channel: &str, subjects: Option<&str>| Action::AclSet {
        channel: channel.to_owned(),
        perm: "view".into(),
        subjects: subjects.map(|s| vec![s.to_owned()]),
    };
    session.act(&set_view("", Some("r:regular"))).await.unwrap();
    let general = ready
        .channels
        .iter()
        .find(|c| c.kind == ChannelKind::Text)
        .unwrap()
        .id
        .clone();
    let body = b"a map of the harbour";
    let hash = upload(&mut session, &url, &general, body).await;
    let meta = serde_json::json!({ "files": [{
        "h": hash, "n": "map.txt", "s": body.len(), "m": "text/plain",
    }] })
    .to_string();
    session.say(&general, "", Some(&meta)).await.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    // Who sees the lobby, in its settings: in the menu of its row, which
    // has its messages, its name to copy, settings and delete.
    xdotool(&["mousemove", "240", "311"]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    xdotool(&["click", "3"]);
    app.expect("the lobby's menu", |l| {
        l == format!("TRACE channel menu {lobby}")
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("guest-4-menu");
    click(296, 409);
    app.expect("the lobby's settings", |l| {
        l == "TRACE dialog channel-settings"
    })
    .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    click(800, 622);
    tokio::time::sleep(Duration::from_millis(800)).await;
    screenshot("guest-5-visible");
    // The server's own list, the first choice: the lobby's goes.
    click(697, 672);
    let open = lobby.clone();
    wait(&mut session, "the lobby closed to guests", |f| match f {
        Frame::Ready(r) => r
            .channels
            .iter()
            .any(|c| c.id == open && !c.guests)
            .then_some(()),
        _ => None,
    })
    .await;
    session
        .act(&set_view(&lobby, Some("r:member")))
        .await
        .unwrap();
    session.act(&set_view("", None)).await.unwrap();
    xdotool(&["key", "Escape"]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    // The files of all channels: one of them moved into a new folder.
    click(209, 105);
    tokio::time::sleep(Duration::from_millis(500)).await;
    click(197, 187);
    app.expect("the files", |l| l == "TRACE dialog files").await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("files-1");
    click(1217, 373);
    tokio::time::sleep(Duration::from_millis(800)).await;
    screenshot("files-2");
    click(1080, 492);
    tokio::time::sleep(Duration::from_millis(800)).await;
    screenshot("files-3");
    click(678, 417);
    tokio::time::sleep(Duration::from_millis(500)).await;
    xdotool(&["type", "--delay", "15", "maps"]);
    xdotool(&["key", "Return"]);
    // The list is asked for anew: the file is in the folder, and nowhere
    // else is one of that name.
    app.expect("the file moved", |l| l == "TRACE files /maps/map.txt")
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("files-4");
    xdotool(&["key", "Escape"]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    // The switch, in the server's settings.
    click(209, 105);
    tokio::time::sleep(Duration::from_millis(500)).await;
    click(230, 314);
    app.expect("the server's settings", |l| {
        l == "TRACE dialog server-settings"
    })
    .await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    screenshot("guest-6-switch");
    click(624, 555);
    app.expect("asked about off", |l| l == "TRACE dialog confirm")
        .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("guest-7-off");
    click(932, 573);
    let mode = |on: bool| {
        move |f: &Frame| match f {
            Frame::Server { server } if server.guests == on => Some(()),
            _ => None,
        }
    };
    wait(&mut session, "guest mode off", mode(false)).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    // The settings are there again: on, which is asked about too.
    click(624, 555);
    app.expect("the question", |l| l == "TRACE dialog guest-mode")
        .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("guest-8-ask");
    click(623, 568);
    tokio::time::sleep(Duration::from_millis(800)).await;
    // Another lobby, called what is typed.
    click(700, 613);
    xdotool(&["key", "ctrl+a"]);
    xdotool(&["type", "--delay", "15", "Porch"]);
    tokio::time::sleep(Duration::from_millis(400)).await;
    screenshot("guest-9-name");
    click(939, 670);
    wait(&mut session, "guest mode on, with the lobby", |f| match f {
        Frame::Ready(r) if r.server.guests => r
            .channels
            .iter()
            .any(|c| c.name == "Porch" && c.guests && c.kind == ChannelKind::Voice)
            .then_some(()),
        _ => None,
    })
    .await;
}

/// What the owner of a server does with links, files and conversations:
/// an invite made and ended where it is made, a file sent for an hour
/// only, and the messages of one person made quiet and heard again. Two
/// people of one name are in the list of members by their names.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn an_invite_ended_a_file_for_an_hour_and_a_quiet_conversation() {
    let _alone = ONE_WINDOW.lock().await;
    let scratch = std::env::temp_dir().join(format!("schatter-hour-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let (url, claim) = server(scratch.join("server"), "Quay").await;
    let app_dir = scratch.join("app");
    let mut app = App::start(
        &[
            "--address",
            &url,
            "--claim",
            &claim.unwrap(),
            "--name",
            "Mo",
        ],
        &app_dir,
    );
    app.expect("online", |l| l.starts_with("TRACE online Quay"))
        .await;
    app.expect("ready", |l| l.starts_with("TRACE ready")).await;
    tokio::time::sleep(Duration::from_secs(1)).await;

    // The invite dialog, from the server's menu.
    click(209, 105);
    tokio::time::sleep(Duration::from_millis(500)).await;
    click(225, 151);
    app.expect("the invite dialog", |l| l == "TRACE dialog invite")
        .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    click(930, 503);
    tokio::time::sleep(Duration::from_secs(1)).await;
    // Copied, it lets in two people of one name.
    click(950, 451);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let copied = Command::new("xclip")
        .args(["-selection", "clipboard", "-o"])
        .output()
        .expect("xclip is installed");
    let link = String::from_utf8(copied.stdout).unwrap();
    let code = link.split("#invite=").nth(1).unwrap().to_owned();
    let join = |name: &'static str, code: String| {
        let mut options = Options::new(&url);
        options.invite = Some(code);
        async move { Session::connect(&Identity::generate(name).unwrap(), &options).await }
    };
    let (mut kajo, ready) = join("Kajo", code.clone()).await.unwrap();
    let (_other, _) = join("Kajo", code.clone()).await.unwrap();
    app.expect("the two of one name", |l| l == "TRACE namesakes 2")
        .await;
    screenshot("hour-1-invite");
    // Ended where it was made: gone from the list and the field, and it
    // lets nobody in any more.
    click(950, 629);
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("hour-2-ended");
    assert!(
        join("Late", code).await.is_err(),
        "an invite that was ended still lets someone in"
    );
    xdotool(&["key", "Escape"]);

    // A file from the clipboard, as a file manager copies one.
    let note = scratch.join("note.txt");
    std::fs::write(&note, "for an hour\n").unwrap();
    let list = scratch.join("uris");
    std::fs::write(&list, format!("file://{}\r\n", note.display())).unwrap();
    let held = Command::new("xclip")
        .args(["-selection", "clipboard", "-t", "text/uri-list", "-i"])
        .arg(&list)
        .status()
        .expect("xclip is installed");
    assert!(held.success());
    click(800, 887);
    tokio::time::sleep(Duration::from_millis(300)).await;
    xdotool(&["key", "ctrl+v"]);
    tokio::time::sleep(Duration::from_secs(1)).await;
    click(604, 799);
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("hour-3-choices");
    click(604, 700);
    tokio::time::sleep(Duration::from_millis(500)).await;
    screenshot("hour-4-chosen");
    xdotool(&["key", "Return"]);
    let meta = wait(&mut kajo, "the file", |f| match f {
        Frame::Message { m } if !m.files.is_empty() => m.meta.clone(),
        _ => None,
    })
    .await;
    let meta: serde_json::Value = serde_json::from_str(&meta).unwrap();
    assert_eq!(meta["ttl"], 3600, "{meta}");
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("hour-5-sent");

    // A conversation with one of them.
    let mo = ready
        .members
        .iter()
        .find(|m| m.name == "Mo")
        .unwrap()
        .id
        .clone();
    kajo.request(Request::DmOpen { user: mo }).await.unwrap();
    let dm = wait(&mut kajo, "the conversation", |f| match f {
        Frame::Dm { dm } => Some(dm.channel.clone()),
        _ => None,
    })
    .await;
    kajo.say(&dm, "Do you have a minute?", None).await.unwrap();
    app.expect("the direct message", |l| {
        l.contains("Kajo signed Do you have a minute?")
    })
    .await;
    click(132, 105);
    tokio::time::sleep(Duration::from_secs(1)).await;
    xdotool(&["mousemove", "260", "157"]);
    xdotool(&["click", "3"]);
    tokio::time::sleep(Duration::from_millis(800)).await;
    screenshot("hour-6-menu");
    // Quiet: what they write is counted, and nothing else is told of it.
    click(350, 329);
    app.expect("the conversation quiet", |l| l == "TRACE notify none")
        .await;
    xdotool(&["mousemove", "260", "157"]);
    xdotool(&["click", "3"]);
    tokio::time::sleep(Duration::from_millis(800)).await;
    screenshot("hour-7-quiet");
    click(350, 329);
    app.expect("the conversation heard again", |l| {
        l == "TRACE notify default"
    })
    .await;

    // An admin whose name someone else has too: the list says the name,
    // and the start of the key under it.
    xdotool(&["mousemove", "260", "157"]);
    xdotool(&["click", "3"]);
    tokio::time::sleep(Duration::from_millis(800)).await;
    click(320, 401);
    wait(&mut kajo, "being an admin", |f| match f {
        Frame::Member { member } if member.name == "Kajo" && member.role == Role::Admin => Some(()),
        _ => None,
    })
    .await;
    click(132, 163);
    tokio::time::sleep(Duration::from_secs(1)).await;
    screenshot("hour-8-members");
    let _ = std::fs::remove_dir_all(&scratch);
}
