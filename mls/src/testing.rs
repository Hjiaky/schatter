//! A server in memory, for the tests of whoever builds on this crate: it
//! keeps groups as docs/ARCHITECTURE.md ("Encrypted channels") says, and can
//! be set back, hold back and lie. No budgets, no disk, no connections.

#![allow(clippy::unwrap_used, clippy::panic, missing_docs)]

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use openmls::prelude::OpenMlsCrypto;
use openmls::prelude::tls_codec::SecretVLBytes;
use openmls_traits::types::{
    AeadType, Ciphersuite, CryptoError, ExporterSecret, HashType, HpkeCiphertext, HpkeConfig,
    HpkeKeyPair, SignatureScheme,
};

use crate::device::check_package;
use crate::group::{Founding, Outside, Place, With};
use crate::keys::At;
use crate::message::Outer;
use crate::rules::Change;
use crate::wire::{Act, Bytes64, Frame, Head, Own, Package, Request, Restart, State, hash, unpack};
use crate::{Error, MAX_COMMIT, MAX_INFO, MAX_TREE, MAX_WELCOME, RustCrypto, Statement};

/// How long the first in the line has before the next one's turn.
const TURN: i64 = 5_000;
/// How long a device has that was asked to take somebody out.
const DUE: i64 = 10_000;
/// Commits in one answer.
const PAGE: usize = 8;

type Waiting = (At, Bytes64, Bytes64);
/// The commits of a generation, by the epoch each was made at.
type Log = BTreeMap<u64, Bytes64>;
/// Generations that are over: their commits, the epoch they came to, and how
/// the next began.
type Past = BTreeMap<u32, (Log, u64, Restart)>;

pub struct Room {
    pub list: BTreeSet<String>,
    pub group: Outside,
    info: Vec<u8>,
    log: Log,
    past: Past,
    welcomes: BTreeMap<String, Waiting>,
    line: VecDeque<String>,
    turn: Option<(String, i64)>,
    due_users: BTreeSet<String>,
    due_devices: BTreeSet<String>,
    due_act: Option<Act>,
    asked: Option<(String, i64)>,
    /// Since when the epoch is there, and each device's own keys.
    since: i64,
    keys: BTreeMap<String, i64>,
}

impl Room {
    pub fn at(&self) -> At {
        At {
            generation: self.group.place().generation,
            epoch: self.group.epoch(),
        }
    }

    pub fn state(&self) -> State {
        State {
            info: self.info.as_slice().into(),
            tree: self.group.tree().unwrap().as_slice().into(),
        }
    }

    fn is_due(&self) -> bool {
        let roster = self.group.roster().unwrap();
        let mut devices = roster.devices.values();
        devices.any(|d| self.due_users.contains(&d.user) || self.due_devices.contains(&d.key))
    }
}

/// A backup of one channel.
pub struct Backup {
    place: Place,
    list: BTreeSet<String>,
    state: State,
    log: Log,
    past: Past,
}

struct Line {
    user: String,
    device: Option<String>,
    out: VecDeque<Frame>,
}

/// What came of a request, where it was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Stale,
    Not(&'static str),
    Rule(Error),
}

pub struct Server {
    pub id: String,
    pub now: i64,
    crypto: RustCrypto,
    devices: BTreeMap<String, (Statement, String)>,
    pub rooms: BTreeMap<String, Room>,
    lines: BTreeMap<usize, Line>,
}

impl Server {
    pub fn new(id: &str, now: i64) -> Self {
        Self {
            id: id.to_owned(),
            now,
            crypto: RustCrypto::default(),
            devices: BTreeMap::new(),
            rooms: BTreeMap::new(),
            lines: BTreeMap::new(),
        }
    }

    pub fn connect(&mut self, line: usize, user: &str) {
        let user = user.to_owned();
        let (device, out) = Default::default();
        self.lines.insert(line, Line { user, device, out });
    }

    pub fn disconnect(&mut self, line: usize) {
        self.lines.remove(&line);
    }

    /// The next frame for a connection.
    pub fn next(&mut self, line: usize) -> Option<Frame> {
        self.lines.get_mut(&line)?.out.pop_front()
    }

    fn send(&mut self, line: usize, frame: Frame) {
        if let Some(line) = self.lines.get_mut(&line) {
            line.out.push_back(frame);
        }
    }

