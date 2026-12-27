//! The key to talk while another program is in front: a game, mostly.
//!
//! The key is only looked at, never taken: the program in front goes on
//! getting it. So nothing is grabbed (`XGrabKey`, `RegisterHotKey`) and
//! nothing hooks the keyboard. On X11 (`elsewhere/x11.rs`) and on Windows
//! (`elsewhere/windows.rs`) a thread asks every [`EVERY`] whether this one
//! key is down. Under Wayland no program may ask that; there the desktop is
//! asked to say so (`elsewhere/portal.rs`, the GlobalShortcuts portal),
//! where it can, and it is the desktop that then keeps the key from others.
//! What other keys do is not looked at, and nothing is written down.
//!
//! A [`Watch`] runs only while it is needed (`ui.rs`, `tend_elsewhere`):
//! push to talk, switched on for other programs, in a call, and, where the
//! key is looked at, only while the window is not in front. A microphone
//! must not stay open because something here went wrong, so:
//!
//! - the end of a watch lets go of the key first, and nothing its thread
//!   says after that is heard ([`Gate`]);
//! - a key found down counts only once it was seen up: one held while the
//!   watch began, or while the screen was locked, has to be pressed anew;
//! - what cannot be asked is a key let go;
//! - while the key is held that is said again and again, and the network
//!   thread shuts the microphone once it no longer hears it (`net.rs`,
//!   [`STALE`]).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
mod portal;
#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
mod x11;

/// How often the key is looked at. A word begins a hundredth of a second
/// later at most, which nobody hears.
const EVERY: Duration = Duration::from_millis(12);
/// How long to wait before what failed is tried again.
const AGAIN: Duration = Duration::from_secs(1);
/// How often a key that is held is said to be held.
const BEAT: Duration = Duration::from_millis(250);
/// A key last said to be held this long ago is held no more.
pub const STALE: Duration = Duration::from_secs(1);

/// How the key can be heard while another program is in front.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
pub enum Way {
    /// By looking whether it is down.
    Look,
    /// The desktop says when it goes down and up.
    Portal,
    /// Not at all: a Wayland desktop without that portal.
    Nowhere,
}

/// The name a desktop that hands the key on is asked for it by, for telling
/// whether the one it took is that one; the key's own where none is asked.
pub fn asked_as(key: &str) -> String {
    #[cfg(target_os = "linux")]
    return portal::trigger(key);
    #[cfg(not(target_os = "linux"))]
    key.to_owned()
}

/// How it stands with the key of a watch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    /// The desktop was asked for the key and has not answered: it may be
    /// asking the person. (Under Wayland only.)
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Asked,
    /// The key is heard. With it, what the desktop calls the key it chose,
    /// where it is the desktop that chooses.
    Heard(Option<String>),
    /// There is no such key on this keyboard, or the desktop did not give it.
    Refused,
}

/// What a watch says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Told {
    Held(bool),
    Stands(Standing),
}

/// The one way out of a watch's threads. Closed, it lets go of the key and
/// says nothing any more, whatever the threads still come up with.
struct Gate {
    tell: Box<dyn Fn(Told) + Send>,
    closed: bool,
    held: bool,
    said: Instant,
}

impl Gate {
    fn held(&mut self, held: bool) {
        if held && self.held {
            return self.beat();
        }
        if self.closed || held == self.held {
            return;
        }
        self.held = held;
        self.said = Instant::now();
        (self.tell)(Told::Held(held));
    }

    /// Says once more that the key is held, if it is and it is time to.
    fn beat(&mut self) {
        if !self.closed && self.held && self.said.elapsed() >= BEAT {
            self.said = Instant::now();
            (self.tell)(Told::Held(true));
        }
    }

    fn stands(&mut self, standing: Standing) {
        if !self.closed {
            (self.tell)(Told::Stands(standing));
        }
    }

    fn close(&mut self) {
        self.held(false);
        self.closed = true;
    }
}

/// What the threads of a watch share.
#[derive(Clone)]
struct Shared {
    gate: Arc<Mutex<Gate>>,
    /// The screen is locked: no key talks.
    locked: Arc<AtomicBool>,
    #[cfg(target_os = "linux")]
    bus: Arc<Mutex<Option<zbus::blocking::Connection>>>,
}

impl Shared {
    fn gate(&self) -> std::sync::MutexGuard<'_, Gate> {
        self.gate.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn held(&self, held: bool) {
        self.gate().held(held);
    }

    #[cfg(target_os = "linux")]
    fn beat(&self) {
        self.gate().beat();
    }

