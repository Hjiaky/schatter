//! The desktop around the window: a tray icon that shows whether the
//! microphone is muted, and a key that mutes while another program has the
//! focus. GPUI has neither, so this is where other crates come in:
//!
//! - the tray is a StatusNotifierItem on D-Bus (`ksni`), which is what
//!   KDE, and GNOME with an extension, show. Windows would need another
//!   crate behind the same few lines.
//! - the key is grabbed from the X server (`global-hotkey`). Under Wayland
//!   there is nothing to grab: a compositor hands out global keys through
//!   the GlobalShortcuts portal, which this does not speak.
//!
//! Both run on threads of their own and only say "toggle" to the window.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use ksni::blocking::TrayMethods;

pub struct Desk {
    toggles: Arc<AtomicU32>,
    seen: AtomicU32,
    tray: Result<ksni::blocking::Handle<Tray>, String>,
    key: Result<GlobalHotKeyManager, String>,
}

struct Tray {
    muted: bool,
    toggles: Arc<AtomicU32>,
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "schatter-spike".into()
    }
    fn title(&self) -> String {
        if self.muted {
            "Schatter (muted)"
        } else {
            "Schatter"
        }
        .into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        // A disc, drawn here: green in voice, red when muted. ARGB, 32 × 32.
        let (r, g, b) = if self.muted {
            (0xd9, 0x53, 0x4f)
        } else {
            (0x4c, 0xaf, 0x6a)
        };
        let mut data = Vec::with_capacity(32 * 32 * 4);
        for y in 0..32i32 {
            for x in 0..32i32 {
                let inside = (x - 16).pow(2) + (y - 16).pow(2) <= 14 * 14;
                data.extend(if inside {
                    [0xff, r, g, b]
                } else {
                    [0, 0, 0, 0]
                });
            }
        }
        vec![ksni::Icon {
            width: 32,
            height: 32,
            data,
        }]
    }
    /// A click on the icon.
    fn activate(&mut self, _x: i32, _y: i32) {
        self.toggles.fetch_add(1, Ordering::Relaxed);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        vec![
            ksni::menu::StandardItem {
                label: if self.muted { "Unmute" } else { "Mute" }.into(),
                activate: Box::new(|tray: &mut Self| {
                    tray.toggles.fetch_add(1, Ordering::Relaxed);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

impl Desk {
    pub fn start() -> Self {
        let toggles = Arc::new(AtomicU32::new(0));
        let tray = Tray {
            muted: false,
            toggles: toggles.clone(),
        }
        .spawn()
        .map_err(|e| e.to_string());
        let key = GlobalHotKeyManager::new()
            .and_then(|manager| {
                let key = HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyM);
                manager.register(key).map(|()| manager)
            })
            .map_err(|e| e.to_string());
        Self {
            toggles,
            seen: AtomicU32::new(0),
            tray,
            key,
        }
    }

    /// Shows the state in the tray.
    pub fn show(&self, muted: bool) {
        if let Ok(tray) = &self.tray {
            tray.update(|tray| tray.muted = muted);
        }
    }

    /// How often mute was toggled from outside the window since the last
    /// call: by the global key, or by the tray.
    pub fn take_presses(&self) -> u32 {
        while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
            if event.state == HotKeyState::Pressed {
                self.toggles.fetch_add(1, Ordering::Relaxed);
            }
        }
        let taken = self.toggles.swap(0, Ordering::Relaxed);
        self.seen.fetch_add(taken, Ordering::Relaxed);
        taken
    }

    pub fn presses(&self) -> u32 {
        self.seen.load(Ordering::Relaxed)
    }

    pub fn status(&self) -> String {
        let say = |what: &str, r: Result<(), &String>| match r {
            Ok(()) => format!("{what}: up"),
            Err(why) => format!("{what}: not available ({why})"),
        };
        format!(
            "{}\n{}",
            say("tray icon", self.tray.as_ref().map(|_| ())),
            say("global key (Ctrl+Shift+M)", self.key.as_ref().map(|_| ())),
        )
    }
}
