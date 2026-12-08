//! The apps folder: modules the person put in `apps/` beside
//! `settings.json` (`docs/design/apps-proposal.md` §5). Read when the
//! Games menu is opened, on the blocking pool, never watched.
//!
//! Every file there is anyone's bytes. The ends: the first
//! [`MAX_ENTRIES`] entries of the directory are looked at; of those,
//! regular files (links are not followed) ending in `.wasm` of at most
//! `schatter_game::ends::MODULE` bytes by their size before a byte is
//! read, at most [`MAX_APPS`] of them, by name.
// Until the window lists them.
#![allow(dead_code)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use schatter_game::About;

pub const MAX_ENTRIES: usize = 256;
pub const MAX_APPS: usize = 32;

/// One file of the folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppFile {
    /// The file's name without `.wasm`, as shown: at most 32 characters,
    /// none a control character or one that turns text around.
    pub file: String,
    pub path: PathBuf,
    /// SHA-256 of its bytes when it was listed, hex.
    pub sha256: String,
    /// What the module says about itself, if it does.
    pub about: Option<About>,
}

impl AppFile {
    /// The name shown and put in an invitation: the module's, else the
    /// file's.
    pub fn name(&self) -> &str {
        self.about.as_ref().map_or(&self.file, |a| &a.name)
    }

    /// How many may sit at it: the module's word, else one.
    pub fn seats(&self) -> (u32, u32) {
        self.about.as_ref().map_or((1, 1), |a| (a.min, a.max))
    }

    /// Where its blob is kept: the file's path with `.data` for `.wasm`,
    /// in the same case letter by letter (`a.WASM` keeps `a.DATA`), so
    /// that `a.wasm` and `a.WASM`, two files where names keep their case,
    /// never share one.
    pub fn blob(&self) -> PathBuf {
        let wasm = self.path.extension().map(|e| e.to_string_lossy());
        let data: String = wasm
            .as_deref()
            .unwrap_or("wasm")
            .chars()
            .zip("data".chars())
            .map(|(w, d)| {
                if w.is_ascii_uppercase() {
                    d.to_ascii_uppercase()
                } else {
                    d
                }
            })
            .collect();
        self.path.with_extension(data)
    }

    /// The first 8 digits of its hash: enough for two people to tell
    /// whether they hold the same file.
    pub fn short_hash(&self) -> &str {
        self.sha256.get(..8).unwrap_or(&self.sha256)
    }
}

/// What the folder holds, and how many files were left out (too many, too
/// large, not readable).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    pub apps: Vec<AppFile>,
    pub left_out: usize,
}

/// The largest module, as the folder reads it.
const MODULE: u64 = schatter_game::ends::MODULE as u64;
/// What a file's name is cut to when shown.
const MAX_SHOWN: usize = 32;

/// Reads the folder. Blocking: call it on the blocking pool. A folder
/// that is not there is an empty one; so is one that is a link, or that
/// cannot be read.
///
/// At most [`MAX_APPS`] files are read, each to at most
/// `ends::MODULE + 1` bytes: the first by name of those that pass by their
/// size. One of them that cannot be read, or grew, is left out, and no
/// other is read in its place.
pub fn list(dir: &Path) -> Listing {
    let mut listing = Listing::default();
    // The folder itself is not followed out of either.
    if !std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()) {
        return listing;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return listing;
    };
    // (shown, name on the disk) of each file that may be read.
    let mut found: Vec<(String, OsString)> = Vec::new();
    for entry in entries.take(MAX_ENTRIES) {
        let Ok(entry) = entry else {
            continue;
        };
        let name = entry.file_name();
        let Some(shown) = shown(&name) else {
            continue;
        };
        // Not followed: a link, a folder, a pipe or a device is passed by.
        match std::fs::symlink_metadata(entry.path()) {
            Ok(m) if !m.is_file() => {}
            Ok(m) if m.len() <= MODULE => found.push((shown, name)),
            // Too large by its size, or gone or unreadable since.
            Ok(_) | Err(_) => listing.left_out += 1,
        }
    }
    found.sort();
    if found.len() > MAX_APPS {
        listing.left_out += found.len() - MAX_APPS;
        found.truncate(MAX_APPS);
    }
    for (file, name) in found {
        let path = dir.join(name);
        match read(&path) {
            Ok(bytes) => listing.apps.push(AppFile {
                file,
                sha256: crate::fetch::sha256_hex(&bytes),
                about: schatter_game::manifest::read(&bytes),
                path,
            }),
            Err(_) => listing.left_out += 1,
        }
    }
    listing
}

