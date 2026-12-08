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

    /// Where its blob is kept: the file's path with `.data` for `.wasm`.
    pub fn blob(&self) -> PathBuf {
        self.path.with_extension("data")
    }
}

/// What the folder holds, and how many files were left out (too many, too
/// large, not readable).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    pub apps: Vec<AppFile>,
    pub left_out: usize,
}

/// Reads the folder. Blocking: call it on the blocking pool. A folder
/// that is not there is an empty one.
pub fn list(dir: &Path) -> Listing {
    // Not built yet.
    let _ = dir;
    Listing::default()
}

/// The module's bytes as they are now, with the hash they have now: the
/// file may have changed since it was listed. Blocking.
pub fn open(app: &AppFile) -> Result<(Arc<[u8]>, String), String> {
    // Not built yet.
    let _ = app;
    Err("Apps cannot be opened yet.".into())
}
