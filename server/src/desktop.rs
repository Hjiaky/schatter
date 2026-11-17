//! The desktop app packages the operator put in `{data_dir}/desktop`, found
//! once at start. Only what the scan lists is ever served.

use std::io::Read;
use std::path::Path;

use sha2::{Digest, Sha256};

pub struct Package {
    pub file: String,
    pub sha256: String,
    pub size: u64,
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
                serde_json::json!({"url": format!("/desktop/{}", p.file), "sha256": p.sha256, "size": p.size})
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

/// (version, is_windows) of a file name that is a package.
fn package_name(name: &str) -> Option<(&str, bool)> {
    let rest = name.strip_prefix("Schatter-")?;
    let (v, windows) = match rest.strip_suffix(".AppImage") {
        Some(v) => (v, false),
        None => (rest.strip_suffix("-setup.exe")?, true),
    };
    parse_version(v)?;
    Some((v, windows))
}

fn package(dir: &Path, file: &str) -> Option<Package> {
    let mut f = std::fs::File::open(dir.join(file)).ok()?;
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
    Some(Package {
        file: file.to_owned(),
        sha256,
        size,
    })
}

/// Reads `dir` once. `None` when there is no package. Symlinks and
/// directories are ignored.
pub fn scan(dir: &Path) -> Option<Desktop> {
    let mut found: Vec<(String, [u64; 3], bool)> = Vec::new();
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Some((v, windows)) = package_name(&name) else {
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
