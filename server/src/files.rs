//! Uploaded files on disk, named by the SHA-256 of their content. What a
//! file is, and who may see it, lives in the database.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::db::Db;
use crate::proto::UPLOAD_CHUNK;

/// How long an upload may take from `file_begin` to its last piece, at
/// least ...
const TICKET_LIFETIME: Duration = Duration::from_secs(30 * 60);
/// ... and for a large file as long as it takes at this many bytes a
/// second (half a megabit), up to [`TICKET_LIFETIME_MOST`]: a server that
/// takes large files must give a slow link time for them.
const TICKET_RATE: u64 = 64 * 1024;
const TICKET_LIFETIME_MOST: Duration = Duration::from_secs(6 * 3600);

/// How long the ticket for a file of `size` bytes is good for.
fn ticket_lifetime(size: u64) -> Duration {
    Duration::from_secs(size / TICKET_RATE).clamp(TICKET_LIFETIME, TICKET_LIFETIME_MOST)
}
const TICKETS_PER_MEMBER: usize = 4;

#[derive(Clone)]
pub struct Store {
    root: PathBuf,
    /// Serialises "keep a file and record its blob" against "unlink a
    /// blob": without it an upload of bytes that are just being unlinked
    /// would record a blob whose file is gone. Never held across an await.
    lock: Arc<Mutex<()>>,
}

impl Store {
    /// Creates `files/` and `files/tmp/` and empties `tmp/`: whatever lies
    /// there is an upload the last run did not finish.
    pub fn open(data_dir: &Path) -> io::Result<Store> {
        let root = data_dir.join("files");
        let tmp = root.join("tmp");
        match std::fs::remove_dir_all(&tmp) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        std::fs::create_dir_all(&tmp)?;
        Ok(Store {
            root,
            lock: Arc::default(),
        })
    }

    /// `hash` must be hex (the caller computed it); the first two digits
    /// name the directory.
    pub fn path(&self, hash: &str) -> PathBuf {
        // A hash from a database someone edited by hand may be anything;
        // one too short names a file that is not there.
        self.root.join(hash.get(..2).unwrap_or("--")).join(hash)
    }

    pub fn tmp(&self, ticket: &str) -> PathBuf {
        self.root.join("tmp").join(ticket)
    }

    /// Moves a finished upload into place. If the same content is already
    /// there, the new copy is dropped.
    pub fn keep(&self, ticket: &str, hash: &str) -> io::Result<()> {
        let from = self.tmp(ticket);
        let to = self.path(hash);
        if to.exists() {
            return std::fs::remove_file(from);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&from, std::fs::Permissions::from_mode(0o600))?;
        }
        if let Some(dir) = to.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::rename(from, to)
    }

    /// Unlinks files whose blob the database dropped. A hash that has a
    /// blob row again was uploaded since, and its file stays. A crash
    /// between the commit and this unlink (or between `keep` and its blob
    /// row) leaves a file that [`Store::sweep`] removes at the next start.
    pub fn remove(&self, db: &Db, hashes: &[String]) {
        off_the_runtime(|| self.remove_now(db, hashes));
    }

    fn remove_now(&self, db: &Db, hashes: &[String]) {
        let _held = locked(&self.lock);
        for h in hashes {
            match db.blob(h) {
                Ok(None) => {}
                Ok(Some(_)) => continue,
                Err(e) => {
                    tracing::warn!("checking blob {h}: {e:#}");
                    continue;
                }
            }
            match std::fs::remove_file(self.path(h)) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => {
                    tracing::warn!("removing file {h}: {e}");
                }
                _ => {}
            }
        }
    }
}

impl Store {
    /// Removes the files under `files/xx/` that no blob row names: what a
    /// crash left between keeping a file and recording it, or between
    /// dropping a blob and unlinking its file. Nothing counts them and
    /// nothing else would ever remove them. Only names the store itself
    /// gives (64 hex digits, in the directory of their first two) are
    /// touched.
    ///
    /// A crash leaves a few such files. When most of what is stored is
    /// named by no blob, the database is not the one these files belong
    /// to (a copy made without its journal, another server's, one put
    /// back from before the uploads): then nothing is removed
    /// ([`Swept::NotOurs`], R2-33-1).
    pub fn sweep(&self, db: &Db) -> io::Result<Swept> {
        let _held = locked(&self.lock);
        let (unnamed, stored) = self.unnamed(db)?;
        if unnamed.len() > SWEEP_AT_MOST && unnamed.len() > stored / 2 {
            return Ok(Swept::NotOurs {
                unnamed: unnamed.len(),
                stored,
            });
        }
        let mut bytes = 0;
        for (path, len) in &unnamed {
            std::fs::remove_file(path)?;
            bytes += len;
        }
        Ok(Swept::Removed(unnamed.len(), bytes))
    }

