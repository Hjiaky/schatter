//! What the desktop app's shell does, on Windows, as far as a runner with
//! no one at it can see: the program gives itself the identity that its
//! toasts and its taskbar button go by, a second start hands over to the
//! first and ends, and a start on another directory runs beside it. What
//! needs a person (a toast on the screen and its click, the tray's icon
//! and menu, the flashing taskbar button, keys while another program is in
//! front) is listed in `RELEASE.md`. Linux's counterpart is `shell.rs`.
//!
//! Run by the Windows CI job, and under Wine by `windows.sh`. Wine 9
//! makes a second "first instance" of a named pipe where Windows refuses
//! it, and Rune's one instance rests on that refusal: there, and only
//! where a probe finds exactly that, the hand-over is skipped.
#![cfg(windows)]

use std::io::BufRead;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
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
            .env("SCHATTER_AUDIO", "null")
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("the program");
        let out = child.stdout.take().unwrap();
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                let _ = tx.send(line);
            }
        });
        Self {
            child,
            lines,
            seen: Vec::new(),
        }
    }

    /// Waits for a line that starts so; the lines before it are kept.
    fn wait_for(&mut self, start: &str, secs: u64) -> Option<String> {
        let since = Instant::now();
        while since.elapsed() < Duration::from_secs(secs) {
            if let Some(line) = self.seen.iter().find(|l| l.starts_with(start)) {
                return Some(line.clone());
            }
            if let Ok(line) = self.lines.recv_timeout(Duration::from_millis(200)) {
                self.seen.push(line);
            }
        }
        None
    }

    fn ended(&mut self, secs: u64) -> bool {
        let since = Instant::now();
        while since.elapsed() < Duration::from_secs(secs) {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn registry(args: &[&str]) -> (bool, String) {
    let out = Command::new("reg").args(args).output().expect("reg.exe");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

const KEY: &str = "HKCU\\Software\\Classes\\AppUserModelId\\de.schatter.native";

/// Whether this system refuses a second pipe made with
/// `FILE_FLAG_FIRST_PIPE_INSTANCE` while the first is open, as Windows
/// documents (`ERROR_ACCESS_DENIED`) and Rune's `single_instance` needs.
fn first_pipe_instance_is_kept() -> bool {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateNamedPipeW(
            name: *const u16,
            open_mode: u32,
            pipe_mode: u32,
            instances: u32,
            out_size: u32,
            in_size: u32,
            timeout: u32,
            security: *const c_void,
        ) -> isize;
        fn CloseHandle(handle: isize) -> i32;
        fn GetLastError() -> u32;
    }
    const PIPE_ACCESS_DUPLEX: u32 = 3;
    const FILE_FLAG_FIRST_PIPE_INSTANCE: u32 = 0x0008_0000;
    const PIPE_UNLIMITED_INSTANCES: u32 = 255;
    const INVALID: isize = -1;
    const ERROR_ACCESS_DENIED: u32 = 5;
    let name: Vec<u16> = format!(r"\\.\pipe\schatter-first-instance-{}", std::process::id())
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let make = || {
        // SAFETY: a NUL-terminated name that outlives the call, and no
        // security attributes.
        unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                0,
                PIPE_UNLIMITED_INSTANCES,
                16,
                16,
                0,
                std::ptr::null(),
            )
        }
    };
    let first = make();
    assert_ne!(first, INVALID, "no named pipe could be made at all");
    let second = make();
    // SAFETY: reads this thread's last error, right after the call.
    let refused = second == INVALID && unsafe { GetLastError() } == ERROR_ACCESS_DENIED;
    // SAFETY: handles made above, each closed once.
    unsafe {
        if second != INVALID {
            CloseHandle(second);
        }
        CloseHandle(first);
    }
    refused
}

#[test]
#[ignore = "needs a Windows desktop and a graphics adapter (WARP will do)"]
fn the_program_has_an_identity_and_one_instance_per_directory() {
    let dir = std::env::temp_dir().join(format!("schatter-shell-{}", std::process::id()));
    let other = std::env::temp_dir().join(format!("schatter-shell-b-{}", std::process::id()));
    let _ = registry(&["delete", KEY, "/f"]);

    let mut first = App::start(&dir);
    assert!(
        first.wait_for("TRACE identity", 60).is_some(),
        "the first start never came up: {:?}",
        first.seen
    );

    // Its identity is where Windows reads it: a name, and a picture that
    // is a file (the mark), kept with what the program keeps.
    let (found, text) = registry(&["query", KEY, "/v", "DisplayName"]);
    assert!(found && text.contains("Schatter"), "{text}");
    let (found, text) = registry(&["query", KEY, "/v", "IconUri"]);
    assert!(found && text.contains("toast-icon.png"), "{text}");
    let icon = std::fs::read(dir.join("toast-icon.png")).expect("the picture of the toasts");
    assert!(icon.starts_with(b"\x89PNG"), "not a PNG");

    // A second start on the same directory hands over and ends; the first
    // goes on.
    if first_pipe_instance_is_kept() {
        let mut second = App::start(&dir);
        assert!(
            second.wait_for("TRACE second", 30).is_some(),
            "the second start did not hand over: {:?}",
            second.seen
        );
        assert!(second.ended(15), "the second start did not end");
        assert!(
            matches!(first.child.try_wait(), Ok(None)),
            "the first start went with it"
        );
        assert!(
            first.wait_for("TRACE reopened", 15).is_some(),
            "the first start was not told: {:?}",
            first.seen
        );
    } else {
        println!(
            "SKIPPED: the hand-over to the first start: this system makes a second \
             FILE_FLAG_FIRST_PIPE_INSTANCE pipe of one name (Wine), which Windows refuses"
        );
    }

    // Another directory is another program, beside it.
    let mut beside = App::start(&other);
    assert!(
        beside.wait_for("TRACE identity", 60).is_some(),
        "a start on another directory did not run: {:?}",
        beside.seen
    );
    assert!(matches!(beside.child.try_wait(), Ok(None)));
    assert!(matches!(first.child.try_wait(), Ok(None)));

    drop(beside);
    drop(first);
    let _ = registry(&["delete", KEY, "/f"]);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&other);
}