    fn line_of(&self, device: &str) -> Option<usize> {
        let mut lines = self.lines.iter();
        let found = lines.find(|(_, l)| l.device.as_deref() == Some(device));
        found.map(|(at, _)| *at)
    }

    /// To every device of whoever may read the channel.
    fn tell(&mut self, channel: &str, frame: &Frame) {
        let list = &self.rooms[channel].list;
        for line in self.lines.values_mut() {
            if list.contains(&line.user) && line.device.is_some() {
                line.out.push_back(frame.clone());
            }
        }
    }

    fn head(&self, channel: &str, device: &str) -> Head {
        let room = &self.rooms[channel];
        Head {
            channel: channel.to_owned(),
            generation: room.at().generation,
            epoch: room.at().epoch,
            mark: room.group.mark().unwrap(),
            welcome: room.welcomes.contains_key(device),
        }
    }

    fn welcome(&mut self, channel: &str, device: &str) {
        let Some(line) = self.line_of(device) else {
            return;
        };
        let Some((at, welcome, tree)) = self.rooms[channel].welcomes.get(device).cloned() else {
            return;
        };
        let frame = Frame::MlsWelcome {
            channel: channel.to_owned(),
            generation: at.generation,
            epoch: at.epoch,
            welcome,
            tree,
        };
        self.send(line, frame);
    }

    /// `channel_create` with the first state of its group.
    pub fn create(&mut self, line: usize, channel: &str, state: &State) -> Result<(), Refusal> {
        let user = self.lines[&line].user.clone();
        let place = Place::new(&self.id, channel, 1).map_err(Refusal::Rule)?;
        let group = Outside::new(&self.crypto, place, state).map_err(Refusal::Rule)?;
        if self.rooms.contains_key(channel) || !group.is_founded_by(&user) {
            return Err(Refusal::Not("a channel"));
        }
        let room = Room {
            list: BTreeSet::from([user]),
            group,
            info: unpack(&state.info, MAX_INFO).unwrap(),
            log: Log::new(),
            past: BTreeMap::new(),
            welcomes: BTreeMap::new(),
            line: VecDeque::new(),
            turn: None,
            due_users: BTreeSet::new(),
            due_devices: BTreeSet::new(),
            due_act: None,
            asked: None,
            since: self.now,
            keys: BTreeMap::new(),
        };
        self.rooms.insert(channel.to_owned(), room);
        let head = self.head(channel, "");
        self.tell(channel, &Frame::MlsState(head));
        Ok(())
    }

