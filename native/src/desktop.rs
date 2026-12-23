//! The desktop around the window: notifications of new messages, the
//! tray, and keys that work while another program is in front.
//!
//! On Windows they are toasts under the program's own identity
//! (`desktop/windows.rs`); the tray is Rune's (`Shell_NotifyIcon`). On
//! Linux they go to whatever shows notifications, over D-Bus
//! (`org.freedesktop.Notifications`), from a thread of their own: a
//! notification daemon that does not answer holds up nobody. At most a few
//! wait; more than that while it is slow are left out. One that is clicked
//! opens its channel: another thread listens for that, and knows the last
//! [`REMEMBERED`] notifications by the number the window gave them.

use std::sync::OnceLock;
use std::sync::mpsc::{SyncSender, sync_channel};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::register as register_identity;

use crate::toast::{BODY_MAX, TITLE_MAX, bounded};

#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
struct Note {
    title: String,
    body: String,
    tag: u32,
    /// What a later notification with the same words replaces this one by
    /// (the web client's `tag`); empty for one that is never replaced.
    replaces: String,
}

/// The longest key a notification is replaced by (the desktop app cuts its
/// tags at this too).
const REPLACES_MAX: usize = 100;
/// How many notifications are remembered by their key, to be replaced: the
/// desktop app's `SHOWN_MAX`. Past that the oldest are let go, and one of
/// them that comes again is a new notification.
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
const REPLACEABLE: usize = 50;

/// The notifications that may be replaced, by key, with the number the
/// notification server gave each, the oldest first.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[derive(Default)]
struct Replaceable {
    kept: std::collections::VecDeque<(String, u32)>,
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
impl Replaceable {
    /// The number of the notification this key was shown as, or 0 (what
    /// the server takes for "none") where there is none.
    fn id(&self, key: &str) -> u32 {
        if key.is_empty() {
            return 0;
        }
        self.kept
            .iter()
            .find(|(k, _)| k == key)
            .map_or(0, |(_, id)| *id)
    }

    /// The key was shown as `id`: it is the newest now.
    fn keep(&mut self, key: &str, id: u32) {
        if key.is_empty() {
            return;
        }
        self.kept.retain(|(k, _)| k != key);
        self.kept.push_back((key.to_owned(), id));
        while self.kept.len() > REPLACEABLE {
            self.kept.pop_front();
        }
    }
}

/// The tag a toast is replaced by, from a key of any length: Windows keeps
/// 64 characters of a tag (16 before the Anniversary Update), so it is the
/// 16 hex digits of a hash of the key (FNV-1a).
#[cfg_attr(not(windows), allow(dead_code))]
fn toast_tag(key: &str) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in key.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// How many notifications are known again when clicked.
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
const REMEMBERED: usize = 32;

/// The notifications shown: the daemon's number, and the window's.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn shown() -> &'static Mutex<std::collections::VecDeque<(u32, u32)>> {
    static SHOWN: OnceLock<Mutex<std::collections::VecDeque<(u32, u32)>>> = OnceLock::new();
    SHOWN.get_or_init(Mutex::default)
}

/// The notifications shown that a later one may replace.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn replaceable() -> &'static Mutex<Replaceable> {
    static KNOWN: OnceLock<Mutex<Replaceable>> = OnceLock::new();
    KNOWN.get_or_init(Mutex::default)
}

fn sender() -> Option<&'static SyncSender<Note>> {
    static SENDER: OnceLock<Option<SyncSender<Note>>> = OnceLock::new();
    SENDER
        .get_or_init(|| {
            let (tx, rx) = sync_channel::<Note>(4);
            std::thread::Builder::new()
                .name("notify".into())
                .spawn(move || {
                    let mut bus = None;
                    while let Ok(note) = rx.recv() {
                        show(&mut bus, &note);
                    }
                })
                .ok()?;
            Some(tx)
        })
        .as_ref()
}

/// Shows a notification, if something on this desktop shows them; when
/// it is clicked, the window is asked to open `tag` ([`Ask::Open`]). One
/// that comes with the same `replaces` as one shown before takes its
/// place (the web client's tag: the notification server's `replaces_id`
/// on Linux, the toast's tag and group on Windows); an empty one is never
/// replaced.
pub fn notify(title: &str, body: &str, tag: u32, replaces: &str) {
    if let Some(tx) = sender() {
        let _ = tx.try_send(Note {
            title: bounded(title, TITLE_MAX),
            body: bounded(body, BODY_MAX),
            tag,
            replaces: replaces.chars().take(REPLACES_MAX).collect(),
        });
    }
}

