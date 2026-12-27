//! The system's keyring: it keeps one random key, and the files that hold
//! one's identities are sealed with it (`store.rs`, `core/src/idfile.rs`).
//! So what lies on the disk is of no use without the person's login. On
//! Linux that is the Secret Service (GNOME's keyring, KWallet, KeePassXC),
//! on Windows DPAPI, which keeps nothing itself: there the entry named in
//! the file is the key, sealed for this user.
//!
//! It protects a disk, a backup, a folder that is copied. It does not
//! protect from a program that runs as the same person: that one can ask
//! the keyring as this one does.
//!
//! What a keyring says is input like any other. It may be locked, gone,
//! silent, or give back something else than it was given, and each of
//! these is told apart ([`Why`]) and has an end.

use std::time::Duration;

use zeroize::Zeroizing;

#[cfg(target_os = "linux")]
pub(crate) mod linux;
#[cfg(windows)]
mod windows;

/// The key the files are sealed with. Wiped when it is let go of.
pub type Key = Zeroizing<[u8; 32]>;

/// Why a keyring did not do what was asked, in the web client's words
/// (`KeyringWhy`, `core.keyring.*` and `settings.keyring.*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// There is none, or none was ever set up.
    None,
    /// It is locked, and the person was not asked or did not unlock it.
    /// (DPAPI never is: who is logged in has it.)
    #[cfg_attr(windows, allow(dead_code))]
    Locked,
    /// It did not answer in time.
    Late,
    /// It is there, and does not have what was asked for, or gave
    /// something else.
    Wrong,
}

impl Why {
    pub fn name(self) -> &'static str {
        match self {
            Why::None => "none",
            Why::Locked => "locked",
            Why::Late => "late",
            Why::Wrong => "wrong",
        }
    }
}

/// How long a keyring has to answer.
pub const ANSWER: Duration = Duration::from_secs(3);

/// A keyring. Each call may take a while, and as long as a person takes: never
/// on the window's thread. Only with `ask` may the system put a question to
/// the person.
pub trait Ring: Send + Sync {
    /// What a file calls it (`service` in its `kdf`).
    fn service(&self) -> &'static str;
    /// Keeps `key`; the entry it is found by again.
    fn keep(&self, key: &Key, ask: bool) -> Result<String, Why>;
    fn find(&self, entry: &str, ask: bool) -> Result<Key, Why>;
    /// What has to be over before a key it gives back is known to be kept,
    /// and not only remembered: on Linux this run of the computer
    /// (`boot:…`), on Windows this run of the program (`run:…`). `None`
    /// where the system does not say.
    fn since(&self) -> Option<String>;
    /// Whether the system had to ask the person before a key was found, in
    /// this run of the program.
    fn asked(&self) -> bool {
        false
    }
    /// Lets go of an entry that turned out to be of no use.
    fn forget(&self, _entry: &str) {}
}

/// The keyring of the system this runs on, if there is a way to one.
pub fn system() -> Option<Box<dyn Ring>> {
    #[cfg(target_os = "linux")]
    return Some(Box::new(linux::SecretService::default()));
    #[cfg(windows)]
    return Some(Box::new(windows::Dpapi));
    #[cfg(not(any(target_os = "linux", windows)))]
    None
}

/// Random bytes.
pub fn random<const N: usize>() -> Result<Zeroizing<[u8; N]>, Why> {
    let mut bytes = Zeroizing::new([0u8; N]);
    getrandom::fill(bytes.as_mut()).map_err(|_| Why::None)?;
    Ok(bytes)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