    pub fn take(&mut self, line: usize, request: Request) -> Result<(), Refusal> {
        let user = self.lines[&line].user.clone();
        let device = self.lines[&line].device.clone().unwrap_or_default();
        match request {
            Request::MlsHello { key } => {
                self.lines.get_mut(&line).unwrap().device = Some(key.clone());
                let own = self.devices.values().filter(|(d, _)| d.user == user);
                let devices = own
                    .map(|(device, package)| Own {
                        device: device.clone(),
                        package: hash(&unpack(package, crate::MAX_PACKAGE).unwrap()),
                    })
                    .collect();
                let rooms = self.rooms.iter().filter(|(_, r)| r.list.contains(&user));
                let ids: Vec<String> = rooms.map(|(id, _)| id.clone()).collect();
                let channels = ids.iter().map(|id| self.head(id, &key)).collect();
                self.send(line, Frame::MlsReady { devices, channels });
                for id in ids {
                    self.welcome(&id, &key);
                }
            }
            Request::MlsDevice {
                key,
                kind,
                ts,
                sig,
                package,
            } => {
                let device = Statement {
                    user,
                    key: key.clone(),
                    kind,
                    ts,
                    sig,
                };
                let (_, of) = check_package(&self.crypto, &self.id, &package, self.now)
                    .map_err(Refusal::Rule)?;
                if of != device {
                    return Err(Refusal::Not("its package"));
                }
                self.devices.insert(key, (device, package.0));
            }
            Request::MlsDeviceDel { key, .. } => {
                self.devices.remove(&key);
                let ids: Vec<String> = self.rooms.keys().cloned().collect();
                for id in ids {
                    self.rooms
                        .get_mut(&id)
                        .unwrap()
                        .due_devices
                        .insert(key.clone());
                    self.ask(&id);
                }
            }
            Request::MlsPackages { channel, users } => {
                may(&mut self.rooms, &user, &channel)?;
                let of = self
                    .devices
                    .values()
                    .filter(|(d, _)| users.contains(&d.user));
                let packages = of
                    .map(|(d, package)| Package {
                        user: d.user.clone(),
                        package: Bytes64(package.clone()),
                    })
                    .collect();
                self.send(line, Frame::MlsPackages { channel, packages });
            }
            Request::MlsGroup { channel } => {
                let room = may(&mut self.rooms, &user, &channel)?;
                if !room.line.contains(&device) {
                    room.line.push_back(device);
                }
                self.turn(&channel);
            }
            Request::MlsLog {
                channel,
                generation,
                epoch,
            } => {
                let room = may(&mut self.rooms, &user, &channel)?;
                let here = room.at().epoch;
                let (log, end, restart) = match room.past.get(&generation) {
                    Some((log, end, next)) => (log, *end, Some(next.clone())),
                    None => (&room.log, here, None),
                };
                let cut = epoch < end && !log.contains_key(&epoch);
                let commits: Vec<Bytes64> = match cut {
                    true => Vec::new(),
                    false => log
                        .range(epoch..)
                        .take(PAGE)
                        .map(|(_, c)| c.clone())
                        .collect(),
                };
                let seen = room.welcomes.get(&device);
                let at = At { generation, epoch };
                if seen.is_some_and(|(w, ..)| at >= *w) {
                    room.welcomes.remove(&device);
                }
                let frame = Frame::MlsLog {
                    channel,
                    generation,
                    epoch,
                    cut,
                    restart,
                    commits,
                };
                self.send(line, frame);
            }
            Request::MlsCommit {
                channel,
                generation,
                epoch,
                commit,
                info,
                welcome,
                act,
            } => {
                let at = may(&mut self.rooms, &user, &channel)?.at();
                if at != (At { generation, epoch }) {
                    let frame = stale(&channel, &self.rooms[&channel]);
                    self.send(line, frame);
                    return Err(Refusal::Stale);
                }
                self.commit(&user, &device, &channel, &commit, &info, welcome, act)?;
            }
            Request::MlsRestart {
                channel,
                generation,
                state,
                sig,
                act,
            } => {
                let restart = Restart {
                    user: user.clone(),
                    generation,
                    state,
                    sig,
                };
                let room = may(&mut self.rooms, &user, &channel)?;
                let keeps = room.group.roster().unwrap().keepers.contains(&user);
                // Higher, and not so high that nobody could go on from there.
                let now = room.at().generation;
                if !keeps || generation <= now || generation > now.saturating_add(1000) {
                    return Err(Refusal::Not("a restart"));
                }
                let end = room.at().epoch;
                let group = Founding::check(&self.crypto, &self.id, &channel, &restart)
                    .map_err(Refusal::Rule)?;
                let room = self.rooms.get_mut(&channel).unwrap();
                room.group = group;
                room.info = unpack(&restart.state.info, MAX_INFO).unwrap();
                let log = std::mem::take(&mut room.log);
                room.past.insert(now, (log, end, restart.clone()));
                room.welcomes.clear();
                room.line.clear();
                room.turn = None;
                room.since = self.now;
                if let Some(act) = act {
                    self.listed(&channel, &act);
                }
                self.tell(&channel.clone(), &Frame::MlsRestart { channel, restart });
            }
            Request::MlsBad {
                channel,
                generation,
                epoch,
                hash,
            } => {
                let keepers = may(&mut self.rooms, &user, &channel)?
                    .group
                    .roster()
                    .unwrap()
                    .keepers;
                let frame = Frame::MlsBad {
                    channel,
                    generation,
                    epoch,
                    hash,
                    user,
                };
                for line in self.lines.values_mut() {
                    if keepers.contains(&line.user) {
                        line.out.push_back(frame.clone());
                    }
                }
            }
        }
        Ok(())
    }

    /// An `acl_set` of who may see the channel. As an `act` frame it is the
    /// server's to check; here it is taken as it stands.
    fn listed(&mut self, channel: &str, act: &Act) {
        let act: serde_json::Value = serde_json::from_str(&act.act).unwrap();
        assert_eq!(act["k"], "acl_set");
        let subjects = act["subjects"].as_array().unwrap().iter();
        let people = subjects.map(|s| s.as_str().unwrap().strip_prefix("u:").unwrap().to_owned());
        self.rooms.get_mut(channel).unwrap().list = people.collect();
    }

