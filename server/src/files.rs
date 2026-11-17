//! Uploaded files on disk, named by the SHA-256 of their content. What a
//! file is, and who may see it, lives in the database.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::db::Db;
use crate::proto::UPLOAD_CHUNK;

/// How long an upload may take from `file_begin` to its last piece.
const TICKET_LIFETIME: Duration = Duration::from_secs(30 * 60);
const TICKETS_PER_MEMBER: usize = 4;

pub struct Store {
    root: PathBuf,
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
        Ok(Store { root })
    }

    /// `hash` must be hex (the caller computed it); the first two digits
    /// name the directory.
    pub fn path(&self, hash: &str) -> PathBuf {
        self.root.join(&hash[..2]).join(hash)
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
        std::fs::create_dir_all(to.parent().expect("a blob path has a directory"))?;
        std::fs::rename(from, to)
    }

    pub fn remove(&self, hashes: &[String]) {
        for h in hashes {
            if let Err(e) = std::fs::remove_file(self.path(h)) {
                tracing::warn!("removing file {h}: {e}");
            }
        }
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
    size: u64,
    hash: String,
    written: u64,
    started: Instant,
    /// Taken while a piece is being appended, so two pieces of one ticket
    /// cannot interleave.
    hasher: Option<Sha256>,
}

/// Uploads in progress. In memory: a restart ends them, and the client
/// starts the file again.
#[derive(Default)]
pub struct Tickets {
    open: Mutex<HashMap<String, Open>>,
}

impl Tickets {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Open>> {
        self.open.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A ticket for `user` to upload `size` bytes of `hash`; `None` when
    /// they have four open already.
    pub fn open(&self, user: &str, size: u64, hash: &str) -> Option<String> {
        let mut open = self.lock();
        if open.values().filter(|o| o.user == user).count() >= TICKETS_PER_MEMBER {
            return None;
        }
        let ticket = crate::auth::random_hex::<16>();
        open.insert(
            ticket.clone(),
            Open {
                user: user.to_owned(),
                size,
                hash: hash.to_owned(),
                written: 0,
                started: Instant::now(),
                hasher: Some(Sha256::new()),
            },
        );
        Some(ticket)
    }

    /// Sizes of the open tickets: room the quota has promised already.
    pub fn pending_bytes(&self) -> u64 {
        self.lock().values().map(|o| o.size).sum()
    }

    /// Drops tickets that ran out, and what they wrote.
    pub fn expire(&self, store: &Store) {
        self.lock().retain(|ticket, o| {
            let alive = o.started.elapsed() < TICKET_LIFETIME;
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
            let mut open = self.lock();
            let Some(o) = open.get_mut(ticket) else {
                return Piece::Unknown;
            };
            if o.started.elapsed() >= TICKET_LIFETIME {
                open.remove(ticket);
                let _ = std::fs::remove_file(store.tmp(ticket));
                return Piece::Unknown;
            }
            let written = o.written;
            if at != written {
                return Piece::WrongOffset(written);
            }
            let Some(hasher) = o.hasher.take() else {
                // Another piece of this ticket is being written.
                return Piece::WrongOffset(written);
            };
            if piece.len() > UPLOAD_CHUNK || written + piece.len() as u64 > o.size {
                open.remove(ticket);
                let _ = std::fs::remove_file(store.tmp(ticket));
                return Piece::Mismatch;
            }
            (hasher, written, o.size)
        };

        // The disk and the hash are not the runtime's to wait for.
        let tmp = store.tmp(ticket);
        let data = piece.to_vec();
        let last = written + data.len() as u64 == size;
        let work = tokio::task::spawn_blocking(move || -> io::Result<(Sha256, Vec<u8>)> {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&tmp)?
                .write_all(&data)?;
            hasher.update(&data);
            let mut head = Vec::new();
            if last {
                std::fs::File::open(&tmp)?.take(64).read_to_end(&mut head)?;
            }
            Ok((hasher, head))
        })
        .await;

        let mut open = self.lock();
        let (hasher, head) = match work {
            Ok(Ok(done)) => done,
            failed => {
                tracing::warn!("writing an upload piece: {failed:?}");
                open.remove(ticket);
                let _ = std::fs::remove_file(store.tmp(ticket));
                return Piece::Unknown;
            }
        };
        let o = open.get_mut(ticket).expect("only this call removes it");
        o.written += piece.len() as u64;
        if !last {
            o.hasher = Some(hasher);
            return Piece::Stored;
        }
        let o = open.remove(ticket).expect("just found");
        drop(open);
        if hex::encode(hasher.finalize()) != o.hash {
            let _ = std::fs::remove_file(store.tmp(ticket));
            return Piece::Mismatch;
        }
        let (mime, _) = crate::media::kind(&head);
        let kept = store
            .keep(ticket, &o.hash)
            .map_err(anyhow::Error::from)
            .and_then(|()| {
                db.finish_upload(&o.hash, o.size as i64, mime, &o.user, crate::db::now_ms())
            });
        match kept {
            Ok(()) => Piece::Done,
            Err(e) => {
                tracing::warn!("keeping an upload: {e:#}");
                let _ = std::fs::remove_file(store.tmp(ticket));
                Piece::Unknown
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Store, Tickets};

    #[test]
    fn pending_bytes_sums_open_tickets_and_four_is_the_most() {
        let tickets = Tickets::default();
        assert_eq!(tickets.pending_bytes(), 0);
        for size in [10, 20, 30, 40] {
            assert!(tickets.open("u", size, "h").is_some());
        }
        assert!(tickets.open("u", 50, "h").is_none());
        assert!(tickets.open("other", 5, "h").is_some());
        assert_eq!(tickets.pending_bytes(), 105);
    }

    #[test]
    fn keep_moves_once() {
        let dir =
            std::env::temp_dir().join(format!("schatter-files-{}", crate::auth::random_hex::<8>()));
        let store = Store::open(&dir).unwrap();
        let hash = "abcdef0123";
        for t in ["t1", "t2"] {
            std::fs::write(store.tmp(t), b"same").unwrap();
            store.keep(t, hash).unwrap();
        }
        assert_eq!(std::fs::read(store.path(hash)).unwrap(), b"same");
        assert!(store.path(hash).ends_with("ab/abcdef0123"));
        assert_eq!(std::fs::read_dir(dir.join("files/tmp")).unwrap().count(), 0);
        store.remove(&[hash.to_owned()]);
        assert!(!store.path(hash).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
