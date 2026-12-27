//! The files that hold identities, sealed with a key of the system's
//! keyring (`keyring.rs`): `identity.json`, those of `identities/` and the
//! ones put aside (`identity.previous-…`). A sealed file is an identity
//! file of version 2 whose key a keyring has (`core/src/idfile.rs`).
//!
//! The first rule is that nobody loses who they are:
//!
//! - A file is sealed only with a key the keyring gave back, over a new
//!   connection, as it was given; and only a file that was written, read
//!   back and opened takes the place of the one before.
//! - A sealed file that does not open is never written over, and nobody
//!   new is made in its place ([`Store::shut`]): the window says what is
//!   wrong and what can be done.
//! - Where there is no keyring, or it fails, the files stay as they were
//!   before there was one, and the settings say so ([`Keeping`]).
//!
//! Only [`Store::open_ring`], [`Store::seal_all`] and [`Store::find_key`]
//! ask the keyring, which may take long. Everything else goes by the keys
//! they found.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};

use schatter_core::idfile::{Locked, Problem};
use schatter_core::{Identity, IdentityFile};

use super::{IDENTITIES, Store, is_key, read, write_checked};
use crate::keyring::{Key, Ring, Why};

/// What a key is found by: the kind of keyring, and the entry in it.
type At = (String, String);

#[derive(Default)]
pub(super) struct Vault {
    ring: Option<Box<dyn Ring>>,
    /// Whether files may be sealed here. (Those that are, are opened.)
    seals: bool,
    held: Mutex<Held>,
    /// Held while identity files are read, changed and written: the
    /// window's thread, the network's and the one that seals all do.
    files: Mutex<()>,
}

#[derive(Default)]
struct Held {
    keys: BTreeMap<At, Key>,
    /// The key new files are sealed with, once there is one.
    with: Option<At>,
    /// Why there is none, once that is known.
    why: Option<Why>,
}

/// How the first identity's key lies on the disk, for the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keeping {
    Sealed,
    /// As it is, and why.
    Open(Why),
    /// As it is, because the folder was chosen by hand
    /// (`SCHATTER_NATIVE_DIR`) and may go to another computer.
    Folder,
}

/// The first identity, sealed and not opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shut {
    pub why: Why,
    /// Whose the file says it is.
    pub id: String,
    pub name: String,
}

/// Why a file gave no identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Unopened {
    Not(Problem),
    Shut(Why),
}

impl std::fmt::Display for Unopened {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unopened::Not(why) => why.fmt(f),
            Unopened::Shut(why) => write!(f, "sealed, and the keyring is {}", why.name()),
        }
    }
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

/// The keyring entry a file names, if it is sealed with one.
fn sealed_with(text: &str) -> Option<At> {
    let Ok(IdentityFile::Locked(file)) = IdentityFile::read(text) else {
        return None;
    };
    let (service, entry) = file.keyring()?;
    Some((service.to_owned(), entry.to_owned()))
}

impl Store {
    /// The same store with a keyring to seal with.
    pub fn with_ring(mut self, ring: Option<Box<dyn Ring>>, seals: bool) -> Self {
        self.vault.ring = ring;
        self.vault.seals = seals;
        self
    }