    #[allow(clippy::too_many_arguments)]
    fn commit(
        &mut self,
        user: &str,
        device: &str,
        channel: &str,
        commit: &Bytes64,
        info: &Bytes64,
        welcome: Option<Bytes64>,
        act: Option<Act>,
    ) -> Result<(), Refusal> {
        let not = Refusal::Not("bytes");
        let bytes = unpack(commit, MAX_COMMIT).ok_or(not)?;
        let info = unpack(info, MAX_INFO).ok_or(not)?;
        let welcome_bytes = match &welcome {
            Some(w) => Some(unpack(w, MAX_WELCOME).ok_or(not)?),
            None => None,
        };
        let room = self.rooms.get_mut(channel).unwrap();
        let at = room.at();
        // Looked at on a copy first: what the list and the occasion say
        // comes after what the group says (§9, 3, 5 and 9).
        let mut next = Outside::new(&self.crypto, room.group.place().clone(), &room.state())
            .map_err(Refusal::Rule)?;
        let with = With {
            info: &info,
            welcome: welcome_bytes.as_deref(),
            now: self.now,
        };
        let change = next
            .take(&self.crypto, &bytes, Some(with))
            .map_err(Refusal::Rule)?;
        if change.by.user != user || change.by.key != device {
            return Err(Refusal::Not("yours"));
        }
        self.reason(channel, &change, act.as_ref())?;
        let room = self.rooms.get_mut(channel).unwrap();
        room.group = next;
        room.info = info;
        room.log.insert(at.epoch, commit.clone());
        room.since = self.now;
        if change.added.is_empty() {
            room.keys.insert(device.to_owned(), self.now);
        }
        let tree = Bytes64::from(room.group.tree().unwrap().as_slice());
        assert!(unpack(&tree, MAX_TREE).is_some());
        let now = room.at();
        for added in &change.added {
            let waiting = (now, welcome.clone().unwrap(), tree.clone());
            room.welcomes.insert(added.key.clone(), waiting);
        }
        if room.turn.as_ref().is_some_and(|(d, _)| d == device) {
            room.turn = None;
        }
        if !room.is_due() {
            room.due_users.clear();
            room.due_devices.clear();
            room.due_act = None;
            room.asked = None;
        }
        // Who is new learns of the channel first.
        for added in &change.added {
            if change.let_in.contains(&added.user)
                && let Some(line) = self.line_of(&added.key)
            {
                let head = self.head(channel, &added.key);
                self.send(line, Frame::MlsState(head));
            }
        }
        let frame = Frame::MlsCommit {
            channel: channel.to_owned(),
            generation: at.generation,
            epoch: at.epoch,
            commit: commit.clone(),
        };
        self.tell(channel, &frame);
        for added in &change.added {
            self.welcome(channel, &added.key);
        }
        self.turn(channel);
        Ok(())
    }

    fn reason(&mut self, channel: &str, change: &Change, act: Option<&Act>) -> Result<(), Refusal> {
        if let Some(act) = act {
            self.listed(channel, act);
        }
        let room = &self.rooms[channel];
        let keeps = room
            .group
            .roster()
            .unwrap()
            .keepers
            .contains(&change.by.user);
        if !change.let_in.iter().all(|u| room.list.contains(u)) {
            return Err(Refusal::Not("on the list"));
        }
        let may_go = |d: &Statement| {
            keeps
                || d.user == change.by.user
                || !room.list.contains(&d.user)
                || room.due_devices.contains(&d.key)
        };
        if !change.removed.iter().all(may_go) {
            return Err(Refusal::Not("to be removed"));
        }
        const DAY: i64 = 24 * 60 * 60 * 1000;
        let keys = room.keys.get(&change.by.key).copied().unwrap_or(0);
        if change.is_empty() && self.now - room.since < 7 * DAY && self.now - keys < 30 * DAY {
            return Err(Refusal::Not("due"));
        }
        Ok(())
    }

