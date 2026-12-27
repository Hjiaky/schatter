//! The key as a Wayland desktop hands it on: the GlobalShortcuts portal
//! (`org.freedesktop.portal.GlobalShortcuts`). The desktop is told one
//! shortcut, asks the person the first time, and from then on says when the
//! key goes down (`Activated`) and up (`Deactivated`), whichever window is
//! in front. It chooses the key: what is asked for is a wish, and what it
//! took is shown in the settings.
//!
//! The session bus is everyone's who is logged in, so a signal counts only
//! if it comes from whoever owns the portal's name, for this session and
//! this shortcut. Everything the desktop says goes through one queue in the
//! order it was said, on one thread that waits for it.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use zbus::blocking::{Connection, MessageIterator};
use zbus::message::{Flags, Type};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::{AGAIN, BEAT, Shared, Standing};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const SHORTCUTS: &str = "org.freedesktop.portal.GlobalShortcuts";
const REQUEST: &str = "org.freedesktop.portal.Request";
/// What the desktop calls the key is shown, cut short.
const TRIGGER_MAX: usize = 60;
/// How long the session bus may take to let this program in. One that says
/// nothing would hold a thread for good each time the window is left.
const BUS_WITHIN: Duration = Duration::from_secs(10);

type Answer = HashMap<String, OwnedValue>;
type Bound = Vec<(String, HashMap<String, OwnedValue>)>;

/// The session bus, or an error once it took too long. (zbus waits for the
/// other side's greeting without end.)
fn session(bus: zbus::connection::Builder<'_>, within: Duration) -> zbus::Result<Connection> {
    let clock = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?;
    let bus = clock.block_on(async { tokio::time::timeout(within, bus.build()).await });
    match bus {
        Ok(bus) => Ok(bus?.into()),
        Err(_) => Err(std::io::Error::from(std::io::ErrorKind::TimedOut).into()),
    }
}

/// Whether this desktop has the portal, and something behind it: the
/// portal without a backend for it answers with an error.
pub fn there() -> bool {
    let version = || -> zbus::Result<u32> {
        let bus = session(zbus::connection::Builder::session()?, BUS_WITHIN)?;
        let reply = bus.call_method(
            Some(PORTAL),
            PATH,
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &(SHORTCUTS, "version"),
        )?;
        let version: OwnedValue = reply.body().deserialize()?;
        Ok(u32::try_from(version)?)
    };
    match version() {
        Ok(version) => version > 0,
        Err(e) => {
            log::info!("the desktop hands on no keys: {e}");
            false
        }
    }
}

/// Listens until the watch ends. The desktop's portal may be started anew
/// meanwhile: then it is asked again.
pub fn run(key: &str, shared: &Shared, stopped: &Receiver<()>) {
    loop {
        shared.stands(Standing::Asked);
        let end = listen(key, shared);
        shared.held(false);
        if shared.closed() {
            return;
        }
        if let Err(e) = &end {
            log::info!("the desktop does not hand on the key to talk: {e}");
        }
        match end {
            // It said no, or took the key back: asking on would only bring
            // its question again.
            Ok(End::Refused) => {
                shared.stands(Standing::Refused);
                return;
            }
            Ok(End::Gone) | Err(_) => {}
        }
        if stopped.recv_timeout(AGAIN) != Err(RecvTimeoutError::Timeout) {
            return;
        }
    }
}

enum End {
    Refused,
    /// The portal went away, or the bus.
    Gone,
}