    fn stands(&self, standing: Standing) {
        self.gate().stands(standing);
    }

    #[cfg(target_os = "linux")]
    fn closed(&self) -> bool {
        self.gate().closed
    }

    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn lock(&self, locked: bool) {
        self.locked.store(locked, Ordering::Relaxed);
        if locked {
            self.held(false);
        }
    }

    fn is_locked(&self) -> bool {
        self.locked.load(Ordering::Relaxed)
    }

    /// Keeps the connection of a thread that waits on it, for the end of
    /// the watch to close. False: the watch has ended meanwhile.
    #[cfg(target_os = "linux")]
    fn keep(&self, bus: &zbus::blocking::Connection) -> bool {
        *self.bus.lock().unwrap_or_else(|e| e.into_inner()) = Some(bus.clone());
        !self.closed()
    }
}

/// Lets go of the key when a thread ends, however it does.
struct LetGo(Shared);

impl Drop for LetGo {
    fn drop(&mut self) {
        self.0.held(false);
    }
}

/// A key that is listened for while another program is in front, until
/// this is dropped.
pub struct Watch {
    way: Way,
    key: String,
    shared: Shared,
    stop: Sender<()>,
}

impl Watch {
    /// Listens for `key` (as `prefs.ptt_key` names it). What comes of it is
    /// told from threads of this watch.
    pub fn start(way: Way, key: &str, tell: impl Fn(Told) + Send + 'static) -> Self {
        let (stop, stopped) = channel::<()>();
        let shared = Shared {
            gate: Arc::new(Mutex::new(Gate {
                tell: Box::new(tell),
                closed: false,
                held: false,
                said: Instant::now(),
            })),
            locked: Arc::default(),
            #[cfg(target_os = "linux")]
            bus: Arc::default(),
        };
        let watch = Self {
            way,
            key: key.to_owned(),
            shared: shared.clone(),
            stop,
        };
        #[cfg(target_os = "linux")]
        if way == Way::Look {
            portal::watch_the_lock(shared.clone());
        }
        let name = key.to_owned();
        let _ = std::thread::Builder::new()
            .name("talk-key".into())
            .spawn(move || {
                let _let_go = LetGo(shared.clone());
                match way {
                    Way::Look => look(&name, &shared, |wait| {
                        stopped.recv_timeout(wait) == Err(RecvTimeoutError::Timeout)
                    }),
                    #[cfg(target_os = "linux")]
                    Way::Portal => portal::run(&name, &shared, &stopped),
                    _ => {}
                }
            });
        watch
    }

    /// Whether this is the watch for that key, that way.
    pub fn is_for(&self, way: Way, key: &str) -> bool {
        self.way == way && self.key == key
    }

    /// Lets go of the key, until it is pressed again. For a desktop that
    /// says what the key does also while the window is in front: what was
    /// held in another program is not held on in this one.
    pub fn let_go(&self) {
        self.shared.held(false);
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.shared.gate().close();
        let _ = self.stop.send(());
        #[cfg(target_os = "linux")]
        if let Some(bus) = self
            .shared
            .bus
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            // Ends the thread that waits on it, and with it what the
            // desktop holds for this watch.
            let _ = bus.close();
        }
    }
}

/// How the key can be heard here. It may ask the desktop, which may take
/// its time: not on the window's thread.
pub fn way() -> Way {
    #[cfg(target_os = "linux")]
    {
        let var = |name| std::env::var(name).ok();
        if is_wayland(
            var("XDG_SESSION_TYPE").as_deref(),
            var("WAYLAND_DISPLAY").as_deref(),
        ) {
            if portal::there() {
                Way::Portal
            } else {
                Way::Nowhere
            }
        } else if x11::there() {
            Way::Look
        } else {
            Way::Nowhere
        }
    }
    #[cfg(windows)]
    {
        Way::Look
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        Way::Nowhere
    }
}

/// Whether the keyboard, as it is laid out now, has a key that is looked at
/// ([`Way::Look`]). It asks the system: not on the window's thread.
pub fn known(key: &str) -> bool {
    #[cfg(any(target_os = "linux", windows))]
    return System::open(key).is_some_and(|k| k.has());
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = key;
        false
    }
}

/// Whether the session is a Wayland one, also for a program that runs in
/// it through XWayland: that sees only the keys pressed in X11 windows.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn is_wayland(session: Option<&str>, display: Option<&str>) -> bool {
    match session.map(str::trim) {
        Some(s) if s.eq_ignore_ascii_case("wayland") => true,
        Some(s) if s.eq_ignore_ascii_case("x11") => false,
        _ => display.is_some_and(|d| !d.trim().is_empty()),
    }
}

