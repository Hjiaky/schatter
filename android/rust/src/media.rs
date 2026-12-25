//! Pictures and files: fetched into the app's cache, sent from the phone.
//!
//! What arrives is a server's: it goes straight to the disk, never past its
//! bound, and is only there once it had the hash it was asked for by. That
//! hash was signed with the message for a file and its thumbnail, and for
//! the pictures of members and servers is what every server names them by.
//! In the cache a server is a folder called by the hash of its address, and
//! what came from it is called by its own hash: no name a server or a
//! sender chose touches the disk.
//!
//! The same thing asked for twice is fetched once. A server has at most
//! [`SERVER_TURNS`] requests of a kind under way and [`SERVER_JOBS`] in all,
//! so one that is slow holds up only its own; files have turns of their
//! own, so that a film does not hold up faces.

use std::collections::{BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use schatter_core::Error;
use schatter_core::http::{self, Limits};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::runtime::Handle;
use tokio::sync::{Semaphore, oneshot};
use tokio::task::{AbortHandle, spawn_blocking};
use tokio::time::Instant;

use crate::engine::{self, Out, Worker};

/// The largest picture of a member or a server.
const MAX_PICTURE: u64 = 2 << 20;
/// The largest thumbnail, as in the web client.
const MAX_THUMB: u64 = 1 << 20;
/// The largest file. More than the web client checks, which has to hold a
/// file in memory for that: here it is hashed on its way to the disk.
const MAX_FILE: u64 = 256 << 20;
/// What the cache holds before the oldest go.
const MAX_CACHE: u64 = 512 << 20;
/// Requests of a kind (pictures, files) under way at once, over all servers,
/// and to one of them.
const TURNS: usize = 6;
const SERVER_TURNS: usize = 2;
/// What is asked for and not there yet, over all servers and of one.
const JOBS: usize = 512;
const SERVER_JOBS: usize = 128;
/// Those waiting for one and the same thing.
const ASKERS: usize = 64;
/// How long a request may take, and how long a server may be silent.
const PICTURE_WITHIN: Duration = Duration::from_secs(60);
const FILE_WITHIN: Duration = Duration::from_secs(15 * 60);
const IDLE: Duration = Duration::from_secs(20);
/// A request answered with "too many" (429) is made again after a second,
/// so many times, as the other clients do.
const SLOWED: u32 = 8;
const SLOWED_FOR: Duration = Duration::from_secs(1);
/// How long a picture that could not be had is not asked for again, and one
/// that was not what it should be; and how many of those are remembered.
const AGAIN: Duration = Duration::from_secs(60);
const AGAIN_WRONG: Duration = Duration::from_secs(600);
const FAILURES: usize = 512;

/// Why something is not there: keys of `client/src/locales`.
const NOT_LOADED: &str = "core.file.notLoaded";
const NOT_CHECKED: &str = "core.file.notChecked";
const NOT_SIGNED: &str = "core.file.notSigned";
const NOT_CONNECTED: &str = "core.conn.notConnected";

#[derive(Debug, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Cmd {
    /// A picture of the server's: `kind` is `avatar`, `card` or `icon`,
    /// `hash` what the server names it by.
    Picture {
        server: String,
        kind: String,
        hash: String,
    },
    /// A file of a message, checked against `hash`, which its sender signed.
    File {
        server: String,
        /// The app's own name for it, which the answer carries.
        id: String,
        hash: String,
        /// `hash` is that of a file's thumbnail.
        #[serde(default)]
        thumb: bool,
        /// The size its sender signed: more than that is not taken.
        #[serde(default)]
        size: Option<u64>,
    },
    /// Sends the file at `path` (a copy of the app's own) for a message.
    Upload {
        server: String,
        channel: String,
        /// The app's own name for it, which every word about it carries.
        id: String,
        path: String,
    },
    /// Whoever asked by `id` no longer needs it. Nothing is told of it.
    Cancel { id: String },
}

#[derive(Debug, Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Update {
    /// `path` is there to read now; without one, it cannot be had.
    Picture {
        server: String,
        kind: String,
        hash: String,
        path: Option<String>,
    },
    /// `path` is there to read now; without one, `why` it is not.
    File {
        server: String,
        id: String,
        hash: String,
        path: Option<String>,
        why: Option<&'static str>,
    },
    Progress {
        id: String,
        done: u64,
        size: u64,
    },
    Uploaded {
        id: String,
        hash: String,
    },
    UploadFailed {
        id: String,
        why: &'static str,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    /// Of a member or the server: by its hash alone.
    Picture,
    Thumb,
    File,
}

