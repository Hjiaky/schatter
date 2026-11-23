//! What is kept between runs: who the user is and which server they use.
//! Two small files in a directory of the user's own, written so that
//! nobody else on the machine can read the key.

use std::path::{Path, PathBuf};

use schatter_core::Identity;
use serde::{Deserialize, Serialize};

/// The server this client uses, and the key it had: a server is its key,
/// and one that answers at this address with another is refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub address: String,
    pub server_id: String,
    #[serde(default)]
    pub name: String,
}

pub struct Store {
    dir: PathBuf,
}

/// Largest file read back: both are a few hundred bytes.
const MAX_FILE: u64 = 64 * 1024;

impl Store {
    /// `$SCHATTER_NATIVE_DIR`, or `schatter-native` in the user's
    /// configuration directory.
    pub fn open() -> Result<Self, String> {
        let dir = std::env::var_os("SCHATTER_NATIVE_DIR")
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("XDG_CONFIG_HOME")
                    .filter(|d| !d.is_empty())
                    .map(|d| PathBuf::from(d).join("schatter-native"))
            })
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|d| !d.is_empty())
                    .map(|d| PathBuf::from(d).join(".config").join("schatter-native"))
            })
            .ok_or("no home directory to keep the identity in")?;
        Self::at(&dir)
    }

    pub fn at(dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        private(dir, 0o700);
        Ok(Self {
            dir: dir.to_owned(),
        })
    }

    /// The identity kept here, or a new one, which is then kept. A file
    /// that is there and cannot be read is an error, not a reason to make
    /// a new key over it.
    pub fn identity(&self, name: &str) -> Result<Identity, String> {
        let path = self.dir.join("identity.json");
        match read(&path)? {
            Some(text) => Identity::import(&text).map_err(|e| format!("{}: {e}", path.display())),
            None => {
                let identity = Identity::generate(name).map_err(|e| e.to_string())?;
                write(&path, &identity.export())?;
                Ok(identity)
            }
        }
    }

    pub fn save_identity(&self, identity: &Identity) -> Result<(), String> {
        write(&self.dir.join("identity.json"), &identity.export())
    }

    pub fn server(&self) -> Option<Saved> {
        let text = read(&self.dir.join("server.json")).ok()??;
        serde_json::from_str(&text).ok()
    }

    pub fn save_server(&self, saved: &Saved) -> Result<(), String> {
        let text = serde_json::to_string_pretty(saved).map_err(|e| e.to_string())?;
        write(&self.dir.join("server.json"), &text)
    }

    pub fn forget_server(&self) {
        let _ = std::fs::remove_file(self.dir.join("server.json"));
    }
}

fn read(path: &Path) -> Result<Option<String>, String> {
    match std::fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
        Ok(meta) if meta.len() > MAX_FILE => {
            return Err(format!(
                "{}: too large to be what it should be",
                path.display()
            ));
        }
        Ok(_) => {}
    }
    std::fs::read_to_string(path)
        .map(Some)
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Writes beside the file and renames over it, so a crash leaves the old
/// file or the new one, never half of one.
fn write(path: &Path, text: &str) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    let fail = |e: std::io::Error| format!("{}: {e}", path.display());
    {
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp).map_err(fail)?;
        file.write_all(text.as_bytes()).map_err(fail)?;
        file.sync_all().map_err(fail)?;
    }
    private(&tmp, 0o600);
    std::fs::rename(&tmp, path).map_err(fail)
}

fn private(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("schatter-native-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn the_identity_is_made_once_and_kept_private() {
        let dir = scratch("identity");
        let store = Store::at(&dir).unwrap();
        let first = store.identity("Olivia").unwrap();
        let again = Store::at(&dir).unwrap().identity("Someone else").unwrap();
        assert_eq!(first.id(), again.id());
        assert_eq!(again.name, "Olivia");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&dir.join("identity.json")), 0o600);
            assert_eq!(mode(&dir), 0o700);
        }
        // A file that is there and is no identity is not written over.
        std::fs::write(dir.join("identity.json"), "not an identity").unwrap();
        assert!(store.identity("x").is_err());
        assert_eq!(
            std::fs::read_to_string(dir.join("identity.json")).unwrap(),
            "not an identity"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_server_is_kept_with_its_key() {
        let dir = scratch("server");
        let store = Store::at(&dir).unwrap();
        assert_eq!(store.server(), None);
        let saved = Saved {
            address: "https://chat.example.org".into(),
            server_id: "ab".repeat(32),
            name: "Harbour".into(),
        };
        store.save_server(&saved).unwrap();
        assert_eq!(store.server(), Some(saved));
        std::fs::write(dir.join("server.json"), "{").unwrap();
        assert_eq!(store.server(), None);
        store.forget_server();
        assert!(!dir.join("server.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
