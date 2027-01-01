//! This program as a device in encrypted channels ([`crate::enc`]), and
//! where it keeps what that takes: the groups' state and the keys of what was
//! written, as files in a folder of the program's
//! (docs/design/channel-encryption.md, §7).
//!
//! Each thing is a file of its own, written beside the old one and renamed
//! over it, so that after a crash it is there as it was or as it is. Where
//! the program has a key for it, from the system's keyring or Android's
//! Keystore, every file is sealed with that.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use schatter_mls::machine::Put;
use schatter_mls::{At, Error as MlsError, Machine, Out, Status};
use schatter_proto as proto;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::identity::{Identity, random_bytes};
use crate::wire::{Ended, Line, Trouble, What};

/// One program's devices: one for each of its identities on each server.
/// One of these for the whole program, handed to every session
/// ([`crate::Options::devices`]).
#[derive(Clone)]
pub struct Devices(Arc<Inner>);

struct Inner {
    kind: String,
    dir: PathBuf,
    key: Option<Zeroizing<[u8; 32]>>,
    open: Mutex<HashMap<(String, String), Slot>>,
}

/// Opened by the first session that needs it and kept for the next one.
pub(crate) type Slot = Arc<tokio::sync::Mutex<Place>>;

#[derive(Default)]
pub(crate) struct Place {
    pub room: Option<Room>,
    /// The session it works for: the latest. One before it, whose
    /// connection has not ended yet, leaves it alone.
    pub session: u64,
}

impl fmt::Debug for Devices {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Devices({})", self.0.kind)
    }
}

impl Devices {
    /// `kind` is what this program calls itself, one of
    /// [`schatter_proto::DEVICE_KINDS`]. `dir` is a folder of its own, made
    /// when it is needed, and not one that goes into a backup: a copy of an
    /// older state is of no use and would only confuse the channels. `key`
    /// seals the files; without one they lie there as they are, and with one
    /// those that do are sealed.
    pub fn new(kind: &str, dir: impl Into<PathBuf>, key: Option<[u8; 32]>) -> Self {
        Self(Arc::new(Inner {
            kind: kind.to_owned(),
            dir: dir.into(),
            key: key.map(Zeroizing::new),
            open: Mutex::default(),
        }))
    }

    pub(crate) fn slot(&self, server: &str, user: &str) -> Slot {
        let mut open = self.0.open.lock().unwrap_or_else(|e| e.into_inner());
        open.entry((server.to_owned(), user.to_owned()))
            .or_default()
            .clone()
    }

    fn path(&self, server: &str, user: &str) -> PathBuf {
        self.0.dir.join(server).join(user)
    }

    /// Whether anything is kept of this identity on this server.
    pub(crate) fn has(&self, server: &str, user: &str) -> bool {
        self.path(server, user).join(DEVICE).exists()
    }

