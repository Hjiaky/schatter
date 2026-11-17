//! Uploaded files on disk, named by the SHA-256 of their content. What a
//! file is, and who may see it, lives in the database.

use std::io;
use std::path::{Path, PathBuf};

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

#[cfg(test)]
mod tests {
    use super::Store;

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
