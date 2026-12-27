//! The Secret Service over D-Bus
//! (specifications.freedesktop.org/secret-service/0.2). The key goes to it
//! and comes back encrypted for the way (`dh-ietf1024-sha256-aes128-cbc-pkcs7`)
//! where the service has that, which all in use have, and as it is where
//! it does not: the bus is this person's own either way.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use aes::cipher::{BlockCipherDecrypt, BlockCipherEncrypt, KeyInit};
use hkdf::Hkdf;
use num_bigint::BigUint;
use serde::{Deserialize, Serialize};
use zbus::blocking::connection::Builder;
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::Type;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Type as Shape, Value};
use zeroize::Zeroizing;

use super::{ANSWER, Key, Ring, Why, hex, random};

const NAME: &str = "org.freedesktop.secrets";
const AT: &str = "/org/freedesktop/secrets";
const SERVICE: &str = "org.freedesktop.Secret.Service";
const COLLECTION: &str = "org.freedesktop.Secret.Collection";
const ITEM: &str = "org.freedesktop.Secret.Item";
const PROMPT: &str = "org.freedesktop.Secret.Prompt";
/// How long a person has for the system's question for a password.
const PERSON: Duration = Duration::from_secs(180);
const DH: &str = "dh-ietf1024-sha256-aes128-cbc-pkcs7";
/// How this program's entries are told from others'.
const PROGRAM: &str = "schatter-native";

#[derive(Clone, Default)]
pub struct SecretService {
    /// Another bus than this session's: a test brings its own.
    pub bus: Option<String>,
    /// Another file than the kernel's that says which run of the computer
    /// this is: a test's too.
    pub boot: Option<std::path::PathBuf>,
    /// The person opened the keyring for a key that was looked for.
    asked: Arc<AtomicBool>,
}

impl Ring for SecretService {
    fn service(&self) -> &'static str {
        "secret-service"
    }

    fn keep(&self, key: &Key, ask: bool) -> Result<String, Why> {
        let (key, bus) = (key.clone(), self.bus.clone());
        within(ask, move || Talk::new(bus)?.keep(&key, ask))
    }

    /// Each time over a connection of its own: what is found was there.
    fn find(&self, entry: &str, ask: bool) -> Result<Key, Why> {
        let (entry, bus) = (entry.to_owned(), self.bus.clone());
        let asked = self.asked.clone();
        within(ask, move || {
            let talk = Talk::new(bus)?;
            let key = talk.find(&entry, ask)?;
            if talk.asked.get() {
                asked.store(true, Ordering::Relaxed);
            }
            Ok(key)
        })
    }

    fn asked(&self) -> bool {
        self.asked.load(Ordering::Relaxed)
    }

    /// A keyring may outlive this program with what it has in its memory
    /// only, and the login too (one that is let linger keeps its
    /// services), but not the computer's being started anew.
    fn since(&self) -> Option<String> {
        let kernels = std::path::Path::new("/proc/sys/kernel/random/boot_id");
        let id = std::fs::read_to_string(self.boot.as_deref().unwrap_or(kernels)).ok()?;
        let id = id.trim();
        let one = id.len() == 36 && id.bytes().all(|b| b == b'-' || b.is_ascii_hexdigit());
        one.then(|| format!("boot:{id}"))
    }

    fn forget(&self, entry: &str) {
        let (entry, bus) = (entry.to_owned(), self.bus.clone());
        let _ = within(false, move || Talk::new(bus)?.forget(&entry));
    }
}

/// Runs `f` beside this thread and waits no longer than it may take: a bus
/// that takes a connection and never says a word has no time limit of its
/// own.
fn within<T: Send + 'static>(
    ask: bool,
    f: impl FnOnce() -> Result<T, Why> + Send + 'static,
) -> Result<T, Why> {
    let (tx, rx) = mpsc::channel();
    let started = std::thread::Builder::new()
        .name("keyring".into())
        .spawn(move || {
            let _ = tx.send(f());
        });
    if started.is_err() {
        return Err(Why::None);
    }
    rx.recv_timeout(if ask { PERSON } else { ANSWER })
        .unwrap_or(Err(Why::Late))
}