    /// Deletes all that is kept of an identity on a server, keys and all: where
    /// the person asked for just that. **Not for a server that is taken off
    /// the list**: they are a member there still, and the history has to be
    /// there when they add it again. Whoever leaves one by
    /// [`crate::wire::Action::Leave`] need not ask for it either.
    pub async fn forget(&self, server: &str, user: &str) -> io::Result<()> {
        if !proto::is_hex(server, 64) || !proto::is_hex(user, 64) {
            return Ok(());
        }
        let slot = self.slot(server, user);
        let mut place = slot.lock().await;
        // Its lock on the folder goes with it.
        place.room = None;
        place.session = place.session.wrapping_add(1);
        match fs::remove_dir_all(self.path(server, user)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// "Use this device again", after it was taken back from another one
    /// (`no_device`): with the next session it is a new device, which can
    /// still read what this one could. Connect anew afterwards. Whoever the
    /// person had not said yes to ([`crate::wire::Access::Unproven`]) is asked
    /// about again.
    pub async fn renew(&self, server: &str, user: &str) -> Result<(), Trouble> {
        if !proto::is_hex(server, 64) || !proto::is_hex(user, 64) {
            return Ok(());
        }
        let slot = self.slot(server, user);
        let mut place = slot.lock_owned().await;
        place.session = place.session.wrapping_add(1);
        let (devices, server, user) = (self.clone(), server.to_owned(), user.to_owned());
        let done = tokio::task::spawn_blocking(move || match place.room.take() {
            Some(mut room) => {
                // What is wrong on this connection hides who is not proven.
                room.machine.disconnected();
                let all: Vec<String> = room.machine.channels().map(str::to_owned).collect();
                for id in all {
                    if let Some(Status::Unproven { strangers }) = room.machine.status(&id) {
                        room.note(|more| drop(more.strangers.insert(id, strangers)))?;
                    }
                }
                room.folder.renew()
            }
            None => devices.folder(&server, &user)?.renew(),
        });
        done.await.unwrap_or(Err(Trouble::Storage))
    }

    fn folder(&self, server: &str, user: &str) -> Result<Folder, Trouble> {
        let bound = format!("schatter-store-v1\n{server}\n{user}");
        Folder::open(self.path(server, user), self.0.key.clone(), bound)
    }

    /// Opens what there is, or begins a new device.
    pub(crate) fn open(&self, me: &Identity, server: &str, now: i64) -> Result<Room, Trouble> {
        let folder = self.folder(server, me.id())?;
        let mut stored = folder.read()?;
        let more: More = stored
            .remove(MORE)
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        let mut lines = BTreeMap::new();
        stored.retain(|key, text| {
            let of = key.strip_prefix("lines/");
            if let Some(channel) = of
                && let Ok(all) = serde_json::from_slice::<Vec<KeptLine>>(text)
            {
                lines.insert(channel.to_owned(), all);
            }
            of.is_none()
        });
        let machine = |stored: &BTreeMap<String, Zeroizing<Vec<u8>>>| {
            let signer = me.clone();
            let stored = stored.iter().map(|(k, v)| (k.clone(), v.clone()));
            let sign = Box::new(move |text: &str| signer.sign(text));
            Machine::open(server, me.id(), &self.0.kind, stored, sign, now)
        };
        let mut anew = !stored.contains_key(DEVICE);
        let (machine, out) = match machine(&stored) {
            // The device is lost, and with it its place in every group. What
            // it could read it still can, and it comes in anew.
            Err(MlsError::Damaged) => {
                anew = true;
                stored.retain(|key, _| key.starts_with("keys/"));
                machine(&stored)
            }
            made => made,
        }
        .map_err(|_| Trouble::Storage)?;
        let mut room = Room {
            machine,
            folder,
            more,
            written: Written::default(),
            lines,
        };
        // A new device with the keys of one before it counts everybody in those
        // as known. Who was not is held back here.
        if anew {
            room.note(|more| {
                for (channel, strangers) in std::mem::take(&mut more.strangers) {
                    more.held.entry(channel).or_default().extend(strangers);
                }
            })?;
        }
        room.write(&out.store)?;
        Ok(room)
    }
}

/// What is kept beside the machine's own state.
#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct More {
    /// What each channel was called: to name one that is gone missing.
    pub names: BTreeMap<String, String>,
    /// Since when this person is in each, by this clock.
    pub since: BTreeMap<String, i64>,
    /// How each ended last, and the time of the signed action that did it: it,
    /// or one before it, does not end the channel again.
    pub ended: BTreeMap<String, (i64, Ended)>,
    /// Channels that were to be made, until the server is seen to have them.
    pub making: BTreeSet<String>,
    /// Who is new in a channel and not said yes to, as the machine has it.
    pub strangers: BTreeMap<String, Vec<String>>,
    /// The same, of a device before this one.
    pub held: BTreeMap<String, Vec<String>>,
    /// One's own devices that the person was told of.
    pub devices: BTreeSet<String>,
}

/// A line of a channel, as it is kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct KeptLine {
    at: i64,
    epoch: Option<At>,
    what: What,
}

/// A device on one server: the machine, and its disk.
pub(crate) struct Room {
    pub machine: Machine,
    folder: Folder,
    pub more: More,
    pub written: Written,
    /// The last lines of each channel. They go with its keys.
    lines: BTreeMap<String, Vec<KeptLine>>,
}