#[cfg(target_os = "linux")]
fn show(bus: &mut Option<zbus::blocking::Connection>, note: &Note) {
    use std::collections::HashMap;
    if bus.is_none() {
        *bus = zbus::blocking::Connection::session().ok();
    }
    let Some(connection) = bus else { return };
    let hints: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
    let replaces = replaceable()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .id(&note.replaces);
    let sent = connection.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        &(
            "Schatter",
            replaces,
            "",
            note.title.as_str(),
            // The body may be read as markup; the summary is plain text.
            escape(&note.body).as_str(),
            // A click on the notification itself.
            vec!["default", ""],
            hints,
            -1i32,
        ),
    );
    match sent {
        Ok(reply) => {
            if let Ok(id) = reply.body().deserialize::<u32>() {
                replaceable()
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .keep(&note.replaces, id);
                let mut shown = shown().lock().unwrap_or_else(|e| e.into_inner());
                // What it replaced is gone: a click is on the new one.
                shown.retain(|(shown, _)| *shown != id);
                if shown.len() >= REMEMBERED {
                    shown.pop_front();
                }
                shown.push_back((id, note.tag));
            }
        }
        // The session's bus went away; it is looked for again next time.
        Err(_) => *bus = None,
    }
}

/// Text as it stands in a notification's body, which a desktop may read
/// as markup: what was written is shown, never taken as a tag.
#[cfg(target_os = "linux")]
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Waits for clicks on notifications, for as long as there is a bus.
#[cfg(target_os = "linux")]
fn listen_for_clicks(asks: UnboundedSender<Ask>) {
    let listen = move || -> zbus::Result<()> {
        let connection = zbus::blocking::Connection::session()?;
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("org.freedesktop.Notifications")?
            .member("ActionInvoked")?
            .build();
        // A few at a time: more clicks than that at once are not real.
        let signals = zbus::blocking::MessageIterator::for_match_rule(rule, &connection, Some(16))?;
        for message in signals {
            let Ok(message) = message else { continue };
            let Ok((id, action)) = message.body().deserialize::<(u32, String)>() else {
                continue;
            };
            if action != "default" {
                continue;
            }
            let tag = shown()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .find(|(shown, _)| *shown == id)
                .map(|(_, tag)| *tag);
            if let Some(tag) = tag
                && asks.send(Ask::Open(tag)).is_err()
            {
                break;
            }
        }
        Ok(())
    };
    let _ = std::thread::Builder::new()
        .name("notify-clicks".into())
        .spawn(move || {
            if let Err(e) = listen() {
                log::info!("clicks on notifications are not heard: {e}");
            }
        });
}

#[cfg(windows)]
fn show(_: &mut Option<()>, note: &Note) {
    windows::post(note);
}

#[cfg(not(any(target_os = "linux", windows)))]
fn show(_: &mut Option<()>, _: &Note) {}

// ------------------------------------------------------- tray and keys

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
#[cfg(target_os = "linux")]
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

/// What the tray or a key outside the window asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
pub enum Ask {
    Show,
    /// The tray's icon was clicked: the window goes if it is there, and
    /// comes if it is not.
    Toggle,
    /// A notification was clicked: the one the window numbered so.
    Open(u32),
    Mute,
    Deafen,
    Leave,
    Quit,
}

/// How the person is in voice, as the tray shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Voice {
    Off,
    Live,
    Muted,
    Deaf,
}

/// The words of the tray, in the language in use.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Words {
    pub show: String,
    pub mute: String,
    pub deafen: String,
    pub leave: String,
    pub quit: String,
    pub off: String,
    pub live: String,
    pub muted: String,
    pub deaf: String,
}

/// The tray and the keys that work in other programs. Either may be
/// missing (no StatusNotifier host, Wayland, Windows): what is there works.
pub struct Desk {
    #[cfg(target_os = "linux")]
    tray: Option<ksni::blocking::Handle<Tray>>,
    #[cfg(windows)]
    tray: Option<windows::Tray>,
    keys: Option<GlobalHotKeyManager>,
    registered: Arc<Mutex<HashMap<u32, (HotKey, Ask)>>>,
    shown: Option<(Voice, bool, Words)>,
}

#[cfg(target_os = "linux")]
struct Tray {
    voice: Voice,
    unread: bool,
    words: Words,
    asks: UnboundedSender<Ask>,
}

#[cfg(target_os = "linux")]
impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "schatter".into()
    }
    fn title(&self) -> String {
        tooltip(&self.words, self.voice)
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        // StatusNotifierItem wants ARGB, a byte order of its own.
        let data = icon_rgba(self.voice, self.unread)
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[3], p[0], p[1], p[2]])
            .collect();
        vec![ksni::Icon {
            width: ICON_SIDE as i32,
            height: ICON_SIDE as i32,
            data,
        }]
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.asks.send(Ask::Toggle);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        menu(&self.words, self.voice)
            .into_iter()
            .map(|line| match line {
                Line::Separator => ksni::MenuItem::Separator,
                Line::Item {
                    label,
                    ask,
                    enabled,
                } => ksni::menu::StandardItem {
                    label,
                    enabled,
                    activate: Box::new(move |tray: &mut Self| {
                        let _ = tray.asks.send(ask);
                    }),
                    ..Default::default()
                }
                .into(),
            })
            .collect()
    }
}