/// What is fetched, and what it is known by meanwhile.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Key {
    server: String,
    kind: Kind,
    hash: String,
}

/// Who is told of it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Asker {
    /// By the kind it was asked as.
    Picture(String),
    /// By the app's name for it.
    File(String),
}

impl Asker {
    fn told(self, key: &Key, got: &Result<String, &'static str>) -> engine::Update {
        let (server, hash) = (key.server.clone(), key.hash.clone());
        let path = got.as_ref().ok().cloned();
        engine::Update::Media(match self {
            Asker::Picture(kind) => Update::Picture {
                server,
                kind,
                hash,
                path,
            },
            Asker::File(id) => Update::File {
                server,
                id,
                hash,
                path,
                why: got.as_ref().err().copied(),
            },
        })
    }
}

struct Job {
    askers: BTreeSet<Asker>,
    task: AbortHandle,
    /// Tells it from one for the same thing that was given up before.
    number: u64,
}

/// The turns of a server: for pictures, for files.
type Turns = [Arc<Semaphore>; 2];

fn turns(each: usize) -> Turns {
    std::array::from_fn(|_| Arc::new(Semaphore::new(each)))
}

#[derive(Default)]
struct State {
    jobs: HashMap<Key, Job>,
    failed: HashMap<Key, (Instant, &'static str)>,
    turns: HashMap<String, Turns>,
    made: u64,
}

struct Shared {
    out: Out,
    cache: Arc<Cache>,
    state: Mutex<State>,
    turns: Turns,
    /// Files looked for on the disk at once.
    looking: Semaphore,
}

pub(crate) struct Media(Arc<Shared>);

impl Media {
    pub(crate) fn new(out: Out, cache: String) -> Self {
        Self(Arc::new(Shared {
            out,
            cache: Arc::new(Cache::new(Path::new(&cache).join("media"), MAX_CACHE)),
            state: Mutex::default(),
            turns: turns(TURNS),
            looking: Semaphore::new(2),
        }))
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        for (_, job) in self.0.state().jobs.drain() {
            job.task.abort();
        }
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Has `asker` told of what `key` names once it is there. Says why not
    /// where that is known at once.
    fn ask(
        self: &Arc<Self>,
        key: Key,
        path: String,
        size: Option<u64>,
        asker: Asker,
    ) -> Result<(), &'static str> {
        let mut state = self.state();
        if let Some(job) = state.jobs.get_mut(&key) {
            if job.askers.len() >= ASKERS && !job.askers.contains(&asker) {
                return Err(NOT_LOADED);
            }
            job.askers.insert(asker);
            return Ok(());
        }
        // A file the person asked for by hand is tried each time.
        if key.kind != Kind::File
            && let Some((until, why)) = state.failed.get(&key)
            && *until > Instant::now()
        {
            return Err(why);
        }
        let its = state.jobs.keys().filter(|k| k.server == key.server).count();
        if state.jobs.len() >= JOBS || its >= SERVER_JOBS {
            return Err(NOT_LOADED);
        }
        state.made += 1;
        let number = state.made;
        let (shared, of) = (self.clone(), key.clone());
        let task = tokio::spawn(async move {
            let got = shared.fetch(&of, &path, size).await;
            shared.done(of, number, got).await;
        });
        let job = Job {
            askers: BTreeSet::from([asker]),
            task: task.abort_handle(),
            number,
        };
        state.jobs.insert(key, job);
        Ok(())
    }

    async fn done(&self, key: Key, number: u64, got: Result<PathBuf, &'static str>) {
        let askers = {
            let mut state = self.state();
            if state.jobs.get(&key).is_none_or(|j| j.number != number) {
                return;
            }
            if let Err(why) = got {
                state.remember(&key, why);
            }
            state.jobs.remove(&key).map(|j| j.askers)
        };
        let got = got.map(|path| path.to_string_lossy().into_owned());
        for asker in askers.unwrap_or_default() {
            self.out.tell(asker.told(&key, &got)).await;
        }
    }

