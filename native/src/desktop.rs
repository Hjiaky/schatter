//! The desktop around the window: notifications of new messages.
//!
//! On Linux they go to whatever shows notifications, over D-Bus
//! (`org.freedesktop.Notifications`), from a thread of their own: a
//! notification daemon that does not answer holds up nobody. At most a few
//! wait; more than that while it is slow are left out.

use std::sync::OnceLock;
use std::sync::mpsc::{SyncSender, sync_channel};

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
struct Note {
    title: String,
    body: String,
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

/// Shows a notification, if something on this desktop shows them.
pub fn notify(title: &str, body: &str) {
    let cut = |s: &str, n: usize| {
        s.chars()
            .filter(|c| !c.is_control() || *c == '\n')
            .take(n)
            .collect::<String>()
    };
    if let Some(tx) = sender() {
        let _ = tx.try_send(Note {
            title: cut(title, 200),
            body: cut(body, 400),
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
    let sent = connection.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        &(
            "Schatter",
            0u32,
            "",
            note.title.as_str(),
            note.body.as_str(),
            Vec::<&str>::new(),
            hints,
            -1i32,
        ),
    );
    if sent.is_err() {
        // The session's bus went away; it is looked for again next time.
        *bus = None;
    }
}

#[cfg(not(target_os = "linux"))]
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
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub enum Ask {
    Show,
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
        let state = match self.voice {
            Voice::Off => &self.words.off,
            Voice::Live => &self.words.live,
            Voice::Muted => &self.words.muted,
            Voice::Deaf => &self.words.deaf,
        };
        format!("Schatter: {state}")
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![icon(self.voice, self.unread)]
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.asks.send(Ask::Show);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        let item = |label: &str, ask: Ask, enabled: bool| -> ksni::MenuItem<Self> {
            ksni::menu::StandardItem {
                label: label.to_owned(),
                enabled,
                activate: Box::new(move |tray: &mut Self| {
                    let _ = tray.asks.send(ask);
                }),
                ..Default::default()
            }
            .into()
        };
        let in_voice = self.voice != Voice::Off;
        vec![
            item(&self.words.show, Ask::Show, true),
            item(&self.words.mute, Ask::Mute, in_voice),
            item(&self.words.deafen, Ask::Deafen, in_voice),
            item(&self.words.leave, Ask::Leave, in_voice),
            ksni::MenuItem::Separator,
            item(&self.words.quit, Ask::Quit, true),
        ]
    }
}

/// The tray's picture: the mark's discs on its ink, in the accent while in
/// voice and in danger's hue while muted, with a dot for mentions. ARGB,
/// 32 × 32.
#[cfg(target_os = "linux")]
fn icon(voice: Voice, unread: bool) -> ksni::Icon {
    let ink = [0xff, 0x1b, 0x1a, 0x17];
    let disc = match voice {
        Voice::Off => [0xff, 0xe7, 0xe2, 0xd7],
        Voice::Live => [0xff, 0x9f, 0xc8, 0x7e],
        Voice::Muted | Voice::Deaf => [0xff, 0xe0, 0x6c, 0x55],
    };
    let mut data = Vec::with_capacity(32 * 32 * 4);
    let inside =
        |x: i32, y: i32, cx: i32, cy: i32, r: i32| (x - cx).pow(2) + (y - cy).pow(2) <= r * r;
    for y in 0..32i32 {
        for x in 0..32i32 {
            let px = if unread && inside(x, y, 26, 6, 5) {
                [0xff, 0xa3, 0xb8, 0x8f]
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
    ksni::Icon {
        width: 32,
        height: 32,
        data,
    }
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
        #[cfg(not(target_os = "linux"))]
        let _ = words;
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
                #[cfg(target_os = "linux")]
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
        #[cfg(target_os = "linux")]
        return self.tray.is_some();
        #[cfg(not(target_os = "linux"))]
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
    }

    /// Takes these keys for mute and deafen (`ctrl+alt+KeyM`, as
    /// `global-hotkey` reads them), in place of the ones before. Returns
    /// the ones that could not be taken.
    pub fn keys(&mut self, mute: Option<&str>, deafen: Option<&str>) -> Vec<String> {
        let Some(manager) = &self.keys else {
            return mute.into_iter().chain(deafen).map(str::to_owned).collect();
        };
        let mut registered = self.registered.lock().unwrap_or_else(|e| e.into_inner());
        for (_, (key, _)) in registered.drain() {
            let _ = manager.unregister(key);
        }
        let mut refused = Vec::new();
        for (text, ask) in [(mute, Ask::Mute), (deafen, Ask::Deafen)] {
            let Some(text) = text else { continue };
            match text.parse::<HotKey>() {
                Ok(key) if manager.register(key).is_ok() => {
                    registered.insert(key.id(), (key, ask));
                }
                _ => refused.push(text.to_owned()),
            }
        }
        refused
    }
}

/// A key pressed in the window as `global-hotkey` names it, if it is one
/// that may work in other programs: with Ctrl, Alt or Super, or a key of
/// F1 to F24 (as the web client's desktop app takes them).
pub fn global_name(keystroke: &gpui::Keystroke) -> Option<String> {
    let key = keystroke.key.as_str();
    let code = match key {
        k if k.len() == 1 && k.chars().all(|c| c.is_ascii_alphabetic()) => {
            format!("Key{}", k.to_ascii_uppercase())
        }
        k if k.len() == 1 && k.chars().all(|c| c.is_ascii_digit()) => format!("Digit{k}"),
        k if k.starts_with('f') && k[1..].parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)) => {
            k.to_ascii_uppercase()
        }
        "space" => "Space".into(),
        _ => return None,
    };
    let m = &keystroke.modifiers;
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
