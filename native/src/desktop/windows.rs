//! Windows: what the desktop app (Electron) does there, in the same
//! places.
//!
//! * **Toasts**, shown by Windows' own notifications
//!   (`Windows.UI.Notifications`) under the program's identity, an
//!   `AppUserModelID` that `register` gives the process and names in the
//!   registry, so that every toast shows "Schatter" and the mark above it,
//!   as Electron's do for the desktop app. A click on one raises the
//!   window and opens its channel ([`Ask::Open`]), while the program
//!   runs, as in Electron. What a toast says is cut and written as XML
//!   text by `crate::toast`, which has the tests.
//! * **The tray**, Rune's: an icon in the notification area
//!   (`Shell_NotifyIcon`), a click on it shows or hides the window, the
//!   menu has what Electron's has. With it, closing the window keeps the
//!   program running (`ui.rs`, `close_asked`).
//!
//! None of this has run on a Windows desktop (`docs/ARCHITECTURE.md` →
//! Known gaps); the tests below run on the Windows CI job, and what they
//! cannot see is listed in `native/RELEASE.md`.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::Mutex;

use tokio::sync::mpsc::UnboundedSender;
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::core::{HSTRING, IInspectable, Ref};

use super::{
    Ask, ICON_SIDE, Line, Note, REMEMBERED, Voice, Words, ask_from_id, ask_id, icon_rgba, menu,
    toast_tag, tooltip,
};
use crate::toast::{APP_NAME, APP_USER_MODEL_ID, toast_xml};

/// Where the tray and the toasts say what was asked: the window's side
/// of [`Desk::start`](super::Desk::start). A toast's click comes on a
/// thread of Windows' own.
static ASKS: Mutex<Option<UnboundedSender<Ask>>> = Mutex::new(None);

/// The toasts shown last, kept so that their click is still heard (a
/// toast whose object is gone no longer calls anyone). The oldest goes
/// first.
static KEPT: Mutex<VecDeque<ToastNotification>> = Mutex::new(VecDeque::new());

fn ask(ask: Ask) {
    let asks = ASKS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(asks) = asks.as_ref() {
        let _ = asks.send(ask);
    }
}

/// From now on, a click on a toast says [`Ask::Open`] to `asks`.
pub fn listen_for_clicks(asks: UnboundedSender<Ask>) {
    *ASKS.lock().unwrap_or_else(|e| e.into_inner()) = Some(asks);
}

/// Gives this process its identity and tells Windows who that is: the
/// taskbar groups the windows under it, and toasts name it. Done first
/// thing in `main`, before a window opens; nothing here is needed to run,
/// so a failure is said and the program goes on (toasts then go unshown).
///
/// What Windows reads is `HKCU\Software\Classes\AppUserModelId\<id>`: the
/// name shown above each toast, and the picture beside it, which has to be
/// a file (`toast-icon.png` in `dir`, where the program keeps what is its).
/// Only a change is written.
pub fn register(dir: &Path) {
    // SAFETY: the string outlives the call, which copies it.
    if let Err(e) =
        unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(APP_USER_MODEL_ID)) }
    {
        log::warn!("no identity for the taskbar and the toasts: {e}");
    }
    if let Err(why) = register_toasts(dir) {
        log::warn!("toasts are not registered: {why}");
    }
}

fn register_toasts(dir: &Path) -> Result<(), String> {
    let icon = dir.join("toast-icon.png");
    if std::fs::read(&icon).ok().as_deref() != Some(crate::icon::png()) {
        std::fs::write(&icon, crate::icon::png())
            .map_err(|e| format!("{}: {e}", icon.display()))?;
    }
    let path = format!("Software\\Classes\\AppUserModelId\\{APP_USER_MODEL_ID}");
    let key = windows_registry::CURRENT_USER
        .create(path)
        .map_err(|e| format!("the registry: {e}"))?;
    let icon = icon.to_string_lossy().into_owned();
    for (name, value) in [("DisplayName", APP_NAME), ("IconUri", icon.as_str())] {
        if key.get_string(name).ok().as_deref() != Some(value) {
            key.set_string(name, value)
                .map_err(|e| format!("{name}: {e}"))?;
        }
    }
    Ok(())
}

/// Windows' runtime for the toasts: the process's multithreaded apartment,
/// kept for as long as the process runs. A thread that joined the apartment
/// itself would take it down with it when it ends, and with it what the
/// `windows` crate keeps of the runtime for every thread (the XML
/// document's factory): the next toast, from another thread, then reads
/// freed memory. A thread that something else made a single-threaded
/// apartment of stays one; the calls are tried all the same.
fn runtime() {
    use std::sync::OnceLock;
    static APARTMENT: OnceLock<()> = OnceLock::new();
    APARTMENT.get_or_init(|| {
        // SAFETY: no arguments; the usage it takes is kept for the process.
        if let Err(e) = unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() } {
            log::info!("Windows' runtime: {e}");
        }
    });
}