impl Room {
    /// Who is in a channel that a device before this one was not told yes to.
    pub fn held(&self, channel: &str) -> Vec<String> {
        let Some(held) = self.more.held.get(channel) else {
            return Vec::new();
        };
        // Who is in is not known yet: then all of them.
        let roster = self.machine.readers(channel).map(|(roster, _)| roster);
        let here = held
            .iter()
            .filter(|u| roster.as_ref().is_none_or(|r| r.has(u)));
        here.cloned().collect()
    }

    /// Adds lines to those of a channel, and writes them down.
    pub fn add_lines(&mut self, channel: &str, new: &[Line]) -> Result<(), Trouble> {
        // Of one that was let go of in the same step nothing is kept.
        if !self.machine.channels().any(|c| c == channel) {
            return Ok(());
        }
        let lines = self.lines.entry(channel.to_owned()).or_default();
        lines.extend(new.iter().map(|line| KeptLine {
            at: line.at,
            epoch: line.epoch,
            what: line.what.clone(),
        }));
        let over = lines.len().saturating_sub(crate::state::MAX_LINES);
        lines.drain(..over);
        let text = serde_json::to_vec(lines).map_err(|_| Trouble::Storage)?;
        self.folder.put(&format!("lines/{channel}"), Some(&text))
    }

    pub fn lines(&self) -> Vec<(String, Line)> {
        let all = self.lines.iter();
        all.flat_map(|(channel, lines)| {
            lines.iter().map(|line| {
                let line = Line {
                    at: line.at,
                    after: 0,
                    epoch: line.epoch,
                    what: line.what.clone(),
                };
                (channel.clone(), line)
            })
        })
        .collect()
    }

    /// Does something with the machine and writes down what it says, all of
    /// it, before anybody hears of the rest.
    pub fn step<T>(
        &mut self,
        what: impl FnOnce(&mut Machine) -> (T, Out),
    ) -> Result<(T, Out), Trouble> {
        let (answer, mut out) = what(&mut self.machine);
        self.write(&std::mem::take(&mut out.store))?;
        Ok((answer, out))
    }

    fn write(&mut self, all: &[Put]) -> Result<(), Trouble> {
        for put in all {
            self.folder
                .put(&put.key, put.value.as_ref().map(|v| v.as_slice()))?;
            if let (Some(channel), None) = (put.key.strip_prefix("keys/"), &put.value) {
                self.lines.remove(channel);
                self.folder.put(&format!("lines/{channel}"), None)?;
            }
        }
        Ok(())
    }

    /// Changes what is kept beside it, and writes that down if it changed.
    pub fn note(&mut self, change: impl FnOnce(&mut More)) -> Result<(), Trouble> {
        let before = serde_json::to_vec(&self.more).unwrap_or_default();
        change(&mut self.more);
        match serde_json::to_vec(&self.more) {
            Ok(after) if after != before => self.folder.put(MORE, Some(&after)),
            _ => Ok(()),
        }
    }
}

/// Where one's own messages were written, which an edit has to name. Of as
/// many as a [`crate::State`] can hold.
#[derive(Default)]
pub(crate) struct Written {
    at: HashMap<String, At>,
    order: VecDeque<String>,
}

impl Written {
    const MOST: usize = crate::state::MAX_LOGS * crate::state::MAX_LOG;

    pub fn note(&mut self, id: &str, at: At) {
        if self.at.insert(id.to_owned(), at).is_none() {
            self.order.push_back(id.to_owned());
        }
        if self.order.len() > Self::MOST
            && let Some(old) = self.order.pop_front()
        {
            self.at.remove(&old);
        }
    }

    pub fn get(&self, id: &str) -> Option<At> {
        self.at.get(id).copied()
    }
}

// ----------------------------------------------------------------- files

const DEVICE: &str = "device";
const MORE: &str = "more";
/// Held while the folder is in use: two programs with one device would undo
/// each other's steps.
const LOCK: &str = "lock";
/// Far more than anything stored here is.
const MAX_FILE: u64 = 64 * 1024 * 1024;