fn listen(key: &str, shared: &Shared) -> zbus::Result<End> {
    let bus = session(zbus::connection::Builder::session()?, BUS_WITHIN)?;
    if !shared.keep(&bus) {
        return Ok(End::Gone);
    }
    // Whose program this is, for one the desktop did not start itself: it
    // remembers by that what the person allowed. Not every desktop asks.
    let none: HashMap<&str, Value<'_>> = HashMap::new();
    let _ = bus.call_method(
        Some(PORTAL),
        PATH,
        Some("org.freedesktop.host.portal.Registry"),
        "Register",
        &(crate::icon::APP_ID, &none),
    );
    let mut said = MessageIterator::from(&bus);
    for rule in [
        format!("type='signal',sender='{PORTAL}'"),
        format!(
            "type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg0='{PORTAL}'"
        ),
    ] {
        add_match(&bus, &rule)?;
    }
    let mut lock = Lock::ask(&bus)?;
    let owner: String = bus
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "GetNameOwner",
            &(PORTAL,),
        )?
        .body()
        .deserialize()?;

    let options = HashMap::from([
        ("handle_token", Value::from("schatter_session")),
        ("session_handle_token", Value::from("schatter_talk")),
    ]);
    let Some(made) = ask(
        &bus,
        &mut said,
        (&mut lock, shared),
        &owner,
        "CreateSession",
        &(options,),
    )?
    else {
        return Ok(End::Refused);
    };
    // The portal says it as text; an object's path is what it means.
    let session = made
        .get("session_handle")
        .and_then(|v| match &**v {
            Value::Str(s) => Some(s.as_str().to_owned()),
            Value::ObjectPath(p) => Some(p.as_str().to_owned()),
            _ => None,
        })
        .and_then(|s| OwnedObjectPath::try_from(s).ok())
        .ok_or_else(|| zbus::Error::Failure("no session".into()))?;

    // The key is in the shortcut's name: a desktop that remembers one asks
    // again for another, rather than holding on to the one before.
    let id = format!("talk-{key}");
    let shortcut = HashMap::from([
        (
            "description",
            Value::from(crate::ui::i18n::t("settings.voice.ptt")),
        ),
        ("preferred_trigger", Value::from(trigger(key))),
    ]);
    let options = HashMap::from([("handle_token", Value::from("schatter_bind"))]);
    let Some(bound) = ask(
        &bus,
        &mut said,
        (&mut lock, shared),
        &owner,
        "BindShortcuts",
        &(&session, vec![(id.as_str(), shortcut)], "", options),
    )?
    else {
        return Ok(End::Refused);
    };
    let Some(called) = given(&bound, &id) else {
        return Ok(End::Refused);
    };
    shared.stands(Standing::Heard(called));

    // Only while the bus is there to say that the key was let go.
    let _beating = Beating::start(shared.clone());
    for message in said {
        let message = message?;
        let from = |who: &str| message.header().sender().is_some_and(|s| s.as_str() == who);
        if lock.heard(&message, shared) {
            continue;
        }
        let header = message.header();
        if message.message_type() != Type::Signal {
            continue;
        }
        let member = header.member().map_or("", |m| m.as_str());
        match header.interface().map_or("", |i| i.as_str()) {
            SHORTCUTS if from(&owner) => {
                let body = message.body();
                let Ok((of, which, _, _)) =
                    body.deserialize::<(OwnedObjectPath, String, u64, HashMap<String, Value<'_>>)>(
                    )
                else {
                    continue;
                };
                if of != session || which != id {
                    continue;
                }
                match member {
                    "Activated" => shared.held(!shared.is_locked()),
                    "Deactivated" => shared.held(false),
                    _ => {}
                }
            }
            "org.freedesktop.portal.Session"
                if from(&owner)
                    && member == "Closed"
                    && header.path().is_some_and(|p| *p == *session) =>
            {
                return Ok(End::Refused);
            }
            "org.freedesktop.DBus"
                if member == "NameOwnerChanged" && from("org.freedesktop.DBus") =>
            {
                let body = message.body();
                if body
                    .deserialize::<(&str, &str, &str)>()
                    .is_ok_and(|(name, _, _)| name == PORTAL)
                {
                    return Ok(End::Gone);
                }
            }
            _ => {}
        }
    }
    Ok(End::Gone)
}

/// Says on that the key is held, for as long as it is, from a thread of its
/// own: the one that listens waits for the desktop. It ends with this.
struct Beating {
    _end: std::sync::mpsc::Sender<()>,
}

impl Beating {
    fn start(shared: Shared) -> Self {
        let (end, ended) = std::sync::mpsc::channel::<()>();
        let _ = std::thread::Builder::new()
            .name("talk-beat".into())
            .spawn(move || {
                while ended.recv_timeout(BEAT / 2) == Err(RecvTimeoutError::Timeout) {
                    shared.beat();
                }
            });
        Self { _end: end }
    }
}

fn add_match(bus: &Connection, rule: &str) -> zbus::Result<()> {
    bus.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "AddMatch",
        &(rule,),
    )
    .map(|_| ())
}