    pub(super) fn identity_files(&self) -> MutexGuard<'_, ()> {
        lock(&self.vault.files)
    }

    /// The identity in a file's text, by the keys found so far.
    pub(super) fn open_text(&self, text: &str) -> Result<Identity, Unopened> {
        let file = match IdentityFile::read(text).map_err(Unopened::Not)? {
            IdentityFile::Open(identity) => return Ok(identity),
            IdentityFile::Locked(file) => file,
        };
        let Some((service, entry)) = file.keyring() else {
            return Err(Unopened::Not(Problem::Password));
        };
        let held = lock(&self.vault.held);
        match held.keys.get(&(service.to_owned(), entry.to_owned())) {
            Some(key) => file.open_with(key).map_err(|_| Unopened::Shut(Why::Wrong)),
            None => Err(Unopened::Shut(held.why.unwrap_or(Why::Late))),
        }
    }

    /// What a file is to hold for `identity`: sealed, where there is a key.
    pub(super) fn text_of(&self, identity: &Identity) -> String {
        let held = lock(&self.vault.held);
        let sealed = held.with.as_ref().and_then(|at| {
            let key = held.keys.get(at)?;
            identity.sealed(&at.0, &at.1, key).ok()
        });
        sealed.unwrap_or_else(|| identity.export())
    }

    /// Writes an identity's file. What was there goes only once the new one
    /// was read back and opened as the same person.
    pub(super) fn write_identity(&self, path: &Path, identity: &Identity) -> Result<(), String> {
        let secret = zeroize::Zeroizing::new(identity.secret_hex());
        let same = |back: &str| {
            self.open_text(back)
                .is_ok_and(|b| *secret == *zeroize::Zeroizing::new(b.secret_hex()))
        };
        write_checked(path, &self.text_of(identity), same)
    }

    /// The first identity, where its file is sealed and does not open.
    pub fn shut(&self) -> Option<Shut> {
        let text = read(&self.dir.join("identity.json")).ok()??;
        let Err(Unopened::Shut(why)) = self.open_text(&text) else {
            return None;
        };
        let Ok(IdentityFile::Locked(file)) = IdentityFile::read(&text) else {
            return None;
        };
        Some(Shut {
            why,
            id: file.id().unwrap_or_default().to_owned(),
            name: file.name(),
        })
    }

    /// How the key lies on the disk. `None` while the keyring was not
    /// asked yet.
    pub fn keeping(&self) -> Option<Keeping> {
        let text = read(&self.dir.join("identity.json")).ok()??;
        if sealed_with(&text).is_some() {
            return Some(Keeping::Sealed);
        }
        if !self.vault.seals {
            return Some(Keeping::Folder);
        }
        lock(&self.vault.held).why.map(Keeping::Open)
    }

    /// Identities beside the first whose files are sealed and do not open.
    pub fn unopened(&self) -> usize {
        self.slots()
            .iter()
            .filter_map(|path| read(path).ok()?)
            .filter(|text| matches!(self.open_text(text), Err(Unopened::Shut(_))))
            .count()
    }

    /// The files of `identities/`.
    fn slots(&self) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(self.dir.join(IDENTITIES)) else {
            return Vec::new();
        };
        entries
            .filter_map(Result::ok)
            .take(4 * super::MAX_IDENTITIES)
            .map(|e| e.path().join("identity.json"))
            .collect()
    }

    /// Those an import put aside.
    fn previous(&self) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        entries
            .filter_map(Result::ok)
            .filter(|e| {
                let name = e.file_name();
                let name = name.to_string_lossy();
                name.starts_with("identity.previous-") && name.ends_with(".json")
            })
            .take(256)
            .map(|e| e.path())
            .collect()
    }

    /// Finds the key of a sealed file, asking the keyring where it is not
    /// known yet. Only with `ask` may the system ask the person.
    pub fn find_key(&self, file: &Locked, ask: bool) -> Result<Identity, Why> {
        let (service, entry) = file.keyring().ok_or(Why::Wrong)?;
        self.fetch(&(service.to_owned(), entry.to_owned()), ask)?;
        let held = lock(&self.vault.held);
        let key = held.keys.get(&(service.to_owned(), entry.to_owned()));
        file.open_with(key.ok_or(Why::Wrong)?)
            .map_err(|_| Why::Wrong)
    }

    fn fetch(&self, at: &At, ask: bool) -> Result<(), Why> {
        if lock(&self.vault.held).keys.contains_key(at) {
            return Ok(());
        }
        let ring = self.vault.ring.as_ref().ok_or(Why::None)?;
        // Sealed by another kind of system: this one's has no such entry.
        if ring.service() != at.0 {
            return Err(Why::Wrong);
        }
        let key = ring.find(&at.1, ask)?;
        lock(&self.vault.held).keys.insert(at.clone(), key);
        Ok(())
    }

    /// Finds the keys the identities here are sealed with. An error where
    /// the first one's is not found: then there is nobody to be.
    pub fn open_ring(&self, ask: bool) -> Result<(), Why> {
        let at = |path: &Path| sealed_with(&read(path).ok()??);
        let first = at(&self.dir.join("identity.json"));
        if let Some(first) = &first {
            let found = self.fetch(first, ask).and_then(|()| {
                let text = read(&self.dir.join("identity.json")).ok().flatten();
                match self.open_text(&text.unwrap_or_default()) {
                    Ok(_) => Ok(()),
                    Err(_) => Err(Why::Wrong),
                }
            });
            let mut held = lock(&self.vault.held);
            held.why = found.err();
            found?;
            held.with = Some(first.clone());
        }
        // The others where it goes without a question of its own.
        for other in self.slots().iter().filter_map(|path| at(path)) {
            if let Err(why) = self.fetch(&other, false) {
                log::warn!(
                    "an identity beside the first is sealed: the keyring is {}",
                    why.name()
                );
                // It would be the same for each, and as slow.
                if why != Why::Wrong {
                    break;
                }
            }
        }
        Ok(())
    }

    /// Seals every identity's file that is still open. An error says why
    /// they stay as they are.
    pub fn seal_all(&self, ask: bool) -> Result<(), Why> {
        if !self.vault.seals {
            return Err(Why::None);
        }
        let done = self.key_to_seal_with(ask).and_then(|()| {
            let _held = self.identity_files();
            let mut all = vec![self.dir.join("identity.json")];
            all.extend(self.slots());
            all.extend(self.previous());
            for path in all {
                let Ok(Some(text)) = read(&path) else {
                    continue;
                };
                let text = zeroize::Zeroizing::new(text);
                if let Ok(IdentityFile::Open(identity)) = IdentityFile::read(&text)
                    && let Err(e) = self.write_identity(&path, &identity)
                {
                    log::warn!("not sealed: {e}");
                    return Err(Why::Wrong);
                }
            }
            Ok(())
        });
        lock(&self.vault.held).why = done.err();
        done
    }

    /// The key in use, or a new one the keyring has kept and given back.
    fn key_to_seal_with(&self, ask: bool) -> Result<(), Why> {
        if lock(&self.vault.held).with.is_some() {
            return Ok(());
        }
        let ring = self.vault.ring.as_ref().ok_or(Why::None)?;
        let key: Key = crate::keyring::random()?;
        let entry = ring.keep(&key, ask)?;
        match ring.find(&entry, false) {
            Ok(back) if *back == *key => {}
            back => {
                ring.forget(&entry);
                return Err(back.err().unwrap_or(Why::Wrong));
            }
        }
        let at = (ring.service().to_owned(), entry);
        let mut held = lock(&self.vault.held);
        held.keys.insert(at.clone(), key);
        held.with = Some(at);
        Ok(())
    }

    /// What is done with the keyring at the start, beside the window's
    /// thread: the identities here are opened, for which the system may ask
    /// the person for the keyring's password, and what is still open is
    /// sealed, for which it may not. Says when it is over.
    pub fn begin(self: &Arc<Self>, ask: bool) -> mpsc::Receiver<Result<(), Why>> {
        let (tx, rx) = mpsc::channel();
        let store = self.clone();
        let started = std::thread::Builder::new()
            .name("seal".into())
            .spawn(move || {
                let opened = store.open_ring(ask);
                if opened.is_ok()
                    && store.vault.seals
                    && let Err(why) = store.seal_all(false)
                {
                    log::info!("the identities are not sealed: {}", why.name());
                }
                let _ = tx.send(opened);
            });
        if let Err(e) = started {
            log::error!("no thread for the keyring: {e}");
        }
        rx
    }

    /// Whose a file is that does not open, as far as it says: the start of
    /// the name it is put aside under.
    pub(super) fn short_of(text: &str) -> Option<String> {
        let Ok(IdentityFile::Locked(file)) = IdentityFile::read(text) else {
            return None;
        };
        let id = file.id().filter(|id| is_key(id))?;
        Some(id[..8].to_owned())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::keyring::linux::standin::Bus;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("schatter-seal-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// The program started once more, with this keyring.
    fn start(dir: &Path, bus: &Bus) -> Arc<Store> {
        let store = Store::at(dir).unwrap();
        Arc::new(store.with_ring(Some(Box::new(bus.ring())), true))
    }

    /// Every file under `dir`, and what is in it.
    fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut all = BTreeMap::new();
        for e in std::fs::read_dir(dir).unwrap().map(Result::unwrap) {
            if e.path().is_dir() {
                all.extend(files(&e.path()));
            } else {
                all.insert(e.path(), std::fs::read(e.path()).unwrap());
            }
        }
        all
    }

    fn readable(dir: &Path, secret: &str) -> bool {
        files(dir)
            .values()
            .any(|data| String::from_utf8_lossy(data).contains(secret))
    }

    /// Three identities as an older version left them: the first, one
    /// beside it, and one an import put aside.
    fn older(dir: &Path) -> [Identity; 3] {
        let store = Store::at(dir).unwrap();
        let before = store.identity("Before").unwrap();
        let first = Identity::generate("Mo").unwrap();
        store.replace_identity(&first).unwrap().unwrap();
        let pia = Identity::generate("Pia").unwrap();
        store.add_identity(&pia).unwrap();
        [first, pia, before]
    }

    #[test]
    fn what_lay_open_is_sealed_and_opens_at_the_next_start() {
        let (dir, bus) = (scratch("moves"), Bus::start());
        let own = older(&dir);
        let store = start(&dir, &bus);
        assert_eq!(store.keeping(), None, "not asked yet");
        assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
        // The thread is over once it has said so.
        assert_eq!(store.keeping(), Some(Keeping::Sealed));
        for identity in &own {
            assert!(!readable(&dir, &identity.secret_hex()), "{identity:?}");
        }
        assert_eq!(bus.count(), 1, "one key for all");
        // The next start is who the last one was, all three.
        let store = start(&dir, &bus);
        assert!(store.shut().is_some());
        assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
        assert!(store.shut().is_none());
        let first = store.identity("nobody").unwrap();
        assert_eq!((first.id(), first.name.as_str()), (own[0].id(), "Mo"));
        assert_eq!(store.identity_by(own[1].id()).unwrap().name, "Pia");
        assert_eq!(store.unopened(), 0);
        let aside = dir.join(format!("identity.previous-{}.json", &own[2].id()[..8]));
        let aside = std::fs::read_to_string(aside).unwrap();
        assert_eq!(store.open_text(&aside).unwrap().id(), own[2].id());
        // A name changed, and one more made: sealed as well, with that key.
        let mut renamed = own[1].clone();
        renamed.name = "Pia B".into();
        store.save_identity(&renamed).unwrap();
        let more = Identity::generate("Lu").unwrap();
        assert_eq!(store.add_identity(&more), Ok(true));
        for identity in [&renamed, &more] {
            assert!(!readable(&dir, &identity.secret_hex()));
            let kept = store.identity_by(identity.id()).unwrap();
            assert_eq!(kept.name, identity.name);
        }
        assert_eq!(bus.count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_first_start_leaves_no_open_key_behind() {
        let (dir, bus) = (scratch("first"), Bus::start());
        let store = start(&dir, &bus);
        assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
        let made = store.identity("Mo").unwrap();
        assert!(!readable(&dir, &made.secret_hex()));
        assert_eq!(store.keeping(), Some(Keeping::Sealed));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Locked, silent, gone, set up anew, lying: each is said, nothing is
    /// written and nobody new is made; and once it opens again it is who
    /// it was.
    #[test]
    fn a_keyring_that_does_not_open_changes_nothing() {
        let (dir, bus) = (scratch("shut"), Bus::start());
        let own = older(&dir);
        start(&dir, &bus).begin(true).recv().unwrap().unwrap();
        let before = files(&dir);
        let shut = |bus: &Bus, why: Why| {
            let store = start(&dir, bus);
            assert_eq!(store.begin(true).recv().unwrap(), Err(why));
            let shut = store.shut().unwrap();
            assert_eq!(shut.why, why);
            assert_eq!((shut.id.as_str(), shut.name.as_str()), (own[0].id(), "Mo"));
            assert!(store.identity_or_aside("x").is_err());
            assert!(store.identity("x").is_err());
            assert_eq!(files(&dir), before, "{why:?}");
            store
        };
        bus.way(|w| (w.locked, w.dismissed) = (true, true));
        let store = shut(&bus, Why::Locked);
        // Asked again, the person enters the password after all.
        bus.way(|w| w.dismissed = false);
        assert_eq!(store.open_ring(true), Ok(()));
        assert_eq!(store.identity("x").unwrap().id(), own[0].id());
        bus.way(|w| w.silent = true);
        shut(&bus, Why::Late);
        bus.way(|w| (w.silent, w.lies) = (false, Some(vec![9; 32])));
        shut(&bus, Why::Wrong);
        bus.way(|w| w.lies = Some(vec![1; 5]));
        shut(&bus, Why::Wrong);
        bus.way(|w| w.lies = None);
        shut(&Bus::empty(), Why::None);
        shut(&Bus::start(), Why::Wrong);
        // Nor does one without any way to a keyring.
        let store = Store::at(&dir).unwrap();
        assert!(store.identity_or_aside("x").is_err());
        assert_eq!(files(&dir), before);
        // It is back.
        let store = start(&dir, &bus);
        assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
        assert_eq!(store.identity("x").unwrap().id(), own[0].id());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The way back by an exported file, or as someone new: the sealed
    /// file is put aside as it was, and opens if the keyring comes back.
    #[test]
    fn another_identity_takes_the_place_only_beside_the_sealed_one() {
        let (dir, bus) = (scratch("replace"), Bus::start());
        let own = older(&dir);
        start(&dir, &bus).begin(true).recv().unwrap().unwrap();
        let sealed = std::fs::read_to_string(dir.join("identity.json")).unwrap();
        let anew = Bus::start();
        let store = start(&dir, &anew);
        assert_eq!(store.begin(true).recv().unwrap(), Err(Why::Wrong));
        // The same person out of a file.
        let aside = store.replace_identity(&own[0]).unwrap().unwrap();
        assert_eq!(
            aside,
            format!("identity.previous-{}.json", &own[0].id()[..8])
        );
        assert_eq!(std::fs::read_to_string(dir.join(&aside)).unwrap(), sealed);
        assert!(store.shut().is_none());
        assert_eq!(store.identity("x").unwrap().id(), own[0].id());
        // Sealed again, with a key the new keyring has; the one beside it
        // still waits for the old one, and is not touched.
        assert_eq!(store.seal_all(false), Ok(()));
        assert!(!readable(&dir, &own[0].secret_hex()));
        assert_eq!(store.unopened(), 1);
        let store = start(&dir, &anew);
        assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
        assert_eq!(store.identity("x").unwrap().id(), own[0].id());
        assert_eq!(store.unopened(), 1);
        // The old keyring, back: what was put aside opens.
        let store = start(&dir, &bus);
        let Ok(IdentityFile::Locked(file)) = IdentityFile::read(&sealed) else {
            panic!("{sealed}");
        };
        assert_eq!(store.find_key(&file, false).unwrap().id(), own[0].id());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_key_the_keyring_does_not_give_back_seals_nothing() {
        let (dir, bus) = (scratch("lies"), Bus::start());
        let own = older(&dir);
        let before = files(&dir);
        let stays = |bus: &Bus, seals: bool, why: Why, keeping: Keeping| {
            let store = Store::at(&dir).unwrap();
            let store = Arc::new(store.with_ring(Some(Box::new(bus.ring())), seals));
            assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
            assert_eq!(store.seal_all(false), Err(why));
            assert_eq!(store.keeping(), Some(keeping));
            assert_eq!(files(&dir), before);
            assert_eq!(store.identity("x").unwrap().id(), own[0].id());
        };
        bus.way(|w| w.lies = Some(vec![9; 32]));
        stays(&bus, true, Why::Wrong, Keeping::Open(Why::Wrong));
        assert_eq!(bus.count(), 0, "a key of no use is taken back");
        bus.way(|w| (w.lies, w.forgets) = (None, true));
        stays(&bus, true, Why::Wrong, Keeping::Open(Why::Wrong));
        bus.way(|w| (w.forgets, w.locked) = (false, true));
        stays(&bus, true, Why::Locked, Keeping::Open(Why::Locked));
        assert_eq!(bus.way(|w| w.asked), 0, "nobody is asked for this");
        bus.way(|w| (w.locked, w.silent) = (false, true));
        stays(&bus, true, Why::Late, Keeping::Open(Why::Late));
        bus.way(|w| w.silent = false);
        stays(&Bus::empty(), true, Why::None, Keeping::Open(Why::None));
        // A folder chosen by hand is not sealed at all.
        stays(&bus, false, Why::None, Keeping::Folder);
        assert_eq!(bus.count(), 0);
        // The person asks for it: then the system may ask back.
        bus.way(|w| w.locked = true);
        let store = start(&dir, &bus);
        assert_eq!(store.seal_all(true), Ok(()));
        assert_eq!(store.keeping(), Some(Keeping::Sealed));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A sealed file somebody changed does not open, and is not taken for
    /// a damaged one.
    #[test]
    fn a_sealed_file_that_was_changed_is_shut() {
        let (dir, bus) = (scratch("changed"), Bus::start());
        older(&dir);
        start(&dir, &bus).begin(true).recv().unwrap().unwrap();
        let path = dir.join("identity.json");
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, text.replace("\"Mo\"", "\"Eve\"")).unwrap();
        let store = start(&dir, &bus);
        assert_eq!(store.begin(true).recv().unwrap(), Err(Why::Wrong));
        assert_eq!(store.shut().unwrap().why, Why::Wrong);
        assert!(store.identity_or_aside("x").is_err());
        assert!(path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