    async fn fetch(
        &self,
        key: &Key,
        path: &str,
        size: Option<u64>,
    ) -> Result<PathBuf, &'static str> {
        {
            let _turn = self.looking.acquire().await;
            let (cache, key) = (self.cache.clone(), key.clone());
            let found = spawn_blocking(move || cache.find(&key.server, &key.hash)).await;
            if let Ok(Some(path)) = found {
                return Ok(path);
            }
        }
        let of = usize::from(key.kind == Kind::File);
        let its = {
            let mut state = self.state();
            let its = state.turns.entry(key.server.clone());
            its.or_insert_with(|| turns(SERVER_TURNS))[of].clone()
        };
        // The server's own turn first: while its requests wait for each
        // other they hold none of the turns of the others.
        let _its_turn = its.acquire().await;
        let mut slowed = 0;
        loop {
            let turn = self.turns[of].acquire().await;
            // On a thread of its own, because the disk may take its time.
            // That one cannot be aborted: it ends when `alive` is dropped.
            let (alive, gone) = oneshot::channel::<()>();
            let (cache, key, path) = (self.cache.clone(), key.clone(), path.to_owned());
            let runtime = Handle::current();
            let got = spawn_blocking(move || {
                runtime.block_on(async {
                    tokio::select! {
                        got = cache.fetch(&key, &path, size) => got,
                        _ = gone => Err(Failed::For(NOT_LOADED)),
                    }
                })
            })
            .await;
            drop(alive);
            drop(turn);
            match got {
                Ok(Ok(path)) => return Ok(path),
                Ok(Err(Failed::Slowed)) if slowed < SLOWED => {
                    slowed += 1;
                    tokio::time::sleep(SLOWED_FOR).await;
                }
                Ok(Err(Failed::For(why))) => return Err(why),
                Ok(Err(Failed::Slowed)) | Err(_) => return Err(NOT_LOADED),
            }
        }
    }
}

impl State {
    fn remember(&mut self, key: &Key, why: &'static str) {
        if key.kind == Kind::File {
            return;
        }
        let now = Instant::now();
        self.failed.retain(|_, (until, _)| *until > now);
        if self.failed.len() >= FAILURES {
            let first = self.failed.iter().min_by_key(|(_, (until, _))| *until);
            if let Some(first) = first.map(|(k, _)| k.clone()) {
                self.failed.remove(&first);
            }
        }
        let wait = if why == NOT_LOADED {
            AGAIN
        } else {
            AGAIN_WRONG
        };
        self.failed.insert(key.clone(), (now + wait, why));
    }
}

fn is_hash(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Worker {
    pub(crate) async fn media_command(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Picture { server, kind, hash } => {
                let known = matches!(kind.as_str(), "avatar" | "card" | "icon");
                let path = (known && is_hash(&hash) && self.conns.contains_key(&server))
                    .then(|| format!("/api/avatar/{hash}"))
                    .ok_or(NOT_LOADED);
                let key = Key {
                    server,
                    kind: Kind::Picture,
                    hash,
                };
                self.fetch(key, path, None, Asker::Picture(kind)).await;
            }
            Cmd::File {
                server,
                id,
                hash,
                thumb,
                size,
            } => {
                let state = self.conns.get(&server).and_then(|c| c.state.as_ref());
                let path = match state.map(|s| s.file_key.as_str()) {
                    _ if !is_hash(&hash) => Err(NOT_LOADED),
                    None => Err(NOT_CONNECTED),
                    // A server does not look at the name in the address, so
                    // it is not told the one the file has.
                    Some(k) => Ok(format!("/f/{hash}/file?k={}", http::encode(k))),
                };
                let kind = if thumb { Kind::Thumb } else { Kind::File };
                let key = Key { server, kind, hash };
                self.fetch(key, path, size, Asker::File(id)).await;
            }
            // Package "files".
            Cmd::Upload { .. } => {}
            Cmd::Cancel { id } => {
                let asker = Asker::File(id);
                self.media.0.state().jobs.retain(|_, job| {
                    let left = job.askers.remove(&asker) && job.askers.is_empty();
                    if left {
                        job.task.abort();
                    }
                    !left
                });
            }
        }
    }

    async fn fetch(
        &self,
        key: Key,
        path: Result<String, &'static str>,
        size: Option<u64>,
        asker: Asker,
    ) {
        let media = &self.media.0;
        let asked = path.and_then(|path| media.ask(key.clone(), path, size, asker.clone()));
        if let Err(why) = asked {
            media.out.tell(asker.told(&key, &Err(why))).await;
        }
    }

    /// Connected again: what could not be had may be there now.
    pub(crate) fn media_up(&self, server: &str) {
        let mut state = self.media.0.state();
        state
            .failed
            .retain(|key, (_, why)| key.server != server || *why != NOT_LOADED);
    }

    /// The server is no longer in the list: nothing of it stays.
    pub(crate) fn media_gone(&self, server: &str) {
        let mut state = self.media.0.state();
        state.turns.remove(server);
        state.failed.retain(|key, _| key.server != server);
        state.jobs.retain(|key, job| {
            let gone = key.server == server;
            if gone {
                job.task.abort();
            }
            !gone
        });
        let folder = self.media.0.cache.folder(server);
        spawn_blocking(move || fs::remove_dir_all(folder));
    }
}