    /// Hands the group's state to the next in line, one at a time (§4.5).
    fn turn(&mut self, channel: &str) {
        let now = self.now;
        let room = self.rooms.get_mut(channel).unwrap();
        if room.turn.as_ref().is_some_and(|(_, until)| now < *until) {
            return;
        }
        room.turn = None;
        while let Some(device) = self.rooms.get_mut(channel).unwrap().line.pop_front() {
            if self.line_of(&device).is_none() {
                continue;
            }
            let room = self.rooms.get_mut(channel).unwrap();
            room.turn = Some((device.clone(), now + TURN));
            let frame = Frame::MlsGroup {
                channel: channel.to_owned(),
                generation: room.at().generation,
                epoch: room.at().epoch,
                mark: room.group.mark().unwrap(),
                state: room.state(),
            };
            // Two programs may say that they are the same device.
            for line in self.lines.values_mut() {
                if line.device.as_ref() == Some(&device) {
                    line.out.push_back(frame.clone());
                }
            }
            return;
        }
    }

    /// Somebody is off the list: one device is asked to take them out.
    pub fn remove(&mut self, channel: &str, user: &str, act: Option<Act>) {
        let room = self.rooms.get_mut(channel).unwrap();
        room.list.remove(user);
        room.due_users.insert(user.to_owned());
        room.due_act = act;
        self.ask(channel);
    }

    fn ask(&mut self, channel: &str) {
        let now = self.now;
        let room = &self.rooms[channel];
        if !room.is_due() || room.asked.as_ref().is_some_and(|(_, until)| now < *until) {
            return;
        }
        let roster = room.group.roster().unwrap();
        let last = room.asked.as_ref().map(|(d, _)| d.clone());
        let goes =
            |d: &Statement| room.due_users.contains(&d.user) || room.due_devices.contains(&d.key);
        let able: Vec<String> = roster
            .devices
            .values()
            .filter(|d| !goes(d) && self.line_of(&d.key).is_some())
            .map(|d| d.key.clone())
            .collect();
        // The one after the last that was asked.
        let after = able.iter().position(|d| Some(d) == last.as_ref());
        let next = after.map_or(0, |at| at + 1) % able.len().max(1);
        let Some(device) = able.get(next).cloned() else {
            return;
        };
        let frame = Frame::MlsDue {
            channel: channel.to_owned(),
            users: room.due_users.iter().cloned().collect(),
            devices: room.due_devices.iter().cloned().collect(),
            act: room.due_act.clone(),
        };
        let line = self.line_of(&device).unwrap();
        self.send(line, frame);
        self.rooms.get_mut(channel).unwrap().asked = Some((device, now + DUE));
    }

    /// Time has passed.
    pub fn tick(&mut self, now: i64) {
        self.now = now;
        let ids: Vec<String> = self.rooms.keys().cloned().collect();
        for id in ids {
            self.turn(&id);
            self.ask(&id);
        }
    }

    /// Whether a message with this `meta` is taken: under the current epoch
    /// alone, and not while somebody is still to be taken out.
    pub fn say(&mut self, line: usize, channel: &str, meta: &str) -> Result<(), Refusal> {
        let outer = Outer::read(meta).ok_or(Refusal::Not("sealed"))?;
        let room = &self.rooms[channel];
        if !room.list.contains(&self.lines[&line].user) {
            return Err(Refusal::Not("there"));
        }
        if outer.at != room.at() || room.is_due() {
            let frame = stale(channel, room);
            self.send(line, frame);
            return Err(Refusal::Stale);
        }
        Ok(())
    }

    pub fn backup(&self, channel: &str) -> Backup {
        let room = &self.rooms[channel];
        Backup {
            place: room.group.place().clone(),
            list: room.list.clone(),
            state: room.state(),
            log: room.log.clone(),
            past: room.past.clone(),
        }
    }

    /// The backup is put back, and everybody's connection was lost.
    pub fn restore(&mut self, backup: Backup) {
        let channel = backup.place.channel.clone();
        let room = self.rooms.get_mut(&channel).unwrap();
        room.group = Outside::new(&self.crypto, backup.place, &backup.state).unwrap();
        room.info = unpack(&backup.state.info, MAX_INFO).unwrap();
        room.list = backup.list;
        room.log = backup.log;
        room.past = backup.past;
        room.welcomes.clear();
        room.line.clear();
        room.turn = None;
        self.lines.clear();
    }

