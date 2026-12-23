//! The desktop app packages the operator put in `{data_dir}/desktop`, found
//! once at start: the desktop app's (`Schatter-…`) and the native client's
//! (`schatter-native-…`, as its release workflow names them). Only what the
//! scan lists is ever served.

use std::io::Read;
use std::path::Path;

use sha2::{Digest, Sha256};

pub struct Package {
    pub file: String,
    pub sha256: String,
    pub size: u64,
    /// The release key's signature from `<file>.sig`, passed on for the app
    /// to check; the server does not know the key.
    pub sig: Option<String>,
    /// The file the scan read, as [`open`] finds it again.
    pub stamp: Stamp,
}

/// Which file, of which size and age, a package is: what [`open`] holds an
/// open file to before serving it. A file replaced since the scan (another
/// of the same size renamed over it, a link swapped in, bytes written over
/// it) is another file or of another age.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    size: u64,
    modified: Option<std::time::SystemTime>,
    /// Device and inode, where there are such things.
    node: Option<(u64, u64)>,
}

impl Stamp {
    fn of(meta: &std::fs::Metadata) -> Stamp {
        #[cfg(unix)]
        let node = {
            use std::os::unix::fs::MetadataExt;
            Some((meta.dev(), meta.ino()))
        };
        #[cfg(not(unix))]
        let node = None;
        Stamp {
            size: meta.len(),
            modified: meta.modified().ok(),
            node,
        }
    }
}

/// Opens `path` without following a link at its end, then looks at what
/// was opened: a regular file of `stamp`, or nothing. One open, and every
/// check on the handle, so nothing can be swapped in between.
pub fn open(path: &Path, stamp: Stamp) -> Option<std::fs::File> {
    let file = open_plain(path).ok()?;
    let meta = file.metadata().ok()?;
    (meta.is_file() && Stamp::of(&meta) == stamp).then_some(file)
}

pub struct Desktop {
    pub version: String,
    pub linux: Option<Package>,
    pub windows: Option<Package>,
}

impl Desktop {
    pub fn packages(&self) -> impl Iterator<Item = &Package> {
        self.linux.iter().chain(&self.windows)
    }

    /// The `desktop` field of `/api/info`.
    pub fn info(&self) -> serde_json::Value {
        let one = |p: &Option<Package>| {
            p.as_ref().map(|p| {
                let mut v = serde_json::json!({"url": format!("/desktop/{}", p.file), "sha256": p.sha256, "size": p.size});
                if let Some(sig) = &p.sig {
                    v["sig"] = sig.as_str().into();
                }
                v
            })
        };
        let mut v = serde_json::json!({"version": self.version});
        for (key, p) in [("linux", &self.linux), ("windows", &self.windows)] {
            if let Some(p) = one(p) {
                v[key] = p;
            }
        }
        v
    }
}

/// `n.n.n` as numbers, so 0.10.0 is above 0.9.0.
fn parse_version(v: &str) -> Option<[u64; 3]> {
    let mut parts = v.split('.');
    let mut out = [0; 3];
    for slot in &mut out {
        let p = parts.next()?;
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *slot = p.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

/// Which program a package is of.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The desktop app around the web client: `Schatter-<v>.AppImage`,
    /// `Schatter-<v>-setup.exe`.
    App,
    /// The native client: `schatter-native-<v>-x86_64.AppImage`,
    /// `schatter-native-<v>-windows-x86_64-setup.exe`.
    Native,
}

/// (version, is_windows) of a file name that is a package of `kind`.
fn package_name(name: &str, kind: Kind) -> Option<(&str, bool)> {
    let (prefix, linux, windows) = match kind {
        Kind::App => ("Schatter-", ".AppImage", "-setup.exe"),
        Kind::Native => (
            "schatter-native-",
            "-x86_64.AppImage",
            "-windows-x86_64-setup.exe",
        ),
    };
    let rest = name.strip_prefix(prefix)?;
    // The Windows suffix first: it does not end like the Linux one, but a
    // version must not swallow part of a suffix either way.
    let (v, windows) = match rest.strip_suffix(windows) {
        Some(v) => (v, true),
        None => (rest.strip_suffix(linux)?, false),
    };
    parse_version(v)?;
    Some((v, windows))
}

/// Opens a file to read, not through a link at the end of its path.
fn open_plain(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    options.open(path)
}

/// The signature beside the package `file`: 128 hex digits and white space
/// around them, or nothing.
fn signature(dir: &Path, file: &str) -> Option<String> {
    let path = dir.join(format!("{file}.sig"));
    // Looked at first: opening a pipe would wait for its writer.
    if !std::fs::symlink_metadata(&path).ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    open_plain(&path)
        .ok()?
        .take(256)
        .read_to_string(&mut text)
        .ok()?;
    let sig = text.trim();
    (sig.len() == 128 && sig.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| sig.to_ascii_lowercase())
}

fn package(dir: &Path, file: &str) -> Option<Package> {
    let mut f = open_plain(&dir.join(file)).ok()?;
    let meta = f.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    let mut hash = Sha256::new();
    let mut buf = vec![0; 1 << 20];
    let mut size = 0;
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        size += n as u64;
    }
    let sha256 = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    // What was read must be what was looked at: a file that grew or
    // changed while it was hashed is not listed.
    let stamp = Stamp::of(&f.metadata().ok()?);
    (stamp == Stamp::of(&meta) && stamp.size == size).then_some(Package {
        file: file.to_owned(),
        sha256,
        size,
        sig: signature(dir, file),
        stamp,
    })
}