// --------------------------------------------------------------- the cache

/// Why a request brought nothing.
#[derive(Debug, PartialEq, Eq)]
enum Failed {
    /// The server wants to be asked later.
    Slowed,
    For(&'static str),
}

struct Cache {
    dir: PathBuf,
    most: u64,
    /// The room everything takes, once it has been looked at.
    held: Mutex<Option<u64>>,
    parts: AtomicU64,
}

/// A file being written, gone again unless it is kept.
struct Part(PathBuf);

impl Drop for Part {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// The room a file takes: the disk gives it out in blocks, and very many
/// very small files have an end too.
fn room(len: u64) -> u64 {
    len.div_ceil(4096).max(1).saturating_mul(4096)
}

impl Cache {
    fn new(dir: PathBuf, most: u64) -> Self {
        Self {
            dir,
            most,
            held: Mutex::new(None),
            parts: AtomicU64::new(0),
        }
    }

    fn folder(&self, server: &str) -> PathBuf {
        self.dir.join(hex(&Sha256::digest(server)))
    }

    /// The file with this hash, if it is here and still what it was: the
    /// phone may have gone out while it was written.
    fn find(&self, server: &str, hash: &str) -> Option<PathBuf> {
        let path = self.folder(server).join(hash);
        let mut file = File::open(&path).ok()?;
        let mut hasher = Sha256::new();
        let mut piece = vec![0; 64 * 1024];
        loop {
            match file.read(&mut piece) {
                Ok(0) => break,
                Ok(n) => hasher.update(piece.get(..n)?),
                Err(_) => return None,
            }
        }
        if hex(&hasher.finalize()) != hash {
            let _ = fs::remove_file(&path);
            return None;
        }
        // Used now: it goes after those that were not.
        let _ = file.set_modified(SystemTime::now());
        Some(path)
    }

    /// Fetches what `key` names into its place.
    async fn fetch(&self, key: &Key, path: &str, size: Option<u64>) -> Result<PathBuf, Failed> {
        let disk = |e: std::io::Error| {
            log::warn!("the cache cannot be written: {e}");
            Failed::For(NOT_LOADED)
        };
        let (most, within) = match key.kind {
            Kind::Picture => (MAX_PICTURE, PICTURE_WITHIN),
            Kind::Thumb => (MAX_THUMB, PICTURE_WITHIN),
            Kind::File => (MAX_FILE, FILE_WITHIN),
        };
        if size.is_some_and(|size| size > most) {
            return Err(Failed::For(NOT_CHECKED));
        }
        self.look();
        let folder = self.folder(&key.server);
        fs::create_dir_all(&folder).map_err(disk)?;
        let number = self.parts.fetch_add(1, Ordering::Relaxed);
        let part = Part(folder.join(format!("{}.{number}.part", key.hash)));
        let mut file = File::create(&part.0).map_err(disk)?;
        let mut hasher = Sha256::new();
        let mut len = 0u64;
        let mut full = None;
        let mut sink = |data: &[u8]| {
            hasher.update(data);
            len = len.saturating_add(data.len() as u64);
            file.write_all(data).map_err(|e| {
                full = Some(e);
                Error::Closed
            })
        };
        let bound = usize::try_from(size.unwrap_or(most)).unwrap_or(usize::MAX);
        let limits = Limits::new(bound, within);
        let status = http::get_to(&key.server, path, &limits, IDLE, &mut sink).await;
        if let Some(e) = full {
            return Err(disk(e));
        }
        match status {
            Ok(429) => return Err(Failed::Slowed),
            Ok(status) if (200..300).contains(&status) => {}
            // The core's word for a body past its bound (`core/src/http.rs`).
            Err(Error::Protocol(why)) if why == "a body larger than was asked for" => {
                return Err(Failed::For(match size {
                    Some(_) => NOT_SIGNED,
                    None => NOT_CHECKED,
                }));
            }
            _ => return Err(Failed::For(NOT_LOADED)),
        }
        if hex(&hasher.finalize()) != key.hash {
            log::warn!("a file did not have the hash it was asked for by");
            return Err(Failed::For(NOT_SIGNED));
        }
        drop(file);
        let path = folder.join(&key.hash);
        fs::rename(&part.0, &path).map_err(disk)?;
        self.keep(&path, len);
        Ok(path)
    }