    /// Whether anything is stored at all, under a name the store gives.
    pub fn holds_files(&self) -> io::Result<bool> {
        let mut any = false;
        self.each(|_, _, _| {
            any = true;
            Ok(false)
        })?;
        Ok(any)
    }

    /// The stored files no blob row names, with their sizes, and how many
    /// files are stored.
    fn unnamed(&self, db: &Db) -> io::Result<(Vec<(PathBuf, u64)>, usize)> {
        let (mut unnamed, mut stored) = (Vec::new(), 0);
        self.each(|hash, path, len| {
            stored += 1;
            // A database that cannot be asked keeps every file.
            if db.blob(hash).map_err(io::Error::other)?.is_none() {
                unnamed.push((path, len));
            }
            Ok(true)
        })?;
        Ok((unnamed, stored))
    }

    /// Calls `seen` with the hash, path and size of each stored file,
    /// until it says to stop.
    fn each(&self, mut seen: impl FnMut(&str, PathBuf, u64) -> io::Result<bool>) -> io::Result<()> {
        let dirs = match std::fs::read_dir(&self.root) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            dirs => dirs?,
        };
        for dir in dirs {
            let dir = dir?;
            let name = dir.file_name();
            let Some(prefix) = name.to_str().filter(|n| crate::auth::is_hex(n, 2)) else {
                continue;
            };
            if !dir.file_type()?.is_dir() {
                continue;
            }
            for file in std::fs::read_dir(dir.path())? {
                let file = file?;
                let name = file.file_name();
                let Some(hash) = name
                    .to_str()
                    .filter(|h| crate::auth::is_hex(h, 64) && h.starts_with(prefix))
                else {
                    continue;
                };
                let meta = file.metadata()?;
                if !meta.is_file() {
                    continue;
                }
                if !seen(hash, file.path(), meta.len())? {
                    return Ok(());
                }
            }
        }
        Ok(())
    }
}

/// What [`Store::sweep`] did.
#[derive(Debug, PartialEq, Eq)]
pub enum Swept {
    /// So many files, of so many bytes, went.
    Removed(usize, u64),
    /// Nothing went: `unnamed` of the `stored` files are named by no blob,
    /// which is no crash's leftovers.
    NotOurs { unnamed: usize, stored: usize },
}

/// Files a sweep removes without asking how many are stored: more than a
/// crash leaves, far fewer than a server's uploads.
pub const SWEEP_AT_MOST: usize = 16;

/// Runs `work`, which waits on the disk, the database or the store's lock,
/// so that the runtime's other tasks are not held up by it: on a runtime
/// of several threads its thread hands its tasks to another for the time.
/// Anywhere else (a runtime of one thread, none at all, a thread of the
/// blocking pool) it simply runs.
pub(crate) fn off_the_runtime<T>(work: impl FnOnce() -> T) -> T {
    use tokio::runtime::{Handle, RuntimeFlavor};
    match Handle::try_current() {
        Ok(h) if h.runtime_flavor() == RuntimeFlavor::MultiThread => {
            tokio::task::block_in_place(work)
        }
        _ => work(),
    }
}

/// What became of one piece.
#[derive(Debug, PartialEq, Eq)]
pub enum Piece {
    Stored,
    /// The last piece; the file is kept.
    Done,
    /// The piece does not start where the server is; this is where it is.
    WrongOffset(u64),
    /// Too long, or the file's hash is wrong. The upload is dropped.
    Mismatch,
    Unknown,
}

struct Open {
    user: String,
    /// The id of the `file_begin` that asked for it, for `file_cancel`.
    begin: String,
    size: u64,
    hash: String,
    written: u64,
    started: Instant,
    /// How long it is good for, from `started`.
    lifetime: Duration,
    /// Taken while a piece is being appended: that is also how a ticket in
    /// flight is told from one that is idle.
    hasher: Option<Sha256>,
    /// A piece is being read from the network.
    reading: bool,
}