impl From<zbus::Error> for Why {
    fn from(e: zbus::Error) -> Self {
        log::info!("the keyring: {e}");
        let named = |name: &str| match name {
            "org.freedesktop.DBus.Error.NoReply" | "org.freedesktop.DBus.Error.Timeout" => {
                Why::Late
            }
            "org.freedesktop.Secret.Error.IsLocked" => Why::Locked,
            name if name.starts_with("org.freedesktop.Secret.Error.")
                || name == "org.freedesktop.DBus.Error.UnknownObject" =>
            {
                Why::Wrong
            }
            _ => Why::None,
        };
        match &e {
            zbus::Error::MethodError(name, ..) => named(name.as_str()),
            zbus::Error::InputOutput(e) if e.kind() == std::io::ErrorKind::TimedOut => Why::Late,
            // It answered, and not what was asked.
            zbus::Error::Variant(_) | zbus::Error::InvalidReply => Why::Wrong,
            _ => Why::None,
        }
    }
}

impl From<zbus::zvariant::Error> for Why {
    fn from(e: zbus::zvariant::Error) -> Self {
        zbus::Error::from(e).into()
    }
}

/// `Secret` of the specification: the session, the way's parameters, the
/// value, and what kind of value it is.
#[derive(Serialize, Deserialize, Shape)]
struct Secret {
    session: OwnedObjectPath,
    parameters: Vec<u8>,
    value: Vec<u8>,
    kind: String,
}

/// A connection, and how a key is wrapped on it.
struct Talk {
    bus: Connection,
    session: OwnedObjectPath,
    /// `None`: as it is.
    wrap: Option<Zeroizing<[u8; 16]>>,
    /// The person answered a question of the system's.
    asked: Cell<bool>,
}

/// Oakley's second group (RFC 2409, 6.2), which the specification names.
const PRIME: &[u8] = b"FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74020BBEA63B139B22514A08798E3404DDEF9519B3CD3A431B302B0A6DF25F14374FE1356D6D51C245E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7EDEE386BFB5A899FA5AE9F24117C4B1FE649286651ECE65381FFFFFFFFFFFFFFFF";

impl Talk {
    fn new(bus: Option<String>) -> Result<Self, Why> {
        let bus = match &bus {
            Some(address) => Builder::address(address.as_str())?,
            None => Builder::session()?,
        };
        let bus = bus.method_timeout(ANSWER).build()?;
        let (session, wrap) = match open_wrapped(&bus) {
            Ok(opened) => opened,
            // `NotSupported`, or whatever a service says that has only the
            // plain way: it is asked for that one.
            Err(Why::None | Why::Wrong) => {
                let (_, session): (OwnedValue, OwnedObjectPath) = ask(
                    &bus,
                    AT,
                    SERVICE,
                    "OpenSession",
                    &("plain", Value::from("")),
                )?;
                (session, None)
            }
            Err(why) => return Err(why),
        };
        Ok(Self {
            bus,
            session,
            wrap,
            asked: Cell::new(false),
        })
    }