    fn held(&self) -> MutexGuard<'_, Option<u64>> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Once, before the first file is written: how much is here from before,
    /// and away with what was not finished.
    fn look(&self) {
        let mut held = self.held();
        if held.is_none() {
            let mut sum = 0;
            for (path, len, _) in self.all() {
                if path.extension().is_some() {
                    let _ = fs::remove_file(path);
                } else {
                    sum += room(len);
                }
            }
            *held = Some(sum);
        }
    }

    /// Counts a file that came, and lets the oldest go where there are too
    /// many: down to three quarters, so that not every file has to look.
    fn keep(&self, new: &Path, len: u64) {
        let mut held = self.held();
        let sum = held.unwrap_or(0).saturating_add(room(len));
        *held = Some(sum);
        if sum <= self.most {
            return;
        }
        let mut all = self.all();
        all.retain(|(path, ..)| path.extension().is_none());
        all.sort_by_key(|(.., used)| *used);
        let mut sum: u64 = all.iter().map(|(_, len, _)| room(*len)).sum();
        for (path, len, _) in all {
            if sum <= self.most / 4 * 3 {
                break;
            }
            if path != new && fs::remove_file(&path).is_ok() {
                sum = sum.saturating_sub(room(len));
            }
        }
        *held = Some(sum);
    }

    /// Every file here, its size and when it was last used.
    fn all(&self) -> Vec<(PathBuf, u64, SystemTime)> {
        let within = |dir: &Path| fs::read_dir(dir).into_iter().flatten().flatten();
        within(&self.dir)
            .flat_map(|folder| within(&folder.path()))
            .filter_map(|file| {
                let meta = file.metadata().ok()?;
                Some((file.path(), meta.len(), meta.modified().ok()?))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(cache: &Cache, server: &str, data: &[u8], age: u64) -> PathBuf {
        let folder = cache.folder(server);
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(hex(&Sha256::digest(data)));
        fs::write(&path, data).unwrap();
        let file = File::options().write(true).open(&path).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(age))
            .unwrap();
        path
    }

    #[test]
    fn the_oldest_go_when_there_is_too_much() {
        let dir = tempfile::tempdir().unwrap();
        // Room for four files of one block.
        let cache = Cache::new(dir.path().join("media"), 4 * 4096);
        let old: Vec<PathBuf> = (0..4u8)
            .map(|i| put(&cache, "a", &[i], 100 - u64::from(i)))
            .collect();
        fs::write(cache.folder("a").join("x.7.part"), b"half").unwrap();
        cache.look();
        assert!(!cache.folder("a").join("x.7.part").exists());
        // Looked at, the first is the newest.
        let hash = hex(&Sha256::digest([0u8]));
        assert_eq!(cache.find("a", &hash), Some(old[0].clone()));
        let new = put(&cache, "b", b"new", 0);
        cache.keep(&new, 3);
        let there: Vec<bool> = old.iter().map(|p| p.exists()).collect();
        assert_eq!(there, [true, false, false, true]);
        assert!(new.exists());
        assert_eq!(*cache.held(), Some(3 * 4096));
    }

    #[test]
    fn a_damaged_file_is_not_found_again() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path().join("media"), MAX_CACHE);
        let path = put(&cache, "a", b"whole", 0);
        let hash = hex(&Sha256::digest(b"whole"));
        assert!(cache.find("a", &hash).is_some());
        // What one server gave is not another's.
        assert!(cache.find("b", &hash).is_none());
        fs::write(&path, b"who").unwrap();
        assert!(cache.find("a", &hash).is_none());
        assert!(!path.exists());
    }

    #[test]
    fn failures_have_an_end() {
        let mut state = State::default();
        for i in 0..FAILURES + 10 {
            let key = Key {
                server: "a".into(),
                kind: Kind::Thumb,
                hash: i.to_string(),
            };
            state.remember(&key, NOT_LOADED);
        }
        assert_eq!(state.failed.len(), FAILURES);
    }

    #[test]
    fn only_a_hash_is_a_hash() {
        assert!(is_hash(&"0f".repeat(32)));
        for bad in [
            "",
            "../../x",
            &"0F".repeat(32),
            &"0f".repeat(33),
            &"é".repeat(32),
        ] {
            assert!(!is_hash(bad), "{bad}");
        }
    }
}