type Map = Arc<Mutex<HashMap<String, Open>>>;

fn locked<T>(map: &Mutex<T>) -> MutexGuard<'_, T> {
    map.lock().unwrap_or_else(|e| e.into_inner())
}

/// A piece of an upload is on its way in; see [`Tickets::reading`].
pub struct Reading {
    open: Map,
    ticket: String,
}

impl Drop for Reading {
    fn drop(&mut self) {
        if let Some(o) = locked(&self.open).get_mut(&self.ticket) {
            o.reading = false;
        }
    }
}

/// Uploads in progress.
// ponytail: tickets in memory, lost on restart; the client starts the file
// again. Persist them (and keep `tmp/`) if long uploads across restarts matter.
#[derive(Default)]
pub struct Tickets {
    open: Map,
}

/// What the blocking part of a piece found.
enum Written {
    Piece(Piece),
    /// The last piece is in place; only the database row is missing.
    Kept {
        open: Box<Open>,
        mime: &'static str,
    },
}

/// Why `Tickets::open` gave no ticket.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// What is stored, what open uploads will add and this file pass the quota.
    Full,
    /// The same for the member's own share of it.
    Share,
    /// The member has four open already.
    Busy,
}

impl Tickets {
    /// A ticket for `user` to upload `size` bytes of `hash`, asked for by
    /// the `file_begin` called `begin`. `used` of `quota` bytes are stored.
    /// Checked under the lock, so two members at once cannot both take the
    /// last room.
    pub fn open(
        &self,
        user: &str,
        begin: &str,
        size: u64,
        hash: &str,
        used: u64,
        quota: u64,
    ) -> Result<String, Refused> {
        self.open_within(user, begin, size, hash, (used, quota), (0, u64::MAX))
    }

    /// [`Tickets::open`], also within the member's share: `mine.0` of
    /// `mine.1` bytes are theirs, and what they are uploading counts too.
    pub fn open_within(
        &self,
        user: &str,
        begin: &str,
        size: u64,
        hash: &str,
        (used, quota): (u64, u64),
        mine: (u64, u64),
    ) -> Result<String, Refused> {
        let mut open = locked(&self.open);
        let pending = open
            .values()
            .fold(0u64, |sum, o| sum.saturating_add(o.size));
        if used.saturating_add(pending).saturating_add(size) > quota {
            return Err(Refused::Full);
        }
        let pending_mine = open
            .values()
            .filter(|o| o.user == user)
            .fold(0u64, |sum, o| sum.saturating_add(o.size));
        if mine.0.saturating_add(pending_mine).saturating_add(size) > mine.1 {
            return Err(Refused::Share);
        }
        if open.values().filter(|o| o.user == user).count() >= TICKETS_PER_MEMBER {
            return Err(Refused::Busy);
        }
        let ticket = crate::auth::random_hex::<16>();
        open.insert(
            ticket.clone(),
            Open {
                user: user.to_owned(),
                begin: begin.to_owned(),
                size,
                hash: hash.to_owned(),
                written: 0,
                started: Instant::now(),
                lifetime: ticket_lifetime(size),
                hasher: Some(Sha256::new()),
                reading: false,
            },
        );
        Ok(ticket)
    }

    /// Says that a piece for `ticket` is about to be read. `None`: there is
    /// no such ticket. `Some(None)`: one is being read already, and a
    /// second is not taken, so that one ticket is good for one piece in
    /// memory and not for as many as there are connections. The claim ends
    /// when what is returned is dropped.
    pub fn reading(&self, ticket: &str) -> Option<Option<Reading>> {
        let mut open = locked(&self.open);
        let o = open.get_mut(ticket)?;
        if o.reading {
            return Some(None);
        }
        o.reading = true;
        Some(Some(Reading {
            open: self.open.clone(),
            ticket: ticket.to_owned(),
        }))
    }

    /// A ticket nobody will use after all.
    pub fn close(&self, ticket: &str) {
        locked(&self.open).remove(ticket);
    }

    /// Ends what `user` began as `begin`; an id that names nothing is no error.
    pub fn cancel(&self, store: &Store, user: &str, begin: &str) {
        self.end(store, |o| o.user == user && o.begin == begin);
    }