/// Shows a notification as a toast; when it is clicked, the window is
/// asked to open its channel. Nothing is shown where Windows takes no
/// toasts (Focus Assist and the person's settings hold them back by
/// themselves).
pub fn post(note: &Note) {
    if let Err(e) = show(
        &toast_xml(&note.title, &note.body),
        note.tag,
        &note.replaces,
    ) {
        log::info!("a toast was not shown: {e}");
    }
}

fn show(xml: &str, tag: u32, replaces: &str) -> windows::core::Result<()> {
    runtime();
    let toast = made(xml)?;
    // A toast with the tag and group of one shown before takes its place,
    // on the screen and in the action center.
    if !replaces.is_empty() {
        toast.SetTag(&HSTRING::from(toast_tag(replaces)))?;
        toast.SetGroup(&HSTRING::from("schatter"))?;
    }
    toast.Activated(&TypedEventHandler::new(
        move |_: Ref<ToastNotification>, _: Ref<IInspectable>| {
            ask(Ask::Open(tag));
            Ok(())
        },
    ))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_USER_MODEL_ID))?
        .Show(&toast)?;
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if kept.len() >= REMEMBERED {
        kept.pop_front();
    }
    kept.push_back(toast);
    Ok(())
}

/// The toast this XML makes; the XML is read by Windows' own parser, which
/// refuses what is not well formed.
fn made(xml: &str) -> windows::core::Result<ToastNotification> {
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(xml))?;
    ToastNotification::CreateToastNotification(&doc)
}

/// The tray's icon, in Windows' notification area.
pub struct Tray {
    tray: rune::Tray,
    /// What the icon shows now: the picture and the words.
    shown: Mutex<(Voice, bool, Words)>,
}

impl Tray {
    pub fn new(words: &Words, asks: UnboundedSender<Ask>) -> Result<Self, String> {
        let spec = rune::TraySpec::new("schatter", APP_NAME, picture(Voice::Off, false))
            .tooltip(tooltip(words, Voice::Off))
            .menu(items(words, Voice::Off));
        let tray = rune::Tray::new(spec, move |event| match event {
            // As Electron's: a click shows the window, or puts it away.
            rune::TrayEvent::Activate { .. } => {
                let _ = asks.send(Ask::Toggle);
            }
            rune::TrayEvent::Menu(id) => {
                if let Some(wanted) = ask_from_id(&id) {
                    let _ = asks.send(wanted);
                }
            }
            _ => {}
        })
        .map_err(|e| e.to_string())?;
        Ok(Self {
            tray,
            shown: Mutex::new((Voice::Off, false, words.clone())),
        })
    }

    /// Shows how the person is in voice, and whether mentions wait: only
    /// what changed is handed to Windows.
    pub fn show(&self, voice: Voice, unread: bool, words: &Words) {
        let mut shown = self.shown.lock().unwrap_or_else(|e| e.into_inner());
        if (shown.0, shown.1) != (voice, unread)
            && let Err(e) = self.tray.set_icon(picture(voice, unread))
        {
            log::info!("the tray's icon was not changed: {e}");
        }
        if shown.0 != voice || shown.2 != *words {
            self.tray.set_tooltip(tooltip(words, voice));
            self.tray.set_menu(items(words, voice));
        }
        *shown = (voice, unread, words.clone());
    }
}

fn picture(voice: Voice, unread: bool) -> rune::TrayIcon {
    rune::TrayIcon::rgba(ICON_SIDE, ICON_SIDE, icon_rgba(voice, unread))
}

