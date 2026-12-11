//! Asking to be looked at while the window is not in front, as the desktop
//! app blinks its entry in the taskbar (`client/src/lib/attention.ts`): on
//! the events chosen in the settings, until the window is in front again.
//!
//! On X11 the window is marked `_NET_WM_STATE_DEMANDS_ATTENTION`, which a
//! window manager shows as it sees fit (a taskbar entry that blinks or is
//! coloured). Under Wayland a program has no such mark to set, but it may
//! ask for the compositor's attention (xdg-activation): Rune does that,
//! through winit, when a shown window is asked to take the focus
//! (`AppHandle::focus`), and the compositor decides what it shows (GNOME
//! says the window is ready, KDE and Sway colour its entry) and takes the
//! mark away by itself when the window is in front. On Windows the
//! taskbar button is flashed (`FlashWindowEx`, by Rune's
//! `WindowHandle::flash`): twice, and it stays lit until the window is in
//! front, which is what stops it.

use crate::store::Attention;

/// What may ask. `Join`, `Leave` and `Stream` are about the voice channel
/// one is in; `Dm` is a direct message, `Poke` a poke.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    Join,
    Dm,
    Poke,
    Stream,
    Leave,
}

impl Trigger {
    pub fn name(self) -> &'static str {
        match self {
            Trigger::Join => "join",
            Trigger::Dm => "dm",
            Trigger::Poke => "poke",
            Trigger::Stream => "stream",
            Trigger::Leave => "leave",
        }
    }
}

/// Whether this event asks: only while the window is not in front, only
/// for a trigger that is switched on, and never for what is muted (a
/// conversation set to notify about nothing).
pub fn should_blink(trigger: Trigger, prefs: &Attention, focused: bool, muted: bool) -> bool {
    if focused || muted {
        return false;
    }
    match trigger {
        Trigger::Join => prefs.join,
        Trigger::Dm => prefs.dm,
        Trigger::Poke => prefs.poke,
        Trigger::Stream => prefs.stream,
        Trigger::Leave => prefs.leave,
    }
}

/// Whether this session is Wayland's, as winit goes by it when it picks
/// the display: a display named, unless it is told to use X11.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn wayland_session(display: Option<&str>, backend: Option<&str>) -> bool {
    display.is_some_and(|d| !d.is_empty())
        && !backend.is_some_and(|b| b.eq_ignore_ascii_case("x11"))
}

/// Marks this program's window as asking to be looked at, or takes the
/// mark off. Called on the window's thread. On X11 it is done on a thread
/// of its own, since the display is asked and may be slow to answer; one
/// such thread at most, which does what was asked last.
pub fn flash<S: 'static>(app: &rune::AppHandle<S>, on: bool) {
    #[cfg(target_os = "linux")]
    {
        let display = std::env::var("WAYLAND_DISPLAY").ok();
        let backend = std::env::var("WINIT_UNIX_BACKEND").ok();
        if wayland_session(display.as_deref(), backend.as_deref()) {
            // There is no taking it back: the compositor does that when
            // the window is in front.
            if on {
                app.focus();
            }
        } else {
            x11::flash(on);
        }
    }
    #[cfg(windows)]
    {
        let _ = app;
        windows::flash(on);
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = (app, on);
}

/// The window this program draws, once it is there, for what only a
/// handle can ask of it (the taskbar's flash on Windows).
pub fn remember(window: &rune::WindowHandle) {
    #[cfg(windows)]
    windows::remember(window);
    #[cfg(not(windows))]
    let _ = window;
}

#[cfg(windows)]
mod windows {
    use std::cell::RefCell;

    thread_local! {
        /// Rune's handle keeps to the window across a close and a reopen;
        /// it is used where it was made, on the window's thread.
        static WINDOW: RefCell<Option<rune::WindowHandle>> = const { RefCell::new(None) };
    }

    pub fn remember(window: &rune::WindowHandle) {
        WINDOW.with(|w| *w.borrow_mut() = Some(window.clone()));
    }

    /// `FlashWindowEx` on the taskbar button (`FLASHW_TRAY`, twice, left
    /// lit): not while the window is in front, and not while Windows holds
    /// notifications back (Focus Assist, a full-screen program, a
    /// presentation); `false` stops it.
    pub fn flash(on: bool) {
        WINDOW.with(|w| {
            if let Some(window) = w.borrow().as_ref() {
                window.flash(on);
            }
        });
    }
}

#[cfg(target_os = "linux")]
mod x11 {
    use std::sync::atomic::{AtomicBool, Ordering};

    static WANTED: AtomicBool = AtomicBool::new(false);
    static RUNNING: AtomicBool = AtomicBool::new(false);

    /// Windows of this program that are marked, at most.
    const MAX_WINDOWS: usize = 16;

    pub fn flash(on: bool) {
        WANTED.store(on, Ordering::SeqCst);
        if RUNNING.swap(true, Ordering::SeqCst) {
            return;
        }
        let started = std::thread::Builder::new()
            .name("attention".into())
            .spawn(|| {
                loop {
                    let want = WANTED.load(Ordering::SeqCst);
                    let _ = mark(want);
                    RUNNING.store(false, Ordering::SeqCst);
                    // Asked otherwise meanwhile, and nobody else took over.
                    if WANTED.load(Ordering::SeqCst) == want || RUNNING.swap(true, Ordering::SeqCst)
                    {
                        break;
                    }
                }
            });
        if started.is_err() {
            RUNNING.store(false, Ordering::SeqCst);
        }
    }