/// The module's bytes as they are now, with the hash they have now: the
/// file may have changed since it was listed. Blocking.
pub fn open(app: &AppFile) -> Result<(Arc<[u8]>, String), String> {
    let bytes = read(&app.path).map_err(String::from)?;
    let sha256 = crate::fetch::sha256_hex(&bytes);
    Ok((bytes.into(), sha256))
}

/// The name shown for a file of the folder, if it is a module's: the
/// name without `.wasm` (in any case), with no control characters and
/// nothing that turns the text around, at most [`MAX_SHOWN`] characters.
/// A name that is not UTF-8 is shown lossily.
fn shown(name: &std::ffi::OsStr) -> Option<String> {
    let name = name.to_string_lossy();
    // `.wasm` is ASCII: what is cut off ends on a character's boundary.
    let cut = name.len().checked_sub(5)?;
    if !name.get(cut..)?.eq_ignore_ascii_case(".wasm") {
        return None;
    }
    let shown: String = name
        .get(..cut)?
        .chars()
        .filter(|c| !c.is_control() && !crate::fetch::turns(*c))
        .take(MAX_SHOWN)
        .collect();
    Some(if shown.trim().is_empty() {
        "app".into()
    } else {
        shown
    })
}

/// A module's file, read without following a link and without believing
/// its size: what is read is held to `ends::MODULE + 1` bytes, and one
/// that is longer is refused. What is opened is asked again, so a file
/// swapped for a link, a folder or another file after it was looked at
/// is not read.
fn read(path: &Path) -> Result<Vec<u8>, &'static str> {
    use std::io::Read;
    let gone = |e: std::io::Error| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "The app's file is no longer there."
        } else {
            "The app's file cannot be read."
        }
    };
    let before = std::fs::symlink_metadata(path).map_err(gone)?;
    if !before.is_file() {
        return Err("The app's file is no longer a plain file.");
    }
    if before.len() > MODULE {
        return Err("The app's file is larger than 2 MB.");
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    // A pipe put in its place between the look and the open would hold
    // the open until something writes to it; not so without blocking.
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(NONBLOCK);
    }
    // A link is opened as the link, which is then no file.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path).map_err(gone)?;
    let now = file.metadata().map_err(gone)?;
    if !now.is_file() {
        return Err("The app's file is no longer a plain file.");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (now.dev(), now.ino()) != (before.dev(), before.ino()) {
            return Err("The app's file changed while it was read.");
        }
    }
    let mut bytes = Vec::new();
    file.take(MODULE + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "The app's file cannot be read.")?;
    if bytes.len() as u64 > MODULE {
        return Err("The app's file is larger than 2 MB.");
    }
    Ok(bytes)
}