/// The name a menu entry goes by where the tray hands back what it was
/// given (Rune's does): only the entries of [`menu`].
#[cfg_attr(not(windows), allow(dead_code))]
fn ask_id(ask: Ask) -> &'static str {
    match ask {
        Ask::Show => "show",
        Ask::Toggle => "toggle",
        Ask::Open(_) => "open",
        Ask::Mute => "mute",
        Ask::Deafen => "deafen",
        Ask::Leave => "leave",
        Ask::Quit => "quit",
    }
}

/// The entry a name stands for; none for a name the menu does not have.
#[cfg_attr(not(windows), allow(dead_code))]
fn ask_from_id(id: &str) -> Option<Ask> {
    [Ask::Show, Ask::Mute, Ask::Deafen, Ask::Leave, Ask::Quit]
        .into_iter()
        .find(|ask| ask_id(*ask) == id)
}

/// One line of the tray's menu, as Electron's has it
/// (`desktop/main.js`): show, mute, deafen, leave voice, a line, quit.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
pub enum Line {
    Item {
        label: String,
        ask: Ask,
        enabled: bool,
    },
    Separator,
}

/// The tray's menu: what only makes sense in a call (mute, deafen,
/// leave) can be chosen only in one.
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
pub fn menu(words: &Words, voice: Voice) -> Vec<Line> {
    let item = |label: &str, ask: Ask, enabled: bool| Line::Item {
        label: bounded(label, 80),
        ask,
        enabled,
    };
    let in_voice = voice != Voice::Off;
    vec![
        item(&words.show, Ask::Show, true),
        item(&words.mute, Ask::Mute, in_voice),
        item(&words.deafen, Ask::Deafen, in_voice),
        item(&words.leave, Ask::Leave, in_voice),
        Line::Separator,
        item(&words.quit, Ask::Quit, true),
    ]
}

/// What the tray says when the pointer rests on it: the program and how
/// one is in voice. Windows takes 127 characters of it, and so does this.
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
pub fn tooltip(words: &Words, voice: Voice) -> String {
    let state = match voice {
        Voice::Off => &words.off,
        Voice::Live => &words.live,
        Voice::Muted => &words.muted,
        Voice::Deaf => &words.deaf,
    };
    bounded(&format!("Schatter: {state}"), 127)
}

/// How many pixels the tray's picture is a side.
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
pub const ICON_SIDE: u32 = 32;

/// The tray's picture: the mark's discs on its ink, in the accent while in
/// voice and in danger's hue while muted, with a dot for mentions. RGBA,
/// 32 × 32 (`desktop/icons/*.png` are the same, drawn by
/// `desktop/icons.mjs`).
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
pub fn icon_rgba(voice: Voice, unread: bool) -> Vec<u8> {
    let ink = [0x1b, 0x1a, 0x17, 0xff];
    let disc = match voice {
        Voice::Off => [0xe7, 0xe2, 0xd7, 0xff],
        Voice::Live => [0x9f, 0xc8, 0x7e, 0xff],
        Voice::Muted | Voice::Deaf => [0xe0, 0x6c, 0x55, 0xff],
    };
    let side = ICON_SIDE as i32;
    let mut data = Vec::with_capacity((side * side * 4) as usize);
    let inside =
        |x: i32, y: i32, cx: i32, cy: i32, r: i32| (x - cx).pow(2) + (y - cy).pow(2) <= r * r;
    for y in 0..side {
        for x in 0..side {
            let px = if unread && inside(x, y, 26, 6, 5) {
                [0xa3, 0xb8, 0x8f, 0xff]
            } else if [(10, 10), (22, 10), (10, 22), (22, 22)]
                .iter()
                .any(|&(cx, cy)| inside(x, y, cx, cy, 5))
            {
                disc
            } else if inside(x, y, 16, 16, 15) {
                ink
            } else {
                [0, 0, 0, 0]
            };
            data.extend(px);
        }
    }
    data
}