/// A key that is looked at: whether it counts as held.
#[derive(Default)]
struct Press {
    /// It was seen up since the watch began, since the screen was unlocked
    /// and since it could last not be asked.
    fresh: bool,
}

impl Press {
    /// `down`: whether the key is down this moment, `None` where that
    /// could not be asked.
    fn looked(&mut self, down: Option<bool>, locked: bool) -> bool {
        match down {
            Some(false) if !locked => self.fresh = true,
            Some(true) if !locked => return self.fresh,
            _ => self.fresh = false,
        }
        false
    }
}

/// The system's keyboard, asked for one key.
trait Keyboard: Sized {
    /// `None`: it cannot be asked at all just now.
    fn open(key: &str) -> Option<Self>;
    /// Whether this keyboard, as it is laid out now, has the key.
    fn has(&self) -> bool;
    /// Whether the key is down; `None` when it could not be asked, and the
    /// keyboard is opened anew.
    fn down(&mut self) -> Option<bool>;
}

#[cfg(windows)]
use windows::Keys as System;
#[cfg(target_os = "linux")]
use x11::Keys as System;

#[cfg(any(target_os = "linux", windows))]
fn look(key: &str, shared: &Shared, wait: impl Fn(Duration) -> bool) {
    look_at::<System>(key, shared, wait);
}

#[cfg(not(any(target_os = "linux", windows)))]
fn look(_: &str, _: &Shared, _: impl Fn(Duration) -> bool) {}

/// Looks at the key until `wait` says that it is over.
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
fn look_at<K: Keyboard>(key: &str, shared: &Shared, wait: impl Fn(Duration) -> bool) {
    let mut press = Press::default();
    let mut keyboard: Option<K> = None;
    let mut had = None;
    loop {
        if keyboard.is_none() {
            keyboard = K::open(key);
        }
        let down = keyboard.as_mut().and_then(K::down);
        shared.held(press.looked(down, shared.is_locked()));
        if down.is_none() {
            keyboard = None;
        }
        let has = keyboard.as_ref().is_some_and(K::has);
        if had != Some(has) {
            had = Some(has);
            shared.stands(if has {
                Standing::Heard(None)
            } else {
                Standing::Refused
            });
        }
        if !wait(if down.is_some() { EVERY } else { AGAIN }) {
            return;
        }
    }
}