    /// Ends every upload of `user`: they went offline or are no longer a member.
    pub fn close_user(&self, store: &Store, user: &str) {
        self.end(store, |o| o.user == user);
    }

    /// Drops the matching tickets and what they wrote. A piece being written
    /// for one of them finds its ticket gone and removes its file itself.
    fn end(&self, store: &Store, gone: impl Fn(&Open) -> bool) {
        locked(&self.open).retain(|ticket, o| {
            let keep = !gone(o);
            if !keep {
                let _ = std::fs::remove_file(store.tmp(ticket));
            }
            keep
        });
    }

    /// Drops tickets that ran out, and what they wrote. One with a piece
    /// being written is left to finish it.
    pub fn expire(&self, store: &Store) {
        locked(&self.open).retain(|ticket, o| {
            // One whose piece is being written is left alone, but not for
            // good: a piece is at most half a megabyte.
            let age = o.started.elapsed();
            let alive = age < o.lifetime || (o.hasher.is_none() && age < 2 * o.lifetime);
            if !alive {
                let _ = std::fs::remove_file(store.tmp(ticket));
            }
            alive
        });
    }

    /// Appends `piece`, which must start at byte `at`. The last piece
    /// checks the hash and keeps the file.
    pub async fn put(&self, store: &Store, db: &Db, ticket: &str, at: u64, piece: &[u8]) -> Piece {
        let (mut hasher, written, size) = {
            let mut open = locked(&self.open);
            let Some(o) = open.get_mut(ticket) else {
                drop(open);
                // Where abandoned uploads are noticed when no one begins another.
                self.expire(store);
                return Piece::Unknown;
            };
            let written = o.written;
            let Some(hasher) = o.hasher.take() else {
                // Another piece of this ticket is being written.
                return Piece::WrongOffset(written);
            };
            if o.started.elapsed() >= o.lifetime {
                open.remove(ticket);
                let _ = std::fs::remove_file(store.tmp(ticket));
                return Piece::Unknown;
            }
            if at != written {
                o.hasher = Some(hasher);
                return Piece::WrongOffset(written);
            }
            if piece.len() > UPLOAD_CHUNK || written + piece.len() as u64 > o.size {
                open.remove(ticket);
                let _ = std::fs::remove_file(store.tmp(ticket));
                return Piece::Mismatch;
            }
            (hasher, written, o.size)
        };

        // A blocking task runs to the end even when the request is dropped,
        // so the file, the hash and `written` always agree.
        let map = self.open.clone();
        let store_for_task = store.clone();
        let ticket_for_task = ticket.to_owned();
        let data = piece.to_vec();
        let last = written + data.len() as u64 == size;
        let work = tokio::task::spawn_blocking(move || -> Written {
            let store = store_for_task;
            let ticket = ticket_for_task;
            let tmp = store.tmp(&ticket);
            let drop_it = |why: &dyn std::fmt::Debug| {
                tracing::warn!("upload piece: {why:?}");
                locked(&map).remove(&ticket);
                let _ = std::fs::remove_file(&tmp);
                Written::Piece(Piece::Unknown)
            };
            let appended = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&tmp)
                .and_then(|mut f| f.write_all(&data));
            if let Err(e) = appended {
                return drop_it(&e);
            }
            hasher.update(&data);
            let mut open = locked(&map);
            let Some(o) = open.get_mut(&ticket) else {
                drop(open);
                let _ = std::fs::remove_file(&tmp);
                return Written::Piece(Piece::Unknown);
            };
            o.written += data.len() as u64;
            if !last {
                o.hasher = Some(hasher);
                return Written::Piece(Piece::Stored);
            }
            // Found a moment ago, under the same lock.
            let Some(o) = open.remove(&ticket) else {
                let _ = std::fs::remove_file(&tmp);
                return Written::Piece(Piece::Unknown);
            };
            drop(open);
            if hex::encode(hasher.finalize()) != o.hash {
                let _ = std::fs::remove_file(&tmp);
                return Written::Piece(Piece::Mismatch);
            }
            let mut head = Vec::new();
            let read = std::fs::File::open(&tmp).and_then(|f| f.take(64).read_to_end(&mut head));
            match read {
                Ok(_) => Written::Kept {
                    mime: crate::media::kind(&head).0,
                    open: Box::new(o),
                },
                Err(e) => drop_it(&e),
            }
        })
        .await;