impl Desk {
    /// Starts the tray and listens for keys; what they ask comes out of
    /// the receiver.
    pub fn start(words: Words) -> (Self, UnboundedReceiver<Ask>) {
        let (asks, rx) = unbounded_channel();
        #[cfg(target_os = "linux")]
        let tray = {
            use ksni::blocking::TrayMethods;
            Tray {
                voice: Voice::Off,
                unread: false,
                words,
                asks: asks.clone(),
            }
            .spawn()
            .map_err(|e| log::info!("no tray: {e}"))
            .ok()
        };
        #[cfg(windows)]
        let tray = windows::Tray::new(&words, asks.clone())
            .map_err(|e| log::info!("no tray: {e}"))
            .ok();
        #[cfg(windows)]
        windows::listen_for_clicks(asks.clone());
        #[cfg(not(any(target_os = "linux", windows)))]
        let _ = words;
        #[cfg(target_os = "linux")]
        listen_for_clicks(asks.clone());
        let keys = GlobalHotKeyManager::new()
            .map_err(|e| log::info!("no keys outside the window: {e}"))
            .ok();
        let registered: Arc<Mutex<HashMap<u32, (HotKey, Ask)>>> = Arc::default();
        if keys.is_some() {
            let registered = registered.clone();
            let _ = std::thread::Builder::new()
                .name("keys".into())
                .spawn(move || {
                    while let Ok(event) = GlobalHotKeyEvent::receiver().recv() {
                        if event.state != HotKeyState::Pressed {
                            continue;
                        }
                        let ask = registered
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .get(&event.id)
                            .map(|(_, ask)| *ask);
                        if let Some(ask) = ask
                            && asks.send(ask).is_err()
                        {
                            break;
                        }
                    }
                });
        }
        (
            Self {
                #[cfg(any(target_os = "linux", windows))]
                tray,
                keys,
                registered,
                shown: None,
            },
            rx,
        )
    }

    /// Whether there is a tray to keep the program in.
    pub fn has_tray(&self) -> bool {
        #[cfg(any(target_os = "linux", windows))]
        return self.tray.is_some();
        #[cfg(not(any(target_os = "linux", windows)))]
        false
    }

    /// Shows how the person is in voice, and whether mentions wait.
    pub fn show(&mut self, voice: Voice, unread: bool, words: &Words) {
        let now = (voice, unread, words.clone());
        if self.shown.as_ref() == Some(&now) {
            return;
        }
        self.shown = Some(now);
        #[cfg(target_os = "linux")]
        if let Some(tray) = &self.tray {
            let words = words.clone();
            tray.update(move |tray| {
                tray.voice = voice;
                tray.unread = unread;
                tray.words = words;
            });
        }
        #[cfg(windows)]
        if let Some(tray) = &self.tray {
            tray.show(voice, unread, words);
        }
    }

    /// Takes these keys for mute and deafen (`ctrl+alt+KeyM`, as
    /// `global-hotkey` reads them), as the desktop app does: a new key is
    /// tried first, and the one before is let go only if that worked. A key
    /// that cannot be taken is in the list returned, and the one before it
    /// stays as it was.
    pub fn keys(&mut self, mute: Option<&str>, deafen: Option<&str>) -> Vec<String> {
        let Some(manager) = &self.keys else {
            return mute.into_iter().chain(deafen).map(str::to_owned).collect();
        };
        let mut registered = self.registered.lock().unwrap_or_else(|e| e.into_inner());
        let mut refused = Vec::new();
        for (text, ask) in [(mute, Ask::Mute), (deafen, Ask::Deafen)] {
            let held = registered
                .iter()
                .find(|(_, (_, a))| *a == ask)
                .map(|(id, (key, _))| (*id, *key));
            let want = text.map(|t| t.parse::<HotKey>().ok());
            let change = key_change(
                held.map(|(id, _)| id),
                want.map(|k| k.map(|k| k.id())),
                |_| want.flatten().is_some_and(|k| manager.register(k).is_ok()),
            );
            match change {
                KeyChange::Keep => {}
                KeyChange::Take(_) => {
                    if let Some((id, key)) = held {
                        let _ = manager.unregister(key);
                        registered.remove(&id);
                    }
                    if let Some(Some(new)) = want {
                        registered.insert(new.id(), (new, ask));
                    }
                }
                KeyChange::Drop => {
                    if let Some((id, key)) = held {
                        let _ = manager.unregister(key);
                        registered.remove(&id);
                    }
                }
                KeyChange::Refuse => refused.extend(text.map(str::to_owned)),
            }
        }
        refused
    }
}

/// What a change of one global key comes to.
#[derive(Debug, PartialEq, Eq)]
enum KeyChange {
    /// What is asked for is what is held.
    Keep,
    /// The new key was taken: the one before is let go.
    Take(u32),
    /// No key is asked for: the one held is let go.
    Drop,
    /// The new key could not be taken: the one before stays held.
    Refuse,
}