struct Folder {
    dir: PathBuf,
    key: Option<Zeroizing<[u8; 32]>>,
    /// What a sealed file is bound to beside its own name.
    bound: String,
    _lock: File,
}

fn trouble(_: io::Error) -> Trouble {
    Trouble::Storage
}

/// The file of a key, and the key of a file: `group/…` is `group-…`.
fn known(name: &str) -> Option<String> {
    match name.split_once('-') {
        None => (name == DEVICE || name == MORE).then(|| name.to_owned()),
        Some((kind @ ("group" | "keys" | "lines"), id)) if proto::is_enc_channel(id) => {
            Some(format!("{kind}/{id}"))
        }
        Some(_) => None,
    }
}

impl Folder {
    fn open(
        dir: PathBuf,
        key: Option<Zeroizing<[u8; 32]>>,
        bound: String,
    ) -> Result<Self, Trouble> {
        fs::create_dir_all(&dir).map_err(trouble)?;
        let lock = private(&dir.join(LOCK), false).map_err(trouble)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => return Err(Trouble::InUse),
            // A file system without locks: as it was before there were any.
            Err(fs::TryLockError::Error(_)) => {}
        }
        Ok(Self {
            dir,
            key,
            bound,
            _lock: lock,
        })
    }

    /// Lets go of the device and its places, and keeps what it could read.
    /// The device goes last: without it the rest would be another's.
    fn renew(&self) -> Result<(), Trouble> {
        for entry in fs::read_dir(&self.dir).map_err(trouble)? {
            let name = entry.map_err(trouble)?.file_name();
            if let Some(key) = known(&name.to_string_lossy())
                && key.starts_with("group/")
            {
                self.put(&key, None)?;
            }
        }
        self.put(DEVICE, None)
    }

    fn path(&self, key: &str) -> PathBuf {
        self.dir.join(key.replace('/', "-"))
    }

    fn cipher(&self) -> Option<XChaCha20Poly1305> {
        let key = self.key.as_ref()?;
        Some(XChaCha20Poly1305::new(&Key::from(**key)))
    }

    /// All there is. What lies there unsealed though there is a key now is
    /// sealed.
    ///
    /// Nothing is touched before it is known that the key is the right one,
    /// and that is known from a sealed file that opens with it. Where none
    /// does, the keyring may have answered late or with another key, and what
    /// does not open is whole ([`Trouble::Locked`]).
    fn read(&self) -> Result<BTreeMap<String, Zeroizing<Vec<u8>>>, Trouble> {
        let mut all = BTreeMap::new();
        let (mut plain, mut shut, mut damaged) = (Vec::new(), Vec::new(), Vec::new());
        let mut right = false;
        for entry in fs::read_dir(&self.dir).map_err(trouble)? {
            let entry = entry.map_err(trouble)?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(".tmp") {
                // Of a write that a crash ended.
                let _ = fs::remove_file(entry.path());
                continue;
            }
            let Some(key) = known(&name) else { continue };
            let mut bytes = Zeroizing::new(Vec::new());
            File::open(entry.path())
                .and_then(|file| file.take(MAX_FILE).read_to_end(&mut bytes))
                .map_err(trouble)?;
            match self.unpack(&key, &bytes) {
                Some((value, sealed)) => {
                    right |= sealed;
                    if !sealed {
                        plain.push(key.clone());
                    }
                    all.insert(key, value);
                }
                None if bytes.first() == Some(&1) => shut.push(entry.path()),
                None => damaged.push(entry.path()),
            }
        }
        if !shut.is_empty() && !right {
            return Err(Trouble::Locked);
        }
        // Put aside and not written over.
        for path in shut.into_iter().chain(damaged) {
            let _ = fs::rename(&path, path.with_extension("bad"));
        }
        if self.key.is_some() {
            for key in plain {
                self.put(&key, all.get(&key).map(|v| v.as_slice()))?;
            }
        }
        Ok(all)
    }

    /// What a file holds, and whether it was sealed.
    fn unpack(&self, key: &str, bytes: &[u8]) -> Option<(Zeroizing<Vec<u8>>, bool)> {
        match bytes.split_first()? {
            (0, plain) => Some((Zeroizing::new(plain.to_vec()), false)),
            (1, sealed) => {
                let (nonce, msg) = sealed.split_first_chunk::<24>()?;
                let aad = format!("{}\n{key}", self.bound);
                let aad = aad.as_bytes();
                let plain = self
                    .cipher()?
                    .decrypt(&XNonce::from(*nonce), Payload { msg, aad });
                Some((Zeroizing::new(plain.ok()?), true))
            }
            _ => None,
        }
    }

    /// Writes one thing down, or deletes it. Once this is over it is on the
    /// disk.
    fn put(&self, key: &str, value: Option<&[u8]>) -> Result<(), Trouble> {
        let path = self.path(key);
        let Some(msg) = value else {
            return match fs::remove_file(&path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(Trouble::Storage),
                _ => {
                    self.settle();
                    Ok(())
                }
            };
        };
        let bytes = match self.cipher() {
            None => [&[0], msg].concat(),
            Some(cipher) => {
                let nonce = random_bytes::<24>().map_err(|_| Trouble::Storage)?;
                let aad = format!("{}\n{key}", self.bound);
                let aad = aad.as_bytes();
                let sealed = cipher
                    .encrypt(&XNonce::from(nonce), Payload { msg, aad })
                    .map_err(|_| Trouble::Storage)?;
                [&[1], nonce.as_slice(), &sealed].concat()
            }
        };
        let bytes = Zeroizing::new(bytes);
        let tmp = path.with_extension("tmp");
        private(&tmp, true)
            .and_then(|mut file| {
                file.write_all(&bytes)?;
                file.sync_all()
            })
            .and_then(|()| rename_over(&tmp, &path))
            .map_err(trouble)?;
        self.settle();
        Ok(())
    }

    /// A rename is kept only once the folder is. Windows has no such thing.
    fn settle(&self) {
        #[cfg(unix)]
        if let Ok(dir) = File::open(&self.dir) {
            let _ = dir.sync_all();
        }
    }
}