    /// Asks the window manager to set or clear the mark on the windows of
    /// this process, found by `_NET_WM_PID` as `icon::set` finds them.
    /// How many were asked for; none where there is no X11.
    pub fn mark(on: bool) -> Option<usize> {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::{AtomEnum, ClientMessageEvent, ConnectionExt, EventMask};

        let pid = std::process::id();
        let (conn, screen) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots.get(screen)?.root;
        let atom = |name: &[u8]| -> Option<u32> {
            Some(conn.intern_atom(false, name).ok()?.reply().ok()?.atom)
        };
        let wm_pid = atom(b"_NET_WM_PID")?;
        let state = atom(b"_NET_WM_STATE")?;
        let demands = atom(b"_NET_WM_STATE_DEMANDS_ATTENTION")?;
        let mut level = vec![root];
        let mut found = 0;
        for _ in 0..3 {
            let mut next = Vec::new();
            for parent in level {
                let Some(tree) = conn.query_tree(parent).ok().and_then(|c| c.reply().ok()) else {
                    continue;
                };
                for child in tree.children {
                    let theirs = conn
                        .get_property(false, child, wm_pid, AtomEnum::CARDINAL, 0, 1)
                        .ok()
                        .and_then(|c| c.reply().ok())
                        .and_then(|r| r.value32().and_then(|mut v| v.next()));
                    if theirs == Some(pid) {
                        if found < MAX_WINDOWS {
                            // 1 adds the state, 0 takes it off; the last
                            // 1 says a program asks, not a pager.
                            let data = [u32::from(on), demands, 0, 1, 0];
                            let event = ClientMessageEvent::new(32, child, state, data);
                            conn.send_event(
                                false,
                                root,
                                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                                event,
                            )
                            .ok()?;
                            found += 1;
                        }
                    } else if next.len() < 4096 {
                        next.push(child);
                    }
                }
            }
            level = next;
        }
        conn.flush().ok()?;
        Some(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs a display with a window manager: `./e2e.sh` runs it. A window
    /// of this process that is not in front is marked by the window
    /// manager when asked, and unmarked when asked again.
    #[test]
    #[ignore]
    #[cfg(target_os = "linux")]
    fn a_window_behind_is_marked_and_unmarked() {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::{
            AtomEnum, ConnectionExt, CreateWindowAux, PropMode, WindowClass,
        };
        use x11rb::wrapper::ConnectionExt as _;

        let (conn, screen) = x11rb::connect(None).unwrap();
        let root = conn.setup().roots[screen].root;
        let atom = |name: &[u8]| conn.intern_atom(false, name).unwrap().reply().unwrap().atom;
        let (wm_pid, state, demands) = (
            atom(b"_NET_WM_PID"),
            atom(b"_NET_WM_STATE"),
            atom(b"_NET_WM_STATE_DEMANDS_ATTENTION"),
        );
        // Two windows: the one opened last is in front, the first behind.
        let open = || {
            let id = conn.generate_id().unwrap();
            conn.create_window(
                0,
                id,
                root,
                0,
                0,
                200,
                100,
                0,
                WindowClass::INPUT_OUTPUT,
                0,
                &CreateWindowAux::new(),
            )
            .unwrap();
            conn.change_property32(
                PropMode::REPLACE,
                id,
                wm_pid,
                AtomEnum::CARDINAL,
                &[std::process::id()],
            )
            .unwrap();
            conn.map_window(id).unwrap();
            conn.flush().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(500));
            id
        };
        let behind = open();
        let _front = open();
        let marked = |window: u32| {
            conn.get_property(false, window, state, AtomEnum::ATOM, 0, 64)
                .unwrap()
                .reply()
                .unwrap()
                .value32()
                .is_some_and(|mut atoms| atoms.any(|a| a == demands))
        };
        let wait = |want: bool| {
            let since = std::time::Instant::now();
            while marked(behind) != want {
                assert!(since.elapsed().as_secs() < 10, "marked: {}", !want);
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        };
        assert!(!marked(behind));
        assert_eq!(x11::mark(true), Some(2));
        wait(true);
        assert_eq!(x11::mark(false), Some(2));
        wait(false);
    }

    #[test]
    fn wayland_is_where_a_display_is_named_and_x11_not_asked_for() {
        assert!(wayland_session(Some("wayland-0"), None));
        assert!(wayland_session(Some("wayland-1"), Some("wayland")));
        assert!(!wayland_session(None, None));
        assert!(!wayland_session(Some(""), None));
        // A session with both, run on X11 by choice.
        assert!(!wayland_session(Some("wayland-0"), Some("x11")));
        assert!(!wayland_session(Some("wayland-0"), Some("X11")));
    }

    // The rules of `client/scripts/attention.check.mjs`.
    #[test]
    fn it_asks_only_from_behind_for_what_is_chosen_and_not_muted() {
        let prefs = Attention::default();
        assert!(should_blink(Trigger::Join, &prefs, false, false));
        assert!(should_blink(Trigger::Dm, &prefs, false, false));
        assert!(should_blink(Trigger::Poke, &prefs, false, false));
        assert!(!should_blink(Trigger::Stream, &prefs, false, false));
        assert!(!should_blink(Trigger::Leave, &prefs, false, false));
        let all = Attention {
            join: true,
            dm: true,
            poke: true,
            stream: true,
            leave: true,
        };
        for trigger in [
            Trigger::Join,
            Trigger::Dm,
            Trigger::Poke,
            Trigger::Stream,
            Trigger::Leave,
        ] {
            assert!(should_blink(trigger, &all, false, false), "{trigger:?}");
            // Never in front, and never for what is muted.
            assert!(!should_blink(trigger, &all, true, false), "{trigger:?}");
            assert!(!should_blink(trigger, &all, false, true), "{trigger:?}");
        }
        let none = Attention {
            join: false,
            dm: false,
            poke: false,
            stream: false,
            leave: false,
        };
        assert!(!should_blink(Trigger::Poke, &none, false, false));
    }
}
