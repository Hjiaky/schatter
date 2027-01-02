//! What the targets share: a real group, written down once in `fixture.json`
//! (`cargo run --example seeds` makes it and the seeds anew), and a second
//! one at the same channel that the server made itself, with a puppet in it.

#[path = "../../mls/tests/common/mod.rs"]
pub mod common;
pub mod sequence;

use std::collections::BTreeMap;
use std::sync::LazyLock;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signer as _, SigningKey};
use schatter_mls::wire::{Bytes64, Frame, Head, Package, State};
use schatter_mls::{Machine, Outside, Place, RustCrypto};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// Whom the server smuggled in.
pub const PUPPET: u8 = 9;

#[derive(Serialize, Deserialize)]
pub struct Fixture {
    pub server: String,
    pub channel: String,
    pub now: i64,
    /// Where the group stood when the disks were as they are here.
    pub state: State,
    pub epoch: u64,
    /// Its name there (`Outside::mark`).
    pub mark: String,
    /// By person: what their device wrote down.
    pub disks: Vec<(u8, BTreeMap<String, String>)>,
    /// What the server sent the last of them from then on.
    pub honest: Vec<Frame>,
    /// What it can send of its own group.
    pub own: Vec<Frame>,
    pub packages: Vec<Package>,
    /// Sealed messages: author, id, meta, content.
    pub messages: Vec<(u8, String, String, String)>,
}

pub static FIXTURE: LazyLock<Fixture> =
    LazyLock::new(|| serde_json::from_str(include_str!("../fixture.json")).unwrap());
pub static CRYPTO: LazyLock<RustCrypto> = LazyLock::new(RustCrypto::default);

pub fn bytes(text: &Bytes64) -> Vec<u8> {
    STANDARD.decode(&text.0).unwrap()
}

pub fn disk(at: usize) -> BTreeMap<String, Zeroizing<Vec<u8>>> {
    let one = |(k, v): (&String, &String)| (k.clone(), Zeroizing::new(STANDARD.decode(v).unwrap()));
    FIXTURE.disks[at].1.iter().map(one).collect()
}

/// The device of a disk, opened, or not if that does not read.
pub fn machine(at: usize, disk: BTreeMap<String, Zeroizing<Vec<u8>>>) -> Option<Machine> {
    let person = FIXTURE.disks[at].0;
    let signer = Box::new(move |text: &str| common::sign(person, text));
    let user = common::user(person);
    let opened = Machine::open(&FIXTURE.server, &user, "native", disk, signer, FIXTURE.now);
    opened.ok().map(|(machine, _)| machine)
}

pub fn listed(epoch: u64, welcome: bool) -> Frame {
    listed_in(&FIXTURE.channel, epoch, &FIXTURE.mark, welcome)
}

pub fn listed_in(channel: &str, epoch: u64, mark: &str, welcome: bool) -> Frame {
    let head = Head {
        channel: channel.to_owned(),
        generation: 1,
        epoch,
        mark: mark.to_owned(),
        welcome,
    };
    Frame::MlsReady {
        devices: vec![],
        channels: vec![head],
    }
}

pub fn place() -> Place {
    Place::new(&FIXTURE.server, &FIXTURE.channel, 1).unwrap()
}

pub fn outside() -> Outside {
    Outside::new(&CRYPTO, place(), &FIXTURE.state).unwrap()
}

/// The signing key of a device, which stands first on its disk.
fn secret(at: usize) -> SigningKey {
    let device = &disk(at)["device"];
    SigningKey::from_bytes(device[16..48].try_into().unwrap())
}

/// A length as MLS writes it (RFC 9420, §2.1.2), and the string behind it.
pub fn behind(bytes: &[u8]) -> Vec<u8> {
    let len = match bytes.len() {
        n @ 0..64 => vec![n as u8],
        n @ 64..16384 => ((n as u16) | 0x4000).to_be_bytes().to_vec(),
        n => ((n as u32) | 0x8000_0000).to_be_bytes().to_vec(),
    };
    [&len, bytes].concat()
}

/// Past the string that stands at `at`.
pub fn past(bytes: &[u8], at: usize) -> usize {
    let size = 1usize << (bytes[at] >> 6);
    let more = &bytes[at + 1..at + size];
    let first = usize::from(bytes[at] & 0x3f);
    at + size + more.iter().fold(first, |n, b| (n << 8) | usize::from(*b))
}

pub fn sign(at: usize, label: &str, content: &[u8]) -> Vec<u8> {
    let label = format!("MLS 1.0 {label}");
    let all = [behind(label.as_bytes()), behind(content)].concat();
    secret(at).sign(&all).to_bytes().to_vec()
}

/// A commit whose data, proposals and path are `content`, as device `at`
/// would sign it: as a member, or coming in by itself. Without the signature
/// nothing behind it would ever be looked at. The tags are nobody's.
pub fn signed_commit(at: usize, joins: bool, content: &[u8]) -> Vec<u8> {
    let info = bytes(&FIXTURE.state.info);
    // Version and suite; the group's id; its epoch; two hashes; extensions.
    let id = past(&info, 8);
    let context = (0..3).fold(id + 8, |at, _| past(&info, at));
    let sender = match joins {
        true => vec![4],
        false => [&[1][..], &(at as u32).to_be_bytes()].concat(),
    };
    let mut out = [&[0, 1, 0, 1][..], &info[8..id + 8], &sender, content].concat();
    let sig = sign(at, "FramedContentTBS", &[&out, &info[4..context]].concat());
    out.extend(behind(&sig));
    out.extend(behind(&[7; 48]));
    if !joins {
        out.extend(behind(&[7; 48]));
    }
    out
}

/// What of a real commit is `content` above.
pub fn content(commit: &[u8]) -> (bool, Vec<u8>) {
    let sender = past(commit, 4) + 8;
    let joins = commit[sender] == 4;
    let from = sender + if joins { 1 } else { 5 };
    let tags = if joins { 49 } else { 98 };
    (joins, commit[from..commit.len() - tags - 66].to_vec())
}
