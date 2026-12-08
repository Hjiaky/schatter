//! An app's blob on disk (`docs/design/apps-proposal.md` §4.1): one file,
//! at most [`ends::BLOB`] bytes, kept on this machine only.
//!
//! The file is anyone's bytes. It is read as `apps.rs` in the client reads
//! a module: looked at without following a link, opened without blocking
//! (a pipe put there would hold the open), asked again once open, and read
//! to one byte past the end and no further. Anything else there, a file
//! that is longer, a directory, a link, a pipe or one that cannot be read,
//! is "nothing saved", and so on Unix is a file with another name (a
//! hard link). It is written through a temporary file of that
//! write's own in the same directory, made new (never one that was there),
//! readable by its owner only, and renamed into place. All of it on the
//! game thread: a slow disk holds up the app that saves and nothing else.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::runtime::ends;

/// Where a game instance keeps its blob, and whether it may write it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blob {
    pub path: PathBuf,
    /// False for every seat at one window but the first: they all load,
    /// only one saves, so that two instances do not write one file.
    pub save: bool,
}

/// What was saved, or `None` for nothing saved: no file, or one that is
/// not a plain file, is longer than the blob may be or cannot be read.
pub fn read(path: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let limit = ends::BLOB as u64;
    let before = std::fs::symlink_metadata(path).ok()?;
    if !before.is_file() || before.len() > limit {
        return None;
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path).ok()?;
    let now = file.metadata().ok()?;
    if !now.is_file() || now.len() > limit {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (now.dev(), now.ino()) != (before.dev(), before.ino()) {
            return None;
        }
        // A file with a second name elsewhere (`identity.json` linked
        // in) is not the app's: what is loaded may be sent to a table.
        if now.nlink() != 1 {
            return None;
        }
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() > ends::BLOB {
        return None;
    }
    Some(bytes)
}

/// Keeps `bytes` (at most [`ends::BLOB`]), or forgets what was kept when
/// there are none. False when the disk would not.
pub fn write(path: &Path, bytes: &[u8]) -> bool {
    if bytes.len() > ends::BLOB {
        return false;
    }
    if bytes.is_empty() {
        return match std::fs::symlink_metadata(path) {
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
            // A directory there is not ours to remove.
            Ok(m) if m.is_dir() => false,
            Ok(_) => match std::fs::remove_file(path) {
                Ok(()) => true,
                Err(e) => e.kind() == std::io::ErrorKind::NotFound,
            },
        };
    }
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let n = WRITES.fetch_add(1, Ordering::Relaxed);
    let Some(name) = path.file_name() else {
        return false;
    };
    let tmp = path.with_file_name(format!(
        "{}.{}.{n}.tmp",
        name.to_string_lossy(),
        std::process::id()
    ));
    if !write_new(&tmp, bytes) {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    if std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    // The rename itself is kept only once the directory is.
    #[cfg(unix)]
    if let Some(dir) = path.parent()
        && let Ok(dir) = std::fs::File::open(dir)
    {
        let _ = dir.sync_all();
    }
    true
}

/// A file made new, never one that was there (nor a link's target),
/// readable by its owner only.
fn write_new(path: &Path, bytes: &[u8]) -> bool {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let Ok(mut file) = options.open(path) else {
        return false;
    };
    file.write_all(bytes).is_ok() && file.sync_all().is_ok()
}

/// `O_NONBLOCK` where its value is known without the C library (as in
/// the client's `apps.rs`): no effect on a plain file.
#[cfg(all(
    unix,
    any(target_os = "linux", target_os = "android"),
    not(any(
        target_arch = "mips",
        target_arch = "mips64",
        target_arch = "sparc",
        target_arch = "sparc64"
    ))
))]
const NONBLOCK: i32 = 0o4000;
#[cfg(all(
    unix,
    any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    )
))]
const NONBLOCK: i32 = 0x4;
#[cfg(all(
    unix,
    not(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))
))]
const NONBLOCK: i32 = 0;
#[cfg(all(
    unix,
    any(target_os = "linux", target_os = "android"),
    any(
        target_arch = "mips",
        target_arch = "mips64",
        target_arch = "sparc",
        target_arch = "sparc64"
    )
))]
const NONBLOCK: i32 = 0;