/// The rule of the desktop app (`keys` in `desktop/main.js`): the new key
/// is tried first (`register`), and the old one is let go only if that
/// worked. `want`: `None` for no key, `Some(None)` for one that cannot be
/// read.
fn key_change(
    held: Option<u32>,
    want: Option<Option<u32>>,
    register: impl FnOnce(u32) -> bool,
) -> KeyChange {
    match want {
        None if held.is_some() => KeyChange::Drop,
        None => KeyChange::Keep,
        Some(None) => KeyChange::Refuse,
        Some(Some(id)) if held == Some(id) => KeyChange::Keep,
        Some(Some(id)) if register(id) => KeyChange::Take(id),
        Some(Some(_)) => KeyChange::Refuse,
    }
}

struct Held {
    control: bool,
    alt: bool,
    shift: bool,
    platform: bool,
}

/// A letter, a digit or the space bar as `global-hotkey` names its key.
fn char_code(c: char) -> Option<String> {
    match c {
        c if c.is_ascii_alphabetic() => Some(format!("Key{}", c.to_ascii_uppercase())),
        c if c.is_ascii_digit() => Some(format!("Digit{c}")),
        ' ' => Some("Space".into()),
        _ => None,
    }
}

/// A key pressed in the window as `global-hotkey` names it, if it is one
/// that may work in other programs: with Ctrl, Alt or Super, or a key of
/// F1 to F24 (as the web client's desktop app takes them).
pub fn global_name(e: &rune::KeyEvent, tx: &rune::Tx) -> Option<String> {
    // The character the key types without modifiers, where the window
    // knows it: with Alt held, what arrives may be another one. Only a
    // character these keys are named by: on a layout with other letters
    // it is what arrives with Ctrl that names the key.
    let typed = |c: char| tx.key_base().filter(char::is_ascii).unwrap_or(c);
    let code = match &e.key {
        rune::Key::Function(n) if (1..=24).contains(n) => format!("F{n}"),
        rune::Key::Command(c) => char_code(typed(*c))?,
        rune::Key::Text(text) => {
            let mut chars = text.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else {
                return None;
            };
            char_code(typed(c))?
        }
        _ => return None,
    };
    let m = Held {
        control: e.mods.ctrl,
        alt: e.mods.alt,
        shift: e.mods.shift,
        platform: e.mods.logo,
    };
    let function = code.starts_with('F') && !code.starts_with("Key");
    if !(m.control || m.alt || m.platform || function) {
        return None;
    }
    let mut parts = Vec::new();
    if m.control {
        parts.push("ctrl");
    }
    if m.alt {
        parts.push("alt");
    }
    if m.shift {
        parts.push("shift");
    }
    if m.platform {
        parts.push("super");
    }
    let mut out = parts.join("+");
    if !out.is_empty() {
        out.push('+');
    }
    out.push_str(&code);
    Some(out)
}

#[cfg(test)]
mod keys {
    use super::char_code;

    #[test]
    fn a_global_key_is_a_letter_a_digit_or_the_space_bar() {
        assert_eq!(char_code('m').as_deref(), Some("KeyM"));
        assert_eq!(char_code('M').as_deref(), Some("KeyM"));
        assert_eq!(char_code('7').as_deref(), Some("Digit7"));
        assert_eq!(char_code(' ').as_deref(), Some("Space"));
        for other in ['ь', 'ö', '`', '-', '\n', '٣'] {
            assert_eq!(char_code(other), None, "{other:?}");
        }
    }
}

#[cfg(test)]
mod tray {
    use super::*;

    fn words() -> Words {
        Words {
            show: "Show".into(),
            mute: "Mute".into(),
            deafen: "Deafen".into(),
            leave: "Leave voice".into(),
            quit: "Quit".into(),
            off: "not in voice".into(),
            live: "in voice".into(),
            muted: "muted".into(),
            deaf: "deafened".into(),
        }
    }

    fn labels(lines: &[Line]) -> Vec<String> {
        lines
            .iter()
            .map(|l| match l {
                Line::Item { label, .. } => label.clone(),
                Line::Separator => "-".into(),
            })
            .collect()
    }

    /// `desktop/main.js`: Show, Mute, Deafen, Leave voice, a line, Quit.
    #[test]
    fn the_menu_is_electrons() {
        let lines = menu(&words(), Voice::Live);
        assert_eq!(
            labels(&lines),
            ["Show", "Mute", "Deafen", "Leave voice", "-", "Quit"]
        );
        let asks: Vec<Ask> = lines
            .iter()
            .filter_map(|l| match l {
                Line::Item { ask, .. } => Some(*ask),
                Line::Separator => None,
            })
            .collect();
        assert_eq!(
            asks,
            [Ask::Show, Ask::Mute, Ask::Deafen, Ask::Leave, Ask::Quit]
        );
    }

    #[test]
    fn what_belongs_to_a_call_is_for_a_call() {
        let enabled = |voice| -> Vec<bool> {
            menu(&words(), voice)
                .iter()
                .filter_map(|l| match l {
                    Line::Item { enabled, .. } => Some(*enabled),
                    Line::Separator => None,
                })
                .collect()
        };
        assert_eq!(enabled(Voice::Off), [true, false, false, false, true]);
        for voice in [Voice::Live, Voice::Muted, Voice::Deaf] {
            assert_eq!(enabled(voice), [true; 5], "{voice:?}");
        }
    }

