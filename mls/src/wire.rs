//! What goes between client and server about encrypted channels (feature
//! `mls`; docs/ARCHITECTURE.md, "Encrypted channels"), and how bytes stand
//! in it: base64, in its one spelling, measured before it is read.

use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use openmls::messages::group_info::VerifiableGroupInfo;
use openmls::prelude::tls_codec::DeserializeBytes;
use openmls::prelude::{MlsMessageBodyIn, MlsMessageIn, ProtocolMessage, RatchetTreeIn, Welcome};
use serde::{Deserialize, Serialize};
use sha2::Digest as _;

use crate::device::Statement;
use crate::{Error, MAX_COMMIT, MAX_INFO, MAX_TREE, MAX_WELCOME, Result};

/// Bytes in base64, and never in a log.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Bytes64(pub String);

impl fmt::Debug for Bytes64 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} characters", self.0.len())
    }
}

impl From<&[u8]> for Bytes64 {
    fn from(bytes: &[u8]) -> Self {
        Self(STANDARD.encode(bytes))
    }
}

impl std::ops::Deref for Bytes64 {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

/// The bytes of `text`, at most `most` of them: looked at before any of it
/// is decoded.
pub(crate) fn unpack(text: &str, most: usize) -> Option<Vec<u8>> {
    if text.len() > most.div_ceil(3).checked_mul(4)? {
        return None;
    }
    STANDARD.decode(text).ok().filter(|b| b.len() <= most)
}

pub(crate) fn pack(it: &impl openmls::prelude::tls_codec::Serialize) -> Result<Vec<u8>> {
    it.tls_serialize_detached().map_err(|_| Error::Library)
}

/// Reads `bytes` to the last one.
pub(crate) fn exact<T: DeserializeBytes>(bytes: &[u8]) -> Result<T> {
    T::tls_deserialize_exact_bytes(bytes).map_err(|_| Error::Invalid)
}

fn message(bytes: &[u8], most: usize) -> Result<MlsMessageBodyIn> {
    if bytes.len() > most {
        return Err(Error::Invalid);
    }
    Ok(exact::<MlsMessageIn>(bytes)?.extract())
}

pub(crate) fn read_commit(bytes: &[u8]) -> Result<ProtocolMessage> {
    match message(bytes, MAX_COMMIT)? {
        MlsMessageBodyIn::PublicMessage(m) => Ok(ProtocolMessage::PublicMessage(Box::new(m))),
        _ => Err(Error::Invalid),
    }
}

pub(crate) fn read_info(bytes: &[u8]) -> Result<VerifiableGroupInfo> {
    match message(bytes, MAX_INFO)? {
        MlsMessageBodyIn::GroupInfo(info) => Ok(info),
        _ => Err(Error::Invalid),
    }
}

pub(crate) fn read_welcome(bytes: &[u8]) -> Result<Welcome> {
    match message(bytes, MAX_WELCOME)? {
        MlsMessageBodyIn::Welcome(welcome) => Ok(welcome),
        _ => Err(Error::Invalid),
    }
}

pub(crate) fn read_tree(bytes: &[u8]) -> Result<RatchetTreeIn> {
    let fits = bytes.len() <= MAX_TREE && places(bytes).is_some_and(|n| n <= MAX_PLACES);
    if !fits {
        return Err(Error::Invalid);
    }
    exact(bytes)
}

/// Nodes in the tree of a group of [`crate::rules::MAX_DEVICES`]: leaves are
/// taken from the left, and there are always a power of two.
const MAX_PLACES: usize = 2 * crate::rules::MAX_DEVICES.next_power_of_two() - 1;

/// How many nodes a tree has (RFC 9420, §7.8 and §12.4.3.3), the empty ones
/// among them. Those are one byte each, and the library hashes them all: of
/// what [`MAX_TREE`] lets in, that would be most of a second.
fn places(bytes: &[u8]) -> Option<usize> {
    /// Past a string behind its length (§2.1.2).
    fn string(at: &[u8]) -> Option<(&[u8], &[u8])> {
        let (first, _) = at.split_first()?;
        let (size, rest) = at.split_at_checked(1 << (first >> 6))?;
        let more = size.iter().skip(1);
        let len = more.fold(usize::from(first & 0x3f), |n, b| (n << 8) | usize::from(*b));
        rest.split_at_checked(len)
    }
    let strings = |at, n: usize| (0..n).try_fold(at, |at, _| string(at).map(|(_, rest)| rest));
    let (mut at, rest) = string(bytes)?;
    let mut all = 0usize;
    while let Some((there, next)) = at.split_first() {
        all = all.checked_add(1).filter(|n| *n <= MAX_PLACES)?;
        at = match (there, next.split_first()) {
            (0, _) => next,
            // A leaf: two keys; a credential; five lists of what it can do;
            // where it is from; extensions and signature.
            (1, Some((1, leaf))) => {
                let (_, credential) = strings(leaf, 2)?.split_at_checked(2)?;
                let (from, rest) = strings(credential, 6)?.split_first()?;
                let rest = match from {
                    1 => rest.get(16..)?,
                    2 => rest,
                    3 => strings(rest, 1)?,
                    _ => return None,
                };
                strings(rest, 2)?
            }
            (1, Some((2, parent))) => strings(parent, 3)?,
            _ => return None,
        };
    }
    rest.is_empty().then_some(all)
}

/// The SHA-256 a commit is named by.
pub fn hash(bytes: &[u8]) -> String {
    hex::encode(sha2::Sha256::digest(bytes))
}

/// A device's key package, and whose it is by the server's word.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Package {
    pub user: String,
    pub package: Bytes64,
}

