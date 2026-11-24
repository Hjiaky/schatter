//! The desktop around the window: notifications of new messages.
//!
//! On Linux they go to whatever shows notifications, over D-Bus
//! (`org.freedesktop.Notifications`), from a thread of their own: a
//! notification daemon that does not answer holds up nobody. At most a few
//! wait; more than that while it is slow are left out.

use std::sync::OnceLock;
use std::sync::mpsc::{SyncSender, sync_channel};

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