        match work {
            Ok(Written::Piece(piece)) => piece,
            Ok(Written::Kept { open, mime }) => {
                let size = open.size as i64;
                let done = off_the_runtime(|| {
                    // Under the store's lock, so an unlink of the same bytes
                    // cannot fall between keeping the file and its blob row.
                    let _held = locked(&store.lock);
                    store
                        .keep(ticket, &open.hash)
                        .map_err(anyhow::Error::from)
                        .and_then(|()| {
                            db.finish_upload(
                                &open.hash,
                                size,
                                mime,
                                &open.user,
                                crate::db::now_ms(),
                            )
                        })
                });
                match done {
                    Ok(()) => Piece::Done,
                    Err(e) => {
                        let _ = std::fs::remove_file(store.tmp(ticket));
                        tracing::warn!("recording an upload: {e:#}");
                        Piece::Unknown
                    }
                }
            }
            Err(e) => {
                // The piece was not dealt with to its end: the ticket is in
                // no state to go on from, and must not hold its place.
                tracing::warn!("upload piece task: {e}");
                locked(&self.open).remove(ticket);
                let _ = std::fs::remove_file(store.tmp(ticket));
                Piece::Unknown
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SWEEP_AT_MOST, Store, Swept, Tickets};

    #[test]
    fn the_quota_counts_open_tickets_and_four_is_the_most() {
        use super::Refused;
        let tickets = Tickets::default();
        // 4 of 10 bytes stored: an upload of 4 fits, a second one beside it does not.
        assert!(tickets.open("a", "b", 4, "h", 4, 10).is_ok());
        assert_eq!(tickets.open("b", "b", 4, "h", 4, 10), Err(Refused::Full));
        assert!(tickets.open("b", "b", 2, "h", 4, 10).is_ok());
        for _ in 0..3 {
            assert!(tickets.open("a", "b", 1, "h", 0, u64::MAX).is_ok());
        }
        assert_eq!(
            tickets.open("a", "b", 1, "h", 0, u64::MAX),
            Err(Refused::Busy)
        );
        assert!(tickets.open("c", "b", 1, "h", 0, u64::MAX).is_ok());
    }

    // fix-01: storage and tickets
    #[test]
    fn a_member_has_a_share_and_their_open_tickets_count_in_it() {
        use super::Refused;
        let tickets = Tickets::default();
        let all = (0, u64::MAX);
        // 4 of their 10 bytes stored: 4 fit, then nothing more of theirs ...
        assert!(tickets.open_within("a", "b", 4, "h", all, (4, 10)).is_ok());
        assert_eq!(
            tickets.open_within("a", "b", 4, "h", all, (4, 10)),
            Err(Refused::Share)
        );
        // ... while someone else has their own.
        assert!(tickets.open_within("c", "b", 4, "h", all, (4, 10)).is_ok());
        assert_eq!(
            tickets.open_within("c", "b", 7, "h", all, (0, 10)),
            Err(Refused::Share)
        );
    }

    #[test]
    fn a_large_file_has_time_to_arrive() {
        use super::{Duration, Instant, TICKET_LIFETIME, TICKET_LIFETIME_MOST};
        let dir =
            std::env::temp_dir().join(format!("schatter-files-{}", crate::auth::random_hex::<8>()));
        let store = Store::open(&dir).unwrap();
        let tickets = Tickets::default();
        let small = tickets.open("u", "b", 1000, "h", 0, u64::MAX).unwrap();
        let large = tickets
            .open("u", "b", 2_000_000_000, "h", 0, u64::MAX)
            .unwrap();
        let huge = tickets.open("u", "b", u64::MAX, "h", 0, u64::MAX).unwrap();
        let Some(old) = Instant::now().checked_sub(TICKET_LIFETIME + Duration::from_secs(60))
        else {
            return;
        };
        for t in [&small, &large, &huge] {
            tickets.open.lock().unwrap().get_mut(t).unwrap().started = old;
        }
        tickets.expire(&store);
        {
            let open = tickets.open.lock().unwrap();
            assert!(!open.contains_key(&small));
            assert!(open.contains_key(&large));
            assert!(open.contains_key(&huge));
        }
        // Not for ever, though.
        let Some(older) =
            Instant::now().checked_sub(TICKET_LIFETIME_MOST + Duration::from_secs(60))
        else {
            return;
        };
        tickets.open.lock().unwrap().get_mut(&huge).unwrap().started = older;
        tickets.expire(&store);
        assert!(!tickets.open.lock().unwrap().contains_key(&huge));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn expiry_leaves_a_piece_in_flight_alone_and_put_survives_a_removed_ticket() {
        use super::{Instant, Piece, TICKET_LIFETIME};
        let dir =
            std::env::temp_dir().join(format!("schatter-files-{}", crate::auth::random_hex::<8>()));
        let store = Store::open(&dir).unwrap();
        let db = crate::db::Db::in_memory().unwrap();
        let tickets = Tickets::default();
        let old = Instant::now() - TICKET_LIFETIME - std::time::Duration::from_secs(1);
        let busy = tickets.open("u", "b", 10, "h", 0, 100).unwrap();
        let idle = tickets.open("u", "b", 10, "h", 0, 100).unwrap();
        for t in [&busy, &idle] {
            tickets.open.lock().unwrap().get_mut(t).unwrap().started = old;
        }
        // A piece of `busy` is being written: its hasher is out.
        tickets.open.lock().unwrap().get_mut(&busy).unwrap().hasher = None;
        tickets.expire(&store);
        {
            let open = tickets.open.lock().unwrap();
            assert!(open.contains_key(&busy));
            assert!(!open.contains_key(&idle));
        }
        assert_eq!(
            tickets.put(&store, &db, &idle, 0, b"x").await,
            Piece::Unknown
        );
        assert_eq!(
            tickets.put(&store, &db, &busy, 0, b"x").await,
            Piece::WrongOffset(0)
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn keep_moves_once() {
        let dir =
            std::env::temp_dir().join(format!("schatter-files-{}", crate::auth::random_hex::<8>()));
        let store = Store::open(&dir).unwrap();
        let db = crate::db::Db::in_memory().unwrap();
        let hash = "abcdef0123";
        for t in ["t1", "t2"] {
            std::fs::write(store.tmp(t), b"same").unwrap();
            store.keep(t, hash).unwrap();
        }
        assert_eq!(std::fs::read(store.path(hash)).unwrap(), b"same");
        assert!(store.path(hash).ends_with("ab/abcdef0123"));
        assert_eq!(std::fs::read_dir(dir.join("files/tmp")).unwrap().count(), 0);
        store.remove(&db, &[hash.to_owned()]);
        assert!(!store.path(hash).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_unlink_does_not_take_a_file_uploaded_since_its_delete() {
        let dir =
            std::env::temp_dir().join(format!("schatter-files-{}", crate::auth::random_hex::<8>()));
        let store = Store::open(&dir).unwrap();
        let db = crate::db::Db::in_memory().unwrap();
        let hash = "abcdef0123";
        // The file is stored, then a delete commits: the blob row is gone.
        std::fs::write(store.tmp("t1"), b"same").unwrap();
        store.keep("t1", hash).unwrap();
        // The same bytes finish uploading before the delete's unlink runs.
        std::fs::write(store.tmp("t2"), b"same").unwrap();
        store.keep("t2", hash).unwrap();
        db.finish_upload(hash, 4, "x/y", "u", 1).unwrap();
        store.remove(&db, &[hash.to_owned()]);
        assert!(store.path(hash).exists());
        assert!(db.blob(hash).unwrap().is_some());
        // With no blob row the unlink goes through, and a missing file is quiet.
        db.drop_stale_uploads(i64::MAX).unwrap();
        store.remove(&db, &[hash.to_owned()]);
        assert!(!store.path(hash).exists());
        store.remove(&db, &[hash.to_owned()]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // fix-04: orphans swept at start, blocking work off the runtime.

    #[test]
    fn the_sweep_takes_only_files_no_blob_names() {
        let dir =
            std::env::temp_dir().join(format!("schatter-files-{}", crate::auth::random_hex::<8>()));
        let store = Store::open(&dir).unwrap();
        let db = crate::db::Db::in_memory().unwrap();
        let named = "ab".to_owned() + &"1".repeat(62);
        let orphan = "ab".to_owned() + &"2".repeat(62);
        let elsewhere = "cd".to_owned() + &"3".repeat(62);
        for (t, h) in [("t1", &named), ("t2", &orphan), ("t3", &elsewhere)] {
            std::fs::write(store.tmp(t), b"four").unwrap();
            store.keep(t, h).unwrap();
        }
        db.finish_upload(&named, 4, "x/y", "u", 1).unwrap();
        // Not names the store gives: a file in the wrong directory, another name.
        let misplaced = dir.join("files/ab").join(&elsewhere);
        std::fs::copy(store.path(&elsewhere), &misplaced).unwrap();
        std::fs::write(dir.join("files/ab/notes"), b"x").unwrap();
        assert!(store.holds_files().unwrap());
        assert_eq!(store.sweep(&db).unwrap(), Swept::Removed(2, 8));
        assert!(store.path(&named).exists());
        assert!(!store.path(&orphan).exists());
        assert!(!store.path(&elsewhere).exists());
        assert!(misplaced.exists());
        assert!(dir.join("files/ab/notes").exists());
        assert_eq!(store.sweep(&db).unwrap(), Swept::Removed(0, 0));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// R2-33-1: a database that names almost none of the stored files is
    /// not the one they belong to, and the sweep leaves them all.
    #[test]
    fn the_sweep_leaves_files_of_another_database() {
        let dir =
            std::env::temp_dir().join(format!("schatter-files-{}", crate::auth::random_hex::<8>()));
        let store = Store::open(&dir).unwrap();
        assert!(!store.holds_files().unwrap());
        let db = crate::db::Db::in_memory().unwrap();
        let hash = |n: usize| format!("{n:064x}");
        let stored = 3 * SWEEP_AT_MOST;
        for n in 0..stored {
            std::fs::write(store.tmp("t"), b"four").unwrap();
            store.keep("t", &hash(n)).unwrap();
        }
        // An empty database, and one that names a few.
        for named in [0, 5] {
            for n in 0..named {
                db.finish_upload(&hash(n), 4, "x/y", "u", 1).unwrap();
            }
            assert_eq!(
                store.sweep(&db).unwrap(),
                Swept::NotOurs {
                    unnamed: stored - named,
                    stored
                }
            );
            assert!((0..stored).all(|n| store.path(&hash(n)).exists()));
        }
        // One that names most of them: the rest are a crash's, and go.
        for n in 5..stored - SWEEP_AT_MOST - 1 {
            db.finish_upload(&hash(n), 4, "x/y", "u", 1).unwrap();
        }
        assert_eq!(
            store.sweep(&db).unwrap(),
            Swept::Removed(SWEEP_AT_MOST + 1, 4 * (SWEEP_AT_MOST as u64 + 1))
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A finishing upload that waits for the store's lock (held here by an
    /// unlink, say) lets the runtime's other tasks go on meanwhile.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_finishing_upload_that_waits_holds_up_no_other_task() {
        use super::{Piece, locked};
        use sha2::Digest as _;
        use std::sync::Arc;
        use std::time::{Duration, Instant};
        let dir =
            std::env::temp_dir().join(format!("schatter-files-{}", crate::auth::random_hex::<8>()));
        let store = Store::open(&dir).unwrap();
        let db = Arc::new(crate::db::Db::in_memory().unwrap());
        let tickets = Arc::new(Tickets::default());
        let hash = hex::encode(sha2::Sha256::digest(b"x"));
        let ticket = tickets.open("u", "b", 1, &hash, 0, 100).unwrap();

        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let holder = {
            let store = store.clone();
            std::thread::spawn(move || {
                let _held = locked(&store.lock);
                held_tx.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(1500));
            })
        };
        held_rx.recv().unwrap();
        let put = {
            let (store, db, tickets) = (store.clone(), db.clone(), tickets.clone());
            tokio::spawn(async move { tickets.put(&store, &db, &ticket, 0, b"x").await })
        };
        let started = Instant::now();
        let other = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            started.elapsed()
        });
        let waited = other.await.unwrap();
        assert!(
            waited < Duration::from_millis(900),
            "held up for {waited:?}"
        );
        assert_eq!(put.await.unwrap(), Piece::Done);
        holder.join().unwrap();
        assert!(db.blob(&hash).unwrap().is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