/// The menu as Rune's tray takes it.
fn items(words: &Words, voice: Voice) -> Vec<rune::TrayItem> {
    menu(words, voice)
        .into_iter()
        .map(|line| match line {
            Line::Separator => rune::TrayItem::Separator,
            Line::Item {
                label,
                ask,
                enabled,
            } => rune::TrayItem::action(ask_id(ask), label).enabled(enabled),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Wine has no class for Windows' XML parser (the class is not
    /// registered there); every Windows has it. Only that one refusal
    /// skips a test.
    fn no_parser() -> bool {
        const NOT_REGISTERED: i32 = 0x8004_0154_u32 as i32;
        match XmlDocument::new() {
            Err(e) if e.code().0 == NOT_REGISTERED => {
                eprintln!("SKIPPED: Windows' XML parser is not here (Wine)");
                true
            }
            _ => false,
        }
    }

    /// What Windows' own XML parser makes of a toast: every text of the
    /// toast is one `<text>`, whatever was written in it, and nothing else
    /// appeared (no picture, no button, no link) for markup in a message.
    #[test]
    fn windows_reads_hostile_text_as_text() {
        runtime();
        if no_parser() {
            return;
        }
        let hostile = [
            "</text><image src=\"file:///c:/secret.png\"/><text>",
            "</binding></visual><actions><action content=\"Go\" arguments=\"x\" activationType=\"protocol\"/></actions><toast>",
            "<![CDATA[ x ]]> & &amp; &#x41; &lt; ' \"",
            "<?xml version=\"1.0\"?><!DOCTYPE x [<!ENTITY e \"y\">]>&e;",
        ];
        for text in hostile {
            let xml = toast_xml(text, text);
            let doc = XmlDocument::new().unwrap();
            doc.LoadXml(&HSTRING::from(&xml)).unwrap();
            let count = |tag: &str| {
                doc.GetElementsByTagName(&HSTRING::from(tag))
                    .unwrap()
                    .Length()
                    .unwrap()
            };
            assert_eq!(count("text"), 2, "{xml}");
            for other in ["image", "actions", "action", "input", "audio", "group"] {
                assert_eq!(count(other), 0, "{other} in {xml}");
            }
            let texts = doc.GetElementsByTagName(&HSTRING::from("text")).unwrap();
            for i in 0..2 {
                let got = texts.Item(i).unwrap().InnerText().unwrap().to_string();
                assert_eq!(got, text, "{xml}");
            }
            // And a toast can be made of it.
            assert!(made(&xml).is_ok(), "{xml}");
        }
    }

    /// A toast is made on a thread after the thread of the one before
    /// has ended, as the program's toasts come from whichever thread: the
    /// runtime the first one started is still there for the second.
    #[test]
    fn a_toast_is_made_after_the_thread_of_the_last_one_ended() {
        for _ in 0..3 {
            let ok = std::thread::spawn(|| {
                runtime();
                if no_parser() {
                    return true;
                }
                made(&toast_xml("a", "b")).is_ok()
            })
            .join()
            .expect("the thread did not end the program");
            assert!(ok);
        }
    }

    /// Windows takes every length the program may write, with the
    /// characters that are longest escaped.
    #[test]
    fn windows_takes_the_longest_toast() {
        runtime();
        if no_parser() {
            return;
        }
        let long = "<&\"'>".repeat(1000);
        assert!(made(&toast_xml(&long, &long)).is_ok());
        assert!(made(&toast_xml("", "")).is_ok());
    }

    /// The identity is written where Windows reads it, once. Writes the
    /// current user's registry, as the program does at every start: for
    /// the Windows CI job, and for a person who has the program.
    #[test]
    #[ignore = "writes HKCU\\Software\\Classes\\AppUserModelId: the Windows CI job runs it"]
    fn the_identity_is_registered_with_a_name_and_a_picture() {
        let dir = std::env::temp_dir().join(format!("schatter-toast-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        register(&dir);
        register(&dir);
        let key = windows_registry::CURRENT_USER
            .open(format!(
                "Software\\Classes\\AppUserModelId\\{APP_USER_MODEL_ID}"
            ))
            .expect("the identity's key");
        assert_eq!(key.get_string("DisplayName").unwrap(), APP_NAME);
        let icon = key.get_string("IconUri").unwrap();
        assert_eq!(std::fs::read(&icon).unwrap(), crate::icon::png());
        assert!(icon.starts_with(dir.to_str().unwrap()), "{icon}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A toast is handed to Windows under the identity. Whether it is
    /// *shown* is Windows' own choice (Focus Assist, the person's
    /// settings, a runner with no one at it): what is checked is that
    /// Windows takes it, and what it answers is printed.
    #[test]
    #[ignore = "needs Windows' notification service: the Windows CI job runs it"]
    fn a_toast_is_handed_to_windows() {
        let dir = std::env::temp_dir().join(format!("schatter-toast-show-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        register(&dir);
        let (asks, _heard) = tokio::sync::mpsc::unbounded_channel();
        listen_for_clicks(asks);
        let xml = toast_xml(
            "Olivia in #general",
            "</text><image src=\"x\"/> hello & <b>bye</b>",
        );
        let shown = show(&xml, 7, "a key");
        println!("Windows answered: {shown:?}");
        assert!(shown.is_ok(), "{shown:?}");
        assert_eq!(KEPT.lock().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The tray takes its icon and menu, and every change of them. A
    /// runner may have no notification area: then it says so, and the
    /// program runs without a tray as it does there.
    #[test]
    #[ignore = "needs Windows' notification area: the Windows CI job runs it"]
    fn the_tray_takes_its_icon_and_menu() {
        let words = Words {
            show: "Show".into(),
            mute: "Mute".into(),
            deafen: "Deafen".into(),
            leave: "Leave".into(),
            quit: "Quit".into(),
            ..Words::default()
        };
        let (asks, _heard) = tokio::sync::mpsc::unbounded_channel();
        let tray = match Tray::new(&words, asks) {
            Ok(tray) => tray,
            Err(e) => {
                println!("NO TRAY: {e}");
                return;
            }
        };
        for voice in [Voice::Live, Voice::Muted, Voice::Deaf, Voice::Off] {
            for unread in [false, true] {
                tray.show(voice, unread, &words);
            }
        }
        let german = Words {
            quit: "Beenden".into(),
            ..words
        };
        tray.show(Voice::Off, false, &german);
        println!("the tray took every change");
    }
}