    /// The commits are gone, as after 90 days.
    pub fn forget_log(&mut self, channel: &str) {
        self.rooms.get_mut(channel).unwrap().log.clear();
    }

    /// A frame of the test's own making.
    pub fn lie(&mut self, line: usize, frame: Frame) {
        self.send(line, frame);
    }
}

/// A string as MLS writes it, behind its length (RFC 9420, §2.1.2).
pub fn behind(bytes: &[u8]) -> Vec<u8> {
    let len = match bytes.len() {
        n @ 0..64 => vec![n as u8],
        n @ 64..16384 => ((n as u16) | 0x4000).to_be_bytes().to_vec(),
        n => ((n as u32) | 0x8000_0000).to_be_bytes().to_vec(),
    };
    [&len, bytes].concat()
}

/// Where the string whose length stands at `at` begins and ends.
pub(crate) fn string(bytes: &[u8], at: usize) -> (usize, usize) {
    let size = 1usize << (bytes[at] >> 6);
    let first = usize::from(bytes[at] & 0x3f);
    let more = bytes[at + 1..at + size].iter();
    let n = more.fold(first, |n, b| (n << 8) | usize::from(*b));
    (at + size, at + size + n)
}

/// The state of a group that was just begun, with its one device at the far
/// end of a tree of 2 to the power of `height` places and nothing in the
/// others. `signs` is the signature of that device's key.
pub fn empty_places(state: &State, height: u32, signs: &dyn Fn(&[u8]) -> Vec<u8>) -> State {
    let info = unpack(&state.info, MAX_INFO).unwrap();
    let tree = unpack(&state.tree, MAX_TREE).unwrap();
    let (from, to) = string(&tree, 0);
    // Behind "there is one" and "it is a leaf".
    let leaf = &tree[from + 2..to];
    let last = (1u32 << height) - 1;
    let nodes = [&vec![0; 2 * last as usize], &tree[from..to]].concat();
    // The group's id, its epoch, and the hash of the tree.
    let (_, id) = string(&info, 8);
    let (at, end) = string(&info, id + 8);
    assert_eq!(info[at..end], tree_hash(0, 0, 0, leaf));
    let mut info = info[..info.len() - 66].to_vec();
    info[at..end].copy_from_slice(&tree_hash(0, height, last, leaf));
    // Who signs is the last of what is signed.
    let signer = info.len() - 4;
    info[signer..].copy_from_slice(&last.to_be_bytes());
    let said = [&behind(b"MLS 1.0 GroupInfoTBS")[..], &behind(&info[4..])].concat();
    info.extend(behind(&signs(&said)));
    State {
        info: info.as_slice().into(),
        tree: behind(&nodes).as_slice().into(),
    }
}

/// The hash of a tree of `height` with nothing in it but `leaf` at `last`
/// (RFC 9420, §7.8).
fn tree_hash(first: u32, height: u32, last: u32, leaf: &[u8]) -> Vec<u8> {
    use sha2::Digest as _;
    let all = if height == 0 {
        let there: &[u8] = if first == last { leaf } else { &[] };
        let is = u8::from(first == last);
        [&[1][..], &first.to_be_bytes(), &[is], there].concat()
    } else {
        let half = 1 << (height - 1);
        let left = tree_hash(first, height - 1, last, leaf);
        let right = tree_hash(first + half, height - 1, last, leaf);
        [vec![2, 0], behind(&left), behind(&right)].concat()
    };
    sha2::Sha384::digest(&all).to_vec()
}

