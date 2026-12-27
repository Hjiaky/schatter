//! A bus of its own with a Secret Service on it, for the tests: as much of
//! one as `linux.rs` speaks with, and one that can be locked, silent, gone
//! or lying.

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use zbus::blocking::connection::Builder;
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::Type;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zeroize::Zeroizing;

use super::{AT, DH, ITEM, Mine, NAME, PROMPT, Secret, SecretService, cbc, uncbc};

/// How it behaves.
#[derive(Clone)]
pub struct Way {
    pub locked: bool,
    /// The person closes the question instead of answering it.
    pub dismissed: bool,
    /// How often they were asked.
    pub asked: usize,
    /// How often it made a collection.
    pub made: usize,
    /// It says nothing of what is in a locked collection.
    pub hides: bool,
    /// It has the encrypted way.
    pub wraps: bool,
    /// What it calls the default collection.
    pub alias: String,
    /// It gives this for every key.
    pub lies: Option<Vec<u8>>,
    /// It answers every question with a number.
    pub nonsense: bool,
    /// It answers none.
    pub silent: bool,
    /// It says it kept a key and did not.
    pub forgets: bool,
}

const HOME: &str = "/org/freedesktop/secrets/collection/login";

impl Default for Way {
    fn default() -> Self {
        Self {
            locked: false,
            dismissed: false,
            asked: 0,
            made: 0,
            hides: false,
            wraps: true,
            alias: HOME.into(),
            lies: None,
            nonsense: false,
            silent: false,
            forgets: false,
        }
    }
}

#[derive(Default)]
struct Kept {
    way: Way,
    /// By entry: its path, and the key.
    items: HashMap<String, (String, Vec<u8>)>,
    /// How keys are wrapped on each session.
    sessions: HashMap<String, Option<Zeroizing<[u8; 16]>>>,
    /// The values as they came over the bus.
    came: Vec<Vec<u8>>,
    next: usize,
}

