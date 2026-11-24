//! What is kept between runs: who the user is, which server they use and
//! what of their microphone is sent. Three small files in a directory of
//! the user's own, written so that nobody else on the machine can read
//! the key.

use std::path::{Path, PathBuf};

use schatter_core::Identity;
use schatter_gate::{Mode, Settings};
use serde::{Deserialize, Serialize};

/// A server this client has been to, and the key it had there: a server
/// is its key, and one that answers at this address with another is
/// refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    /// As [`canonical`] writes it.
    pub address: String,
    pub server_id: String,
    #[serde(default)]
    pub name: String,
}

/// `server.json`: every server ever reached with its key, and which one
/// to go to at the next start.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Servers {
    #[serde(default)]
    last: Option<String>,
    #[serde(default)]
    known: Vec<Saved>,
}

/// `voice.json`: when the microphone is sent, how sensitive the gate is,
/// whether noise is taken out.
#[derive(Debug, Serialize, Deserialize)]
struct Voice {
    /// `voice` (when I speak) or `always`.
    send: String,
    sensitivity: u8,
    clean: bool,
}

/// Servers whose keys are kept. Beyond that the one not used longest goes.
const MAX_KNOWN: usize = 64;

/// One spelling per server address, so that `https://Chat.example.org/`
/// and `chat.example.org:443` find the same key.
pub fn canonical(address: &str) -> Result<String, String> {
    let parsed = schatter_core::Address::parse(address).map_err(|e| e.to_string())?;
    let scheme = if parsed.tls { "https" } else { "http" };
    Ok(format!("{scheme}://{}", parsed.host_header()))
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

    fn servers(&self) -> Result<Servers, String> {
        let path = self.dir.join("server.json");
        match read(&path)? {
            None => Ok(Servers::default()),
            // A file that cannot be read is not the same as no file: the
            // keys in it are what a server is known by, and going on
            // without them would take any key for any server.
            Some(text) => serde_json::from_str(&text)
                .map_err(|_| format!("{}: not readable; remove it to start over", path.display())),
        }
    }

    /// The server to go to at the next start.
    pub fn last(&self) -> Option<Saved> {
        let servers = self.servers().ok()?;
        let last = servers.last?;
        servers.known.into_iter().find(|s| s.address == last)
    }

    /// The key the server at `address` (canonical) had, if it was ever
    /// reached. An error if what is kept cannot be read.
    pub fn pin(&self, address: &str) -> Result<Option<String>, String> {
        Ok(self
            .servers()?
            .known
            .into_iter()
            .find(|s| s.address == address)
            .map(|s| s.server_id))
    }

    /// Keeps a server that was reached, and makes it the one to go to.
    pub fn save_server(&self, saved: &Saved) -> Result<(), String> {
        let mut servers = self.servers()?;
        servers.known.retain(|s| s.address != saved.address);
        servers.known.push(saved.clone());
        let over = servers.known.len().saturating_sub(MAX_KNOWN);
        servers.known.drain(..over);
        servers.last = Some(saved.address.clone());
        let text = serde_json::to_string_pretty(&servers).map_err(|e| e.to_string())?;
        write(&self.dir.join("server.json"), &text)
    }

    /// The voice gate as it was left, or as it comes. A file that cannot
    /// be read gives the defaults: nothing is at stake in it.
    pub fn gate(&self) -> Settings {
        let path = self.dir.join("voice.json");
        let Some(voice) = read(&path)
            .ok()
            .flatten()
            .and_then(|text| serde_json::from_str::<Voice>(&text).ok())
        else {
            return Settings::default();
        };
        let settings = Settings {
            mode: if voice.send == "always" {
                Mode::Always
            } else {
                Mode::Voice
            },
            sensitivity: voice.sensitivity,
            clean: voice.clean,
        };
        // Held to the range.
        Settings::unpack(settings.pack())
    }

    pub fn save_gate(&self, settings: Settings) -> Result<(), String> {
        let voice = Voice {
            send: match settings.mode {
                Mode::Always => "always",
                Mode::Voice => "voice",
            }
            .into(),
            sensitivity: settings.sensitivity,
            clean: settings.clean,
        };
        let text = serde_json::to_string_pretty(&voice).map_err(|e| e.to_string())?;
        write(&self.dir.join("voice.json"), &text)
    }

    /// No server to go to at the next start. The keys are kept: going
    /// back to a server later still has to find the same one.
    pub fn forget_last(&self) -> Result<(), String> {
        let mut servers = self.servers()?;
        servers.last = None;
        let text = serde_json::to_string_pretty(&servers).map_err(|e| e.to_string())?;
        write(&self.dir.join("server.json"), &text)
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
    fn servers_are_kept_with_their_keys() {
        let dir = scratch("server");
        let store = Store::at(&dir).unwrap();
        assert_eq!(store.last(), None);
        let a = Saved {
            address: canonical("https://Chat.Example.org:443/").unwrap(),
            server_id: "ab".repeat(32),
            name: "Harbour".into(),
        };
        assert_eq!(a.address, "https://chat.example.org");
        store.save_server(&a).unwrap();
        assert_eq!(store.last(), Some(a.clone()));
        // However the address is spelled, it is the same server.
        for spelling in [
            "chat.example.org",
            "https://chat.example.org/x",
            "HTTPS://CHAT.EXAMPLE.ORG",
        ] {
            let address = canonical(spelling).unwrap();
            assert_eq!(
                store.pin(&address).unwrap(),
                Some(a.server_id.clone()),
                "{spelling}"
            );
        }
        // Another port or scheme is another server.
        assert_eq!(
            store
                .pin(&canonical("http://chat.example.org").unwrap())
                .unwrap(),
            None
        );
        assert_eq!(
            store
                .pin(&canonical("https://chat.example.org:4747").unwrap())
                .unwrap(),
            None
        );

        // Going elsewhere does not forget the first one's key.
        let b = Saved {
            address: canonical("http://127.0.0.1:4747").unwrap(),
            server_id: "cd".repeat(32),
            name: "Home".into(),
        };
        store.save_server(&b).unwrap();
        assert_eq!(store.last(), Some(b));
        assert_eq!(store.pin(&a.address).unwrap(), Some(a.server_id.clone()));
        store.forget_last().unwrap();
        assert_eq!(store.last(), None);
        assert_eq!(store.pin(&a.address).unwrap(), Some(a.server_id.clone()));

        // What cannot be read is an error, not "no key known".
        std::fs::write(dir.join("server.json"), "{").unwrap();
        assert!(store.pin(&a.address).is_err());
        assert!(store.save_server(&a).is_err());
        assert_eq!(
            std::fs::read_to_string(dir.join("server.json")).unwrap(),
            "{"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_voice_gate_is_kept() {
        let dir = scratch("gate");
        let store = Store::at(&dir).unwrap();
        assert_eq!(store.gate(), Settings::default());
        let chosen = Settings {
            mode: Mode::Always,
            sensitivity: 9,
            clean: false,
        };
        store.save_gate(chosen).unwrap();
        assert_eq!(Store::at(&dir).unwrap().gate(), chosen);
        // Whatever is in the file, the settings are valid ones.
        for text in [
            "{",
            "[]",
            r#"{"send":"always","sensitivity":250,"clean":true}"#,
            r#"{"send":"loud","sensitivity":3,"clean":false}"#,
            r#"{"send":1}"#,
        ] {
            std::fs::write(dir.join("voice.json"), text).unwrap();
            let read = store.gate();
            assert!(read.sensitivity <= schatter_gate::MAX_SENSITIVITY, "{text}");
        }
        std::fs::write(
            dir.join("voice.json"),
            r#"{"send":"loud","sensitivity":3,"clean":false}"#,
        )
        .unwrap();
        assert_eq!(store.gate().mode, Mode::Voice);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_so_many_servers_are_kept() {
        let dir = scratch("many");
        let store = Store::at(&dir).unwrap();
        for n in 0..MAX_KNOWN + 5 {
            store
                .save_server(&Saved {
                    address: format!("https://s{n}.example.org"),
                    server_id: "ab".repeat(32),
                    name: String::new(),
                })
                .unwrap();
        }
        assert_eq!(store.pin("https://s0.example.org").unwrap(), None);
        assert!(store.pin("https://s5.example.org").unwrap().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