/// A liar: what it seals to whoever `victim` picks does not open.
pub(crate) struct Liar<'a, F: Fn(&[u8]) -> bool + Send + Sync>(pub &'a RustCrypto, pub F);
impl<F: Fn(&[u8]) -> bool + Send + Sync> OpenMlsCrypto for Liar<'_, F> {
    fn supports(&self, c: Ciphersuite) -> Result<(), CryptoError> {
        self.0.supports(c)
    }
    fn supported_ciphersuites(&self) -> Vec<Ciphersuite> {
        self.0.supported_ciphersuites()
    }
    fn hkdf_extract(&self, h: HashType, s: &[u8], i: &[u8]) -> Result<SecretVLBytes, CryptoError> {
        self.0.hkdf_extract(h, s, i)
    }
    fn hmac(&self, h: HashType, k: &[u8], m: &[u8]) -> Result<SecretVLBytes, CryptoError> {
        self.0.hmac(h, k, m)
    }
    fn hkdf_expand(
        &self,
        h: HashType,
        p: &[u8],
        i: &[u8],
        l: usize,
    ) -> Result<SecretVLBytes, CryptoError> {
        self.0.hkdf_expand(h, p, i, l)
    }
    fn hash(&self, h: HashType, d: &[u8]) -> Result<Vec<u8>, CryptoError> {
        self.0.hash(h, d)
    }
    fn aead_encrypt(
        &self,
        a: AeadType,
        k: &[u8],
        d: &[u8],
        n: &[u8],
        x: &[u8],
    ) -> Result<Vec<u8>, CryptoError> {
        self.0.aead_encrypt(a, k, d, n, x)
    }
    fn aead_decrypt(
        &self,
        a: AeadType,
        k: &[u8],
        d: &[u8],
        n: &[u8],
        x: &[u8],
    ) -> Result<Vec<u8>, CryptoError> {
        self.0.aead_decrypt(a, k, d, n, x)
    }
    fn signature_key_gen(&self, a: SignatureScheme) -> Result<(Vec<u8>, Vec<u8>), CryptoError> {
        self.0.signature_key_gen(a)
    }
    fn verify_signature(
        &self,
        a: SignatureScheme,
        d: &[u8],
        p: &[u8],
        s: &[u8],
    ) -> Result<(), CryptoError> {
        self.0.verify_signature(a, d, p, s)
    }
    fn sign(&self, a: SignatureScheme, d: &[u8], k: &[u8]) -> Result<Vec<u8>, CryptoError> {
        self.0.sign(a, d, k)
    }
    fn hpke_seal(
        &self,
        c: HpkeConfig,
        pk: &[u8],
        i: &[u8],
        a: &[u8],
        p: &[u8],
    ) -> Result<HpkeCiphertext, CryptoError> {
        let p = if (self.1)(pk) {
            vec![7; p.len()]
        } else {
            p.to_vec()
        };
        self.0.hpke_seal(c, pk, i, a, &p)
    }
    fn hpke_open(
        &self,
        c: HpkeConfig,
        i: &HpkeCiphertext,
        s: &[u8],
        n: &[u8],
        a: &[u8],
    ) -> Result<Vec<u8>, CryptoError> {
        self.0.hpke_open(c, i, s, n, a)
    }
    fn hpke_setup_sender_and_export(
        &self,
        c: HpkeConfig,
        p: &[u8],
        i: &[u8],
        e: &[u8],
        l: usize,
    ) -> Result<(Vec<u8>, ExporterSecret), CryptoError> {
        self.0.hpke_setup_sender_and_export(c, p, i, e, l)
    }
    fn hpke_setup_receiver_and_export(
        &self,
        c: HpkeConfig,
        e: &[u8],
        s: &[u8],
        i: &[u8],
        x: &[u8],
        l: usize,
    ) -> Result<ExporterSecret, CryptoError> {
        self.0.hpke_setup_receiver_and_export(c, e, s, i, x, l)
    }
    fn derive_hpke_keypair(&self, c: HpkeConfig, i: &[u8]) -> Result<HpkeKeyPair, CryptoError> {
        self.0.derive_hpke_keypair(c, i)
    }
}

impl crate::Machine {
    /// Commits fresh keys that do not open for whoever `broken` picks by the
    /// key it is sealed to.
    pub fn bad_commit(
        &mut self,
        channel: &str,
        broken: impl Fn(&[u8]) -> bool + Send + Sync,
        now: i64,
    ) -> crate::Out {
        self.commit_by_a_liar(channel, broken, now)
    }
}

fn may<'a>(
    rooms: &'a mut BTreeMap<String, Room>,
    user: &str,
    channel: &str,
) -> Result<&'a mut Room, Refusal> {
    match rooms.get_mut(channel) {
        Some(room) if room.list.contains(user) => Ok(room),
        _ => Err(Refusal::Not("there")),
    }
}

fn stale(channel: &str, room: &Room) -> Frame {
    let at = room.at();
    Frame::MlsStale {
        channel: channel.to_owned(),
        generation: at.generation,
        epoch: at.epoch,
        mark: room.group.mark().unwrap(),
    }
}