/// Reads `dir` once for the desktop app. `None` when there is no package.
/// Symlinks and directories are ignored.
pub fn scan(dir: &Path) -> Option<Desktop> {
    scan_kind(dir, Kind::App)
}

/// Reads `dir` once for packages of `kind`.
pub fn scan_kind(dir: &Path, kind: Kind) -> Option<Desktop> {
    let mut found: Vec<(String, [u64; 3], bool)> = Vec::new();
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Some((v, windows)) = package_name(&name, kind) else {
            continue;
        };
        if entry.file_type().is_ok_and(|t| t.is_file()) {
            found.push((name.clone(), parse_version(v)?, windows));
        }
    }
    let best = found.iter().map(|f| f.1).max()?;
    let pick = |windows| {
        let (name, ..) = found.iter().find(|f| f.1 == best && f.2 == windows)?;
        package(dir, name)
    };
    let version = best.map(|n| n.to_string()).join(".");
    let (linux, windows) = (pick(false), pick(true));
    (linux.is_some() || windows.is_some()).then_some(Desktop {
        version,
        linux,
        windows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!(
            "schatter-desktop-{}",
            crate::auth::random_hex::<8>()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn scan_picks_highest_version() {
        let d = dir();
        for n in [
            "Schatter-0.1.0.AppImage",
            "Schatter-0.10.0.AppImage",
            "Schatter-0.9.0-setup.exe",
        ] {
            std::fs::write(d.join(n), b"x").unwrap();
        }
        let s = scan(&d).unwrap();
        assert_eq!(s.version, "0.10.0");
        assert_eq!(s.linux.unwrap().file, "Schatter-0.10.0.AppImage");
        assert!(s.windows.is_none());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn scan_ignores_other_names() {
        let d = dir();
        std::fs::write(d.join("evil.exe"), b"x").unwrap();
        std::fs::write(d.join("Schatter-1.0.AppImage"), b"x").unwrap();
        assert!(scan(&d).is_none());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn scan_ignores_symlink() {
        let d = dir();
        let outside = dir();
        std::fs::write(outside.join("secret"), b"x").unwrap();
        std::fs::write(d.join("Schatter-0.1.0.AppImage"), b"x").unwrap();
        std::os::unix::fs::symlink(outside.join("secret"), d.join("Schatter-1.0.0.AppImage"))
            .unwrap();
        assert_eq!(scan(&d).unwrap().version, "0.1.0");
        std::fs::remove_dir_all(d).unwrap();
        std::fs::remove_dir_all(outside).unwrap();
    }

    #[test]
    fn scan_ignores_directory() {
        let d = dir();
        std::fs::write(d.join("Schatter-0.1.0.AppImage"), b"x").unwrap();
        std::fs::create_dir(d.join("Schatter-1.0.0.AppImage")).unwrap();
        assert_eq!(scan(&d).unwrap().version, "0.1.0");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_native_client_is_listed_apart() {
        let d = dir();
        for n in [
            "Schatter-0.3.0.AppImage",
            "schatter-native-0.1.0-x86_64.AppImage",
            "schatter-native-0.2.0-windows-x86_64-setup.exe",
            "schatter-native-0.1.0-rc.2-x86_64.AppImage",
            "schatter-native-9.9.9-windows-x86_64.exe",
            "schatter-native-9.9.9.AppImage",
        ] {
            std::fs::write(d.join(n), b"x").unwrap();
        }
        let app = scan(&d).unwrap();
        assert_eq!(app.version, "0.3.0");
        let native = scan_kind(&d, Kind::Native).unwrap();
        assert_eq!(native.version, "0.2.0");
        assert!(native.linux.is_none());
        assert_eq!(
            native.windows.unwrap().file,
            "schatter-native-0.2.0-windows-x86_64-setup.exe"
        );
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn scan_passes_on_a_signature_and_nothing_else() {
        let d = dir();
        let name = "Schatter-0.1.0.AppImage";
        let beside = d.join(format!("{name}.sig"));
        std::fs::write(d.join(name), b"abc").unwrap();
        let sig = || scan(&d).unwrap().linux.unwrap().sig;
        assert_eq!(sig(), None);
        std::fs::write(&beside, format!("{}\n", "AB".repeat(64))).unwrap();
        assert_eq!(sig(), Some("ab".repeat(64)));
        assert_eq!(
            scan(&d).unwrap().info()["linux"]["sig"],
            serde_json::json!("ab".repeat(64))
        );
        for bad in [
            String::new(),
            "ab".repeat(63),
            "ab".repeat(65),
            "zz".repeat(64),
            "ab".repeat(1 << 20),
        ] {
            std::fs::write(&beside, bad).unwrap();
            assert_eq!(sig(), None);
        }
        std::fs::write(&beside, [0xff; 128]).unwrap();
        assert_eq!(sig(), None);
        std::fs::remove_file(&beside).unwrap();
        std::fs::create_dir(&beside).unwrap();
        assert_eq!(sig(), None);
        assert!(scan(&d).unwrap().info()["linux"].get("sig").is_none());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn scan_hashes() {
        let d = dir();
        std::fs::write(d.join("Schatter-0.1.0-setup.exe"), b"abc").unwrap();
        let p = scan(&d).unwrap().windows.unwrap();
        assert_eq!(p.size, 3);
        assert_eq!(
            p.sha256,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
