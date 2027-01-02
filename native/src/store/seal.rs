//! The files that hold identities, sealed with a key of the system's
//! keyring (`keyring.rs`): `identity.json`, those of `identities/` and the
//! ones put aside (`identity.previous-…`). A sealed file is an identity
//! file of version 2 whose key a keyring has (`core/src/idfile.rs`).
//!
//! The first rule is that nobody loses who they are:
//!
//! - No file is sealed with a key the keyring may hold in its memory and
//!   nowhere else, as far as anyone can tell. So a new key is on trial
//!   first: an identity that is nobody's is sealed with it
//!   (`identity.keyring.json`), and only once that was opened after the
//!   computer was started anew (on Windows: by a later start of the
//!   program, [`Ring::since`]) are one's own sealed. Until then they lie
//!   there as they are, and the settings say so.
//! - Nobody has to enter a password for this, the keyring's own included:
//!   by themselves files are sealed only with a key that was given back
//!   without a question to the person, by a keyring that was not found
//!   locked since the computer was started. Else only their word does it.
//!   A keyring may be locked later all the same: whoever had to open it is
//!   offered once to switch the sealing off ([`Store::seal_off`]).
//! - Only a file that was written, read back and opened takes the place of
//!   the one before.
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

/// What a new key is tried on: an identity that is nobody's, and what the
/// key has to outlast (`{"since":…,"trial":{…}}`, `Ring::since`). `asked`
/// beside it: when the keyring was last found locked at a start.
const TRIAL: &str = "identity.keyring.json";

/// The folder of what is kept for encrypted channels (`schatter_core::Devices`).
pub(super) const CHANNELS: &str = "channels";

/// What the person chose about the sealing (`{"choice":"off"}`).
const CHOICE: &str = "keyring.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Choice {
    /// Nothing is sealed, and the keyring is left alone.
    Off,
    /// They were offered that, once.
    Offered,
}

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
    /// Each opened a file, or was made here and given back.
    keys: BTreeMap<At, Key>,
    /// The key files are sealed with: one that is known to last.
    with: Option<At>,
    /// There is a key, or could be one, of which that is not known yet.
    on_trial: bool,
    /// Why there is none, once that is known.
    why: Option<Why>,
    /// There is one, and a file sealed with it could not be written.
    unwritten: bool,
}

/// How the first identity's key lies on the disk, for the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keeping {
    Sealed,
    /// As it is, until the next start has seen that the keyring keeps what
    /// it was given.
    Next,
    /// The same, until a start after the computer's own has.
    Boot,
    /// As it is, since the system does not say when it was started.
    Unsure,
    /// As it is, and why.
    Open(Why),
    /// As it is: the person switched the sealing off.
    Off,
    /// As it is: the sealed file could not be written.
    Unwritten,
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

/// A file sealed with a keyring, if `text` is one.
fn sealed(text: &str) -> Option<Locked> {
    match IdentityFile::read(text) {
        Ok(IdentityFile::Locked(file)) if file.keyring().is_some() => Some(file),
        _ => None,
    }
}

/// The keyring entry a file names.
fn at_of(file: &Locked) -> Option<At> {
    let (service, entry) = file.keyring()?;
    Some((service.to_owned(), entry.to_owned()))
}

/// The file of a key on trial, and what the key has to outlast.
struct Trial {
    file: Locked,
    since: Option<String>,
    asked: Option<String>,
}

fn trial(text: &str) -> Option<Trial> {
    // As an earlier version wrote it, which did not ask for that.
    if let Some(file) = sealed(text) {
        return Some(Trial {
            file,
            since: None,
            asked: None,
        });
    }
    let all: serde_json::Value = serde_json::from_str(text).ok()?;
    let word = |name: &str| {
        let word = all.get(name).and_then(|s| s.as_str());
        word.filter(|s| !s.is_empty()).map(str::to_owned)
    };
    Some(Trial {
        file: sealed(&all.get("trial")?.to_string())?,
        since: word("since"),
        asked: word("asked"),
    })
}

/// `identity….json.<process>.<number>.tmp`, as `write_over` names what it
/// writes beside an identity's file.
fn left_behind(name: &str) -> bool {
    let number = |x: &str| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit());
    name.starts_with("identity.")
        && name
            .strip_suffix(".tmp")
            .and_then(|rest| rest.rsplit_once('.'))
            .filter(|(_, n)| number(n))
            .and_then(|(rest, _)| rest.rsplit_once('.'))
            .is_some_and(|(file, process)| {
                number(process) && (file.ends_with(".json") || left_behind(file))
            })
}