    /// The collection keys go to, open. Only with `may_make`, for a key
    /// that is to be kept on the person's word, is one made where none was
    /// ever set up: that asks them to choose a password.
    fn home(&self, may_ask: bool, may_make: bool) -> Result<OwnedObjectPath, Why> {
        let mut at: OwnedObjectPath = ask(&self.bus, AT, SERVICE, "ReadAlias", &("default",))?;
        if at.as_str() == "/" {
            if !may_make {
                return Err(Why::None);
            }
            let about: HashMap<&str, Value<'_>> = HashMap::from([(
                "org.freedesktop.Secret.Collection.Label",
                Value::from("Login"),
            )]);
            let (made, prompt): (OwnedObjectPath, OwnedObjectPath) = ask(
                &self.bus,
                AT,
                SERVICE,
                "CreateCollection",
                &(&about, "default"),
            )?;
            at = made;
            if prompt.as_str() != "/" {
                at = OwnedObjectPath::try_from(self.prompted(&prompt)?).map_err(|_| Why::Wrong)?;
            }
        }
        // What the session's own collection keeps is gone with the session.
        if at.as_str().ends_with("/session") || at.as_str() == "/" {
            return Err(Why::None);
        }
        if self.locked(&at)? {
            if !may_ask {
                return Err(Why::Locked);
            }
            self.unlock(&at)?;
        }
        Ok(at)
    }

    fn locked(&self, collection: &OwnedObjectPath) -> Result<bool, Why> {
        let locked: OwnedValue = ask(
            &self.bus,
            collection.as_str(),
            "org.freedesktop.DBus.Properties",
            "Get",
            &(COLLECTION, "Locked"),
        )?;
        bool::try_from(locked).map_err(|_| Why::Wrong)
    }

    fn unlock(&self, what: &OwnedObjectPath) -> Result<(), Why> {
        let (open, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) =
            ask(&self.bus, AT, SERVICE, "Unlock", &(vec![what],))?;
        if prompt.as_str() == "/" {
            return open.contains(what).then_some(()).ok_or(Why::Locked);
        }
        self.prompted(&prompt).map(drop)
    }

    /// Lets the system put its question to the person, and waits for what
    /// they do.
    fn prompted(&self, prompt: &OwnedObjectPath) -> Result<OwnedValue, Why> {
        // By the name's owner and the prompt's own path: the bus is
        // everyone's who is logged in.
        let rule = format!(
            "type='signal',sender='{NAME}',interface='{PROMPT}',member='Completed',path='{prompt}'"
        );
        let owner: String = self
            .bus
            .call_method(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "GetNameOwner",
                &(NAME,),
            )?
            .body()
            .deserialize()?;
        let said = MessageIterator::from(&self.bus);
        self.bus.call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "AddMatch",
            &(rule,),
        )?;
        ask::<()>(&self.bus, prompt.as_str(), PROMPT, "Prompt", &("",))?;
        for message in said {
            let message = message?;
            let head = message.header();
            if head.message_type() == Type::Signal
                && head.sender().is_some_and(|s| s.as_str() == owner)
                && head.path().is_some_and(|p| p.as_str() == prompt.as_str())
                && head.member().is_some_and(|m| m.as_str() == "Completed")
            {
                let (dismissed, result): (bool, OwnedValue) = message.body().deserialize()?;
                return if dismissed {
                    Err(Why::Locked)
                } else {
                    self.asked.set(true);
                    Ok(result)
                };
            }
        }
        Err(Why::None)
    }

    fn keep(&self, key: &Key, ask_person: bool) -> Result<String, Why> {
        let home = self.home(ask_person, ask_person)?;
        let entry = hex(random::<16>()?.as_ref());
        let attributes = named(&entry);
        let about: HashMap<&str, Value<'_>> = HashMap::from([
            (
                "org.freedesktop.Secret.Item.Label",
                Value::from("Schatter: key to your identities"),
            ),
            (
                "org.freedesktop.Secret.Item.Attributes",
                Value::from(attributes),
            ),
        ]);
        let secret = self.wrapped(key)?;
        let (_, prompt): (OwnedObjectPath, OwnedObjectPath) = ask(
            &self.bus,
            home.as_str(),
            COLLECTION,
            "CreateItem",
            &(&about, &secret, false),
        )?;
        if prompt.as_str() != "/" {
            if !ask_person {
                return Err(Why::Locked);
            }
            self.prompted(&prompt)?;
        }
        Ok(entry)
    }

    /// The items kept under `entry`: those open and those locked.
    fn items(&self, entry: &str) -> Result<(Vec<OwnedObjectPath>, Vec<OwnedObjectPath>), Why> {
        ask(&self.bus, AT, SERVICE, "SearchItems", &(named(entry),))
    }

    fn find(&self, entry: &str, ask_person: bool) -> Result<Key, Why> {
        let (mut open, mut locked) = self.items(entry)?;
        if open.is_empty() && locked.is_empty() {
            // Not there; or not said to be, by a service that says nothing
            // of what is in a locked collection.
            self.home(ask_person, false)?;
            (open, locked) = self.items(entry)?;
        }
        if open.is_empty()
            && let Some(item) = locked.pop()
        {
            if !ask_person {
                return Err(Why::Locked);
            }
            self.unlock(&item)?;
            open.push(item);
        }
        let item = open.first().ok_or(Why::Wrong)?;
        let secret: Secret = ask(
            &self.bus,
            item.as_str(),
            ITEM,
            "GetSecret",
            &(&self.session,),
        )?;
        self.unwrapped(secret)
    }

    fn forget(&self, entry: &str) -> Result<(), Why> {
        for item in self.items(entry)?.0.iter().take(8) {
            let _: OwnedObjectPath = ask(&self.bus, item.as_str(), ITEM, "Delete", &())?;
        }
        Ok(())
    }

    fn wrapped(&self, key: &Key) -> Result<Secret, Why> {
        let (parameters, value) = match &self.wrap {
            None => (Vec::new(), key.to_vec()),
            Some(with) => {
                let iv = random::<16>()?;
                (iv.to_vec(), cbc(with, *iv, key.as_ref()))
            }
        };
        Ok(Secret {
            session: self.session.clone(),
            parameters,
            value,
            kind: "application/octet-stream".into(),
        })
    }

    fn unwrapped(&self, secret: Secret) -> Result<Key, Why> {
        let value = Zeroizing::new(secret.value);
        let plain = match &self.wrap {
            None => value,
            Some(with) => {
                let iv = secret.parameters.try_into().map_err(|_| Why::Wrong)?;
                uncbc(with, iv, &value).ok_or(Why::Wrong)?
            }
        };
        let mut key = Key::default();
        if plain.len() != key.len() {
            return Err(Why::Wrong);
        }
        key.copy_from_slice(&plain);
        Ok(key)
    }
}