/// Asks the portal for something it answers later, on an object of its own
/// for this one question. `None`: the person, or the desktop, said no.
fn ask<B: serde::Serialize + zbus::zvariant::DynamicType>(
    bus: &Connection,
    said: &mut MessageIterator,
    (lock, shared): (&mut Lock, &Shared),
    owner: &str,
    method: &str,
    body: &B,
) -> zbus::Result<Option<Answer>> {
    let question: OwnedObjectPath = bus
        .call_method(Some(PORTAL), PATH, Some(SHORTCUTS), method, body)?
        .body()
        .deserialize()?;
    // The answer may have come before the question's name: both are in the
    // queue, which holds everything said since the connection was made.
    for message in said {
        let message = message?;
        // The person may take their time over it, and lock the screen.
        if lock.heard(&message, shared) {
            continue;
        }
        let header = message.header();
        if message.message_type() == Type::Signal
            && header.interface().is_some_and(|i| i == REQUEST)
            && header.member().is_some_and(|m| m == "Response")
            && header.path().is_some_and(|p| *p == *question)
            && header.sender().is_some_and(|s| s.as_str() == owner)
        {
            let (code, answer): (u32, Answer) = message.body().deserialize()?;
            return Ok((code == 0).then_some(answer));
        }
    }
    Err(zbus::Error::Failure("the bus went away".into()))
}

/// What the desktop calls the key it gave the shortcut, `Some(None)` where
/// it does not say; `None` where it gave it none.
fn given(bound: &Answer, id: &str) -> Option<Option<String>> {
    let list = bound
        .get("shortcuts")
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| Bound::try_from(v).ok())?;
    let (_, about) = list.into_iter().find(|(name, _)| name == id)?;
    let called = about
        .get("trigger_description")
        .and_then(|v| <&str>::try_from(v).ok())
        .map(|s| crate::toast::bounded(&s.replace('\n', " "), TRIGGER_MAX));
    match called {
        // Known, and without a key: the person left it empty.
        Some(called) if called.trim().is_empty() => None,
        called => Some(called),
    }
}

/// A key as the portal is asked for it: by the names of xkbcommon
/// (the XDG shortcuts specification).
pub fn trigger(key: &str) -> String {
    let mut chars = key.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        // On the layouts that have these alone they wait for a letter.
        match c {
            '^' => return "dead_circumflex".into(),
            '´' => return "dead_acute".into(),
            _ => {}
        }
        let sym = xkeysym::Keysym::from_char(c);
        return match sym.name() {
            Some(name) => name.trim_start_matches("XK_").to_owned(),
            None => format!("U{:04X}", u32::from(c)),
        };
    }
    match key {
        "space" => "space",
        "enter" => "Return",
        "backspace" => "BackSpace",
        "tab" => "Tab",
        "escape" => "Escape",
        "delete" => "Delete",
        "insert" => "Insert",
        "home" => "Home",
        "end" => "End",
        "left" => "Left",
        "right" => "Right",
        "up" => "Up",
        "down" => "Down",
        "pageup" => "Page_Up",
        "pagedown" => "Page_Down",
        "capslock" => "Caps_Lock",
        "shiftleft" => "Shift_L",
        "shiftright" => "Shift_R",
        "controlleft" => "Control_L",
        "controlright" => "Control_R",
        "altleft" => "Alt_L",
        "altright" => "Alt_R",
        "superleft" => "Super_L",
        "superright" => "Super_R",
        // F1 to F35.
        f => return f.to_uppercase(),
    }
    .into()
}

// ------------------------------------------------- the lock of the screen

/// Every desktop says it under a name of its own (`org.freedesktop.`,
/// `org.gnome.`, `org.cinnamon.ScreenSaver`, …), and by the same signal.
const LOCK_RULE: &str = "type='signal',member='ActiveChanged'";

/// Who can be asked whether the screen is locked already, each on the path
/// its name spells.
const LOCKERS: [&str; 5] = [
    "org.freedesktop.ScreenSaver",
    "org.gnome.ScreenSaver",
    "org.cinnamon.ScreenSaver",
    "org.mate.ScreenSaver",
    "org.xfce.ScreenSaver",
];

/// What a bus says of the lock of the screen: its signals from here on, and
/// how it stood before anyone listened, which is asked once.
struct Lock {
    /// The questions that wait for their answers.
    asked: Vec<std::num::NonZeroU32>,
}

impl Lock {
    /// Listens first and asks then, so that nothing falls between the two.
    /// The answers come like all else, through the queue of the connection.
    fn ask(bus: &Connection) -> zbus::Result<Self> {
        add_match(bus, LOCK_RULE)?;
        let mut asked = Vec::new();
        for name in LOCKERS {
            let question =
                zbus::Message::method_call(format!("/{}", name.replace('.', "/")), "GetActive")?
                    .destination(name)?
                    .interface(name)?
                    // A desktop's locker that does not run is not started.
                    .with_flags(Flags::NoAutoStart)?
                    .build(&())?;
            asked.push(question.primary_header().serial_num());
            bus.send(&question)?;
        }
        Ok(Self { asked })
    }

