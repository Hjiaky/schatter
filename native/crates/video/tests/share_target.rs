//! fix-09: R13-2 (docs/review/verify-05-call-privacy.md): a share target that
//! was saved and is not there any more must not become the whole screen.
//!
//! Both tests need an X display, as `the_screen_is_captured` does; without
//! one they pass by saying so:
//!
//! ```text
//! xvfb-run -a -s "-screen 0 1280x720x24" cargo test -p schatter-video --test share_target
//! ```
#![cfg(target_os = "linux")]

use schatter_video::capture::{Capturer, targets};

fn display() -> bool {
    if std::env::var_os("DISPLAY").is_none_or(|d| d.is_empty()) {
        eprintln!("no X display: not run");
        return false;
    }
    true
}

/// What `aim` makes of `key`: the size of the first grab, or why it failed.
fn first_grab(key: &str) -> Result<(u32, u32), String> {
    let mut capturer = Capturer::new()?;
    capturer.aim(key, false)?;
    capturer.grab().map(|p| (p.width, p.height))
}

#[test]
fn a_window_that_is_gone_is_not_the_whole_screen() {
    if !display() {
        return;
    }
    // An id that names no window: as after the window was closed, or after
    // a restart of the program it belonged to.
    let key = "window:4194303";
    assert!(targets().iter().all(|t| t.key() != key));
    let screen = Capturer::new().unwrap().size();
    let got = first_grab(key);
    assert!(
        got.is_err(),
        "{key} is not there and {got:?} was captured (the whole screen is {screen:?})"
    );
    // The whole screen, asked for, is still the whole screen.
    assert_eq!(first_grab("screen"), Ok(screen));
}

#[test]
fn a_monitor_that_is_gone_is_not_the_whole_screen() {
    if !display() {
        return;
    }
    // One monitor: `monitor:2`, saved when a second one was plugged in.
    let key = "monitor:2";
    assert!(targets().iter().all(|t| t.key() != key));
    let screen = Capturer::new().unwrap().size();
    let got = first_grab(key);
    assert!(
        got.is_err(),
        "{key} is not there and {got:?} was captured (the whole screen is {screen:?})"
    );
}
