//! Identities sealed with the system's keyring, and as files under a
//! password: the real program, GNOME's real keyring on a session bus and
//! in a home of their own, and a stand-in for the desktop's file window.
//!
//! Passes only if no key lies on the disk as it is, before and after an
//! older version's files are taken in; if a keyring that is locked, gone
//! or set up anew leaves every file as it was and is said; and if the
//! person gets in again by its password at the system's own question, by
//! an exported file and its password, or as someone new when they ask for
//! that. The rules without a window are in `src/store/seal.rs` and
//! `src/keyring/linux.rs`.
//!
//! Needs a display with a window manager, `xdotool`, `import`,
//! `dbus-daemon`, `gnome-keyring-daemon` and `gcr-prompter`: run
//! `./e2e.sh`. `KEYRING_LOOK=de,moss-light` for the pictures in
//! `$E2E_SHOTS`.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use schatter_core::{Identity, IdentityFile};
use zbus::blocking::MessageIterator;
use zbus::blocking::connection::Builder;
use zbus::message::Type;
use zbus::zvariant::{OwnedValue, Value};

const PASSWORD: &str = "a login password";
const PROMPTER: &str = "/usr/libexec/gcr-prompter";

fn sleep(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn xdotool(args: &[&str]) -> String {
    let out = Command::new("xdotool").args(args).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn click(x: u32, y: u32) {
    xdotool(&["mousemove", &x.to_string(), &y.to_string()]);
    sleep(100);
    xdotool(&["click", "1"]);
}

fn typed(text: &str) {
    xdotool(&["type", "--delay", "20", text]);
}

fn picture(name: &str) {
    if let Some(dir) = std::env::var_os("E2E_SHOTS") {
        // What fades in has, also on a busy machine.
        sleep(1200);
        let look = std::env::var("KEYRING_LOOK").unwrap_or("en,moss-dark".into());
        let look = look.replace(',', "-");
        let path = Path::new(&dir).join(format!("keyring-{name}-{look}.png"));
        let _ = Command::new("import")
            .args(["-window", "root"])
            .arg(path)
            .status();
    }
}

/// Ends with the test.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Keyring {
    Open,
    Locked,
    None,
}

/// A login: a bus, and on it a keyring or none. No service is started by
/// asking for it, and the first thing dropped is the last started.
struct Login {
    _on_it: Vec<Running>,
    address: String,
    home: PathBuf,
    _bus: Running,
}

impl Login {
    fn new(scratch: &Path, keyring: Keyring) -> Self {
        let conf = scratch.join("bus.conf");
        let listen = scratch.display();
        std::fs::write(&conf, format!(
            r#"<busconfig><type>session</type><listen>unix:dir={listen}</listen><auth>EXTERNAL</auth>
            <policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>"#,
        )).unwrap();
        let mut bus = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", conf.display()))
            .args(["--nofork", "--print-address"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("dbus-daemon is there");
        let mut address = String::new();
        BufReader::new(bus.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        let mut login = Self {
            _on_it: Vec::new(),
            address: address.trim().to_owned(),
            home: scratch.join("home"),
            _bus: Running(bus),
        };
        std::fs::create_dir_all(login.home.join("run")).unwrap();
        if keyring == Keyring::None {
            return login;
        }
        let mut daemon = login.command("gnome-keyring-daemon");
        daemon.args(["--foreground", "--components=secrets"]);
        if keyring == Keyring::Open {
            daemon.arg("--unlock");
        }
        let mut daemon = daemon
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("gnome-keyring-daemon is there");
        let mut stdin = daemon.stdin.take().unwrap();
        if keyring == Keyring::Open {
            stdin.write_all(PASSWORD.as_bytes()).unwrap();
        }
        drop(stdin);
        login._on_it.push(Running(daemon));
        if keyring == Keyring::Locked {
            let prompter = login
                .command(PROMPTER)
                .spawn()
                .expect("gcr-prompter is there");
            login._on_it.push(Running(prompter));
        }
        let conn = Builder::address(login.address.as_str())
            .unwrap()
            .build()
            .unwrap();
        let until = Instant::now() + Duration::from_secs(10);
        while conn
            .call_method(
                Some("org.freedesktop.secrets"),
                "/org/freedesktop/secrets",
                Some("org.freedesktop.DBus.Peer"),
                "Ping",
                &(),
            )
            .is_err()
        {
            assert!(Instant::now() < until, "no keyring came up");
            sleep(100);
        }
        login
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command
            .env("HOME", &self.home)
            .env("XDG_RUNTIME_DIR", self.home.join("run"))
            .env("DBUS_SESSION_BUS_ADDRESS", &self.address)
            .env_remove("XDG_DATA_HOME")
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("WAYLAND_DISPLAY");
        command
    }

    /// The desktop's window to save a file, which answers at once: `to`.
    fn saves(&self, to: &Path) {
        const PORTAL: &str = "org.freedesktop.portal.Desktop";
        let conn = Builder::address(self.address.as_str())
            .unwrap()
            .name(PORTAL)
            .unwrap()
            .build()
            .unwrap();
        let uri = format!("file://{}", to.display());
        std::thread::spawn(move || {
            for message in MessageIterator::from(&conn) {
                let Ok(message) = message else { return };
                let head = message.header();
                let member = head.member().map(|m| m.to_string()).unwrap_or_default();
                if head.message_type() != Type::MethodCall {
                    continue;
                }
                if member != "SaveFile" {
                    let no = "org.freedesktop.DBus.Error.UnknownMethod";
                    let _ = conn.reply_error(&head, no, &member);
                    continue;
                }
                let body = message.body();
                let (_, _, options): (String, String, HashMap<String, OwnedValue>) =
                    body.deserialize().unwrap();
                let token = String::try_from(options["handle_token"].try_clone().unwrap()).unwrap();
                let who = head.sender().unwrap().as_str()[1..].replace('.', "_");
                let request = format!("/org/freedesktop/portal/desktop/request/{who}/{token}");
                let at = zbus::zvariant::ObjectPath::try_from(request.as_str()).unwrap();
                conn.reply(&head, &at).unwrap();
                let results = HashMap::from([("uris", Value::from(vec![uri.as_str()]))]);
                conn.emit_signal(
                    None::<&str>,
                    &at,
                    "org.freedesktop.portal.Request",
                    "Response",
                    &(0u32, results),
                )
                .unwrap();
            }
        });
    }
}

struct App {
    _program: Running,
    lines: Receiver<String>,
}

impl App {
    fn start(login: &Login, dir: &Path, args: &[&str]) -> Self {
        let mut child = login
            .command(env!("CARGO_BIN_EXE_schatter-native"))
            .args(args)
            .arg("--trace")
            .env("SCHATTER_NATIVE_DIR", dir)
            // The folder is one of this test's choice: sealed all the same.
            .env("SCHATTER_KEYRING", "on")
            .env("SCHATTER_AUDIO", "null")
            .stdout(Stdio::piped())
            .spawn()
            .expect("the program starts");
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                println!("  app: {line}");
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            _program: Running(child),
            lines,
        }
    }

    /// Waits for a line that starts so, and gives the rest of it.
    fn says(&self, start: &str) -> String {
        let until = Instant::now() + Duration::from_secs(20);
        while let Ok(line) = self
            .lines
            .recv_timeout(until.saturating_duration_since(Instant::now()))
        {
            if let Some(rest) = line
                .strip_prefix("TRACE ")
                .and_then(|l| l.strip_prefix(start))
            {
                return rest.trim().to_owned();
            }
        }
        picture("failed");
        panic!("the program never said: {start}");
    }

    /// The window stands and has been drawn.
    fn stands(&self) {
        self.says("drawn");
        sleep(1500);
    }
}

fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut all = BTreeMap::new();
    for e in std::fs::read_dir(dir).unwrap().map(Result::unwrap) {
        if e.path().is_dir() {
            all.extend(files(&e.path()));
        } else if e.file_name().to_string_lossy().starts_with("identity") {
            all.insert(e.path(), std::fs::read(e.path()).unwrap());
        }
    }
    all
}

fn no_open_key(dir: &Path) {
    for (path, data) in files(dir) {
        let text = String::from_utf8(data).unwrap();
        match IdentityFile::read(&text) {
            Ok(IdentityFile::Locked(file)) => assert!(file.keyring().is_some()),
            other => panic!("{}: {other:?}", path.display()),
        }
    }
}

/// The settings with the identity in view, whatever the window's size.
fn settings(app: &App) {
    xdotool(&["key", "ctrl+comma"]);
    app.says("dialog settings");
    sleep(800);
    xdotool(&["mousemove", "900", "700"]);
    for _ in 0..12 {
        xdotool(&["click", "5"]);
    }
    sleep(500);
}

#[test]
#[ignore = "needs a display with a window manager, xdotool and gnome-keyring: run ./e2e.sh"]
fn identities_are_sealed_and_nobody_loses_theirs() {
    let scratch = std::env::temp_dir().join(format!("schatter-keyring-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let dir = scratch.join("app");
    // An older version's: the first, one beside it, and one put aside.
    // (Always the same keys, so that every line is as long and every button
    // where it was.)
    let own = [("5a", "Gus"), ("3c", "Pia"), ("77", "Before")]
        .map(|(byte, name)| Identity::from_secret_hex(&byte.repeat(32), name).unwrap());
    let beside = dir.join("identities").join(&own[1].id()[..16]);
    std::fs::create_dir_all(&beside).unwrap();
    std::fs::write(dir.join("identity.json"), own[0].export()).unwrap();
    std::fs::write(beside.join("identity.json"), own[1].export()).unwrap();
    std::fs::write(dir.join("identity.previous-00000000.json"), own[2].export()).unwrap();
    let look = std::env::var("KEYRING_LOOK").unwrap_or("en,moss-dark".into());
    let (language, theme) = look.split_once(',').unwrap();
    std::fs::write(
        dir.join("settings.json"),
        format!(r#"{{"language":"{language}","theme":"{theme}"}}"#),
    )
    .unwrap();

    // Sealed at the first start, and the same person.
    let login = Login::new(&scratch, Keyring::Open);
    let exported = scratch.join("me.schatter-identity");
    login.saves(&exported);
    let app = App::start(&login, &dir, &[]);
    assert_eq!(app.says("identity"), own[0].id());
    app.stands();
    no_open_key(&dir);
    settings(&app);
    picture("1-settings");
    // Out as a file: under a password, typed twice.
    xdotool(&["key", "Escape"]);
    app.says("dialog closed");
    settings(&app);
    click(1072, if language == "de" { 592 } else { 632 });
    app.says("dialog identity-export");
    sleep(500);
    picture("2-export");
    typed("a password of mine");
    xdotool(&["key", "Tab"]);
    typed("another one");
    xdotool(&["key", "Return"]);
    sleep(500);
    picture("3-export-differs");
    assert!(!exported.exists());
    xdotool(&["key", "ctrl+a"]);
    typed("a password of mine");
    xdotool(&["key", "Return"]);
    app.says("profile");
    let file = std::fs::read_to_string(&exported).unwrap();
    let Ok(IdentityFile::Locked(locked)) = IdentityFile::read(&file) else {
        panic!("{file}");
    };
    let out = locked.open("a password of mine").unwrap();
    assert_eq!(out.secret_hex(), own[0].secret_hex());
    picture("4-exported");
    drop(app);
    let app = App::start(&login, &dir, &[]);
    assert_eq!(app.says("identity"), own[0].id());
    drop(app);
    drop(login);
    let before = files(&dir);

    // Locked: the system asks, and the window waits and says so.
    let login = Login::new(&scratch, Keyring::Locked);
    let app = App::start(&login, &dir, &[]);
    assert_eq!(app.says("shut"), "late");
    app.stands();
    picture("5-locked");
    assert_eq!(files(&dir), before);
    let question = xdotool(&["search", "--onlyvisible", "--class", "gcr-prompter"]);
    let question = question.lines().next().expect("the system's question");
    xdotool(&["windowfocus", "--sync", question]);
    sleep(500);
    typed(PASSWORD);
    xdotool(&["key", "Return"]);
    assert_eq!(app.says("keyring"), "opens");
    assert_eq!(app.says("identity"), own[0].id());
    drop(app);
    drop(login);
    assert_eq!(files(&dir), before);

    // Gone: nothing changes, until the exported file is opened with it.
    let login = Login::new(&scratch, Keyring::None);
    let app = App::start(&login, &dir, &[]);
    assert_eq!(app.says("shut"), "none");
    app.stands();
    picture("6-none");
    // "Try again" has the keys first.
    xdotool(&["key", "Tab", "Return"]);
    assert_eq!(app.says("keyring"), "none");
    assert_eq!(files(&dir), before);
    let second = App::start(&login, &dir, &[&format!("file://{}", exported.display())]);
    second.says("second");
    app.says("dialog identity-unlock");
    sleep(500);
    typed("not that one");
    xdotool(&["key", "Return"]);
    app.says("password wrong");
    picture("7-password");
    assert_eq!(files(&dir), before);
    typed("a password of mine");
    xdotool(&["key", "Return"]);
    assert_eq!(app.says("identity"), own[0].id());
    let aside = dir.join(format!("identity.previous-{}.json", &own[0].id()[..8]));
    assert_eq!(
        std::fs::read(&aside).unwrap(),
        before[&dir.join("identity.json")]
    );
    sleep(500);
    settings(&app);
    picture("8-settings-none");
    drop(app);
    drop(login);

    // Set up anew: sealed again, with what the new one keeps; and what the
    // old one kept waits where it is.
    std::fs::remove_dir_all(scratch.join("home/.local/share/keyrings")).unwrap();
    let login = Login::new(&scratch, Keyring::Open);
    let app = App::start(&login, &dir, &[]);
    assert_eq!(app.says("identity"), own[0].id());
    app.stands();
    no_open_key(&dir);
    settings(&app);
    picture("9-settings-unopened");
    drop(app);
    drop(login);
    std::fs::remove_dir_all(scratch.join("home/.local/share/keyrings")).unwrap();
    let before = files(&dir);
    let login = Login::new(&scratch, Keyring::Open);
    let app = App::start(&login, &dir, &[]);
    assert_eq!(app.says("shut"), "wrong");
    app.stands();
    // As someone new, which is asked first.
    xdotool(&["key", "Tab", "Tab", "Tab", "Return"]);
    sleep(500);
    picture("10-fresh");
    assert_eq!(files(&dir), before);
    xdotool(&["key", "Tab", "Return"]);
    let new = app.says("identity");
    assert!(own.iter().all(|o| o.id() != new));
    sleep(1000);
    picture("11-welcome");
    let kept: Vec<_> = files(&dir).into_values().collect();
    assert!(
        before.values().all(|was| kept.contains(was)),
        "all is still there"
    );
    drop(app);
    let _ = std::fs::remove_dir_all(&scratch);
}