    #[test]
    fn a_menu_names_its_entries_and_hears_them_back() {
        for ask in [Ask::Show, Ask::Mute, Ask::Deafen, Ask::Leave, Ask::Quit] {
            assert_eq!(ask_from_id(ask_id(ask)), Some(ask));
        }
        // The icon's click and a notification's are not entries.
        assert_eq!(ask_from_id(ask_id(Ask::Toggle)), None);
        assert_eq!(ask_from_id(ask_id(Ask::Open(3))), None);
        for other in ["", "SHOW", "show ", "mute\0", "quit;quit"] {
            assert_eq!(ask_from_id(other), None, "{other:?}");
        }
    }

    #[test]
    fn the_tooltip_names_the_state_and_is_short() {
        let w = words();
        assert_eq!(tooltip(&w, Voice::Off), "Schatter: not in voice");
        assert_eq!(tooltip(&w, Voice::Live), "Schatter: in voice");
        assert_eq!(tooltip(&w, Voice::Muted), "Schatter: muted");
        assert_eq!(tooltip(&w, Voice::Deaf), "Schatter: deafened");
        // A translation, or a hostile file, cannot make it longer than
        // Windows takes, nor put a line break in it.
        let long = Words {
            off: format!("a\nb{}", "x".repeat(500)),
            ..w
        };
        let t = tooltip(&long, Voice::Off);
        assert_eq!(t.chars().count(), 127);
        let long = menu(
            &Words {
                show: "y".repeat(500),
                ..words()
            },
            Voice::Off,
        );
        assert_eq!(labels(&long)[0].chars().count(), 80);
    }

    #[test]
    fn a_new_global_key_is_tried_first_and_the_old_one_is_let_go_only_if_it_worked() {
        // Nothing held, a key asked for and given.
        assert_eq!(
            key_change(None, Some(Some(7)), |_| true),
            KeyChange::Take(7)
        );
        // Held, another asked for and given: the old one goes.
        assert_eq!(
            key_change(Some(7), Some(Some(8)), |_| true),
            KeyChange::Take(8)
        );
        // Refused: the old one stays (the desktop app's rule).
        assert_eq!(
            key_change(Some(7), Some(Some(8)), |_| false),
            KeyChange::Refuse
        );
        // A key that cannot be read is refused without asking the system.
        assert_eq!(
            key_change(Some(7), Some(None), |_| panic!("not asked")),
            KeyChange::Refuse
        );
        // The same key again asks for nothing; none asked for lets go.
        assert_eq!(
            key_change(Some(7), Some(Some(7)), |_| panic!("not asked")),
            KeyChange::Keep
        );
        assert_eq!(
            key_change(Some(7), None, |_| panic!("not asked")),
            KeyChange::Drop
        );
        assert_eq!(
            key_change(None, None, |_| panic!("not asked")),
            KeyChange::Keep
        );
    }

    #[test]
    fn the_icon_is_a_square_of_its_side_and_shows_the_state() {
        let at = |icon: &[u8], x: usize, y: usize| {
            let i = (y * ICON_SIDE as usize + x) * 4;
            [icon[i], icon[i + 1], icon[i + 2], icon[i + 3]]
        };
        for voice in [Voice::Off, Voice::Live, Voice::Muted, Voice::Deaf] {
            for unread in [false, true] {
                let icon = icon_rgba(voice, unread);
                assert_eq!(icon.len(), (ICON_SIDE * ICON_SIDE * 4) as usize);
                // The corner is clear, the middle ink, a disc as the state says.
                assert_eq!(at(&icon, 0, 0)[3], 0);
                assert_eq!(at(&icon, 16, 16), [0x1b, 0x1a, 0x17, 0xff]);
                assert_eq!(at(&icon, 10, 10)[3], 0xff);
                assert_eq!(
                    at(&icon, 26, 6) == [0xa3, 0xb8, 0x8f, 0xff],
                    unread,
                    "{voice:?} {unread}"
                );
            }
        }
        let disc = |voice| at(&icon_rgba(voice, false), 10, 10);
        assert_eq!(disc(Voice::Live), [0x9f, 0xc8, 0x7e, 0xff]);
        assert_eq!(disc(Voice::Muted), disc(Voice::Deaf));
        assert_ne!(disc(Voice::Off), disc(Voice::Live));
        assert_ne!(disc(Voice::Off), disc(Voice::Muted));
    }
}

#[cfg(test)]
mod replace_tests {
    use super::*;