/// Whether a key is one that is used in writing: heard in other programs,
/// it sends while one writes there, which the settings say. F8, Ctrl or
/// Caps Lock are not; Shift is, for its capitals, and AltGr.
pub fn writes(key: &str) -> bool {
    key.chars().count() == 1
        || matches!(
            key,
            "space"
                | "enter"
                | "backspace"
                | "delete"
                | "tab"
                | "left"
                | "right"
                | "up"
                | "down"
                | "home"
                | "end"
                | "shiftleft"
                | "shiftright"
                | "altright"
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn gate() -> (Shared, Arc<Mutex<Vec<Told>>>) {
        let told: Arc<Mutex<Vec<Told>>> = Arc::default();
        let to = told.clone();
        let shared = Shared {
            gate: Arc::new(Mutex::new(Gate {
                tell: Box::new(move |t| to.lock().unwrap().push(t)),
                closed: false,
                held: false,
                said: Instant::now(),
            })),
            locked: Arc::default(),
            #[cfg(target_os = "linux")]
            bus: Arc::default(),
        };
        (shared, told)
    }

    fn holds(told: &Mutex<Vec<Told>>) -> Vec<bool> {
        told.lock()
            .unwrap()
            .iter()
            .filter_map(|t| match t {
                Told::Held(held) => Some(*held),
                Told::Stands(_) => None,
            })
            .collect()
    }

    #[test]
    fn a_key_found_down_counts_only_once_it_was_up() {
        let mut press = Press::default();
        // Held as the watch began.
        assert!(!press.looked(Some(true), false));
        assert!(!press.looked(Some(false), false));
        assert!(press.looked(Some(true), false));
        assert!(press.looked(Some(true), false));
        // Could not be asked: let go, and to be pressed anew.
        assert!(!press.looked(None, false));
        assert!(!press.looked(Some(true), false));
        assert!(!press.looked(Some(false), false));
        assert!(press.looked(Some(true), false));
        // Locked: let go, and what is typed there counts for nothing.
        assert!(!press.looked(Some(true), true));
        assert!(!press.looked(Some(false), true));
        assert!(!press.looked(Some(true), false));
        assert!(!press.looked(Some(false), false));
        assert!(press.looked(Some(true), false));
    }

    #[test]
    fn a_closed_gate_lets_go_and_says_nothing_more() {
        let (shared, told) = gate();
        shared.held(true);
        shared.held(true);
        shared.gate().close();
        shared.held(true);
        shared.stands(Standing::Refused);
        assert_eq!(
            *told.lock().unwrap(),
            [Told::Held(true), Told::Held(false)],
            "once each, and nothing after the end"
        );
        // Nothing held: nothing to let go of.
        let (shared, told) = gate();
        shared.gate().close();
        assert!(told.lock().unwrap().is_empty());
    }

    #[test]
    fn a_held_key_is_said_again_and_a_thread_that_ends_lets_go() {
        let (shared, told) = gate();
        shared.held(true);
        shared.gate().said = Instant::now() - BEAT;
        shared.held(true);
        shared.held(true);
        assert_eq!(holds(&told), [true, true]);
        drop(LetGo(shared.clone()));
        assert_eq!(holds(&told), [true, true, false]);
        // Let go of is said once.
        shared.gate().said = Instant::now() - BEAT;
        shared.held(false);
        shared.gate().beat();
        assert_eq!(holds(&told), [true, true, false]);
        assert!(BEAT * 3 < STALE, "a beat or two may come late");
    }

    #[test]
    fn a_locked_screen_lets_go() {
        let (shared, told) = gate();
        shared.held(true);
        shared.lock(true);
        shared.lock(false);
        assert_eq!(holds(&told), [true, false]);
    }

    thread_local! {
        /// What the keyboard of the next test says, the last first: `None`
        /// for a look that fails.
        static LOOKS: RefCell<Vec<Option<bool>>> = const { RefCell::new(Vec::new()) };
        static OPENED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    struct Scripted;

    impl Keyboard for Scripted {
        fn open(key: &str) -> Option<Self> {
            assert_eq!(key, "v");
            OPENED.set(OPENED.get() + 1);
            Some(Self)
        }
        fn has(&self) -> bool {
            true
        }
        fn down(&mut self) -> Option<bool> {
            LOOKS.with_borrow_mut(Vec::pop).flatten()
        }
    }

    #[test]
    fn a_keyboard_that_fails_lets_go_and_is_opened_again() {
        let looks = [
            Some(false),
            Some(true),
            None,
            Some(true),
            Some(false),
            Some(true),
        ];
        LOOKS.set(looks.into_iter().rev().collect());
        let (shared, told) = gate();
        let waited = RefCell::new(Vec::new());
        look_at::<Scripted>("v", &shared, |wait| {
            waited.borrow_mut().push(wait);
            waited.borrow().len() < looks.len()
        });
        assert_eq!(holds(&told), [true, false, true]);
        assert_eq!(OPENED.get(), 2);
        assert_eq!(
            waited.into_inner(),
            [EVERY, EVERY, AGAIN, EVERY, EVERY, EVERY]
        );
        let stands: Vec<Told> = told
            .lock()
            .unwrap()
            .iter()
            .filter(|t| matches!(t, Told::Stands(_)))
            .cloned()
            .collect();
        assert_eq!(
            stands,
            [
                Told::Stands(Standing::Heard(None)),
                Told::Stands(Standing::Refused),
                Told::Stands(Standing::Heard(None)),
            ]
        );
    }

    #[test]
    fn a_wayland_session_is_told_by_its_own_word_first() {
        assert!(is_wayland(Some("wayland"), None));
        assert!(is_wayland(Some("Wayland "), Some("")));
        assert!(!is_wayland(Some("x11"), Some("wayland-0")));
        assert!(is_wayland(Some("tty"), Some("wayland-1")));
        assert!(is_wayland(None, Some("wayland-0")));
        assert!(!is_wayland(None, None));
        assert!(!is_wayland(Some(""), Some("")));
    }

    #[test]
    fn a_key_that_writes_is_told_from_one_that_does_not() {
        for key in [
            "`",
            "a",
            "ö",
            "^",
            "7",
            "space",
            "enter",
            "shiftleft",
            "altright",
        ] {
            assert!(writes(key), "{key}");
        }
        for key in [
            "f1",
            "f8",
            "f24",
            "controlleft",
            "altleft",
            "superleft",
            "capslock",
            "insert",
            "pageup",
            "",
        ] {
            assert!(!writes(key), "{key}");
        }
    }
}