/// One of one's own devices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Own {
    #[serde(flatten)]
    pub device: Statement,
    /// SHA-256 of the key package the server has of it.
    pub package: String,
}

/// Where the group of a channel stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Head {
    pub channel: String,
    pub generation: u32,
    pub epoch: u64,
    /// Which group it is at that epoch ([`crate::Outside::mark`]).
    pub mark: String,
    /// A welcome for this device waits, and comes next.
    #[serde(default)]
    pub welcome: bool,
}

/// A signed action, as in an `act` frame: `act` is the JSON that was signed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Act {
    /// Who signed it. Left out on the way to the server, which knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    pub id: String,
    pub ts: i64,
    pub act: String,
    pub sig: String,
}

/// A group's public state: what its last commit left, signed by whoever
/// made that, and the tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub info: Bytes64,
    pub tree: Bytes64,
}

/// A group as it was begun anew by the keeper `user`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Restart {
    pub user: String,
    pub generation: u32,
    pub state: State,
    pub sig: String,
}

/// From a client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Request {
    /// Which of its person's devices this connection is, once after `ready`.
    /// Answered with [`Frame::MlsReady`].
    MlsHello { key: String },
    /// States a device, or replaces its key package.
    MlsDevice {
        key: String,
        kind: String,
        ts: i64,
        sig: String,
        package: Bytes64,
    },
    /// Takes back one of one's own.
    MlsDeviceDel { key: String, ts: i64, sig: String },
    /// The key packages of people who are to be let in, or to be taken
    /// along in a restart.
    MlsPackages { channel: String, users: Vec<String> },
    /// The public state, to join by oneself: answered one device at a time.
    MlsGroup { channel: String },
    /// The commits since `epoch`, which is the one the asker stands at.
    MlsLog {
        channel: String,
        generation: u32,
        epoch: u64,
    },
    /// The next epoch, out of `epoch`.
    MlsCommit {
        channel: String,
        generation: u32,
        epoch: u64,
        commit: Bytes64,
        info: Bytes64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        welcome: Option<Bytes64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        act: Option<Act>,
    },
    /// A new group for the channel. `act` makes the server's list of who may
    /// read what the keeper's device has.
    MlsRestart {
        channel: String,
        generation: u32,
        state: State,
        sig: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        act: Option<Act>,
    },
    /// This device cannot take the commit `hash` made out of `epoch`.
    MlsBad {
        channel: String,
        generation: u32,
        epoch: u64,
        hash: String,
    },
}

/// From the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Frame {
    /// The answer to [`Request::MlsHello`]: one's own devices, and where the
    /// group of each encrypted channel stands that one may read.
    MlsReady {
        devices: Vec<Own>,
        channels: Vec<Head>,
    },
    /// The same of a channel that came, or that one may read from now on.
    MlsState(Head),
    /// One of one's own devices, as it is now: to all of them.
    MlsDevice {
        #[serde(flatten)]
        device: Own,
        /// It was taken back.
        #[serde(default)]
        gone: bool,
    },
    /// The key packages of those who were asked about, and have any.
    MlsPackages {
        channel: String,
        packages: Vec<Package>,
    },
    /// The public state at `epoch`: it is this device's turn to join.
    MlsGroup {
        channel: String,
        generation: u32,
        epoch: u64,
        mark: String,
        state: State,
    },
    /// Commits in order, the first made out of `epoch`. Empty at the end, or
    /// if the server no longer has the one that was asked for, and then
    /// `cut` says so.
    MlsLog {
        channel: String,
        generation: u32,
        epoch: u64,
        commits: Vec<Bytes64>,
        #[serde(default)]
        cut: bool,
        /// The group was begun anew since: how the next generation began.
        /// With every answer about a generation that is over.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        restart: Option<Restart>,
    },
    /// A commit that was taken, made out of `epoch`: to every device in the
    /// channel, its maker among them.
    MlsCommit {
        channel: String,
        generation: u32,
        epoch: u64,
        commit: Bytes64,
    },
    /// This device was added by the commit that led to `epoch`.
    MlsWelcome {
        channel: String,
        generation: u32,
        epoch: u64,
        welcome: Bytes64,
        /// The tree at that epoch.
        tree: Bytes64,
    },
    /// This device is asked to take out whoever of `users` and `devices` is
    /// still in.
    MlsDue {
        channel: String,
        users: Vec<String>,
        devices: Vec<String>,
        /// The signed action behind it, where a person took one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        act: Option<Act>,
    },
    /// A commit or a message was made under an epoch that is not the
    /// current one.
    MlsStale {
        channel: String,
        generation: u32,
        epoch: u64,
        mark: String,
    },
    MlsRestart {
        channel: String,
        #[serde(flatten)]
        restart: Restart,
    },
    /// The device of `user` cannot take the commit `hash`: to keepers.
    MlsBad {
        channel: String,
        generation: u32,
        epoch: u64,
        hash: String,
        user: String,
    },
}