fn named(entry: &str) -> HashMap<&str, &str> {
    HashMap::from([("application", PROGRAM), ("entry", entry)])
}

/// A call to the service, and its answer read as what it has to be.
fn ask<T: for<'d> Deserialize<'d> + Shape>(
    bus: &Connection,
    at: &str,
    interface: &str,
    method: &str,
    body: &(impl Serialize + zbus::zvariant::DynamicType),
) -> Result<T, Why> {
    let from = Instant::now();
    let reply = bus.call_method(Some(NAME), at, Some(interface), method, body);
    let reply = match reply {
        // Whatever it is called where nothing came: it took all the time
        // there was.
        Err(e) if from.elapsed() + Duration::from_millis(50) >= ANSWER => {
            log::info!("the keyring: {method}: {e}");
            return Err(Why::Late);
        }
        reply => reply?,
    };
    reply.body().deserialize().map_err(Why::from)
}

type Opened = (OwnedObjectPath, Option<Zeroizing<[u8; 16]>>);

/// Agrees on a key for the way: Diffie and Hellman's, and HKDF over what
/// they share.
fn open_wrapped(bus: &Connection) -> Result<Opened, Why> {
    let mine = Mine::new()?;
    let (theirs, session): (OwnedValue, OwnedObjectPath) = ask(
        bus,
        AT,
        SERVICE,
        "OpenSession",
        &(DH, Value::from(mine.public())),
    )?;
    let theirs = Vec::<u8>::try_from(theirs).map_err(|_| Why::Wrong)?;
    Ok((session, Some(mine.with(&theirs)?)))
}

/// One side of the agreement.
struct Mine {
    prime: BigUint,
    secret: BigUint,
}

impl Mine {
    fn new() -> Result<Self, Why> {
        Ok(Self {
            prime: BigUint::parse_bytes(PRIME, 16).ok_or(Why::None)?,
            secret: BigUint::from_bytes_be(random::<128>()?.as_ref()),
        })
    }

    fn public(&self) -> Vec<u8> {
        BigUint::from(2u8)
            .modpow(&self.secret, &self.prime)
            .to_bytes_be()
    }