pub struct Bus {
    daemon: Child,
    dir: std::path::PathBuf,
    address: String,
    kept: Arc<Mutex<Kept>>,
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Bus {
    /// A bus, and nothing on it. No service is started by asking for it.
    pub fn empty() -> Self {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("schatter-bus-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let conf = dir.join("bus.conf");
        std::fs::write(
            &conf,
            format!(
                r#"<busconfig><type>session</type><listen>unix:dir={}</listen><auth>EXTERNAL</auth>
                <policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>"#,
                dir.display()
            ),
        )
        .unwrap();
        let mut daemon = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", conf.display()))
            .args(["--nofork", "--print-address"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("dbus-daemon is there");
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        Self {
            daemon,
            dir,
            address: address.trim().to_owned(),
            kept: Arc::default(),
        }
    }

    /// A bus with a keyring on it, open.
    pub fn start() -> Self {
        let bus = Self::empty();
        let conn = Builder::address(bus.address.as_str())
            .unwrap()
            .name(NAME)
            .unwrap()
            .build()
            .unwrap();
        let kept = bus.kept.clone();
        std::thread::spawn(move || {
            for message in MessageIterator::from(&conn) {
                let Ok(message) = message else { return };
                if message.header().message_type() == Type::MethodCall
                    && let Err(e) = answer(&conn, &message, &mut kept.lock().unwrap())
                {
                    eprintln!("the stand-in: {e}");
                }
            }
        });
        bus
    }

    pub fn ring(&self) -> SecretService {
        SecretService {
            bus: Some(self.address.clone()),
            boot: Some(self.dir.join("boot_id")),
            ..SecretService::default()
        }
    }

    /// The computer is started anew: from now on this is another run of it,
    /// or with `None` nobody can tell which.
    pub fn boot(&self, no: Option<usize>) {
        let id = no.map_or("?".into(), |no| {
            format!("00000000-0000-4000-8000-{no:012}\n")
        });
        std::fs::write(self.dir.join("boot_id"), id).unwrap();
    }

    pub fn way<T>(&self, change: impl FnOnce(&mut Way) -> T) -> T {
        change(&mut self.kept.lock().unwrap().way)
    }

    /// How many keys it has.
    pub fn count(&self) -> usize {
        self.kept.lock().unwrap().items.len()
    }

    /// It forgets all it was given.
    pub fn reset(&self) {
        self.kept.lock().unwrap().items.clear();
    }

    /// Whether `value` came over the bus as it is.
    pub fn seen_plain(&self, value: &[u8]) -> bool {
        self.kept.lock().unwrap().came.iter().any(|v| v == value)
    }
}

fn path(of: &str) -> OwnedObjectPath {
    OwnedObjectPath::try_from(of).unwrap()
}

fn answer(conn: &Connection, message: &zbus::Message, kept: &mut Kept) -> zbus::Result<()> {
    let head = message.header();
    let member = head.member().map(|m| m.to_string()).unwrap_or_default();
    let at = head.path().map(|p| p.to_string()).unwrap_or_default();
    let body = message.body();
    if kept.way.silent {
        return Ok(());
    }
    if kept.way.nonsense {
        return conn.reply(&head, &7u32);
    }
    let shut = kept.way.locked;
    match member.as_str() {
        "OpenSession" => {
            let (algorithm, theirs): (String, OwnedValue) = body.deserialize()?;
            kept.next += 1;
            let session = format!("{AT}/session/s{}", kept.next);
            if algorithm == "plain" {
                kept.sessions.insert(session.clone(), None);
                return conn.reply(&head, &(Value::from(""), path(&session)));
            }
            if algorithm != DH || !kept.way.wraps {
                return conn.reply_error(
                    &head,
                    "org.freedesktop.DBus.Error.NotSupported",
                    &"no such algorithm",
                );
            }
            let mine = Mine::new().unwrap();
            let wrap = mine.with(&Vec::<u8>::try_from(theirs).unwrap()).unwrap();
            kept.sessions.insert(session.clone(), Some(wrap));
            conn.reply(&head, &(Value::from(mine.public()), path(&session)))
        }
        "CreateCollection" => {
            kept.way.made += 1;
            kept.way.alias = HOME.into();
            conn.reply(&head, &(path(HOME), path("/")))
        }
        "ReadAlias" => conn.reply(&head, &path(&kept.way.alias)),
        "Get" => conn.reply(&head, &Value::from(shut)),
        "SearchItems" => {
            let (by,): (HashMap<String, String>,) = body.deserialize()?;
            let found: Vec<OwnedObjectPath> = by
                .get("entry")
                .and_then(|e| kept.items.get(e))
                .filter(|_| !(shut && kept.way.hides))
                .map(|(at, _)| path(at))
                .into_iter()
                .collect();
            let none = Vec::new();
            conn.reply(&head, &if shut { (none, found) } else { (found, none) })
        }
        "Unlock" => {
            let (what,): (Vec<OwnedObjectPath>,) = body.deserialize()?;
            if shut {
                conn.reply(
                    &head,
                    &(
                        Vec::<OwnedObjectPath>::new(),
                        path(&format!("{AT}/prompt/p1")),
                    ),
                )
            } else {
                conn.reply(&head, &(what, path("/")))
            }
        }
        "Prompt" => {
            conn.reply(&head, &())?;
            kept.way.asked += 1;
            kept.way.locked = kept.way.dismissed;
            let result = Value::from(vec![path(HOME)]);
            conn.emit_signal(
                None::<&str>,
                at,
                PROMPT,
                "Completed",
                &(kept.way.dismissed, result),
            )
        }
        "CreateItem" if shut => {
            conn.reply_error(&head, "org.freedesktop.Secret.Error.IsLocked", &"locked")
        }
        "CreateItem" => {
            let (about, secret, _): (HashMap<String, OwnedValue>, Secret, bool) =
                body.deserialize()?;
            let by = about["org.freedesktop.Secret.Item.Attributes"].try_clone()?;
            let by = HashMap::<String, String>::try_from(by)?;
            assert_eq!(by["application"], "schatter-native");
            kept.came.push(secret.value.clone());
            let value = match &kept.sessions[secret.session.as_str()] {
                None => secret.value,
                Some(with) => {
                    let iv = secret.parameters.try_into().unwrap();
                    uncbc(with, iv, &secret.value).unwrap().to_vec()
                }
            };
            kept.next += 1;
            let item = format!("{HOME}/{}", kept.next);
            if !kept.way.forgets {
                kept.items
                    .insert(by["entry"].clone(), (item.clone(), value));
            }
            conn.reply(&head, &(path(&item), path("/")))
        }
        "GetSecret" => {
            let (session,): (OwnedObjectPath,) = body.deserialize()?;
            let Some((_, value)) = kept.items.values().find(|(p, _)| *p == at) else {
                return conn.reply_error(&head, "org.freedesktop.Secret.Error.NoSuchObject", &at);
            };
            let value = kept.way.lies.as_ref().unwrap_or(value);
            let (parameters, value) = match &kept.sessions[session.as_str()] {
                None => (Vec::new(), value.clone()),
                Some(with) => (vec![5; 16], cbc(with, [5; 16], value)),
            };
            let kind = "text/plain".to_owned();
            conn.reply(
                &head,
                &(Secret {
                    session,
                    parameters,
                    value,
                    kind,
                },),
            )
        }
        "Delete" => {
            assert_eq!(head.interface().map(|i| i.as_str()), Some(ITEM));
            kept.items.retain(|_, (p, _)| *p != at);
            conn.reply(&head, &path("/"))
        }
        other => conn.reply_error(&head, "org.freedesktop.DBus.Error.UnknownMethod", &other),
    }
}