/// Whether an identity's file has its key in it as it is.
fn lies_open(path: &Path) -> bool {
    matches!(read(path), Ok(Some(text)) if matches!(IdentityFile::read(&text), Ok(IdentityFile::Open(_))))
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
        if self.off() {
            return identity.export();
        }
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
        if sealed(&text).is_some() {
            return Some(Keeping::Sealed);
        }
        if !self.vault.seals {
            return Some(Keeping::Folder);
        }
        if self.off() {
            return Some(Keeping::Off);
        }
        let held = lock(&self.vault.held);
        if held.unwritten {
            return Some(Keeping::Unwritten);
        }
        if held.on_trial {
            let since = self.vault.ring.as_ref().and_then(|ring| ring.since());
            return Some(match since {
                None => Keeping::Unsure,
                Some(since) if since.starts_with("boot:") => Keeping::Boot,
                Some(_) => Keeping::Next,
            });
        }
        held.why.map(Keeping::Open)
    }

    /// Identities beside the first, ones put aside, and what an end in the
    /// middle of a write left of one, whose keys lie on the disk as they
    /// are.
    pub fn open_beside(&self) -> usize {
        // Not one that is being written right now.
        let _files = self.identity_files();
        let all = self.slots().into_iter().chain(self.previous());
        let left = self.left_behind();
        all.chain(left).filter(|path| lies_open(path)).count()
    }

    /// What an end in the middle of a write left beside the first identity
    /// and beside those of `identities/`.
    fn left_behind(&self) -> Vec<PathBuf> {
        let slots = self.slots();
        let dirs = slots.iter().filter_map(|main| main.parent());
        std::iter::once(self.dir.as_path())
            .chain(dirs)
            .filter_map(|dir| std::fs::read_dir(dir).ok())
            .flat_map(|entries| entries.filter_map(Result::ok).take(4096))
            .filter(|e| left_behind(&e.file_name().to_string_lossy()))
            .map(|e| e.path())
            .collect()
    }

    /// Identities beside the first whose files are sealed and do not open.
    pub fn unopened(&self) -> usize {
        self.slots()
            .iter()
            .filter_map(|path| read(path).ok()?)
            .filter(|text| matches!(self.open_text(text), Err(Unopened::Shut(_))))
            .count()
    }

    /// The file with the key what is kept for encrypted channels is sealed
    /// with: an identity that is nobody's, whose secret is that key. So it
    /// lies on the disk as one's own identities do, is sealed and laid open
    /// with them, and no change of either loses what could be read there.
    fn channels_file(&self) -> PathBuf {
        self.dir.join(CHANNELS).join("identity.json")
    }

    /// That key, made the first time. `None` where it does not open or could
    /// not be kept: sealed with it, nothing there is read or begun anew then.
    pub(super) fn channels_key(&self) -> Option<[u8; 32]> {
        let _files = self.identity_files();
        let path = self.channels_file();
        let text = match read(&path) {
            Ok(text) => text.map(zeroize::Zeroizing::new),
            Err(e) => {
                log::warn!("{}: {e}", path.display());
                return None;
            }
        };
        let found = text.map(|text| match self.open_text(&text) {
            // The keyring was not asked yet, or answered late: now it is, as for
            // an identity (never on the window's thread).
            Err(Unopened::Shut(_)) => match sealed(&text) {
                Some(file) => self.find_key(&file, false).map_err(Unopened::Shut),
                None => Err(Unopened::Not(Problem::Damaged)),
            },
            found => found,
        });
        let identity = match found {
            Some(Ok(identity)) => identity,
            Some(Err(why @ Unopened::Shut(_))) => {
                log::warn!("the keys of encrypted channels: {why}");
                return None;
            }
            // Without it nothing there can be read again. Put aside, and the
            // device begins anew.
            Some(Err(Unopened::Not(why))) => {
                log::warn!("the keys of encrypted channels: {why}");
                let now = crate::ui::time::now_ms();
                let aside = self.dir.join(format!("{CHANNELS}.unreadable.{now}"));
                std::fs::rename(self.dir.join(CHANNELS), aside).ok()?;
                self.new_channels_key(&path)?
            }
            None => self.new_channels_key(&path)?,
        };
        let hex = zeroize::Zeroizing::new(identity.secret_hex());
        let mut key = [0; 32];
        for (byte, pair) in key.iter_mut().zip(hex.as_bytes().chunks(2)) {
            *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
        }
        Some(key)
    }

    fn new_channels_key(&self, path: &Path) -> Option<Identity> {
        let made = Identity::generate("").ok()?;
        let dir = path.parent()?;
        std::fs::create_dir_all(dir).ok()?;
        super::private(dir, 0o700);
        match self.write_identity(path, &made) {
            Ok(()) => Some(made),
            Err(e) => {
                log::warn!("no key for encrypted channels: {e}");
                None
            }
        }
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

    /// The identity in a sealed file, its key asked of the keyring where it
    /// is not known yet. Only with `ask` may the system ask the person.
    pub fn find_key(&self, file: &Locked, ask: bool) -> Result<Identity, Why> {
        let at = at_of(file).ok_or(Why::Wrong)?;
        let open = |key: &Key| file.open_with(key).map_err(|_| Why::Wrong);
        if let Some(key) = lock(&self.vault.held).keys.get(&at) {
            return open(key);
        }
        let ring = self.vault.ring.as_ref().ok_or(Why::None)?;
        // Sealed by another kind of system: this one's has no such entry.
        if ring.service() != at.0 {
            return Err(Why::Wrong);
        }
        let key = ring.find(&at.1, ask)?;
        // Remembered only if it is the one: a wrong one is asked for again.
        let identity = open(&key)?;
        lock(&self.vault.held).keys.insert(at, key);
        Ok(identity)
    }

    /// Finds the keys the identities here are sealed with. An error where
    /// the first one's is not found: then there is nobody to be.
    pub fn open_ring(&self, ask: bool) -> Result<(), Why> {
        let at = |path: &Path| sealed(&read(path).ok()??);
        let first = at(&self.dir.join("identity.json"));
        if let Some(first) = first {
            let found = self.find_key(&first, ask);
            let mut held = lock(&self.vault.held);
            held.why = found.as_ref().err().copied();
            found?;
            held.with = at_of(&first);
        } else if self.vault.seals && !self.off() && !lock(&self.vault.held).on_trial {
            // The key made by an earlier start. Nothing hangs on that one:
            // the person is not asked for it.
            if let Some(found) = self.try_again(false) {
                lock(&self.vault.held).why = found.err();
            }
        }
        // The others where it goes without a question of its own.
        let mut others = self.slots();
        others.push(self.channels_file());
        for other in others.iter().filter_map(|path| at(path)) {
            if let Err(why) = self.find_key(&other, false) {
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

    /// Asks for the key on trial, if there is one. Once it has outlasted
    /// what it has to, it is the one to seal with; else it stays on trial.
    fn try_again(&self, ask: bool) -> Option<Result<(), Why>> {
        let text = read(&self.dir.join(TRIAL)).ok()??;
        let Trial { file, since, asked } = trial(&text)?;
        let now = self.vault.ring.as_ref().and_then(|ring| ring.since());
        let all = || serde_json::from_str::<serde_json::Value>(&text).ok();
        if let Err(why) = self.find_key(&file, ask) {
            // Whoever opens it by other means meanwhile did not mean this.
            if why == Why::Locked
                && !ask
                && asked != now
                && let (Some(now), Some(mut all)) = (&now, all())
                && all.get("trial").is_some()
            {
                all["asked"] = now.as_str().into();
                let text = all.to_string();
                if let Err(e) = write_checked(&self.dir.join(TRIAL), &text, |back| back == text) {
                    log::warn!("not noted that the keyring was locked: {e}");
                }
            }
            return Some(Err(why));
        }
        if since.is_some() && now.is_some() && since != now && (ask || asked != now) {
            lock(&self.vault.held).with = at_of(&file);
            return Some(Ok(()));
        }
        lock(&self.vault.held).on_trial = true;
        // It was not said before what it has to outlast: from now on it is.
        if since.is_none()
            && let Some(now) = now
            && let Some(all) = all()
            && let Err(e) = self.write_trial(&now, all.get("trial").unwrap_or(&all))
        {
            log::warn!("no key on trial: {e}");
        }
        Some(Ok(()))
    }

    fn write_trial(&self, since: &str, file: &serde_json::Value) -> Result<(), String> {
        let text = serde_json::json!({ "since": since, "trial": file }).to_string();
        write_checked(&self.dir.join(TRIAL), &text, |back| back == text)
    }

    /// Seals every identity's file that is still open, or puts a new key on
    /// trial. An error says why they stay as they are.
    pub fn seal_all(&self, ask: bool) -> Result<(), Why> {
        if !self.vault.seals {
            return Err(Why::None);
        }
        let was_off = self.off();
        if was_off && !ask {
            return Ok(());
        }
        lock(&self.vault.held).unwritten = false;
        let known = self.key_to_seal_with(ask);
        lock(&self.vault.held).why = known.err();
        let known = known?;
        // Only now is it switched on again: a question that was closed
        // changes nothing.
        if was_off && let Err(e) = self.choose(Some(Choice::Offered)) {
            log::warn!("still switched off: {e}");
            return Err(Why::Wrong);
        }
        if !known {
            return Ok(());
        }
        let files = self.identity_files();
        let mut all = vec![self.dir.join("identity.json")];
        all.extend(self.slots());
        all.extend(self.previous());
        all.push(self.channels_file());
        // Sealed where they are: whose they are is not lost with them.
        all.extend(self.left_behind());
        let mut left = 0;
        for path in all {
            let Ok(Some(text)) = read(&path) else {
                continue;
            };
            let text = zeroize::Zeroizing::new(text);
            if let Ok(IdentityFile::Open(identity)) = IdentityFile::read(&text)
                && let Err(e) = self.write_identity(&path, &identity)
            {
                // The others all the same.
                log::warn!("not sealed: {e}");
                left += 1;
            }
        }
        if left > 0 {
            drop(files);
            // The first one is not sealed: then it is switched off as before.
            if was_off && lies_open(&self.dir.join("identity.json")) {
                if let Err(e) = self.seal_off() {
                    log::warn!("{e}");
                }
                return Err(Why::Wrong);
            }
            lock(&self.vault.held).unwritten = true;
            return Err(Why::Wrong);
        }
        Ok(())
    }

    /// Whether there is a key to seal with. If not there is one on trial
    /// now: made, kept by the keyring and given back.
    fn key_to_seal_with(&self, ask: bool) -> Result<bool, Why> {
        let why = {
            let held = lock(&self.vault.held);
            if held.with.is_some() {
                return Ok(true);
            }
            if held.on_trial {
                return Ok(false);
            }
            held.why
        };
        // One asked for at the start, and not to be had: only with the
        // person's word is it asked for again.
        if let Some(why) = why.filter(|why| !ask && *why != Why::Wrong)
            && self.dir.join(TRIAL).is_file()
        {
            return Err(why);
        }
        match self.try_again(ask) {
            Some(Ok(())) => return Ok(lock(&self.vault.held).with.is_some()),
            // The keyring did not keep it. Nothing was sealed with it.
            None | Some(Err(Why::Wrong)) => {}
            Some(Err(why)) => return Err(why),
        }
        let ring = self.vault.ring.as_ref().ok_or(Why::None)?;
        let key: Key = crate::keyring::random()?;
        let entry = ring.keep(&key, ask)?;
        let useless = |why: Why| {
            ring.forget(&entry);
            Err(why)
        };
        match ring.find(&entry, false) {
            Ok(back) if *back == *key => {}
            back => return useless(back.err().unwrap_or(Why::Wrong)),
        }
        let nobody = Identity::generate("").map_err(|_| Why::None)?;
        let text = nobody.sealed(ring.service(), &entry, &key);
        let Some(file) = text.ok().and_then(|t| serde_json::from_str(&t).ok()) else {
            return useless(Why::Wrong);
        };
        // Where the system does not say, it is on trial for as long.
        let since = ring.since().unwrap_or_default();
        if let Err(e) = self.write_trial(&since, &file) {
            log::warn!("no key on trial: {e}");
            lock(&self.vault.held).unwritten = true;
            return useless(Why::Wrong);
        }
        let mut held = lock(&self.vault.held);
        held.keys.insert((ring.service().to_owned(), entry), key);
        held.on_trial = true;
        Ok(false)
    }

    /// Removes what an end in the middle of a write left behind: files that
    /// were to take the place of an identity's, which may have a key in
    /// them as it is. Only beside an `identity.json` that is there and
    /// reads (else one may be all there is), and never while an identity is
    /// being written.
    fn sweep(&self) {
        let _files = self.identity_files();
        let mut mains = vec![self.dir.join("identity.json")];
        mains.extend(self.slots());
        mains.push(self.channels_file());
        for main in mains {
            let whole = matches!(read(&main), Ok(Some(text)) if IdentityFile::read(&text).is_ok());
            let dir = main.parent().filter(|_| whole);
            let Some(entries) = dir.and_then(|dir| std::fs::read_dir(dir).ok()) else {
                continue;
            };
            for left in entries.filter_map(Result::ok).take(4096) {
                if left_behind(&left.file_name().to_string_lossy())
                    && let Err(e) = std::fs::remove_file(left.path())
                {
                    log::warn!("{}: {e}", left.path().display());
                }
            }
        }
    }

    fn choice(&self) -> Option<Choice> {
        let text = read(&self.dir.join(CHOICE)).ok()??;
        let all: serde_json::Value = serde_json::from_str(&text).ok()?;
        match all.get("choice")?.as_str()? {
            "off" => Some(Choice::Off),
            "offered" => Some(Choice::Offered),
            _ => None,
        }
    }

    fn choose(&self, choice: Option<Choice>) -> Result<(), String> {
        let word = match choice {
            Some(Choice::Off) => "off",
            Some(Choice::Offered) => "offered",
            None => "",
        };
        let text = serde_json::json!({ "choice": word }).to_string();
        write_checked(&self.dir.join(CHOICE), &text, |back| back == text)
    }

    fn off(&self) -> bool {
        self.choice() == Some(Choice::Off)
    }

    /// Whether to offer to switch the sealing off: the person had to open
    /// the keyring for it, and was never offered that. Once.
    pub fn offers_off(&self) -> bool {
        let asked = self.vault.ring.as_ref().is_some_and(|ring| ring.asked());
        asked
            && self.keeping() == Some(Keeping::Sealed)
            && self.choice().is_none()
            && self.choose(Some(Choice::Offered)).is_ok()
    }

    /// Keeps every identity here as it is from now on, and leaves the
    /// keyring alone. The choice is written first: a start that finds a
    /// sealed file then goes on with this. An error only while nothing
    /// was changed.
    pub fn seal_off(&self) -> Result<(), String> {
        let before = self.choice();
        self.choose(Some(Choice::Off))?;
        self.lay_open().inspect_err(|_| {
            if let Err(e) = self.choose(before) {
                log::warn!("{e}");
            }
        })
    }

    /// Writes as it is what is sealed and opens without a question. Each
    /// file takes the place of the sealed one only once it was read back.
    /// An error where the first one could not be written.
    fn lay_open(&self) -> Result<(), String> {
        let first = self.dir.join("identity.json");
        let mut others = self.slots();
        others.extend(self.previous());
        others.extend(self.left_behind());
        others.push(self.channels_file());
        // Asked before the files are held: it may take long.
        for file in others.iter().filter_map(|path| sealed(&read(path).ok()??)) {
            if self
                .find_key(&file, false)
                .is_err_and(|why| why != Why::Wrong)
            {
                break;
            }
        }
        let _files = self.identity_files();
        let open = |path: &Path| {
            let Ok(Some(text)) = read(path) else {
                return Ok(());
            };
            if sealed(&text).is_none() {
                return Ok(());
            }
            let identity = self.open_text(&text).map_err(|e| e.to_string())?;
            self.write_identity(path, &identity)
        };
        open(&first)?;
        for path in others {
            if let Err(e) = open(&path) {
                log::warn!("still sealed: {e}");
            }
        }
        let mut held = lock(&self.vault.held);
        (held.with, held.on_trial, held.unwritten, held.why) = (None, false, false, None);
        Ok(())
    }

    /// With the first identity open: what is still open is sealed, for
    /// which the system may not ask the person, or what is still sealed
    /// laid open, where that was chosen.
    pub fn once_open(&self) {
        if self.off() {
            if let Err(e) = self.lay_open() {
                log::warn!("still sealed: {e}");
            }
        } else if self.vault.seals
            && let Err(why) = self.seal_all(false)
        {
            log::info!("the identities are not sealed: {}", why.name());
        }
    }

    /// What is done with the keyring at the start, beside the window's
    /// thread: the identities here are opened, for which the system may ask
    /// the person for the keyring's password, and what is still open is
    /// sealed, for which it may not. Says when it is over. Called by the one
    /// program there is for this folder (`rune::single_instance`).
    pub fn begin(self: &Arc<Self>, ask: bool) -> mpsc::Receiver<Result<(), Why>> {
        let (tx, rx) = mpsc::channel();
        let store = self.clone();
        let started = std::thread::Builder::new()
            .name("seal".into())
            .spawn(move || {
                let opened = store.open_ring(ask);
                store.sweep();
                if opened.is_ok() {
                    store.once_open();
                }
                let _ = tx.send(opened);
            });
        if let Err(e) = started {
            log::error!("no thread for the keyring: {e}");
        }
        rx
    }

    /// `identity`, out of a file or made new, takes the place of the first,
    /// which did not open and said it is `was`. The sealed file is put
    /// aside as it is. An error only while nothing was changed.
    pub fn take_place(&self, identity: &Identity, was: &str) -> Result<(), String> {
        self.replace_identity(identity)?;
        let quietly = |what: Result<(), String>| {
            if let Err(e) = what {
                log::warn!("{e}");
            }
        };
        if identity.id() != was {
            // Another person's pictures are not theirs to wear.
            quietly(self.save_avatar(None, None));
            quietly(self.forget_card(None));
        }
        // Kept beside the first until now: it is the first, with what it
        // looks like, and no longer there, where its next name would go.
        let Some(slot) = self
            .slot(identity.id())
            .filter(|s| s.join("identity.json").is_file())
        else {
            return Ok(());
        };
        for picture in ["avatar", "card"] {
            let (from, to) = (slot.join(picture), self.dir.join(picture));
            if from.is_file() {
                quietly(std::fs::rename(&from, &to).map_err(|e| e.to_string()));
            }
        }
        let _files = self.identity_files();
        // A seal of its own that does not open is kept, as any other.
        let kept = match read(&slot.join("identity.json")) {
            Ok(Some(text)) if self.open_text(&text).is_err() => {
                self.keep_previous(&identity.id()[..8], &text).map(drop)
            }
            Ok(_) => Ok(()),
            Err(e) => Err(e.to_string()),
        };
        quietly(kept.and_then(|()| self.remove_identity(identity.id())));
        Ok(())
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

    /// The computer started anew and the program with it, with this keyring.
    fn start(dir: &Path, bus: &Bus) -> Arc<Store> {
        static BOOTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        bus.boot(Some(
            BOOTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        ));
        again(dir, bus)
    }

    /// Only the program started once more.
    fn again(dir: &Path, bus: &Bus) -> Arc<Store> {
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

    /// Started as often as it takes for everything to be sealed.
    fn settled(dir: &Path, bus: &Bus) -> Arc<Store> {
        assert_eq!(start(dir, bus).begin(true).recv().unwrap(), Ok(()));
        let store = start(dir, bus);
        assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
        assert_eq!(store.keeping(), Some(Keeping::Sealed));
        store
    }

    #[test]
    fn what_lay_open_is_sealed_once_the_key_outlasted_the_computer() {
        let (dir, bus) = (scratch("moves"), Bus::start());
        let own = older(&dir);
        let was = files(&dir);
        let store = start(&dir, &bus);
        assert_eq!(store.keeping(), None, "not asked yet");
        assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
        // The key is known to nothing but this run and the keyring's
        // memory: all lies there as it did, and that is said.
        assert_eq!(store.keeping(), Some(Keeping::Boot));
        for (path, data) in &was {
            assert_eq!(&std::fs::read(path).unwrap(), data);
        }
        // Another identity, and one more try, change nothing of that.
        let lu = Identity::generate("Lu").unwrap();
        assert_eq!(store.add_identity(&lu), Ok(true));
        assert_eq!(store.seal_all(true), Ok(()));
        assert!(readable(&dir, &lu.secret_hex()));
        store.remove_identity(lu.id()).unwrap();
        assert_eq!(bus.count(), 1, "one key for all");
        // Nor does the program started again: the keyring still runs.
        for _ in 0..2 {
            let store = again(&dir, &bus);
            assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
            assert_eq!(store.seal_all(true), Ok(()));
            assert_eq!(store.keeping(), Some(Keeping::Boot));
            for (path, data) in &was {
                assert_eq!(&std::fs::read(path).unwrap(), data);
            }
            assert_eq!(bus.count(), 1);
        }
        let store = start(&dir, &bus);
        assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
        // The thread is over once it has said so.
        assert_eq!(store.keeping(), Some(Keeping::Sealed));
        for identity in &own {
            assert!(!readable(&dir, &identity.secret_hex()), "{identity:?}");
        }
        assert_eq!((bus.count(), store.open_beside()), (1, 0));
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
        // A name changed, and one more made: sealed at once, with a key
        // that is known to last.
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

    /// A keyring that has a key only as long as it runs: however often the
    /// program is started in one login, nobody is sealed with a key that
    /// is gone at the next.
    #[test]
    fn a_keyring_that_forgets_costs_nobody_anything() {
        let (dir, bus) = (scratch("forgets"), Bus::start());
        let own = older(&dir);
        for _ in 0..3 {
            for store in [start(&dir, &bus), again(&dir, &bus), again(&dir, &bus)] {
                assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
                assert_eq!(store.keeping(), Some(Keeping::Boot));
                for identity in &own {
                    assert!(readable(&dir, &identity.secret_hex()));
                }
                assert_eq!(bus.count(), 1, "the one of now");
            }
            bus.reset();
        }
        // It learned to keep them.
        settled(&dir, &bus);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Where nobody can tell whether the computer was started anew, the
    /// keys stay as they are, and that is said.
    #[test]
    fn a_system_that_does_not_say_when_it_was_started_seals_nothing() {
        let (dir, bus) = (scratch("unsure"), Bus::start());
        let own = older(&dir);
        bus.boot(None);
        for _ in 0..3 {
            let store = again(&dir, &bus);
            assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
            assert_eq!(store.keeping(), Some(Keeping::Unsure));
            assert!(readable(&dir, &own[0].secret_hex()));
            assert_eq!(bus.count(), 1);
        }
        // It says so from now on, or the key is on trial since a version
        // that did not ask: it counts from here.
        settled(&dir, &bus);
        // And what is sealed stays so.
        bus.boot(None);
        let store = again(&dir, &bus);
        assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
        assert_eq!(store.keeping(), Some(Keeping::Sealed));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_key_on_trial_from_an_earlier_version_is_tried_from_now_on() {
        let (dir, bus) = (scratch("earlier"), Bus::start());
        let own = older(&dir);
        start(&dir, &bus).begin(true).recv().unwrap().unwrap();
        let path = dir.join(TRIAL);
        let all: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        std::fs::write(&path, all["trial"].to_string()).unwrap();
        let store = start(&dir, &bus);
        assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
        assert_eq!(store.keeping(), Some(Keeping::Boot));
        assert!(readable(&dir, &own[0].secret_hex()));
        let store = start(&dir, &bus);
        assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
        assert_eq!((store.keeping(), bus.count()), (Some(Keeping::Sealed), 1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A key left in a file that never got its name is counted, and sealed
    /// where it is: it may be all there is of somebody.
    #[test]
    fn what_was_left_of_a_new_identity_is_counted_and_sealed() {
        let (dir, bus) = (scratch("half"), Bus::start());
        older(&dir);
        settled(&dir, &bus);
        let half = Identity::generate("Half").unwrap();
        let slot = dir.join(IDENTITIES).join(&half.id()[..16]);
        std::fs::create_dir_all(&slot).unwrap();
        let left = slot.join("identity.json.17.0.tmp");
        std::fs::write(&left, half.export()).unwrap();
        let store = again(&dir, &bus);
        assert_eq!(store.open_ring(true), Ok(()));
        assert_eq!(store.keeping(), Some(Keeping::Sealed));
        assert_eq!(store.open_beside(), 1);
        assert_eq!(store.seal_all(true), Ok(()));
        assert_eq!(store.open_beside(), 0);
        assert!(!readable(&dir, &half.secret_hex()));
        let kept = std::fs::read_to_string(&left).unwrap();
        assert_eq!(store.open_text(&kept).unwrap().id(), half.id());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The key of what is kept for encrypted channels goes the way of one's
    /// identities: sealed with them, laid open with them, and the same key
    /// through all of it, or what could be read there were lost.
    #[test]
    fn the_key_of_encrypted_channels_is_sealed_and_never_another() {
        let (dir, bus) = (scratch("channels"), Bus::start());
        older(&dir);
        let store = start(&dir, &bus);
        assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
        let key = store.channels_key().unwrap();
        let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
        assert!(readable(&dir, &hex), "the keyring is on trial");
        assert_eq!(store.channels_key(), Some(key));
        // It is nobody's: no identity of one's own, and not counted as one.
        assert!(store.identities().iter().all(|i| i.secret_hex() != hex));
        settled(&dir, &bus);
        let store = again(&dir, &bus);
        assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
        assert!(!readable(&dir, &hex), "sealed with the others");
        assert_eq!(store.channels_key(), Some(key));
        // Not asked yet, or answered too late before: it is asked now. Locked or
        // without an answer there is no key, and no new one.
        assert_eq!(start(&dir, &bus).channels_key(), Some(key));
        for (locked, silent) in [(true, false), (false, true)] {
            bus.way(|w| (w.locked, w.silent) = (locked, silent));
            let store = start(&dir, &bus);
            assert_eq!(store.channels_key(), None);
            bus.way(|w| (w.locked, w.silent) = (false, false));
            assert_eq!(store.channels_key(), Some(key));
        }
        // Switched off: it lies there as it is, and is the same.
        store.seal_off().unwrap();
        assert!(readable(&dir, &hex));
        assert_eq!(start(&dir, &bus).channels_key(), Some(key));
        // One that does not read is put aside with what it was for.
        std::fs::write(store.channels_file(), "{").unwrap();
        let new = store.channels_key().unwrap();
        assert_ne!(new, key);
        assert_eq!(store.channels_key(), Some(new));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_new_identity_is_sealed_once_the_key_is_known_to_last() {
        let (dir, bus) = (scratch("first"), Bus::start());
        let store = start(&dir, &bus);
        assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
        let made = store.identity("Mo").unwrap();
        assert_eq!(store.keeping(), Some(Keeping::Boot));
        let store = start(&dir, &bus);
        assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
        assert!(!readable(&dir, &made.secret_hex()));
        assert_eq!(store.keeping(), Some(Keeping::Sealed));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// One file that cannot be written does not keep the others open, and
    /// is not passed over in silence.
    #[test]
    fn a_file_that_cannot_be_sealed_is_counted_and_the_others_are() {
        let (dir, bus) = (scratch("unwritten"), Bus::start());
        let own = older(&dir);
        start(&dir, &bus).begin(true).recv().unwrap().unwrap();
        // Nothing can take the place of a folder's file whose name is
        // too long to have anything beside it. (Rights would not stop root.)
        let long = format!("identity.previous-{}.json", "x".repeat(230));
        std::fs::write(dir.join(&long), own[2].export()).unwrap();
        let store = start(&dir, &bus);
        assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
        assert_eq!(store.keeping(), Some(Keeping::Sealed), "the first is");
        assert_eq!(store.open_beside(), 1);
        assert!(!readable(&dir, &own[0].secret_hex()) && !readable(&dir, &own[1].secret_hex()));
        assert_eq!(store.seal_all(true), Err(Why::Wrong));
        std::fs::rename(dir.join(&long), dir.join("identity.previous-x.json")).unwrap();
        assert_eq!(store.seal_all(true), Ok(()));
        assert_eq!(store.open_beside(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What a crash left beside an identity's file goes, and nothing else;
    /// and not where it may be all there is.
    #[test]
    fn what_was_left_of_a_write_goes_once_the_file_is_there() {
        let (dir, bus) = (scratch("left"), Bus::start());
        let own = older(&dir);
        let slot = dir.join(IDENTITIES).join(&own[1].id()[..16]);
        let lone = dir.join(IDENTITIES).join("0".repeat(16));
        std::fs::create_dir_all(&lone).unwrap();
        let left = [
            dir.join("identity.json.17.0.tmp"),
            dir.join("identity.previous-aaaaaaaa-1.json.4242.13.tmp"),
            slot.join("identity.json.17.2.tmp"),
        ];
        let stays = [
            lone.join("identity.json.17.0.tmp"),
            dir.join("identity.json.old.tmp"),
            dir.join("identity.json.17.x.tmp"),
            dir.join("server.json.17.0.tmp"),
            dir.join("my-identity.json.17.0.tmp"),
        ];
        for path in left.iter().chain(&stays) {
            std::fs::write(path, own[0].export()).unwrap();
        }
        start(&dir, &bus).begin(true).recv().unwrap().unwrap();
        assert!(left.iter().all(|p| !p.exists()), "{left:?}");
        assert!(stays.iter().all(|p| p.exists()), "{stays:?}");
        // The first does not read: what lies beside it may be all there is.
        std::fs::write(dir.join("identity.json"), "torn").unwrap();
        std::fs::write(&left[0], own[0].export()).unwrap();
        start(&dir, &bus).begin(true).recv().unwrap().unwrap();
        assert!(left[0].exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// One kept beside the first takes its place: with its pictures, and
    /// not kept twice, so that its next name is there at the next start.
    #[test]
    fn one_kept_beside_the_first_that_takes_its_place_is_there_once() {
        let (dir, bus) = (scratch("beside"), Bus::start());
        let own = older(&dir);
        let store = settled(&dir, &bus);
        store.save_avatar(None, Some(b"mo")).unwrap();
        store.save_card(None, Some(b"mo's")).unwrap();
        store.save_avatar(Some(own[1].id()), Some(b"pia")).unwrap();
        // The keyring is set up anew: neither opens any more.
        let anew = Bus::start();
        let store = start(&dir, &anew);
        assert_eq!(store.begin(true).recv().unwrap(), Err(Why::Wrong));
        let sealed = files(&dir);
        store.take_place(&own[1], own[0].id()).unwrap();
        assert_eq!(store.avatar(None).as_deref(), Some(&b"pia"[..]));
        assert_eq!(store.card(None), None, "Mo's is not worn by Pia");
        assert!(store.identities().is_empty() && store.unopened() == 0);
        let mut renamed = own[1].clone();
        renamed.name = "Pia B".into();
        store.save_identity(&renamed).unwrap();
        assert_eq!(start(&dir, &anew).identity("x").unwrap().name, "Pia B");
        // Both seals are put aside as they were, for a keyring that is back.
        let now: Vec<_> = files(&dir).into_values().collect();
        for (path, data) in sealed {
            let name = path.file_name().unwrap().to_string_lossy();
            if name == "identity.json" {
                assert!(now.contains(&data), "{}", path.display());
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A key that opens nothing is not remembered: the next try asks again.
    #[test]
    fn a_wrong_key_is_asked_for_again() {
        let (dir, bus) = (scratch("wrong-once"), Bus::start());
        let own = older(&dir);
        settled(&dir, &bus);
        bus.way(|w| w.lies = Some(vec![9; 32]));
        let store = start(&dir, &bus);
        assert_eq!(store.begin(true).recv().unwrap(), Err(Why::Wrong));
        bus.way(|w| w.lies = None);
        assert_eq!(store.open_ring(true), Ok(()));
        assert_eq!(store.identity("x").unwrap().id(), own[0].id());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Locked, silent, gone, set up anew, lying: each is said, nothing is
    /// written and nobody new is made; and once it opens again it is who
    /// it was.
    #[test]
    fn a_keyring_that_does_not_open_changes_nothing() {
        let (dir, bus) = (scratch("shut"), Bus::start());
        let own = older(&dir);
        settled(&dir, &bus);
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
        settled(&dir, &bus);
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
        assert_eq!(store.keeping(), Some(Keeping::Boot));
        assert_eq!(store.unopened(), 1);
        let store = start(&dir, &anew);
        assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
        assert!(!readable(&dir, &own[0].secret_hex()));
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
            bus.boot(Some(7));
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
        assert_eq!(store.keeping(), Some(Keeping::Boot));
        // Locked at the next start too: the key on trial waits, and once
        // the person opens the keyring it has outlasted the computer.
        bus.way(|w| w.locked = true);
        let store = start(&dir, &bus);
        assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
        assert_eq!(store.keeping(), Some(Keeping::Open(Why::Locked)));
        assert_eq!(store.seal_all(true), Ok(()));
        assert_eq!(store.keeping(), Some(Keeping::Sealed));
        assert_eq!(bus.count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// By itself nobody is sealed with a key the keyring wants a password
    /// for: not while it is locked, nor once the person has opened it for
    /// something else. Their word does it, or a start with it open.
    #[test]
    fn by_itself_only_a_keyring_that_asks_for_nothing_seals() {
        let (dir, bus) = (scratch("quiet"), Bus::start());
        let own = older(&dir);
        let opened = |store: &Arc<Store>, keeping: Keeping| {
            assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
            assert_eq!(store.keeping(), Some(keeping));
            assert!(!store.offers_off());
        };
        opened(&start(&dir, &bus), Keeping::Boot);
        bus.way(|w| w.locked = true);
        opened(&start(&dir, &bus), Keeping::Open(Why::Locked));
        bus.way(|w| w.locked = false);
        opened(&again(&dir, &bus), Keeping::Boot);
        assert!(own.iter().all(|i| readable(&dir, &i.secret_hex())));
        assert_eq!(bus.way(|w| w.asked), 0, "nobody was asked");
        let kept = files(&dir);
        // On their word.
        bus.way(|w| w.locked = true);
        let store = again(&dir, &bus);
        opened(&store, Keeping::Open(Why::Locked));
        assert_eq!(store.seal_all(true), Ok(()));
        assert_eq!(store.keeping(), Some(Keeping::Sealed));
        assert_eq!(bus.way(|w| w.asked), 1);
        // By itself, once the computer came up with it open.
        for (path, data) in kept {
            std::fs::write(path, data).unwrap();
        }
        opened(&start(&dir, &bus), Keeping::Sealed);
        assert_eq!((bus.way(|w| w.asked), bus.count()), (1, 1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Whoever had to enter a password is offered once to do without; then
    /// every key lies open again and the keyring is left alone, until the
    /// sealing is switched on again.
    #[test]
    fn switched_off_nobody_is_asked_again() {
        let (dir, bus) = (scratch("off"), Bus::start());
        let own = older(&dir);
        settled(&dir, &bus);
        let begun = |bus: &Bus| {
            let store = start(&dir, bus);
            let said = store.begin(true).recv().unwrap();
            (store, said)
        };
        bus.way(|w| w.locked = true);
        let (store, said) = begun(&bus);
        assert_eq!((said, bus.way(|w| w.asked)), (Ok(()), 1));
        assert!(store.offers_off() && !store.offers_off(), "once");
        bus.way(|w| w.locked = true);
        let (store, _) = begun(&bus);
        assert!(!store.offers_off());
        store.seal_off().unwrap();
        assert_eq!(store.keeping(), Some(Keeping::Off));
        assert_eq!(store.identity("x").unwrap().id(), own[0].id());
        for identity in &own {
            assert!(readable(&dir, &identity.secret_hex()));
        }
        // Nobody, whatever the keyring: locked, or none at all.
        let asked = bus.way(|w| (w.locked = true, w.asked).1);
        for bus in [&bus, &Bus::empty(), &bus] {
            let (store, said) = begun(bus);
            assert_eq!((said, store.seal_all(false)), (Ok(()), Ok(())));
            assert_eq!(store.keeping(), Some(Keeping::Off));
            assert_eq!(store.identity("x").unwrap().id(), own[0].id());
            assert_eq!((store.unopened(), store.offers_off()), (0, false));
        }
        assert_eq!(bus.way(|w| w.asked), asked);
        let (store, _) = begun(&bus);
        let lu = Identity::generate("Lu").unwrap();
        assert_eq!(store.add_identity(&lu), Ok(true));
        assert!(readable(&dir, &lu.secret_hex()));
        // On again: with the key the keyring has kept all along.
        assert_eq!(store.seal_all(true), Ok(()));
        assert_eq!(store.keeping(), Some(Keeping::Sealed));
        for identity in own.iter().chain([&lu]) {
            assert!(!readable(&dir, &identity.secret_hex()));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A question that was closed, or no keyring at all, does not switch it
    /// on again: nobody is sealed by itself after that.
    #[test]
    fn switched_off_it_stays_so_until_something_was_sealed() {
        let (dir, bus) = (scratch("still-off"), Bus::start());
        let own = older(&dir);
        start(&dir, &bus).begin(true).recv().unwrap().unwrap();
        let store = start(&dir, &bus);
        store.seal_off().unwrap();
        let is_off = |store: &Store| {
            assert_eq!(store.keeping(), Some(Keeping::Off));
            assert!(own.iter().all(|i| readable(&dir, &i.secret_hex())));
        };
        bus.way(|w| (w.locked, w.dismissed) = (true, true));
        let store = start(&dir, &bus);
        assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
        assert_eq!(store.seal_all(true), Err(Why::Locked));
        is_off(&store);
        let store = start(&dir, &Bus::empty());
        assert_eq!(store.seal_all(true), Err(Why::None));
        is_off(&store);
        bus.way(|w| (w.locked, w.dismissed) = (false, false));
        for _ in 0..3 {
            let store = start(&dir, &bus);
            assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
            is_off(&store);
        }
        // Sealed, it is on.
        let store = start(&dir, &bus);
        assert_eq!(store.seal_all(true), Ok(()));
        assert_eq!(store.keeping(), Some(Keeping::Sealed));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Ended anywhere on the way, everybody is there, and the next start
    /// goes on with it. Where the first cannot be laid open nothing changes.
    #[test]
    fn switching_off_in_part_loses_nobody() {
        let (dir, bus) = (scratch("half-off"), Bus::start());
        let own = older(&dir);
        settled(&dir, &bus);
        let sealed: Vec<_> = files(&dir)
            .into_iter()
            .filter(|(path, _)| !path.ends_with(TRIAL))
            .collect();
        // Without the keyring that has the key it cannot be done.
        let gone = Bus::empty();
        let store = again(&dir, &gone);
        assert!(store.seal_off().is_err());
        assert!(!store.off());
        for (path, data) in &sealed {
            assert_eq!(&std::fs::read(path).unwrap(), data);
        }
        let store = again(&dir, &bus);
        assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
        store.seal_off().unwrap();
        let open = files(&dir);
        // Each file sealed or open, in any mixture, and the choice made.
        for mixture in 0..1u32 << sealed.len() {
            for (n, (path, data)) in sealed.iter().enumerate() {
                let data = if mixture & (1 << n) == 0 {
                    data
                } else {
                    &open[path]
                };
                std::fs::write(path, data).unwrap();
            }
            let store = start(&dir, &bus);
            assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
            assert_eq!(store.keeping(), Some(Keeping::Off), "{mixture:b}");
            assert_eq!(store.identity("x").unwrap().id(), own[0].id());
            for identity in &own {
                assert!(readable(&dir, &identity.secret_hex()), "{mixture:b}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A sealed file somebody changed does not open, and is not taken for
    /// a damaged one.
    #[test]
    fn a_sealed_file_that_was_changed_is_shut() {
        let (dir, bus) = (scratch("changed"), Bus::start());
        older(&dir);
        settled(&dir, &bus);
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

/// With DPAPI, which has no memory to lose: a later run of the program is
/// enough, and the same run is not.
#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    #[test]
    fn a_later_run_of_the_program_is_enough() {
        let dir = std::env::temp_dir().join(format!("schatter-seal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let begun = || {
            let store = Store::at(&dir).unwrap();
            let store = Arc::new(store.with_ring(crate::keyring::system(), true));
            assert_eq!(store.begin(true).recv().unwrap(), Ok(()));
            store
        };
        let made = begun().identity("Mo").unwrap();
        for _ in 0..2 {
            assert_eq!(begun().keeping(), Some(Keeping::Next));
        }
        // As if another run had made it.
        let path = dir.join(TRIAL);
        let text = std::fs::read_to_string(&path).unwrap();
        let mut all: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert!(all["since"].as_str().unwrap().starts_with("run:"));
        all["since"] = "run:another".into();
        std::fs::write(&path, all.to_string()).unwrap();
        let store = begun();
        assert_eq!(store.keeping(), Some(Keeping::Sealed));
        assert_eq!(store.identity("x").unwrap().id(), made.id());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