    /// The key both sides have, given what the other one said.
    fn with(&self, theirs: &[u8]) -> Result<Zeroizing<[u8; 16]>, Why> {
        let one = BigUint::from(1u8);
        // (A number of a megabyte would take its time.)
        let theirs = BigUint::from_bytes_be(theirs.get(..theirs.len().min(129)).unwrap_or(&[]));
        // One of these would make the key anyone's guess.
        if theirs <= one || theirs >= &self.prime - &one {
            return Err(Why::Wrong);
        }
        let bytes = Zeroizing::new(theirs.modpow(&self.secret, &self.prime).to_bytes_be());
        let mut shared = Zeroizing::new([0u8; 128]);
        shared[128 - bytes.len()..].copy_from_slice(&bytes);
        let mut key = Zeroizing::new([0u8; 16]);
        Hkdf::<sha2_11::Sha256>::new(None, shared.as_ref())
            .expand(&[], key.as_mut())
            .map_err(|_| Why::None)?;
        Ok(key)
    }
}

/// AES-128 in CBC with PKCS #7, as the way asks for it. (Nothing here
/// leans on it being authentic: what comes back opens the file or not.)
fn cbc(key: &[u8; 16], iv: [u8; 16], plain: &[u8]) -> Vec<u8> {
    let aes = aes::Aes128::new(&(*key).into());
    let pad = 16 - plain.len() % 16;
    let mut out = plain.to_vec();
    out.resize(plain.len() + pad, pad as u8);
    let mut last = iv;
    for block in out.as_chunks_mut::<16>().0 {
        for (b, l) in block.iter_mut().zip(last) {
            *b ^= l;
        }
        let mut one = (*block).into();
        aes.encrypt_block(&mut one);
        *block = one.into();
        last = *block;
    }
    out
}

fn uncbc(key: &[u8; 16], iv: [u8; 16], sealed: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let aes = aes::Aes128::new(&(*key).into());
    let (blocks, rest) = sealed.as_chunks::<16>();
    if !rest.is_empty() || blocks.len() > 8 {
        return None;
    }
    let mut out = Zeroizing::new(Vec::with_capacity(sealed.len()));
    let mut last = iv;
    for block in blocks {
        let mut one = (*block).into();
        aes.decrypt_block(&mut one);
        let one: [u8; 16] = one.into();
        out.extend(one.iter().zip(last).map(|(b, l)| b ^ l));
        last = *block;
    }
    let pad = usize::from(*out.last()?);
    let end = out.len().checked_sub(pad)?;
    if !(1..=16).contains(&pad) || out[end..].iter().any(|b| usize::from(*b) != pad) {
        return None;
    }
    out.truncate(end);
    Some(out)
}

#[cfg(test)]
#[path = "standin.rs"]
pub mod standin;

#[cfg(test)]
mod tests {
    use super::standin::{Bus, Way};
    use super::*;

    fn key(n: u8) -> Key {
        Zeroizing::new([n; 32])
    }

    #[test]
    fn a_key_is_kept_and_found_again_over_either_way() {
        for wraps in [true, false] {
            let bus = Bus::start();
            bus.way(|w| w.wraps = wraps);
            let ring = bus.ring();
            let entry = ring.keep(&key(7), false).unwrap();
            assert_eq!(ring.find(&entry, false).as_deref(), Ok(&[7; 32]));
            // On the way it was what the service was promised.
            assert_eq!(bus.seen_plain(&[7; 32]), !wraps);
            let other = ring.keep(&key(8), false).unwrap();
            assert_ne!(entry, other);
            assert_eq!(ring.find(&entry, false).as_deref(), Ok(&[7; 32]));
            ring.forget(&entry);
            assert_eq!(ring.find(&entry, false).err(), Some(Why::Wrong));
            assert_eq!(ring.find(&other, false).as_deref(), Ok(&[8; 32]));
        }
    }

