//! The desktop around the window: notifications of new messages.
//!
//! On Linux they go to whatever shows notifications, over D-Bus
//! (`org.freedesktop.Notifications`), from a thread of their own: a
//! notification daemon that does not answer holds up nobody. At most a few
//! wait; more than that while it is slow are left out. One that is clicked
//! opens its channel: another thread listens for that, and knows the last
//! [`REMEMBERED`] notifications by the number the window gave them.

use std::sync::OnceLock;
use std::sync::mpsc::{SyncSender, sync_channel};

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
struct Note {
    title: String,
    body: String,
    tag: u32,
}

/// How many notifications are known again when clicked.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const REMEMBERED: usize = 32;

/// The notifications shown: the daemon's number, and the window's.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn shown() -> &'static Mutex<std::collections::VecDeque<(u32, u32)>> {
    static SHOWN: OnceLock<Mutex<std::collections::VecDeque<(u32, u32)>>> = OnceLock::new();
    SHOWN.get_or_init(Mutex::default)
}

/// What the `notify` thread is asked to do on the session's bus.
enum Job {
    Note(Note),
    /// Show this folder in the file manager.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Folder(std::path::PathBuf),
}

fn sender() -> Option<&'static SyncSender<Job>> {
    static SENDER: OnceLock<Option<SyncSender<Job>>> = OnceLock::new();
    SENDER
        .get_or_init(|| {
            let (tx, rx) = sync_channel::<Job>(4);
            std::thread::Builder::new()
                .name("notify".into())
                .spawn(move || {
                    let mut bus = None;
                    while let Ok(job) = rx.recv() {
                        match job {
                            Job::Note(note) => show(&mut bus, &note),
                            Job::Folder(dir) => show_folder_now(&mut bus, &dir),
                        }
                    }
                })
                .ok()?;
            Some(tx)
        })
        .as_ref()
}

/// Shows a notification, if something on this desktop shows them; when
/// it is clicked, the window is asked to open `tag` ([`Ask::Open`]).
pub fn notify(title: &str, body: &str, tag: u32) {
    let cut = |s: &str, n: usize| {
        s.chars()
            .filter(|c| !c.is_control() || *c == '\n')
            .take(n)
            .collect::<String>()
    };
    if let Some(tx) = sender() {
        let _ = tx.try_send(Job::Note(Note {
            title: cut(title, 200),
            body: cut(body, 400),
            tag,
        }));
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
                let mut shown = shown().lock().unwrap_or_else(|e| e.into_inner());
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

#[cfg(not(target_os = "linux"))]
fn show(_: &mut Option<()>, _: &Note) {}

/// Asks the desktop's file manager to show `dir`
/// (`org.freedesktop.FileManager1.ShowFolders`), from the `notify`
/// thread: nothing is run, no shell, and a file manager that does not
/// answer holds up nobody. False where this desktop has no such thing to
/// ask, or the request was not taken (the queue of 4 is full).
pub fn show_folder(dir: &std::path::Path) -> bool {
    cfg!(target_os = "linux")
        && sender().is_some_and(|tx| tx.try_send(Job::Folder(dir.to_owned())).is_ok())
}

#[cfg(target_os = "linux")]
fn show_folder_now(bus: &mut Option<zbus::blocking::Connection>, dir: &std::path::Path) {
    if bus.is_none() {
        *bus = zbus::blocking::Connection::session().ok();
    }
    let Some(connection) = bus else { return };
    let uri = file_uri(dir);
    let sent = connection.call_method(
        Some("org.freedesktop.FileManager1"),
        "/org/freedesktop/FileManager1",
        Some("org.freedesktop.FileManager1"),
        "ShowFolders",
        &(vec![uri.as_str()], ""),
    );
    if let Err(e) = sent {
        log::info!(
            "the file manager was not asked to show {}: {e}",
            dir.display()
        );
    }
}

#[cfg(not(target_os = "linux"))]
fn show_folder_now(_: &mut Option<()>, _: &std::path::Path) {}

/// `file://` and the path, every byte but the unreserved ones and `/`
/// written as `%xx`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn file_uri(path: &std::path::Path) -> String {
    #[cfg(unix)]
    let bytes = {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes().to_vec()
    };
    #[cfg(not(unix))]
    let bytes = path.to_string_lossy().into_owned().into_bytes();
    let mut uri = String::from("file://");
    for b in bytes {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~') {
            uri.push(char::from(b));
        } else {
            uri.push_str(&format!("%{b:02X}"));
        }
    }
    uri
}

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
    struct Daemon;

    #[zbus::interface(name = "org.freedesktop.Notifications")]
    impl Daemon {
        #[allow(clippy::too_many_arguments)]
        fn notify(
            &self,
            _app: String,
            _replaces: u32,
            _icon: String,
            _summary: String,
            _body: String,
            actions: Vec<String>,
            _hints: HashMap<String, zbus::zvariant::OwnedValue>,
            _timeout: i32,
        ) -> u32 {
            assert_eq!(actions.first().map(String::as_str), Some("default"));
            7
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
        // A click on the icon shows the window.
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
                Ask::Show,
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
            .serve_at("/org/freedesktop/Notifications", Daemon)
            .unwrap()
            .build()
            .unwrap();
        let (_desk, mut asks) = Desk::start(Words::default());
        // The listener is up once it has said what it listens for.
        std::thread::sleep(std::time::Duration::from_millis(500));
        notify("Olivia in #general", "hello", 42);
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
}