    #[test]
    fn a_notification_is_remembered_by_its_key_and_the_memory_has_an_end() {
        let mut known = Replaceable::default();
        assert_eq!(known.id("a"), 0, "nothing shown, nothing to replace");
        known.keep("a", 5);
        assert_eq!(known.id("a"), 5);
        // The same key shown again, as another number: it is that one.
        known.keep("a", 9);
        assert_eq!(known.id("a"), 9);
        assert_eq!(known.kept.len(), 1);
        // A notification without a key is never replaced, or kept.
        known.keep("", 3);
        assert_eq!(known.id(""), 0);
        assert_eq!(known.kept.len(), 1);
        // However many are shown, so many are remembered and no more; the
        // oldest go first, and one used again is the newest.
        for n in 0..1000u32 {
            known.keep(&format!("k{n}"), n + 100);
            known.keep("a", 9);
        }
        assert_eq!(known.kept.len(), REPLACEABLE);
        assert_eq!(known.id("a"), 9);
        assert_eq!(known.id("k999"), 1099);
        assert_eq!(known.id("k0"), 0);
    }

    /// A toast's tag is the same for a key, whatever the key, and short.
    #[test]
    fn a_toast_tag_is_short_and_follows_the_key() {
        assert_eq!(toast_tag("m1"), toast_tag("m1"));
        assert_ne!(toast_tag("m1"), toast_tag("m2"));
        let long = "x".repeat(REPLACES_MAX * 10);
        assert_eq!(toast_tag(&long).len(), 16);
        assert!(toast_tag("é<b>&").chars().all(|c| c.is_ascii_hexdigit()));
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn a_body_is_never_markup() {
        assert_eq!(escape("<b>a</b> & b"), "&lt;b&gt;a&lt;/b&gt; &amp; b");
        assert_eq!(escape("&amp;"), "&amp;amp;");
    }

    /// What shows notifications, as far as this test needs: it numbers
    /// each, and the test says one of them was clicked.
    struct Daemon {
        /// The `replaces_id` of each call, and the number it was given.
        calls: Arc<Mutex<Vec<(u32, u32)>>>,
    }

    #[zbus::interface(name = "org.freedesktop.Notifications")]
    impl Daemon {
        #[allow(clippy::too_many_arguments)]
        fn notify(
            &self,
            _app: String,
            replaces: u32,
            _icon: String,
            _summary: String,
            _body: String,
            actions: Vec<String>,
            _hints: HashMap<String, zbus::zvariant::OwnedValue>,
            _timeout: i32,
        ) -> u32 {
            assert_eq!(actions.first().map(String::as_str), Some("default"));
            // What replaces keeps its number, as the specification says;
            // the rest are 7, 8, ….
            let mut calls = self.calls.lock().unwrap();
            let id = if replaces == 0 {
                7 + calls.iter().filter(|(r, _)| *r == 0).count() as u32
            } else {
                replaces
            };
            calls.push((replaces, id));
            id
        }
    }

    /// What shows trays, as far as this test needs: it takes the
    /// registration of an item and says that it shows them.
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
            // The item names its bus name or its path; the sender is the
            // name it can be reached at either way.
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

    /// Needs a session bus of its own, as the notifications' test.
    #[test]
    #[ignore]
    fn the_tray_shows_and_its_menu_asks() {
        let items: Arc<Mutex<Vec<String>>> = Arc::default();
        let _watcher = zbus::blocking::connection::Builder::session()
            .unwrap()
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
        let words = Words {
            show: "Show".into(),
            mute: "Mute".into(),
            deafen: "Deafen".into(),
            leave: "Leave".into(),
            quit: "Quit".into(),
            ..Words::default()
        };
        let (mut desk, mut asks) = Desk::start(words.clone());
        assert!(desk.has_tray());
        // In voice: mute, deafen and leave can be chosen.
        desk.show(Voice::Live, false, &words);
        let registered = std::time::Instant::now();
        let item = loop {
            if let Some(item) = items.lock().unwrap().first().cloned() {
                break item;
            }
            assert!(
                registered.elapsed().as_secs() < 5,
                "the tray never registered"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        std::thread::sleep(std::time::Duration::from_millis(300));
        let bus = zbus::blocking::Connection::session().unwrap();
        // A click on the icon shows the window, or puts it away.
        bus.call_method(
            Some(item.as_str()),
            "/StatusNotifierItem",
            Some("org.kde.StatusNotifierItem"),
            "Activate",
            &(0i32, 0i32),
        )
        .unwrap();
        // The menu, with the words given; each entry clicked.
        let layout = bus
            .call_method(
                Some(item.as_str()),
                "/MenuBar",
                Some("com.canonical.dbusmenu"),
                "GetLayout",
                &(0i32, -1i32, Vec::<String>::new()),
            )
            .unwrap();
        let text = format!(
            "{:?}",
            layout
                .body()
                .deserialize::<zbus::zvariant::Structure<'_>>()
                .unwrap()
        );
        for word in ["Show", "Mute", "Deafen", "Leave", "Quit"] {
            assert!(text.contains(word), "{word} is not in the menu: {text}");
        }
        for id in 1..=8i32 {
            let _ = bus.call_method(
                Some(item.as_str()),
                "/MenuBar",
                Some("com.canonical.dbusmenu"),
                "Event",
                &(id, "clicked", zbus::zvariant::Value::from(0i32), 0u32),
            );
        }
        let mut heard = Vec::new();
        let asked = std::time::Instant::now();
        while heard.len() < 6 && asked.elapsed().as_secs() < 5 {
            match asks.try_recv() {
                Ok(ask) => heard.push(ask),
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(20)),
            }
        }
        assert_eq!(
            heard,
            [
                Ask::Toggle,
                Ask::Show,
                Ask::Mute,
                Ask::Deafen,
                Ask::Leave,
                Ask::Quit
            ]
        );
    }

    /// Needs a session bus of its own: `dbus-run-session -- cargo test
    /// --bin schatter-native -- --ignored a_clicked`, as `e2e.sh` does.
    #[test]
    #[ignore]
    fn a_clicked_notification_asks_for_its_channel() {
        let daemon = zbus::blocking::connection::Builder::session()
            .unwrap()
            .name("org.freedesktop.Notifications")
            .unwrap()
            .serve_at(
                "/org/freedesktop/Notifications",
                Daemon {
                    calls: Arc::default(),
                },
            )
            .unwrap()
            .build()
            .unwrap();
        let (_desk, mut asks) = Desk::start(Words::default());
        // The listener is up once it has said what it listens for.
        std::thread::sleep(std::time::Duration::from_millis(500));
        notify("Olivia in #general", "hello", 42, "");
        let numbered = std::time::Instant::now();
        while !shown().lock().unwrap().iter().any(|(id, _)| *id == 7) {
            assert!(numbered.elapsed().as_secs() < 5, "never shown");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // A click on something else, and on a notification not known, ask
        // for nothing.
        for (id, action) in [(7u32, "other"), (8, "default"), (7, "default")] {
            daemon
                .emit_signal(
                    None::<()>,
                    "/org/freedesktop/Notifications",
                    "org.freedesktop.Notifications",
                    "ActionInvoked",
                    &(id, action),
                )
                .unwrap();
        }
        let asked = std::time::Instant::now();
        loop {
            match asks.try_recv() {
                Ok(ask) => {
                    assert_eq!(ask, Ask::Open(42));
                    break;
                }
                Err(_) => {
                    assert!(asked.elapsed().as_secs() < 5, "the click was not heard");
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(asks.try_recv().is_err(), "only the one click asks");
    }

    /// A notification that comes with the key of one shown before is sent
    /// to the notification server as replacing it (`replaces_id`), keeps
    /// its number, and is the one a click is on. Needs a session bus of
    /// its own, as the one above.
    #[test]
    #[ignore]
    fn a_clicked_notification_that_replaced_another_asks_for_its_own_channel() {
        let calls: Arc<Mutex<Vec<(u32, u32)>>> = Arc::default();
        let daemon = zbus::blocking::connection::Builder::session()
            .unwrap()
            .name("org.freedesktop.Notifications")
            .unwrap()
            .serve_at(
                "/org/freedesktop/Notifications",
                Daemon {
                    calls: calls.clone(),
                },
            )
            .unwrap()
            .build()
            .unwrap();
        let (_desk, mut asks) = Desk::start(Words::default());
        std::thread::sleep(std::time::Duration::from_millis(500));
        notify("Olivia in #general", "one", 1, "m1");
        notify("Mo in #random", "other", 2, "m2");
        notify("Olivia in #general", "two", 3, "m1");
        notify("Nobody", "no key", 4, "");
        let asked = std::time::Instant::now();
        while calls.lock().unwrap().len() < 4 {
            assert!(asked.elapsed().as_secs() < 5, "never shown");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // The first is replaced by the third, and nothing else is.
        assert_eq!(*calls.lock().unwrap(), [(0, 7), (0, 8), (7, 7), (0, 9)]);
        daemon
            .emit_signal(
                None::<()>,
                "/org/freedesktop/Notifications",
                "org.freedesktop.Notifications",
                "ActionInvoked",
                &(7u32, "default"),
            )
            .unwrap();
        let asked = std::time::Instant::now();
        loop {
            match asks.try_recv() {
                Ok(ask) => {
                    assert_eq!(ask, Ask::Open(3), "the click is on what replaced it");
                    break;
                }
                Err(_) => {
                    assert!(asked.elapsed().as_secs() < 5, "the click was not heard");
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            }
        }
    }
}