/// `O_NONBLOCK` where its value is known without the C library: no effect
/// on a plain file.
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

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "schatter-native-apps-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names(listing: &Listing) -> Vec<&str> {
        listing.apps.iter().map(|a| a.file.as_str()).collect()
    }

    #[test]
    fn an_empty_folder_and_a_missing_one_list_nothing() {
        let dir = scratch("empty");
        assert_eq!(list(&dir), Listing::default());
        assert_eq!(list(&dir.join("not-there")), Listing::default());
        // A file where the folder should be is no folder.
        std::fs::write(dir.join("file"), b"x").unwrap();
        assert_eq!(list(&dir.join("file")), Listing::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn good_files_are_listed_by_name_with_their_hash() {
        let dir = scratch("three");
        std::fs::write(dir.join("chess.wasm"), b"c").unwrap();
        std::fs::write(dir.join("Ball.WASM"), b"b").unwrap();
        std::fs::write(dir.join("anagram.Wasm"), b"a").unwrap();
        // Not modules: not listed, not counted.
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        std::fs::write(dir.join("chess.data"), b"x").unwrap();
        std::fs::write(dir.join("wasm"), b"x").unwrap();
        let listing = list(&dir);
        assert_eq!(names(&listing), ["Ball", "anagram", "chess"]);
        assert_eq!(listing.left_out, 0);
        let chess = &listing.apps[2];
        assert_eq!(chess.path, dir.join("chess.wasm"));
        assert_eq!(chess.sha256, crate::fetch::sha256_hex(b"c"));
        assert_eq!(chess.short_hash(), &chess.sha256[..8]);
        assert_eq!(chess.blob(), dir.join("chess.data"));
        let (bytes, hash) = open(chess).unwrap();
        assert_eq!(&*bytes, b"c");
        assert_eq!(hash, chess.sha256);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_so_many_entries_are_looked_at_and_so_many_listed() {
        let dir = scratch("many");
        for i in 0..300 {
            std::fs::write(dir.join(format!("app{i:03}.wasm")), [i as u8]).unwrap();
        }
        let listing = list(&dir);
        assert_eq!(listing.apps.len(), MAX_APPS);
        // Of the 256 looked at, those not listed are counted; the 44 not
        // looked at are not.
        assert_eq!(listing.left_out, MAX_ENTRIES - MAX_APPS);
        assert!(listing.apps.windows(2).all(|w| w[0].file < w[1].file));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_too_large_by_its_size_is_left_out_unread() {
        let dir = scratch("large");
        // Sparse: 3 GB by its size, nothing on the disk. Were it read,
        // the test would take its time and its memory.
        let file = std::fs::File::create(dir.join("huge.wasm")).unwrap();
        file.set_len(3 << 30).unwrap();
        // One byte over the end is over it too; at the end is not.
        let file = std::fs::File::create(dir.join("over.wasm")).unwrap();
        file.set_len(MODULE + 1).unwrap();
        let file = std::fs::File::create(dir.join("whole.wasm")).unwrap();
        file.set_len(MODULE).unwrap();
        let listing = list(&dir);
        assert_eq!(names(&listing), ["whole"]);
        assert_eq!(listing.left_out, 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_named_like_a_module_is_passed_by() {
        let dir = scratch("folder");
        std::fs::create_dir(dir.join("x.wasm")).unwrap();
        std::fs::write(dir.join("x.wasm").join("y.wasm"), b"y").unwrap();
        assert_eq!(list(&dir), Listing::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(unix)]
    fn links_are_not_followed() {
        let dir = scratch("links");
        let outside = scratch("links-outside");
        std::fs::write(outside.join("real.wasm"), b"r").unwrap();
        std::os::unix::fs::symlink(outside.join("real.wasm"), dir.join("out.wasm")).unwrap();
        std::os::unix::fs::symlink("/dev/zero", dir.join("zero.wasm")).unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("folder.wasm")).unwrap();
        assert_eq!(list(&dir), Listing::default());
        // Nor is the folder itself, when it is a link.
        let linked = dir.join("linked");
        std::os::unix::fs::symlink(&outside, &linked).unwrap();
        assert_eq!(list(&linked), Listing::default());
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    #[cfg(unix)]
    fn a_pipe_is_passed_by() {
        let dir = scratch("pipe");
        let made = std::process::Command::new("mkfifo")
            .arg(dir.join("pipe.wasm"))
            .status();
        if !made.is_ok_and(|s| s.success()) {
            eprintln!("skipped: no mkfifo here");
            return;
        }
        assert_eq!(list(&dir), Listing::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(unix)]
    fn a_file_that_cannot_be_read_is_counted() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("unreadable");
        let path = dir.join("locked.wasm");
        std::fs::write(&path, b"l").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&path).is_ok() {
            // Root reads it all the same: nothing to see here.
            eprintln!("skipped: the file is readable to whoever runs this (root)");
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        std::fs::write(dir.join("open.wasm"), b"o").unwrap();
        let listing = list(&dir);
        assert_eq!(names(&listing), ["open"]);
        assert_eq!(listing.left_out, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn names_are_shown_cut_and_with_nothing_that_turns_them_around() {
        let dir = scratch("names");
        std::fs::write(dir.join("bell\u{7}\u{1b}[31m.wasm"), b"1").unwrap();
        std::fs::write(dir.join("photo\u{202E}gpj.wasm"), b"2").unwrap();
        std::fs::write(dir.join("\u{2066}\u{2069}.wasm"), b"3").unwrap();
        std::fs::write(dir.join(format!("{}.wasm", "z".repeat(200))), b"4").unwrap();
        std::fs::write(dir.join("photogpj.wasm"), b"5").unwrap();
        let listing = list(&dir);
        assert_eq!(listing.left_out, 0);
        let shown = names(&listing);
        assert_eq!(
            shown,
            [
                "app",
                "bell[31m",
                "photogpj",
                "photogpj",
                &*"z".repeat(MAX_SHOWN)
            ]
        );
        // The two shown alike are both there, each with its own file.
        assert_ne!(listing.apps[2].sha256, listing.apps[3].sha256);
        for app in &listing.apps {
            assert!(app.file.chars().count() <= MAX_SHOWN);
            assert!(
                app.file
                    .chars()
                    .all(|c| !c.is_control() && !crate::fetch::turns(c))
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(unix)]
    fn a_name_that_is_not_utf8_is_shown_lossily() {
        use std::os::unix::ffi::OsStrExt;
        let dir = scratch("lossy");
        let name = std::ffi::OsStr::from_bytes(b"bad\xffname.wasm");
        if std::fs::write(dir.join(name), b"x").is_err() {
            eprintln!("skipped: this file system takes only UTF-8 names");
            return;
        }
        // Nor does a broken byte before it make `.wasm` of something else.
        std::fs::write(dir.join(std::ffi::OsStr::from_bytes(b"x.was\xff")), b"y").unwrap();
        let listing = list(&dir);
        assert_eq!(names(&listing), ["bad\u{FFFD}name"]);
        assert_eq!(listing.apps[0].path, dir.join(name));
        assert!(open(&listing.apps[0]).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_two_modules_share_a_blob() {
        let dir = scratch("blobs");
        // Where names keep their case, these are three files: each keeps
        // a blob of its own, never another's.
        for name in ["a.wasm", "a.WASM", "a.Wasm"] {
            if std::fs::write(dir.join(name), name).is_err() {
                return;
            }
        }
        let listing = list(&dir);
        let mut blobs: Vec<PathBuf> = listing.apps.iter().map(AppFile::blob).collect();
        assert_eq!(blobs.len(), listing.apps.len());
        for (app, blob) in listing.apps.iter().zip(&blobs) {
            assert_eq!(blob.parent(), app.path.parent());
            assert_ne!(blob, &app.path);
        }
        blobs.sort();
        blobs.dedup();
        assert_eq!(blobs.len(), listing.apps.len(), "{blobs:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_changed_since_it_was_listed_is_opened_as_it_is_now() {
        let dir = scratch("swapped");
        let path = dir.join("game.wasm");
        std::fs::write(&path, b"old").unwrap();
        let listing = list(&dir);
        let app = &listing.apps[0];
        // Swapped for another file, as a save does it.
        std::fs::write(dir.join("new"), b"new").unwrap();
        std::fs::rename(dir.join("new"), &path).unwrap();
        let (bytes, hash) = open(app).unwrap();
        assert_eq!(&*bytes, b"new");
        assert_eq!(hash, crate::fetch::sha256_hex(b"new"));
        assert_ne!(hash, app.sha256);

        // Grown past the end.
        std::fs::write(&path, vec![0u8; MODULE as usize + 1]).unwrap();
        assert!(open(app).is_err());
        // A folder now.
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(open(app).is_err());
        // Gone.
        std::fs::remove_dir(&path).unwrap();
        assert!(open(app).is_err());
        // A link to a file outside, and to what never ends.
        #[cfg(unix)]
        {
            let outside = scratch("swapped-outside");
            std::fs::write(outside.join("real.wasm"), b"r").unwrap();
            std::os::unix::fs::symlink(outside.join("real.wasm"), &path).unwrap();
            let refused = open(app).unwrap_err();
            assert!(refused.len() < 80, "{refused}");
            std::fs::remove_file(&path).unwrap();
            std::os::unix::fs::symlink("/dev/zero", &path).unwrap();
            assert!(open(app).is_err());
            let _ = std::fs::remove_dir_all(&outside);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
