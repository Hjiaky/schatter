//! What the desktop app's shell does, done here. One program for what is
//! kept in one place: a second start on the same directory shows the
//! window of the first and ends, and a start on another directory runs
//! beside it. The keys that zoom, and the zoom kept. A window that is
//! closed goes to the tray and comes back from it.
//!
//! It needs a display with a window manager and a session bus of its
//! own, so it is not run by `cargo test` alone: `./e2e.sh`. Linux only; the
//! same on Windows is `tests/windows_shell.rs`.
#![cfg(target_os = "linux")]

use std::io::BufRead;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct App {
    child: Child,
    lines: Receiver<String>,
    seen: Vec<String>,
}

impl App {
    fn start(dir: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_schatter-native"))
            .arg("--trace")
            .env("SCHATTER_NATIVE_DIR", dir)
            .env("SCHATTER_AUDIO", "tone:1000")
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

    /// Whether a line that is `line` was printed within `within`.
    fn says(&mut self, line: &str, within: Duration) -> bool {
        let deadline = Instant::now() + within;
        loop {
            while let Ok(l) = self.lines.try_recv() {
                println!("  app {}: {l}", self.child.id());
                self.seen.push(l);
            }
            if let Some(at) = self.seen.iter().position(|l| l == line) {
                self.seen.remove(at);
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn said(&mut self, start: &str, within: Duration) -> bool {
        let deadline = Instant::now() + within;
        loop {
            while let Ok(l) = self.lines.try_recv() {
                println!("  app {}: {l}", self.child.id());
                self.seen.push(l);
            }
            if self.seen.iter().any(|l| l.starts_with(start)) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Whether the program ended by itself within `within`, and well.
    fn ended(&mut self, within: Duration) -> Option<bool> {
        let deadline = Instant::now() + within;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return Some(status.success());
            }
            if Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The windows of process `pid` that are on the screen.
fn shown(pid: u32) -> usize {
    let out = Command::new("xdotool")
        .args(["search", "--onlyvisible", "--pid", &pid.to_string()])
        .output()
        .expect("xdotool is installed");
    String::from_utf8_lossy(&out.stdout).lines().count()
}

fn xdotool(args: &[&str]) {
    let status = Command::new("xdotool")
        .args(args)
        .status()
        .expect("xdotool is installed");
    assert!(status.success(), "xdotool {args:?}");
}

fn wait_for(what: &str, mut is: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !is() {
        assert!(Instant::now() < deadline, "never: {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// What shows trays, as far as this test needs: it takes the registration
/// of an item and says that it shows them (as the stand-in of
/// `desktop.rs`'s own test).
struct Watcher {
    items: Arc<Mutex<Vec<String>>>,
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(
        &self,
        service: String,
        #[zbus(header)] header: zbus::message::Header<'_>,
    ) {
        let sender = header.sender().map(|s| s.to_string()).unwrap_or(service);
        self.items.lock().unwrap().push(sender);
    }

    fn register_status_notifier_host(&self, _service: String) {}

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.items.lock().unwrap().clone()
    }

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }
}

/// Closing hides the window where there is a tray, a click on the tray's
/// icon shows it and hides it, and a second start shows it too.
fn closed_to_the_tray(dir: &Path) {
    let items: Arc<Mutex<Vec<String>>> = Arc::default();
    let _watcher = zbus::blocking::connection::Builder::session()
        .expect("a session bus: run ./e2e.sh")
        .name("org.kde.StatusNotifierWatcher")
        .unwrap()
        .serve_at(
            "/StatusNotifierWatcher",
            Watcher {
                items: items.clone(),
            },
        )
        .unwrap()
        .build()
        .unwrap();
    let mut app = App::start(dir);
    assert!(app.said("TRACE identity ", Duration::from_secs(20)));
    let pid = app.child.id();
    wait_for("the window", || shown(pid) > 0);
    wait_for("the tray", || !items.lock().unwrap().is_empty());
    let item = items.lock().unwrap().first().cloned().unwrap();
    let bus = zbus::blocking::Connection::session().unwrap();
    let click = || {
        bus.call_method(
            Some(item.as_str()),
            "/StatusNotifierItem",
            Some("org.kde.StatusNotifierItem"),
            "Activate",
            &(0i32, 0i32),
        )
        .unwrap();
    };

    // The window manager's key for closing a window: it is hidden, and
    // the program goes on.
    std::thread::sleep(Duration::from_millis(500));
    xdotool(&["key", "alt+F4"]);
    assert!(app.says("TRACE closed to the tray", Duration::from_secs(10)));
    wait_for("the window hidden", || shown(pid) == 0);
    assert_eq!(app.ended(Duration::from_secs(1)), None, "it goes on");

    // The tray's icon shows it, and puts it away again.
    click();
    assert!(app.says("TRACE tray shows", Duration::from_secs(10)));
    wait_for("the window back", || shown(pid) > 0);
    click();
    assert!(app.says("TRACE tray hides", Duration::from_secs(10)));
    wait_for("the window hidden again", || shown(pid) == 0);

    // Started once more while it is hidden: the window is shown.
    let mut second = App::start(dir);
    assert_eq!(second.ended(Duration::from_secs(20)), Some(true));
    assert!(app.says("TRACE reopened", Duration::from_secs(10)));
    wait_for("the window back for a second start", || shown(pid) > 0);
}

#[test]
#[ignore = "needs a display with a window manager, xdotool and a session bus: run ./e2e.sh"]
fn a_second_start_shows_the_first_and_another_place_runs_beside_it() {
    let scratch = std::env::temp_dir().join(format!("schatter-instance-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let (here, there) = (scratch.join("here"), scratch.join("there"));
    // One after the other: they share the screen and its keys.
    closed_to_the_tray(&scratch.join("tray"));

    let mut first = App::start(&here);
    assert!(first.said("TRACE identity ", Duration::from_secs(20)));
    let pid = first.child.id();
    wait_for("the first window", || shown(pid) > 0);
    let identity = std::fs::read(here.join("identity.json")).unwrap();

    // Ctrl with + - 0 zooms, in half levels, and the zoom is kept.
    for (key, zoom) in [
        ("ctrl+plus", 1),
        ("ctrl+equal", 2),
        ("ctrl+minus", 1),
        ("ctrl+0", 0),
        ("ctrl+minus", -1),
    ] {
        xdotool(&["key", key]);
        assert!(
            first.says(&format!("TRACE zoom {zoom}"), Duration::from_secs(10)),
            "{key}"
        );
    }
    wait_for("the zoom kept", || {
        std::fs::read_to_string(here.join("settings.json"))
            .is_ok_and(|s| s.contains("\"zoom\": -1"))
    });

    // Started again on the same place: it ends, and the first is told.
    let mut second = App::start(&here);
    assert_eq!(second.ended(Duration::from_secs(20)), Some(true));
    assert!(second.says("TRACE second", Duration::from_secs(2)));
    assert!(
        !second.said("TRACE identity ", Duration::ZERO),
        "the second read the identity"
    );
    assert!(first.says("TRACE reopened", Duration::from_secs(10)));
    assert_eq!(first.ended(Duration::ZERO), None, "the first goes on");

    // With the first window put away, a start brings it back.
    let window = Command::new("xdotool")
        .args(["search", "--onlyvisible", "--pid", &pid.to_string()])
        .output()
        .unwrap();
    for id in String::from_utf8_lossy(&window.stdout).lines() {
        let _ = Command::new("xdotool")
            .args(["windowminimize", id])
            .status();
    }
    wait_for("the window put away", || shown(pid) == 0);
    let mut third = App::start(&here);
    assert_eq!(third.ended(Duration::from_secs(20)), Some(true));
    assert!(first.says("TRACE reopened", Duration::from_secs(10)));
    wait_for("the window back", || shown(pid) > 0);

    // Another place is another program, and runs beside the first.
    let mut other = App::start(&there);
    assert!(other.said("TRACE identity ", Duration::from_secs(20)));
    assert_eq!(other.ended(Duration::from_secs(2)), None);
    assert!(!other.said("TRACE second", Duration::ZERO));
    assert!(!first.says("TRACE reopened", Duration::from_secs(1)));

    // The first gone (killed, as a crash would end it): the next start on
    // its place is the first again, with what was kept.
    drop(first);
    let mut again = App::start(&here);
    assert!(again.said("TRACE identity ", Duration::from_secs(20)));
    assert_eq!(again.ended(Duration::from_secs(2)), None);
    assert_eq!(std::fs::read(here.join("identity.json")).unwrap(), identity);
    drop(again);
    drop(other);
    let _ = std::fs::remove_dir_all(&scratch);
}