/// A file only its owner reads.
fn private(path: &Path, empty: bool) -> io::Result<File> {
    let mut options = File::options();
    options.write(true).create(true).truncate(empty);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options.open(path)
}

/// Windows refuses for as long as a virus scanner has one of the two open:
/// tried again for a quarter of a second.
fn rename_over(from: &Path, to: &Path) -> io::Result<()> {
    let mut tries = 0;
    loop {
        match fs::rename(from, to) {
            Err(e)
                if cfg!(windows) && e.kind() == io::ErrorKind::PermissionDenied && tries < 50 =>
            {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            other => return other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> PathBuf {
        let name = format!("schatter-devices-{}", crate::new_id().unwrap());
        std::env::temp_dir().join(name)
    }

    fn open(dir: &Path, key: Option<[u8; 32]>) -> Result<Folder, Trouble> {
        Folder::open(dir.to_owned(), key.map(Zeroizing::new), "here".into())
    }

    #[test]
    fn what_is_written_is_there_and_sealed_with_the_key_there_is() {
        let dir = dir();
        let keys = format!("keys/{}", "ab".repeat(16));
        let folder = open(&dir, None).unwrap();
        folder.put(DEVICE, Some(b"secret")).unwrap();
        folder.put(&keys, Some(b"secret keys")).unwrap();
        // One program at a time.
        assert!(matches!(open(&dir, None), Err(Trouble::InUse)));
        drop(folder);
        // Of a write that did not end, and what is nobody's.
        fs::write(dir.join("group-x.tmp"), b"half").unwrap();
        fs::write(dir.join("notes"), b"mine").unwrap();

        let folder = open(&dir, Some([1; 32])).unwrap();
        let all = folder.read().unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[&keys].as_slice(), b"secret keys");
        assert!(!dir.join("group-x.tmp").exists() && dir.join("notes").exists());
        drop(folder);
        // Sealed now that there is a key.
        for file in [DEVICE, &keys.replace('/', "-")] {
            let bytes = fs::read(dir.join(file)).unwrap();
            assert!(!bytes.windows(6).any(|w| w == b"secret"), "{file}");
        }
        // Without it, or with another, nothing is begun anew.
        for key in [None, Some([2; 32])] {
            let folder = open(&dir, key).unwrap();
            assert_eq!(folder.read().err(), Some(Trouble::Locked));
            assert!(dir.join(DEVICE).exists());
        }
        // Whatever lies beside what cannot be opened, whichever comes first,
        // and where the device itself is gone or lies open.
        let id = "ab".repeat(16);
        let names = [
            DEVICE,
            MORE,
            &keys,
            &format!("group/{id}"),
            &format!("lines/{id}"),
        ];
        let whole = open(&dir, Some([1; 32])).unwrap();
        for name in names {
            whole.put(name, Some(b"secret")).unwrap();
        }
        drop(whole);
        for state in 0..3 {
            let first = fs::read(dir.join(DEVICE)).unwrap();
            match state {
                1 => fs::write(dir.join(DEVICE), b"\0secret").unwrap(),
                2 => fs::remove_file(dir.join(DEVICE)).unwrap(),
                _ => {}
            }
            let there = || {
                let all = fs::read_dir(&dir).unwrap();
                let all = all.map(|e| e.unwrap().path());
                all.map(|p| (fs::read(&p).unwrap(), p))
                    .collect::<BTreeSet<_>>()
            };
            let before = there();
            for key in [None, Some([2; 32])] {
                let folder = open(&dir, key).unwrap();
                assert_eq!(folder.read().err(), Some(Trouble::Locked), "{state}");
                assert!(there() == before, "{state}: something was touched");
            }
            fs::write(dir.join(DEVICE), first).unwrap();
        }
        let folder = open(&dir, Some([1; 32])).unwrap();
        assert_eq!(folder.read().unwrap().len(), names.len());
        for name in &names[1..] {
            if *name != keys {
                folder.put(name, None).unwrap();
            }
        }
        drop(folder);
        // One damaged, or put in another's place, is put aside.
        let folder = open(&dir, Some([1; 32])).unwrap();
        fs::copy(dir.join(DEVICE), folder.path(&keys)).unwrap();
        assert_eq!(folder.read().unwrap().len(), 1);
        assert!(folder.path(&keys).with_extension("bad").exists());
        folder.put(DEVICE, None).unwrap();
        folder.put(DEVICE, None).unwrap();
        assert!(folder.read().unwrap().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A device that does not read any more goes, and what it could read
    /// stays; a damaged group is joined again.
    #[test]
    fn a_lost_device_keeps_its_history() {
        let (dir, me, server) = (dir(), Identity::generate("x").unwrap(), "5e".repeat(32));
        let devices = Devices::new("native", &dir, None);
        let id = "ab".repeat(16);
        let mut room = devices.open(&me, &server, 1).unwrap();
        room.step(|m| {
            let (_, out) = m.create(&id, 1).unwrap();
            ((), out)
        })
        .unwrap();
        room.note(|more| {
            more.names.insert(id.clone(), "plans".into());
        })
        .unwrap();
        let key = room.machine.device().key.clone();
        drop(room);
        let room = devices.open(&me, &server, 2).unwrap();
        assert_eq!(room.machine.device().key, key);
        assert_eq!(room.more.names[&id], "plans");
        assert!(room.machine.readers(&id).is_some());
        drop(room);
        fs::write(devices.path(&server, me.id()).join(DEVICE), b"\0damaged").unwrap();
        let room = devices.open(&me, &server, 3).unwrap();
        assert_ne!(room.machine.device().key, key);
        assert!(room.machine.readers(&id).is_none());
        assert_eq!(room.machine.channels().collect::<Vec<_>>(), [&id]);
        drop(room);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_was_written_where_has_an_end() {
        let mut written = Written::default();
        let at = |epoch| At {
            generation: 1,
            epoch,
        };
        for n in 0..Written::MOST + 10 {
            written.note(&n.to_string(), at(1));
        }
        written.note("20", at(2));
        assert_eq!(written.at.len(), Written::MOST);
        assert!(written.get("3").is_none() && written.get("20") == Some(at(2)));
    }
}