    /// Whether a message was about the lock; if so it is noted. A signal is
    /// newer than any answer that comes after it: those count no more.
    fn heard(&mut self, message: &zbus::Message, shared: &Shared) -> bool {
        let header = message.header();
        if let Some(to) = header.reply_serial()
            && let Some(at) = self.asked.iter().position(|serial| *serial == to)
        {
            self.asked.swap_remove(at);
            if message.message_type() == Type::MethodReturn
                && message.body().deserialize::<bool>().unwrap_or_default()
            {
                shared.lock(true);
            }
            return true;
        }
        let is = message.message_type() == Type::Signal
            && header.member().is_some_and(|m| m == "ActiveChanged")
            && header
                .interface()
                .is_some_and(|i| i.as_str().ends_with(".ScreenSaver"));
        if is && let Ok(active) = message.body().deserialize::<bool>() {
            self.asked.clear();
            shared.lock(active);
        }
        is
    }
}

/// Listens for the lock of the screen beside a key that is looked at, for
/// as long as its watch runs. Without a session bus nobody says it; the
/// key's own state is true there too.
pub fn watch_the_lock(shared: Shared) {
    let listen = move || -> zbus::Result<()> {
        let bus = session(zbus::connection::Builder::session()?, BUS_WITHIN)?;
        if !shared.keep(&bus) {
            return Ok(());
        }
        let said = MessageIterator::from(&bus);
        let mut lock = Lock::ask(&bus)?;
        for message in said {
            lock.heard(&message?, &shared);
        }
        Ok(())
    };
    let _ = std::thread::Builder::new()
        .name("talk-lock".into())
        .spawn(move || {
            let _ = listen();
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bus_that_says_nothing_is_not_waited_for_without_end() {
        use std::io::Read;
        let path = std::env::temp_dir().join(format!("schatter-silent-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let silent = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let address = format!("unix:path={}", path.display());
        let began = std::time::Instant::now();
        let bus = zbus::connection::Builder::address(address.as_str()).unwrap();
        assert!(session(bus, Duration::from_millis(300)).is_err());
        assert!(began.elapsed() < Duration::from_secs(5));
        // And it is let go of: the bus sees the end of it.
        let (mut there, _) = silent.accept().unwrap();
        there
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut said = Vec::new();
        there.read_to_end(&mut said).expect("the way stays open");
        assert!(!said.is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_key_is_asked_for_by_the_name_desktops_know() {
        for (key, name) in [
            ("`", "grave"),
            ("^", "dead_circumflex"),
            ("´", "dead_acute"),
            ("a", "a"),
            ("7", "7"),
            ("ö", "odiaeresis"),
            ("ß", "ssharp"),
            ("+", "plus"),
            ("-", "minus"),
            ("space", "space"),
            ("f8", "F8"),
            ("f24", "F24"),
            ("controlleft", "Control_L"),
            ("pagedown", "Page_Down"),
        ] {
            assert_eq!(trigger(key), name, "{key}");
        }
    }

    #[test]
    fn what_the_desktop_gave_is_read_whatever_it_says() {
        let about = |called: Option<&str>| -> HashMap<String, Value<'static>> {
            called
                .map(|c| ("trigger_description".to_owned(), Value::from(c.to_owned())))
                .into_iter()
                .collect()
        };
        let answer = |list: Vec<(String, HashMap<String, Value<'static>>)>| -> Answer {
            HashMap::from([(
                "shortcuts".to_owned(),
                Value::from(list).try_to_owned().unwrap(),
            )])
        };
        let one = |called| answer(vec![("talk-f8".to_owned(), about(called))]);
        assert_eq!(given(&one(Some("F8")), "talk-f8"), Some(Some("F8".into())));
        assert_eq!(given(&one(None), "talk-f8"), Some(None));
        assert_eq!(given(&one(Some("  ")), "talk-f8"), None, "no key");
        assert_eq!(given(&one(Some("F8")), "talk-f9"), None, "another's");
        assert_eq!(given(&answer(vec![]), "talk-f8"), None);
        assert_eq!(given(&Answer::new(), "talk-f8"), None);
        let odd = Answer::from([(
            "shortcuts".to_owned(),
            Value::from(7u32).try_to_owned().unwrap(),
        )]);
        assert_eq!(given(&odd, "talk-f8"), None);
        let long = given(&one(Some(&"x\n".repeat(500))), "talk-f8")
            .unwrap()
            .unwrap();
        assert!(long.chars().count() <= TRIGGER_MAX && !long.contains('\n'));
    }
}
