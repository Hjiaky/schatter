//! Encrypted channels (docs/design/channel-encryption.md): an MLS group of
//! devices for each, whose epochs give the keys its messages are sealed with.

mod blob;
#[cfg(all(test, feature = "testing"))]
mod crafted;
pub mod device;
pub mod exit;
pub mod group;
pub mod keys;
pub mod machine;
pub mod message;
#[cfg(all(test, feature = "testing"))]
mod proofs;
pub mod rules;
pub mod seal;
pub mod store;
#[cfg(feature = "testing")]
pub mod testing;
#[cfg(all(test, feature = "testing"))]
mod vectors;
#[cfg(target_arch = "wasm32")]
mod wasm;
pub mod wire;

use std::fmt;

pub use device::{Device, Statement, check_package};
pub use group::{Founding, Made, Outside, Place, With};
pub use keys::At;
pub use machine::{Event, Machine, Out, Status};
pub use openmls_rust_crypto::RustCrypto;
pub use rules::{Change, Refused, Roster};

/// The one suite: X25519 with ML-KEM-768, AES-256-GCM, SHA-384, Ed25519
/// (`0x0011` in draft-ietf-mls-pq-ciphersuites-08).
pub(crate) const SUITE: openmls::prelude::Ciphersuite = device::suite();

/// The extension that names a group's keepers, from the range for private
/// use.
pub(crate) const KEEPERS: u16 = 0xf53a;

/// Bytes, each looked at before the library sees one of them.
pub const MAX_COMMIT: usize = 256 * 1024;
pub const MAX_WELCOME: usize = 64 * 1024;
pub const MAX_INFO: usize = 8 * 1024;
pub const MAX_TREE: usize = 768 * 1024;
pub const MAX_PACKAGE: usize = 4 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// What came does not read, does not hold, or is for something else.
    Invalid,
    /// The rules do not allow it.
    Refused(Refused),
    /// The system gave no random bytes.
    Random,
    /// The identity did not sign, or is none.
    Identity,
    /// Not as things stand: there is no such group here, somebody who is no
    /// keeper asked, or another press is under way.
    NotNow,
    /// What was stored does not read.
    Damaged,
    /// Nothing that should happen: the library failed on our own state.
    Library,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Error::Invalid => "not a sound group message",
            Error::Refused(_) => "not allowed in this group",
            Error::Random => "no random bytes",
            Error::Identity => "the identity did not sign",
            Error::NotNow => "not possible as things stand",
            Error::Damaged => "what was stored does not read",
            Error::Library => "the group could not be worked on",
        })
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;