    #[test]
    fn a_locked_one_asks_the_person_only_when_it_may() {
        let bus = Bus::start();
        let ring = bus.ring();
        let entry = ring.keep(&key(7), false).unwrap();
        // Whether it says what is in a locked collection or not.
        for hides in [false, true] {
            bus.way(|w| (w.locked, w.hides, w.asked) = (true, hides, 0));
            assert_eq!(ring.find(&entry, false).err(), Some(Why::Locked));
            assert_eq!(ring.keep(&key(9), false).err(), Some(Why::Locked));
            assert_eq!(bus.way(|w| w.asked), 0);
            // The person says no, then enters the password.
            bus.way(|w| w.dismissed = true);
            assert_eq!(ring.find(&entry, true).err(), Some(Why::Locked));
            bus.way(|w| w.dismissed = false);
            assert_eq!(ring.find(&entry, true).as_deref(), Ok(&[7; 32]));
            assert_eq!(bus.way(|w| w.asked), 2);
        }
    }

    #[test]
    fn what_is_no_keyring_is_told_from_one_that_fails() {
        // No bus; a bus and nothing on it.
        let nowhere = SecretService {
            bus: Some("unix:path=/nowhere/at/all".into()),
            ..SecretService::default()
        };
        assert_eq!(nowhere.keep(&key(1), true).err(), Some(Why::None));
        assert_eq!(nowhere.find("00", true).err(), Some(Why::None));
        let empty = Bus::empty();
        assert_eq!(empty.ring().keep(&key(1), false).err(), Some(Why::None));
        assert_eq!(empty.ring().find("00", false).err(), Some(Why::None));

        let bus = Bus::start();
        let ring = bus.ring();
        let entry = ring.keep(&key(7), false).unwrap();
        // None was ever set up, or only what is gone with the session.
        for alias in ["/", "/org/freedesktop/secrets/collection/session"] {
            bus.way(|w| w.alias = alias.into());
            assert_eq!(ring.keep(&key(1), false).err(), Some(Why::None));
        }
        bus.way(|w| *w = Way::default());
        // Only a key that is to be kept makes one, and only on the person's
        // word: one that is looked for is not in a keyring made for it.
        bus.way(|w| w.alias = "/".into());
        assert_eq!(ring.find("00ff", true).err(), Some(Why::None));
        assert_eq!(bus.way(|w| w.made), 0);
        let there = ring.keep(&key(5), true).unwrap();
        assert_eq!(bus.way(|w| w.made), 1);
        assert_eq!(ring.find(&there, false).as_deref(), Ok(&[5; 32]));
        bus.way(|w| *w = Way::default());
        // It gives back something else, or nothing that is a key.
        for lie in [vec![9u8; 32], vec![7; 31], vec![], vec![7; 4096]] {
            bus.way(|w| w.lies = Some(lie.clone()));
            let said = ring.find(&entry, false);
            assert!(said.as_deref() != Ok(&[7; 32]), "{} bytes", lie.len());
            if lie.len() != 32 {
                assert_eq!(said.err(), Some(Why::Wrong));
            }
        }
        // It answers, and not the question.
        bus.way(|w| (w.lies, w.nonsense) = (None, true));
        assert!(matches!(
            ring.find(&entry, true).err(),
            Some(Why::Wrong | Why::None)
        ));
        // It never answers: that has an end.
        bus.way(|w| (w.nonsense, w.silent) = (false, true));
        let from = Instant::now();
        assert_eq!(ring.find(&entry, false).err(), Some(Why::Late));
        assert!(from.elapsed() < ANSWER * 2, "{:?}", from.elapsed());
    }

    #[test]
    fn a_way_agreed_on_with_nonsense_is_none() {
        let mine = Mine::new().unwrap();
        for bad in [&[][..], &[0], &[1], &[0xff; 128], &[0xff; 4096]] {
            assert_eq!(mine.with(bad).err(), Some(Why::Wrong));
        }
        let theirs = Mine::new().unwrap();
        assert_eq!(
            mine.with(&theirs.public()).unwrap(),
            theirs.with(&mine.public()).unwrap()
        );
        let (key, iv) = ([1; 16], [2; 16]);
        for n in [0, 1, 15, 16, 32] {
            let plain = vec![3u8; n];
            assert_eq!(*uncbc(&key, iv, &cbc(&key, iv, &plain)).unwrap(), plain);
        }
        for bad in [vec![], vec![0; 15], vec![0; 16], vec![0; 16 * 9]] {
            assert!(uncbc(&key, iv, &bad).is_none());
        }
    }
}
