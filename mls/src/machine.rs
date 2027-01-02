//! What a device does in its encrypted channels: keep a group, follow it,
//! change it, come back into it, begin it anew (§4, §7). One [`Machine`] for
//! a server; it takes what came and what time it is, and gives back what to
//! write down, what to send and what to tell ([`Out`]). It has no network,
//! no files and no clock of its own, so every client is the same one.
//!
//! It believes the server nothing. Every commit is held to the rules here,
//! a state the server offers counts only if this device comes to the same
//! by following the commits since its own, and where the server no longer
//! has those, whoever is new in what it offers is named before anything is
//! written for them ([`Status::Unproven`]).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use openmls_rust_crypto::RustCrypto;
use schatter_proto as proto;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::blob::{Reader, Writer};
use crate::device::{Device, Statement, packages_of};
use crate::group::{Fault, Founding, Made, Member, Outside, Place, Wish};
use crate::keys::{At, Keyring, Now, edit_key};
use crate::message::{self, Outer, What};
use crate::rules::{self, Change, MAX_ADDED, MAX_DEVICES, MAX_PEOPLE, Roster};
use crate::seal::{NONCE, blank, fits};
use crate::store::{Provider, Shelf};
use crate::wire::{Act, Bytes64, Frame, Head, Own, Package, Request, State, hash, unpack};
use crate::{Error, MAX_COMMIT, MAX_TREE, MAX_WELCOME, Result};

const SECOND: i64 = 1000;
const HOUR: i64 = 60 * 60 * SECOND;
const DAY: i64 = 24 * HOUR;

/// An epoch is not written in once it is this old.
const EPOCH_LIFE: i64 = 7 * DAY;
/// A device's own keys in a group, and its key package.
const KEYS_LIFE: i64 = 30 * DAY;
/// The keys of a channel one was taken out of are kept for so long.
const KEPT: i64 = 30 * DAY;
/// The private half of a key package that was replaced, for a welcome on its
/// way: at most so long, and not once the server says that none waits. Who
/// has it opens that welcome again, and with it what passed by since.
const PACKAGE_KEPT: i64 = 7 * DAY;
/// The key of what passes by outlives its epoch for what is on its way.
const LIVE_AFTER: i64 = 60 * SECOND;
/// How long an answer is waited for.
const PATIENCE: i64 = 30 * SECOND;
/// Whoever made a commit that did not win waits up to this before the next.
const AGAIN: u64 = 2000;
/// Restarts a group can be ahead by, as the server holds them to as well:
/// from the last number there is nobody could go on.
const MAX_AHEAD: u32 = 1000;
/// Channels a device keeps: those a server may have, and as many that it
/// no longer lists.
const MAX_CHANNELS: usize = 100;
/// Commits whose makers are remembered, for a keeper who is told that
/// somebody cannot take one.
const MAX_RECENT: usize = 32;

/// How a channel is for whoever shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum Status {
    /// It can be written in.
    Open,
    /// It is being caught up with. `keeper`: this person is on the server's
    /// list and not in the group, and a keeper has to let them in.
    Waiting { keeper: bool },
    /// It can be read, but the server no longer has what happened in
    /// between, and these people are new since. Nothing is written until the
    /// person says that it is well ([`Machine::accept`]).
    Unproven { strangers: Vec<String> },
    /// This person is not in it, or not any more.
    Closed,
    /// It does not go on by itself: a keeper can begin it anew.
    Broken { why: Why },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// The server is behind this device: a backup was put back.
    SetBack,
    /// The server passed on a change that nobody may make.
    Rules,
    /// What the server shows is not what its commits lead to.
    Split,
    /// More epochs than are kept.
    Full,
}

/// What to tell the person, or whoever holds the messages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "e", rename_all = "snake_case")]
pub enum Event {
    /// Said anew whenever a channel's status or epoch changed: messages that
    /// could not be written or opened yet can be tried again.
    Status {
        channel: String,
        #[serde(flatten)]
        status: Status,
        at: Option<At>,
    },
    /// A line in the channel. `at`: the epoch it led to, so it stands before
    /// the messages of that one.
    Change {
        channel: String,
        at: At,
        change: Change,
    },
    /// The keeper `by` began it anew, at `at`.
    Restarted { channel: String, at: At, by: String },
    /// Messages written in between stay closed on this device.
    Missed { channel: String },
    /// The server no longer lists an encrypted channel this device has keys
    /// of, and no removal was seen.
    Missing { channel: String },
    /// These people have no device that can be let in.
    NoDevice { channel: String, users: Vec<String> },
    /// The device of `user` says it cannot take a commit; who made that.
    Bad {
        channel: String,
        user: String,
        by: Option<String>,
    },
    /// Another program works with a copy of this device's state, and has just
    /// changed a group with its key. Two cannot be one device, so this one
    /// gives way and does nothing more: open the machine again without the
    /// stored `device`, as a new one, which keeps what can be read.
    Copied,
    /// One of one's own devices came or went. Not said of this one.
    Device { device: Statement, gone: bool },
}

/// What a call gives back. **In this order**: write all of `store` down,
/// each as one piece and one after the other, then send, then tell. What is
/// sent before it is stored cannot be made good after a crash.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Out {
    pub store: Vec<Put>,
    pub send: Vec<Request>,
    pub tell: Vec<Event>,
    /// When [`Machine::tick`] is to be called at the latest (ms).
    pub wake: Option<i64>,
}

/// One thing to write down under `key`, or to delete. It holds secrets:
/// sealed on the disk where the system allows (§7).
#[derive(PartialEq, Eq)]
pub struct Put {
    pub key: String,
    pub value: Option<Zeroizing<Vec<u8>>>,
}

impl fmt::Debug for Put {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Put({})", self.key)
    }
}

/// As JSON the key, and the value in base64 or null.
impl Serialize for Put {
    fn serialize<S: serde::Serializer>(&self, to: S) -> std::result::Result<S::Ok, S::Error> {
        let value = self
            .value
            .as_ref()
            .map(|v| Zeroizing::new(STANDARD.encode(v)));
        (&self.key, value.as_ref().map(|v| v.as_str())).serialize(to)
    }
}

/// A message as it goes out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sealed {
    pub meta: String,
    pub content: String,
}

/// Why nothing was sealed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotSealed {
    /// Not yet: keep the text, and try again at the next
    /// [`Event::Status`] that says `Open`.
    Wait,
    /// Not here: see the channel's status.
    Closed,
    /// It is more than a message holds, or has a `meta` with no place here.
    Invalid,
    /// Of an edit: this device has no key of the message's epoch.
    NoKey,
}

/// What came of opening a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum Opened {
    Open {
        text: String,
        /// The `meta` as a message has it that was never sealed.
        meta: Option<String>,
        /// Where the message was written: an edit of it names this.
        written: At,
        at: At,
    },
    /// Of an epoch that is still to come: try again at the next
    /// [`Event::Status`].
    Later,
    Shut {
        why: Shut,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shut {
    /// It was not sealed, or not in a form that is read here.
    Form,
    /// From a time of which this device has no key.
    NoKey,
    /// Sealed in another group of the same place: the channel is split.
    Split,
    /// Its author was not in the group then.
    Author,
    /// New, and written under an epoch that is over.
    Old,
    /// It does not open.
    Damaged,
}

/// A message to open. Its signature is the caller's to check, as of every
/// message: what was signed is what came.
#[derive(Debug, Clone, Copy)]
pub struct Came<'a> {
    pub channel: &'a str,
    pub author: &'a str,
    pub id: &'a str,
    pub meta: &'a str,
    pub content: &'a str,
    pub kind: Kind,
    /// Came as new, and not out of the history.
    pub new: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Message,
    /// The text is that of an edit.
    Edit,
    Ephemeral,
}

/// What a press asked for, until it is done.
enum Want {
    LetIn {
        users: BTreeSet<String>,
        act: Option<Act>,
    },
    TakeOut {
        users: BTreeSet<String>,
        act: Option<Act>,
    },
    Keepers {
        keepers: BTreeSet<String>,
        act: Option<Act>,
    },
    Fresh,
}

/// A commit, a joining or a new group that is on its way to the server.
struct Sent {
    /// The epoch it goes out from; of a new group the one it begins at.
    from: At,
    hash: String,
    /// The group this device will be in, unless it is in it already.
    group: Option<Member>,
    /// Whether this device had followed to the group it comes into, and so
    /// saw everybody come. Noted here, for the program may end before the
    /// answer.
    saw: bool,
    /// The press's signed action went along.
    act: bool,
    fresh: bool,
    when: i64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ask {
    Log(At),
    Group,
    Packages,
}

#[derive(Default)]
struct Channel {
    /// The last good state, and its keys.
    group: Option<Member>,
    now: Option<Now>,
    /// A commit came that this device cannot take: `group` is where it
    /// stood last, and the way back is from outside.
    lost: bool,
    keys: Keyring,
    /// The live key of the epoch before, and until when.
    before: Option<(Now, i64)>,
    since: i64,
    fresh: i64,
    /// Whom a signed removal named and who is still to be taken out.
    owed: BTreeSet<String>,
    owed_devices: BTreeSet<String>,
    /// Who is to be let in again after a restart.
    left: BTreeSet<String>,
    /// Who went while this device followed from outside, and so after the
    /// last state it was in: a restart out of that leaves them out.
    went: BTreeSet<String>,
    strangers: Vec<String>,
    /// Who was in when this device last had nobody waiting for a yes: whom
    /// its person knows of. What a server shows meanwhile adds nobody.
    vouched: BTreeSet<String>,
    /// Taken out, by somebody else.
    ended: Option<i64>,
    /// The last epoch before that: a welcome to it is an old one.
    over: Option<At>,
    sent: Option<Sent>,
    /// The commit of this device's own that it counts on no more.
    given_up: Option<String>,

    // Of this connection, and not stored.
    head: Option<At>,
    /// Which group the server says it has at that epoch.
    mark: Option<(At, String)>,
    broken: Option<Why>,
    /// Following from outside, out of a state this device trusts.
    outside: Option<Outside>,
    offer: Option<(At, State)>,
    welcome: Option<(At, Vec<u8>, Vec<u8>)>,
    /// The server has no commits that lead on from the last good state.
    cut: bool,
    /// This person is not in the group that is there.
    uninvited: bool,
    want: Option<Want>,
    asked: Option<(Ask, i64)>,
    not_before: i64,
    recent: VecDeque<(String, String)>,
    said: Option<(Status, Option<At>)>,
    dirty: bool,
    new_keys: bool,
}

impl Channel {
    fn at(&self) -> Option<At> {
        self.group.as_ref().map(at_of)
    }

    /// Where this device stands with what it trusts.
    fn stand(&self) -> Option<At> {
        match &self.outside {
            Some(outside) => Some(At {
                generation: outside.place().generation,
                epoch: outside.epoch(),
            }),
            None if self.lost => None,
            None => self.at(),
        }
    }

    /// Whether `restart` is the one this device sent.
    fn began(&self, restart: &crate::wire::Restart) -> bool {
        let sent = self.sent.as_ref();
        sent.is_some_and(|s| Ok(&s.hash) == Founding::hash(&restart.state).as_ref())
    }

    /// Of `people` in a group this device comes into, those its person has not
    /// said yes to: who was not in with the last key there is, unless it
    /// `saw` everybody come, and who was waiting for that yes already.
    fn new_among(&self, people: BTreeSet<&str>, saw: bool) -> Vec<String> {
        let first = self.keys.last().is_none();
        let known = |p: &str| first || self.vouched.contains(p);
        let waits = |p: &str| self.strangers.iter().any(|s| s == p);
        let new = |p: &&str| waits(p) || !(saw || known(p));
        people.into_iter().filter(new).map(str::to_owned).collect()
    }

    /// Whether a group of that generation can follow on what there was here.
    fn can_be(&self, generation: u32) -> bool {
        let last = self.keys.last().map(|at| at.generation);
        last.is_none_or(|last| generation <= last.saturating_add(MAX_AHEAD))
    }

    /// The server says where it stands, and with which group.
    fn heads(&mut self, at: At, mark: String) {
        self.head = Some(at);
        self.mark = Some((at, mark));
    }

    /// Whether the server has another group at the very epoch this device
    /// stands at: it was set back and went on, or keeps two.
    fn is_other(&self) -> bool {
        let Some((at, mark)) = &self.mark else {
            return false;
        };
        let here = match (&self.outside, &self.group) {
            _ if self.stand() != Some(*at) => return false,
            (Some(outside), _) => outside.mark(),
            (None, Some(group)) => group.mark(),
            (None, None) => return false,
        };
        here.as_ref() != Ok(mark)
    }

    fn inside(&self) -> bool {
        self.group.is_some() && !self.lost
    }

    fn status(&self) -> Status {
        if let Some(why) = self.broken {
            return Status::Broken { why };
        }
        if self.ended.is_some() {
            return Status::Closed;
        }
        if !self.inside() || self.head.is_some_and(|h| Some(h) != self.at()) {
            return Status::Waiting {
                keeper: self.uninvited,
            };
        }
        match self.strangers.is_empty() {
            true => Status::Open,
            false => Status::Unproven {
                strangers: self.strangers.clone(),
            },
        }
    }

    /// The group is at another epoch: its keys, and what goes with the old.
    fn enter(&mut self, now: i64) -> Result<()> {
        let Some(group) = &self.group else {
            return Ok(());
        };
        let keys = Now::of(group)?;
        self.keys.add(&keys, &group.roster());
        if let Some(before) = self.now.replace(keys) {
            self.before = Some((before, now.saturating_add(LIVE_AFTER)));
        }
        if self.strangers.is_empty() {
            let people = group.roster();
            self.vouched = people.people().into_iter().map(str::to_owned).collect();
        }
        self.since = now;
        self.uninvited = false;
        self.dirty = true;
        self.new_keys = true;
        if self.keys.is_full() {
            self.broken = Some(Why::Full);
        }
        Ok(())
    }

    /// What is left of a channel one was taken out of: the keys, for a while.
    fn end(&mut self, now: i64) {
        let keys = std::mem::take(&mut self.keys);
        *self = Self {
            strangers: std::mem::take(&mut self.strangers),
            vouched: std::mem::take(&mut self.vouched),
            over: keys.last().or(self.over),
            keys,
            ended: Some(now),
            head: self.head,
            said: self.said.take(),
            dirty: true,
            ..Self::default()
        };
    }

    /// For a new device in the place of the one that was here: what can be
    /// read stays, and so does who has to be looked at before anything is
    /// written. To begin anew is no way around that yes.
    fn inherited(self) -> Self {
        Self {
            over: self.keys.last().max(self.over),
            keys: self.keys,
            strangers: self.strangers,
            vouched: self.vouched,
            dirty: true,
            ..Self::default()
        }
    }

    fn save(&self) -> Zeroizing<Vec<u8>> {
        let mut out = Writer::new();
        out.num(FORM);
        let option = |out: &mut Writer, group: Option<&Member>| {
            out.num(group.is_some().into());
            if let Some(group) = group {
                group.save(out);
            }
        };
        option(&mut out, self.group.as_ref());
        for flag in [self.lost, self.sent.is_some(), self.ended.is_some()] {
            out.num(flag.into());
        }
        for time in [self.since, self.fresh, self.ended.unwrap_or(0)] {
            out.num(time.cast_unsigned());
        }
        for list in [&self.owed, &self.owed_devices, &self.left, &self.went] {
            out.count(list.len());
            list.iter().for_each(|id| out.bytes(id.as_bytes()));
        }
        out.count(self.vouched.len());
        self.vouched.iter().for_each(|id| out.bytes(id.as_bytes()));
        out.count(self.strangers.len());
        self.strangers
            .iter()
            .for_each(|id| out.bytes(id.as_bytes()));
        out.num(self.over.is_some().into());
        if let Some(over) = self.over {
            out.num(over.generation.into());
            out.num(over.epoch);
        }
        if let Some(sent) = &self.sent {
            out.num(sent.from.generation.into());
            out.num(sent.from.epoch);
            out.bytes(sent.hash.as_bytes());
            out.num(sent.fresh.into());
            out.num(sent.saw.into());
            option(&mut out, sent.group.as_ref());
        }
        out.done()
    }

    fn read(crypto: &Arc<RustCrypto>, server: &str, channel: &str, bytes: &[u8]) -> Option<Self> {
        let mut from = Reader(bytes);
        if from.num()? != FORM {
            return None;
        }
        let option = |from: &mut Reader<'_>| {
            Some(match from.num()? {
                0 => None,
                _ => Some(Member::read(crypto, server, channel, from)?),
            })
        };
        let group = option(&mut from)?;
        let (lost, sent, ended) = (from.num()? != 0, from.num()? != 0, from.num()? != 0);
        let mut time = || Some(from.num()?.cast_signed());
        let (since, fresh, ended_at) = (time()?, time()?, time()?);
        let mut list = || {
            (0..from.count()?)
                .map(|_| from.text().map(str::to_owned))
                .collect::<Option<BTreeSet<_>>>()
        };
        let (owed, owed_devices, left) = (list()?, list()?, list()?);
        let (went, vouched, strangers) = (list()?, list()?, list()?);
        let over = match from.num()? {
            0 => None,
            _ => Some(At {
                generation: from.int()?,
                epoch: from.num()?,
            }),
        };
        let sent = match sent {
            false => None,
            true => Some(Sent {
                from: At {
                    generation: from.int()?,
                    epoch: from.num()?,
                },
                hash: from.text()?.to_owned(),
                fresh: from.num()? != 0,
                saw: from.num()? != 0,
                act: false,
                group: option(&mut from)?,
                when: 0,
            }),
        };
        from.end()?;
        let now = match &group {
            Some(group) => Some(Now::of(group).ok()?),
            None => None,
        };
        Some(Self {
            group,
            now,
            lost,
            since,
            fresh,
            owed,
            owed_devices,
            left,
            went,
            strangers: strangers.into_iter().collect(),
            vouched,
            ended: ended.then_some(ended_at),
            over,
            sent,
            ..Self::default()
        })
    }
}

fn at_of(group: &Member) -> At {
    At {
        generation: group.place.generation,
        epoch: group.epoch(),
    }
}

/// The form of what is stored, ours and the library's: another version of
/// either is another number.
const FORM: u64 = 1;

/// A key package of this device: its private half, and what the server has.
struct Packed {
    made: i64,
    bytes: Vec<u8>,
    shelf: Shelf,
}

/// Makes the identity's signature over a text. The identity itself stays
/// where it is.
pub type Sign = Box<dyn Fn(&str) -> String + Send>;

pub struct Machine {
    crypto: Arc<RustCrypto>,
    server: String,
    device: Device,
    sign: Sign,
    package: Packed,
    /// Those before it, each until when it is kept.
    old: Vec<(i64, Shelf)>,
    /// The package was used, or is old, or the server has another.
    stale: bool,
    connected: bool,
    /// See [`Event::Copied`].
    copied: bool,
    /// When this device renews its keys where they are old: some time in the
    /// hour after it connected, so that not everybody does at once.
    renew_at: i64,
    channels: BTreeMap<String, Channel>,
}

impl fmt::Debug for Machine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Machine")
            .field("device", &self.device)
            .field("channels", &self.channels.len())
            .finish_non_exhaustive()
    }
}

const DEVICE_KEY: &str = "device";

fn group_key(channel: &str) -> String {
    format!("group/{channel}")
}

fn keys_key(channel: &str) -> String {
    format!("keys/{channel}")
}

fn below(n: u64) -> i64 {
    let mut bytes = [0u8; 8];
    // Without chance everybody waits the same, which costs a few rounds.
    let _ = getrandom::fill(&mut bytes);
    i64::try_from(u64::from_be_bytes(bytes) % n.max(1)).unwrap_or(0)
}

fn make_package(crypto: &Arc<RustCrypto>, device: &Device, now: i64) -> Result<Packed> {
    let provider = Provider::new(crypto);
    let bytes = device.package(&provider, now)?;
    Ok(Packed {
        made: now,
        bytes,
        shelf: provider.shelf,
    })
}

impl Machine {
    /// The device of `user` on `server`, out of what was `stored` of it, all
    /// that [`Out::store`] ever asked for and was not deleted again; a new
    /// one where nothing was. `kind` is one of [`proto::DEVICE_KINDS`].
    ///
    /// A channel whose state does not read is joined again; its keys count
    /// by themselves. An error where the device itself does not read: to go
    /// on is to begin as a new one, with all that is stored but the device.
    /// The same takes the place of one that its person removed.
    pub fn open(
        server: &str,
        user: &str,
        kind: &str,
        stored: impl IntoIterator<Item = (String, Zeroizing<Vec<u8>>)>,
        sign: Sign,
        now: i64,
    ) -> Result<(Self, Out)> {
        if !proto::is_hex(server, 64) {
            return Err(Error::Invalid);
        }
        let crypto = Arc::new(RustCrypto::default());
        let mut mine = None;
        let mut channels: BTreeMap<String, Channel> = BTreeMap::new();
        let mut keys = Vec::new();
        for (key, value) in stored {
            match key.split_once('/') {
                None if key == DEVICE_KEY => mine = Some(value),
                Some(("group", id)) if proto::is_enc_channel(id) => {
                    if let Some(channel) = Channel::read(&crypto, server, id, &value) {
                        channels.insert(id.to_owned(), channel);
                    }
                }
                Some(("keys", id)) if proto::is_enc_channel(id) => {
                    keys.push((id.to_owned(), value));
                }
                _ => {}
            }
        }
        for (id, value) in keys {
            let Some(keys) = Keyring::read(&value) else {
                continue;
            };
            // One epoch alone without the rest is a start that was cut short:
            // nobody was to be looked at yet.
            let one = keys.first() == keys.last();
            if one || channels.get(&id).is_some_and(|c| !c.vouched.is_empty()) {
                let c = channels.entry(id).or_default();
                if c.vouched.is_empty() {
                    let all = keys.last_people().into_iter();
                    c.vouched = all.map(str::to_owned).collect();
                }
                c.keys = keys;
                continue;
            }
            // What was beside the keys is gone, and with it who was still to
            // be looked at: then it is everybody.
            let all = keys.last_people().into_iter().filter(|p| *p != user);
            let strangers = all.map(str::to_owned).collect();
            let left = Channel {
                strangers,
                vouched: [user.to_owned()].into(),
                keys,
                ..Channel::default()
            };
            channels.insert(id, left.inherited());
        }
        let fresh = mine.is_none();
        if fresh {
            channels = channels
                .into_iter()
                .map(|(id, c)| (id, c.inherited()))
                .collect();
        }
        let (device, package, old) = match mine {
            Some(bytes) => read_device(&bytes).ok_or(Error::Damaged)?,
            None => {
                let device = Device::new(server, user, kind, now, &*sign)?;
                let package = make_package(&crypto, &device, now)?;
                (device, package, Vec::new())
            }
        };
        if device.statement.user != user || !device.statement.holds(server) {
            return Err(Error::Damaged);
        }
        let mut machine = Self {
            crypto,
            server: server.to_owned(),
            device,
            sign,
            package,
            old,
            stale: false,
            connected: false,
            copied: false,
            renew_at: 0,
            channels,
        };
        let mut out = Out::default();
        if fresh {
            out.store.push(machine.saved());
            out = machine.finish(now, out);
        }
        Ok((machine, out))
    }

    fn saved(&self) -> Put {
        let mut out = Writer::new();
        out.num(FORM);
        self.device.save(&mut out);
        out.num(self.package.made.cast_unsigned());
        out.bytes(&self.package.bytes);
        self.package.shelf.save(&mut out);
        out.count(self.old.len());
        for (until, shelf) in &self.old {
            out.num(until.cast_unsigned());
            shelf.save(&mut out);
        }
        Put {
            key: DEVICE_KEY.to_owned(),
            value: Some(out.done()),
        }
    }

    /// This device.
    pub fn device(&self) -> &Statement {
        &self.device.statement
    }

    // ------------------------------------------------------------- coming in

    /// A frame of the server's.
    pub fn take(&mut self, frame: Frame, now: i64) -> Out {
        let mut out = Out::default();
        let touched = self.taken(frame, now, &mut out);
        for id in touched {
            self.drive(&id, now, &mut out);
        }
        self.finish(now, out)
    }

    /// There is a connection to a server that lists `mls`.
    pub fn connected(&mut self, now: i64) -> Out {
        let hello = Request::MlsHello {
            key: self.device.statement.key.clone(),
        };
        let out = Out {
            send: vec![hello],
            ..Out::default()
        };
        self.finish(now, out)
    }

    /// The connection is gone: what was asked for will not be answered.
    pub fn disconnected(&mut self) {
        self.connected = false;
        for channel in self.channels.values_mut() {
            channel.head = None;
            channel.mark = None;
            channel.asked = None;
            channel.not_before = 0;
            channel.offer = None;
            channel.welcome = None;
            // Of what it found wrong, a server that came back may be rid.
            channel.broken = channel.broken.filter(|why| *why == Why::Full);
        }
    }

    /// Time has passed: at the latest when [`Out::wake`] said.
    pub fn tick(&mut self, now: i64) -> Out {
        let mut out = Out::default();
        let gone: Vec<String> = self
            .channels
            .iter()
            .filter(|(_, c)| c.ended.is_some_and(|e| now >= e.saturating_add(KEPT)))
            .map(|(id, _)| id.clone())
            .collect();
        for id in gone {
            self.drop_channel(&id, &mut out);
        }
        let before = self.old.len();
        self.old.retain(|(until, _)| now < *until);
        if self.old.len() != before {
            out.store.push(self.saved());
        }
        let ids: Vec<String> = self.channels.keys().cloned().collect();
        for id in ids {
            if let Some(c) = self.channels.get_mut(&id) {
                if c.before.as_ref().is_some_and(|(_, until)| now >= *until) {
                    c.before = None;
                }
                if c.asked
                    .is_some_and(|(_, when)| now >= when.saturating_add(PATIENCE))
                {
                    c.asked = None;
                }
            }
            self.drive(&id, now, &mut out);
        }
        self.finish(now, out)
    }

    /// Notes what a frame says, and gives the channels it is about.
    fn taken(&mut self, frame: Frame, now: i64, out: &mut Out) -> Vec<String> {
        match frame {
            Frame::MlsReady { devices, channels } => {
                return self.ready(&devices, channels, now, out);
            }
            Frame::MlsState(head) => {
                let id = head.channel.clone();
                self.headed(head, now);
                return vec![id];
            }
            Frame::MlsDevice { device, gone } => {
                let device = device.device;
                let other = device.key != self.device.statement.key;
                if other && device.user == self.device.statement.user && device.holds(&self.server)
                {
                    out.tell.push(Event::Device { device, gone });
                }
                return Vec::new();
            }
            _ => {}
        }
        let id = match &frame {
            Frame::MlsPackages { channel, .. }
            | Frame::MlsGroup { channel, .. }
            | Frame::MlsLog { channel, .. }
            | Frame::MlsCommit { channel, .. }
            | Frame::MlsWelcome { channel, .. }
            | Frame::MlsDue { channel, .. }
            | Frame::MlsStale { channel, .. }
            | Frame::MlsRestart { channel, .. }
            | Frame::MlsBad { channel, .. } => channel.clone(),
            Frame::MlsReady { .. } | Frame::MlsState(_) | Frame::MlsDevice { .. } => {
                return Vec::new();
            }
        };
        let Some(c) = self.channels.get_mut(&id) else {
            return Vec::new();
        };
        match frame {
            Frame::MlsStale {
                generation,
                epoch,
                mark,
                ..
            } => {
                // What came in its place is in the log, or that it was this one
                // after all.
                c.heads(At { generation, epoch }, mark);
            }
            Frame::MlsCommit {
                generation,
                epoch,
                commit,
                ..
            } => {
                let at = At { generation, epoch };
                let next = At {
                    epoch: epoch.saturating_add(1),
                    ..at
                };
                c.head = c.head.max(Some(next));
                if let Some(commit) = unpack(&commit, MAX_COMMIT) {
                    self.commit(&id, at, &commit, now, out);
                }
            }
            Frame::MlsLog {
                generation,
                epoch,
                commits,
                cut,
                restart,
                ..
            } => {
                let from = At { generation, epoch };
                // The answer to what was asked last, and no other: one that was
                // asked for twice would speak of where this device no longer is.
                if !matches!(c.asked, Some((Ask::Log(at), _)) if at == from) {
                    return Vec::new();
                }
                c.asked = None;
                let none = commits.is_empty();
                let mut at = from;
                for commit in commits {
                    let Some(commit) = unpack(&commit, MAX_COMMIT) else {
                        break;
                    };
                    self.commit(&id, at, &commit, now, out);
                    at.epoch = at.epoch.saturating_add(1);
                }
                let Some(c) = self.channels.get_mut(&id) else {
                    return Vec::new();
                };
                // What went wrong in a generation that is over does not
                // matter, if a keeper this device knows began the next.
                let over = restart.is_some() && c.broken.is_some_and(|why| why != Why::Full);
                if over {
                    c.broken = None;
                }
                if none || over {
                    self.log_ends(&id, from, cut, restart, now, out);
                }
            }
            Frame::MlsGroup {
                generation,
                epoch,
                mark,
                state,
                ..
            } => {
                if !matches!(c.asked, Some((Ask::Group, _))) {
                    return Vec::new();
                }
                c.asked = None;
                let at = At { generation, epoch };
                c.heads(at, mark);
                c.offer = Some((at, state));
            }
            Frame::MlsWelcome {
                generation,
                epoch,
                welcome,
                tree,
                ..
            } => {
                let at = At { generation, epoch };
                let bytes = unpack(&welcome, MAX_WELCOME).zip(unpack(&tree, MAX_TREE));
                if let Some((welcome, tree)) = bytes {
                    c.head = c.head.max(Some(at));
                    c.welcome = Some((at, welcome, tree));
                }
            }
            Frame::MlsRestart { restart, .. } => {
                // How it began comes again at the end of the log, and is
                // looked at there: with everything that came before it.
                c.head = Some(At {
                    generation: restart.generation,
                    epoch: 0,
                });
                c.mark = None;
                // Whatever was wrong with the group before, this may mend.
                c.broken = c.broken.filter(|why| *why == Why::Full);
                if c.began(&restart) {
                    self.won(&id, now, out);
                }
            }
            Frame::MlsDue {
                users,
                devices,
                act,
                ..
            } => c.owe(&self.server, users, devices, act.as_ref()),
            Frame::MlsPackages { packages, .. } => {
                if !matches!(c.asked, Some((Ask::Packages, _))) {
                    return Vec::new();
                }
                c.asked = None;
                self.add(&id, &packages, now, out);
            }
            Frame::MlsBad { hash, user, .. } => {
                let by = c.recent.iter().find(|(h, _)| *h == hash);
                let by = by.map(|(_, by)| by.clone());
                if rules::is_user(&user) {
                    out.tell.push(Event::Bad {
                        channel: id.clone(),
                        user,
                        by,
                    });
                }
            }
            Frame::MlsReady { .. } | Frame::MlsState(_) | Frame::MlsDevice { .. } => {}
        }
        vec![id]
    }

    /// Room for a channel the server names.
    fn headed(&mut self, head: Head, now: i64) {
        let room = self.channels.len() < MAX_CHANNELS || self.channels.contains_key(&head.channel);
        if !proto::is_enc_channel(&head.channel) || !room {
            return;
        }
        let c = self.channels.entry(head.channel).or_default();
        let at = At {
            generation: head.generation,
            epoch: head.epoch,
        };
        c.heads(at, head.mark);
        // The welcome comes next; to ask meanwhile would be to go in twice.
        c.asked = head.welcome.then_some((Ask::Group, now));
    }

    fn ready(&mut self, devices: &[Own], heads: Vec<Head>, now: i64, out: &mut Out) -> Vec<String> {
        self.disconnected();
        self.connected = true;
        self.renew_at = now.saturating_add(below(HOUR.unsigned_abs()));
        let listed = devices
            .iter()
            .any(|d| d.device == self.device.statement && d.package == hash(&self.package.bytes));
        self.stale |= now >= self.package.made.saturating_add(KEYS_LIFE);
        if listed && !self.old.is_empty() && !heads.iter().any(|h| h.welcome) {
            self.old.clear();
            out.store.push(self.saved());
        }
        if !listed && !self.stale {
            out.send.push(self.stated());
        }
        // Names a server gave once, of which nothing came.
        self.channels.retain(|_, c| {
            c.group.is_some() || c.keys.last().is_some() || c.sent.is_some() || c.ended.is_some()
        });
        let mut ids = Vec::new();
        for head in heads.into_iter().take(MAX_CHANNELS) {
            ids.push(head.channel.clone());
            self.headed(head, now);
        }
        for (id, c) in &self.channels {
            if c.head.is_none() && c.ended.is_none() {
                out.tell.push(Event::Missing {
                    channel: id.clone(),
                });
            }
        }
        ids
    }

    fn stated(&self) -> Request {
        let Statement {
            key,
            kind,
            ts,
            sig,
            user: _,
        } = self.device.statement.clone();
        Request::MlsDevice {
            key,
            kind,
            ts,
            sig,
            package: self.package.bytes.as_slice().into(),
        }
    }

    /// A commit made at `at`, from the log or as it happened.
    fn commit(&mut self, id: &str, at: At, commit: &[u8], now: i64, out: &mut Out) {
        let Some(c) = self.channels.get_mut(id) else {
            return;
        };
        if c.broken.is_some() {
            return;
        }
        let name = hash(commit);
        if c.sent
            .as_ref()
            .is_some_and(|s| s.from == at && s.hash == name)
        {
            self.won(id, now, out);
            return;
        }
        if c.sent.as_ref().is_some_and(|s| s.from == at) {
            // Another one won. Of a commit in the group itself, taking this
            // one forgets it there as well.
            c.given_up = c.sent.take().map(|s| s.hash);
            c.dirty = true;
            c.not_before = now.saturating_add(below(AGAIN));
        }
        if c.stand() != Some(at) {
            return;
        }
        let next = At {
            epoch: at.epoch.saturating_add(1),
            ..at
        };
        let change = if let Some(outside) = &mut c.outside {
            match outside.take(&self.crypto, commit, None) {
                Ok(change) => change,
                Err(Error::Refused(_)) => {
                    c.broken = Some(Why::Rules);
                    return;
                }
                Err(_) => {
                    c.broken = Some(Why::Split);
                    return;
                }
            }
        } else {
            let Some(group) = &mut c.group else {
                return;
            };
            match group.take(commit) {
                Ok((change, gone)) => {
                    if gone {
                        out.tell.push(Event::Change {
                            channel: id.to_owned(),
                            at: next,
                            change,
                        });
                        c.end(now);
                        return;
                    }
                    if c.enter(now).is_err() {
                        c.broken = Some(Why::Split);
                    }
                    change
                }
                Err(Fault::Refused(_)) => {
                    c.broken = Some(Why::Rules);
                    return;
                }
                Err(why) => {
                    self.lose(id, commit, why == Fault::Bad, now, out);
                    return;
                }
            }
        };
        if !c.strangers.is_empty() {
            // Let in by whoever keeps a group that nobody said yes to.
            for user in &change.let_in {
                if !c.vouched.contains(user) && !c.strangers.contains(user) {
                    c.strangers.push(user.clone());
                    c.dirty = true;
                }
            }
        }
        c.recent.push_back((name.clone(), change.by.user.clone()));
        if c.recent.len() > MAX_RECENT {
            c.recent.pop_front();
        }
        let me = &self.device.statement;
        let mine = change.by.key == me.key;
        if c.outside.is_some() && mine && c.given_up.as_ref() != Some(&name) {
            self.copied = true;
            out.tell.push(Event::Copied);
        }
        let out_again = c.outside.is_some() && change.gone.contains(&me.user);
        let added = change.added.iter().any(|d| d.key == me.key);
        if c.outside.is_some() {
            c.went.extend(change.gone.iter().cloned());
            c.went.retain(|p| !change.let_in.contains(p));
            c.dirty = true;
        }
        out.tell.push(Event::Change {
            channel: id.to_owned(),
            at: next,
            change,
        });
        if out_again {
            c.end(now);
        } else if c.outside.is_some() && added && c.welcome.is_none() {
            // The welcome that goes with this is on its way.
            c.asked = Some((Ask::Group, now));
        }
    }

    /// This device cannot take a commit that the server took. It follows
    /// from outside from here on, out of its last good state.
    /// One that takes out this device alone, and not its person, is no `bad`
    /// one: it comes in again like any other device of theirs.
    fn lose(&mut self, id: &str, commit: &[u8], bad: bool, now: i64, out: &mut Out) {
        let Some(c) = self.channels.get_mut(id) else {
            return;
        };
        let Some(group) = &c.group else {
            return;
        };
        let at = at_of(group);
        c.sent = None;
        c.lost = true;
        c.dirty = true;
        c.outside = group
            .state(&self.device)
            .and_then(|state| Outside::new(&self.crypto, group.place.clone(), &state))
            .ok();
        self.commit(id, at, commit, now, out);
        let Some(c) = self.channels.get_mut(id) else {
            return;
        };
        // One that is no commit at all is the server's doing, and this device
        // still stands where it stood.
        if c.broken.is_some() {
            c.lost = false;
            c.outside = None;
        } else {
            if bad {
                out.send.push(Request::MlsBad {
                    channel: id.to_owned(),
                    generation: at.generation,
                    epoch: at.epoch,
                    hash: hash(commit),
                });
            }
            out.tell.push(Event::Missed {
                channel: id.to_owned(),
            });
        }
    }

    /// What this device sent is what counts.
    fn won(&mut self, id: &str, now: i64, out: &mut Out) {
        let Some(c) = self.channels.get_mut(id) else {
            return;
        };
        let Some(sent) = c.sent.take() else {
            return;
        };
        let me = self.device.statement.clone();
        if sent.fresh {
            c.fresh = now;
        }
        match &mut c.want {
            Some(Want::Fresh) if sent.fresh => c.want = None,
            // Done once: what is left to do is the group's. Not where another
            // commit went first, as one that takes out somebody who was owed.
            Some(Want::LetIn { act, .. } | Want::TakeOut { act, .. }) if sent.act => *act = None,
            _ => {}
        }
        let change = match sent.group {
            Some(group) => {
                c.strangers = c.new_among(group.roster().people(), sent.saw);
                c.group = Some(group);
                c.lost = false;
                c.cut = false;
                c.outside = None;
                c.went.clear();
                c.offer = None;
                Change {
                    by: me,
                    joined: true,
                    added: Vec::new(),
                    removed: Vec::new(),
                    let_in: Vec::new(),
                    gone: Vec::new(),
                    keepers: None,
                }
            }
            None => match c.group.as_mut().map(Member::confirm) {
                Some(Ok(change)) => change,
                _ => {
                    c.broken = Some(Why::Split);
                    return;
                }
            },
        };
        if c.enter(now).is_err() {
            c.broken = Some(Why::Split);
        }
        c.head = c.head.max(c.at());
        if let Some(at) = c.at() {
            out.tell.push(Event::Change {
                channel: id.to_owned(),
                at,
                change,
            });
        }
    }

    /// The server has no further commit after `from`.
    fn log_ends(
        &mut self,
        id: &str,
        from: At,
        cut: bool,
        restart: Option<crate::wire::Restart>,
        now: i64,
        out: &mut Out,
    ) {
        let Some(c) = self.channels.get_mut(id) else {
            return;
        };
        // What was sent from here did not arrive.
        let stand = c.stand();
        let never = |sent: &Sent| {
            // A group begun anew would stand where this one ends.
            let begun = sent.group.is_some() && sent.from.epoch == 0;
            sent.from == from || (begun && restart.is_none() && stand == Some(from))
        };
        if c.sent.as_ref().is_some_and(never) {
            c.given_up = c.sent.take().map(|s| s.hash);
            c.left.clear();
            c.dirty = true;
            if let Some(group) = &mut c.group
                && group.cancel().is_err()
            {
                c.broken = Some(Why::Split);
                return;
            }
        }
        if let Some(restart) = restart {
            if c.began(&restart) {
                self.won(id, now, out);
                return;
            }
            // Of those who kept it in the last state this device holds.
            let roster = match &c.outside {
                Some(outside) => outside.roster(),
                None => c.group.as_ref().map(Member::roster),
            };
            let keeper = roster.is_some_and(|r| r.keepers.contains(&restart.user));
            let later = c.stand().is_some_and(|s| restart.generation > s.generation)
                && c.can_be(restart.generation);
            match Founding::check(&self.crypto, &self.server, id, &restart) {
                Ok(group) if keeper && later => {
                    c.sent = None;
                    c.outside = Some(group);
                    c.lost = true;
                    c.dirty = true;
                    out.tell.push(Event::Restarted {
                        channel: id.to_owned(),
                        at: At {
                            generation: restart.generation,
                            epoch: 0,
                        },
                        by: restart.user,
                    });
                    return;
                }
                // Whoever began it may have been named in what is gone.
                _ if cut => {}
                _ => {
                    c.broken = Some(Why::Rules);
                    return;
                }
            }
        }
        if cut {
            c.cut = true;
            c.outside = None;
            c.lost = true;
            c.dirty = true;
            out.tell.push(Event::Missed {
                channel: id.to_owned(),
            });
            return;
        }
        // It says there is more and has none: again later, not at once.
        if c.head > c.stand() {
            c.not_before = now.saturating_add(PATIENCE);
        }
    }

    // ----------------------------------------------------------- going on

    /// The next step of a channel, if there is one to take now.
    fn drive(&mut self, id: &str, now: i64, out: &mut Out) {
        if self.copied {
            return;
        }
        let Some(c) = self.channels.get_mut(id) else {
            return;
        };
        let Some(head) = c.head else {
            return;
        };
        if c.broken.is_some() {
            return;
        }
        if c.is_other() {
            c.broken = Some(Why::Split);
            return;
        }
        if c.welcome.is_some() {
            self.welcomed(id, now, out);
        }
        let Some(c) = self.channels.get_mut(id) else {
            return;
        };
        if c.ended.is_some() {
            // Back in only by a welcome: whoever was taken out cannot come
            // by themselves.
            return;
        }
        let waits = c
            .asked
            .is_some_and(|(_, when)| now < when.saturating_add(PATIENCE));
        if waits || now < c.not_before {
            return;
        }
        if c.lost && c.outside.is_none() && !c.cut {
            let state = c
                .group
                .as_ref()
                .map(|g| (g.place.clone(), g.state(&self.device)));
            c.outside = match state {
                Some((place, Ok(state))) => Outside::new(&self.crypto, place, &state).ok(),
                _ => None,
            };
            c.cut = c.outside.is_none();
        }
        if let Some(sent) = &c.sent {
            // Unanswered: what became of it stands in the log.
            if sent.from != head || now >= sent.when.saturating_add(PATIENCE) {
                let at = match sent.group.is_some() && sent.from.epoch == 0 {
                    true => c.stand(),
                    false => Some(sent.from),
                };
                match at {
                    Some(at) => ask_log(id, c, at, now, out),
                    // A channel this device was to make, and nothing came.
                    None => c.sent = None,
                }
            }
            return;
        }
        match c.stand() {
            Some(at) if head < at => {
                c.broken = Some(Why::SetBack);
            }
            Some(at) if head > at => ask_log(id, c, at, now, out),
            Some(_) if c.inside() => self.duties(id, now, out),
            _ => self.come_in(id, now, out),
        }
    }

    /// Joins by itself, in its turn, out of a state that is what it came to
    /// by following, or the first it sees.
    fn come_in(&mut self, id: &str, now: i64, out: &mut Out) {
        let Some(c) = self.channels.get_mut(id) else {
            return;
        };
        let me = &self.device.statement;
        if let Some(outside) = &c.outside
            && !outside.roster().is_some_and(|r| r.has(&me.user))
        {
            // After a restart: a keeper lets everybody in again.
            c.uninvited = true;
            return;
        }
        // One of an epoch that is over, or not reached yet, is of no use.
        let here = c.stand().or(c.head);
        let offer = c.offer.take().filter(|(at, _)| Some(*at) == here);
        let Some((at, state)) = offer else {
            c.asked = Some((Ask::Group, now));
            out.send.push(Request::MlsGroup {
                channel: id.to_owned(),
            });
            return;
        };
        if !c.can_be(at.generation) {
            c.broken = Some(Why::Rules);
            return;
        }
        let place = match Place::new(&self.server, id, at.generation) {
            Ok(place) => place,
            Err(_) => return,
        };
        let Ok(offered) = Outside::new(&self.crypto, place.clone(), &state) else {
            c.broken = Some(Why::Split);
            return;
        };
        let other = c
            .mark
            .as_ref()
            .is_some_and(|(of, mark)| *of == at && offered.mark().as_ref() != Ok(mark));
        if offered.epoch() != at.epoch
            || other
            || c.outside.as_ref().is_some_and(|o| !o.same(&offered))
        {
            c.broken = Some(Why::Split);
            return;
        }
        if !offered.roster().is_some_and(|r| r.has(&me.user)) {
            // On the server's list, and not in the group: a keeper has to
            // let this person in.
            c.uninvited = true;
            c.not_before = now.saturating_add(HOUR);
            return;
        }
        let Ok((group, made)) = Member::joining(&self.crypto, &self.device, place, &state) else {
            c.broken = Some(Why::Split);
            return;
        };
        send_commit(id, c, at, made, Some(group), None, now, out);
    }

    /// Comes in through the welcome that is there, if it is its time.
    fn welcomed(&mut self, id: &str, now: i64, out: &mut Out) {
        let Some(c) = self.channels.get_mut(id) else {
            return;
        };
        let Some((at, welcome, tree)) = c.welcome.take() else {
            return;
        };
        if matches!(c.asked, Some((Ask::Group, _))) {
            c.asked = None;
        }
        // In the group already, as far as that or farther: nothing to do.
        if c.inside() && c.at().is_some_and(|here| here >= at) {
            return;
        }
        // With a state to go by, the group has to be what its commits lead
        // to from there.
        let known = c.group.is_some() && !c.cut;
        if known {
            let stand = c.stand();
            if stand.is_none_or(|stand| stand < at) {
                c.welcome = Some((at, welcome, tree));
                return;
            }
            // Too late to compare: this device comes by itself.
            if stand != Some(at) {
                return;
            }
        }
        if !c.can_be(at.generation) {
            c.broken = Some(Why::Rules);
            return;
        }
        let Ok(place) = Place::new(&self.server, id, at.generation) else {
            return;
        };
        let shelves = std::iter::once(&self.package.shelf).chain(self.old.iter().map(|(_, s)| s));
        let joined = shelves.into_iter().find_map(|shelf| {
            let shelf = shelf.copy();
            let place = place.clone();
            Member::welcomed(&self.crypto, &self.device, place, shelf, &welcome, &tree).ok()
        });
        let Some((group, change)) = joined else {
            // Its key package is gone. Its person is in: it comes by itself.
            return;
        };
        if known && !c.outside.as_ref().is_some_and(|o| group.same(o)) {
            c.broken = Some(Why::Split);
            return;
        }
        // Played again: one goes back into no epoch that is over.
        let here = at_of(&group);
        if c.over.is_some_and(|over| here <= over) || c.keys.last().is_some_and(|k| here < k) {
            return;
        }
        c.strangers = c.new_among(group.roster().people(), known);
        c.group = Some(group);
        c.lost = false;
        c.cut = false;
        c.outside = None;
        c.went.clear();
        c.ended = None;
        c.over = None;
        c.sent = None;
        c.fresh = now;
        if c.enter(now).is_err() {
            c.broken = Some(Why::Split);
        }
        out.tell.push(Event::Change {
            channel: id.to_owned(),
            at,
            change,
        });
        // What came since; and the server sees that the welcome arrived.
        ask_log(id, c, at, now, out);
        self.stale = true;
    }

    /// What a device that is up to date has to do in its group.
    fn duties(&mut self, id: &str, now: i64, out: &mut Out) {
        let Some(c) = self.channels.get_mut(id) else {
            return;
        };
        let Some(group) = &c.group else {
            return;
        };
        let at = at_of(group);
        let roster = group.roster();
        let me = &self.device.statement;
        // Nobody can take themselves out; another device is asked.
        let goes = |d: &Statement| {
            d.key != me.key && (c.owed.contains(&d.user) || c.owed_devices.contains(&d.key))
        };
        if let Some(wish) = take_out(&roster, goes) {
            self.make(id, at, wish, None, now, out);
            return;
        }
        if !c.owed.is_empty() || !c.owed_devices.is_empty() {
            c.owed.clear();
            c.owed_devices.clear();
            c.dirty = true;
        }
        match &mut c.want {
            Some(Want::LetIn { users, .. }) => {
                let ask = Request::MlsPackages {
                    channel: id.to_owned(),
                    users: users.iter().cloned().collect(),
                };
                c.asked = Some((Ask::Packages, now));
                out.send.push(ask);
            }
            Some(Want::TakeOut { users, act }) => {
                let act = act.clone();
                let wish = take_out(&roster, |d| d.key != me.key && users.contains(&d.user));
                match wish {
                    Some(wish) => self.make(id, at, wish, act, now, out),
                    None => c.want = None,
                }
            }
            Some(Want::Keepers { keepers, act }) => {
                if *keepers == roster.keepers {
                    c.want = None;
                    return;
                }
                let act = act.clone();
                let wish = Wish {
                    keepers: Some(keepers.clone()),
                    ..Wish::default()
                };
                self.make(id, at, wish, act, now, out);
            }
            Some(Want::Fresh) => self.make(id, at, Wish::default(), None, now, out),
            None if !c.left.is_empty() => {
                c.want = Some(Want::LetIn {
                    users: std::mem::take(&mut c.left),
                    act: None,
                });
                self.duties(id, now, out);
            }
            None if now >= c.fresh.saturating_add(KEYS_LIFE) && now >= self.renew_at => {
                c.want = Some(Want::Fresh);
                self.duties(id, now, out);
            }
            None => {}
        }
    }

    /// The key packages of those who are to be let in have come.
    fn add(&mut self, id: &str, packages: &[Package], now: i64, out: &mut Out) {
        let Some(c) = self.channels.get_mut(id) else {
            return;
        };
        let (Some(group), Some(Want::LetIn { users, act })) = (&c.group, &mut c.want) else {
            return;
        };
        let at = at_of(group);
        let roster = group.roster();
        let mut keys: BTreeSet<String> = roster.devices.values().map(|d| d.key.clone()).collect();
        let packages = packages.get(..MAX_DEVICES).unwrap_or(packages);
        let mut all = packages_of(&*self.crypto, &self.server, packages, now);
        all.retain(|(_, d)| users.contains(&d.user) && keys.insert(d.key.clone()));
        let with: BTreeSet<&str> = all.iter().map(|(_, d)| d.user.as_str()).collect();
        let without: Vec<String> = users
            .iter()
            .filter(|u| !with.contains(u.as_str()) && !roster.has(u))
            .cloned()
            .collect();
        users.retain(|u| with.contains(u.as_str()));
        if !without.is_empty() {
            out.tell.push(Event::NoDevice {
                channel: id.to_owned(),
                users: without,
            });
        }
        if all.is_empty() {
            c.want = None;
            return;
        }
        all.truncate(MAX_ADDED);
        // The act is for the list, and goes along once.
        let act = act.clone();
        let wish = Wish {
            add: all.into_iter().map(|(package, _)| package).collect(),
            ..Wish::default()
        };
        self.make(id, at, wish, act, now, out);
    }

    fn make(&mut self, id: &str, at: At, wish: Wish, act: Option<Act>, now: i64, out: &mut Out) {
        let Some(c) = self.channels.get_mut(id) else {
            return;
        };
        let Some(group) = &mut c.group else {
            return;
        };
        match group.commit(&self.device, wish) {
            Ok(made) => send_commit(id, c, at, made, None, act, now, out),
            // Against the rules, or more than there is room for: what was
            // asked for cannot be done.
            Err(_) => {
                c.want = None;
                c.not_before = now.saturating_add(60 * SECOND);
            }
        }
    }

    // -------------------------------------------------------------- presses

    /// Makes the group of a new channel `id`, 32 hex digits of the caller's
    /// choice ([`new_channel`]). What it begins with goes out with
    /// `channel_create`; the server's [`Frame::MlsState`] says that it is
    /// there.
    pub fn create(&mut self, id: &str, now: i64) -> Result<(State, Out)> {
        if self.channels.contains_key(id) || self.channels.len() >= MAX_CHANNELS {
            return Err(Error::Invalid);
        }
        let place = Place::new(&self.server, id, 1)?;
        let (group, state) = Member::create(&self.crypto, &self.device, place, now)?;
        let mut c = Channel {
            group: Some(group),
            fresh: now,
            ..Channel::default()
        };
        c.enter(now)?;
        self.channels.insert(id.to_owned(), c);
        Ok((state, self.finish(now, Out::default())))
    }

    fn want(&mut self, id: &str, want: Want, now: i64) -> Result<Out> {
        let c = self.channels.get_mut(id).ok_or(Error::Invalid)?;
        let keeps = c
            .group
            .as_ref()
            .is_some_and(|g| g.roster().keepers.contains(&self.device.statement.user));
        if !c.inside()
            || !c.strangers.is_empty()
            || !keeps
            || matches!(&c.want, Some(w) if !matches!(w, Want::Fresh))
        {
            return Err(Error::NotNow);
        }
        c.want = Some(want);
        let mut out = Out::default();
        self.drive(id, now, &mut out);
        Ok(self.finish(now, out))
    }

    /// A keeper lets people in, with all their devices. `act` is the signed
    /// action that puts them on the server's list. An error while another
    /// press is still under way, and for who is no keeper.
    pub fn let_in(&mut self, id: &str, users: &[String], act: Act, now: i64) -> Result<Out> {
        let want = Want::LetIn {
            users: people(users)?,
            act: Some(act),
        };
        self.want(id, want, now)
    }

    /// A keeper takes people out.
    pub fn take_out(&mut self, id: &str, users: &[String], act: Act, now: i64) -> Result<Out> {
        let want = Want::TakeOut {
            users: people(users)?,
            act: Some(act),
        };
        self.want(id, want, now)
    }

    /// A keeper says who the keepers are from now on.
    pub fn name_keepers(&mut self, id: &str, keepers: &[String], now: i64) -> Result<Out> {
        let want = Want::Keepers {
            keepers: people(keepers)?,
            act: None,
        };
        self.want(id, want, now)
    }

    /// Whom a restart would take along: who is in this device's last good
    /// state, without `but` and whoever is still to be taken out. `None` for
    /// who was no keeper there.
    pub fn restart_with(&self, id: &str, but: &[String]) -> Option<Vec<String>> {
        let c = self.channels.get(id)?;
        let roster = c.group.as_ref()?.roster();
        let me = &self.device.statement.user;
        if c.ended.is_some() || !roster.keepers.contains(me) {
            return None;
        }
        let people = roster.people().into_iter();
        let goes = |p: &str| {
            c.owed.contains(p)
                || c.went.contains(p)
                || c.strangers.iter().chain(but).any(|b| b == p)
        };
        let stay = people.filter(|p| !goes(p));
        Some(stay.map(str::to_owned).collect())
    }

    /// A keeper begins the group anew, out of its last good state
    /// ([`Machine::restart_with`]). `act` makes the server's list the same.
    /// The others are let in again once the server has taken it.
    pub fn restart(&mut self, id: &str, but: &[String], act: Option<Act>, now: i64) -> Result<Out> {
        let mut people: BTreeSet<String> = self
            .restart_with(id, but)
            .ok_or(Error::NotNow)?
            .into_iter()
            .collect();
        people.remove(&self.device.statement.user);
        let c = self.channels.get_mut(id).ok_or(Error::Invalid)?;
        let head = c.head.ok_or(Error::NotNow)?;
        let here = c.stand().or(c.at()).ok_or(Error::NotNow)?;
        if head.generation > here.generation.saturating_add(MAX_AHEAD) {
            return Err(Error::NotNow);
        }
        let generation = here
            .generation
            .max(head.generation)
            .checked_add(1)
            .ok_or(Error::Invalid)?;
        let place = Place::new(&self.server, id, generation)?;
        let (group, state) = Member::create(&self.crypto, &self.device, place, now)?;
        let said = Founding::hash(&state)?;
        let payload = proto::group_payload(&self.server, id, generation, &said);
        let request = Request::MlsRestart {
            channel: id.to_owned(),
            generation,
            state,
            sig: (self.sign)(&payload),
            act,
        };
        if let Some(old) = &mut c.group {
            old.cancel()?;
        }
        c.sent = Some(Sent {
            from: At {
                generation,
                epoch: 0,
            },
            hash: said,
            group: Some(group),
            saw: true,
            act: false,
            fresh: true,
            when: now,
        });
        c.left = people;
        c.broken = None;
        c.want = None;
        c.dirty = true;
        let out = Out {
            send: vec![request],
            ..Out::default()
        };
        Ok(self.finish(now, out))
    }

    /// The person has looked at who is new ([`Status::Unproven`]), and `shown`
    /// is who was named to them. An error if somebody else is new by now, or if
    /// the channel stands otherwise.
    pub fn accept(&mut self, id: &str, shown: &[String], now: i64) -> Result<Out> {
        let c = self.channels.get_mut(id).ok_or(Error::Invalid)?;
        let all = c.strangers.iter().all(|s| shown.contains(s));
        if !matches!(c.status(), Status::Unproven { .. }) || !all {
            return Err(Error::NotNow);
        }
        c.strangers.clear();
        let roster = c.group.as_ref().map(Member::roster);
        let people = roster.iter().flat_map(Roster::people);
        c.vouched = people.map(str::to_owned).collect();
        c.dirty = true;
        Ok(self.finish(now, Out::default()))
    }

    /// The server refused what was sent for this channel, for a reason that
    /// is not [`Frame::MlsStale`]: too often, or not allowed. A press is
    /// forgotten; what has to be done is tried again later.
    pub fn refused(&mut self, id: &str, now: i64) -> Out {
        if let Some(c) = self.channels.get_mut(id) {
            if let Some(sent) = c.sent.take() {
                c.given_up = Some(sent.hash);
                c.dirty = true;
                if let Some(group) = &mut c.group {
                    let _ = group.cancel();
                }
            }
            c.want = None;
            c.asked = None;
            c.not_before = now.saturating_add(60 * SECOND);
        }
        self.finish(now, Out::default())
    }

    /// Everything of a channel, keys and all, is forgotten: the person left
    /// it, or has dismissed that it is missing.
    pub fn forget(&mut self, id: &str, now: i64) -> Out {
        let mut out = Out::default();
        self.drop_channel(id, &mut out);
        self.finish(now, out)
    }

    /// Somebody else ended it, by a signed action: this person was taken
    /// out, or the channel deleted. Its group goes at once, its keys after 30
    /// days.
    pub fn ended(&mut self, id: &str, now: i64) -> Out {
        if let Some(c) = self.channels.get_mut(id) {
            c.end(now);
        }
        self.finish(now, Out::default())
    }

    fn drop_channel(&mut self, id: &str, out: &mut Out) {
        if self.channels.remove(id).is_some() {
            for key in [group_key(id), keys_key(id)] {
                out.store.push(Put { key, value: None });
            }
        }
    }

    // ------------------------------------------------------------- messages

    /// Seals what is written. Where something has to be done to the group
    /// first, `Out` does it, and the caller keeps the text
    /// ([`NotSealed::Wait`]).
    #[allow(clippy::too_many_arguments)]
    pub fn seal(
        &mut self,
        channel: &str,
        what: What,
        id: &str,
        meta: Option<&str>,
        text: &str,
        now: i64,
    ) -> (std::result::Result<Sealed, NotSealed>, Out) {
        let mut nonce = [0u8; NONCE];
        if getrandom::fill(&mut nonce).is_err() {
            return (Err(NotSealed::Wait), Out::default());
        }
        let mut out = Out::default();
        let sealed = self.sealed(channel, what, id, meta, text, nonce, now, &mut out);
        (sealed, self.finish(now, out))
    }

    #[allow(clippy::too_many_arguments)]
    fn sealed(
        &mut self,
        channel: &str,
        what: What,
        id: &str,
        meta: Option<&str>,
        text: &str,
        nonce: [u8; NONCE],
        now: i64,
        out: &mut Out,
    ) -> std::result::Result<Sealed, NotSealed> {
        let c = self.channels.get_mut(channel).ok_or(NotSealed::Closed)?;
        match c.status() {
            Status::Open => {}
            Status::Waiting { .. } => return Err(NotSealed::Wait),
            _ => return Err(NotSealed::Closed),
        }
        if blank(text) || !proto::valid_id(id) {
            return Err(NotSealed::Invalid);
        }
        let (re, inner) = message::split(meta)
            .filter(|(_, inner)| fits(inner, text))
            .ok_or(NotSealed::Invalid)?;
        // Nothing is written for somebody who was taken out, whatever the
        // server says, nor under a key that has served its time.
        let owes = !c.owed.is_empty() || !c.owed_devices.is_empty();
        let old =
            now >= c.since.saturating_add(EPOCH_LIFE) || now >= c.fresh.saturating_add(KEYS_LIFE);
        if old && c.want.is_none() {
            c.want = Some(Want::Fresh);
        }
        if owes || old {
            c.not_before = 0;
            self.drive(channel, now, out);
            return Err(NotSealed::Wait);
        }
        let keys = c.now.as_ref().ok_or(NotSealed::Closed)?;
        let bound = message::bound(
            &self.server,
            channel,
            what,
            keys.at,
            &self.device.statement.user,
            id,
        );
        let edit;
        let (key, of) = match what {
            What::Message => (&keys.text, None),
            What::Ephemeral => (&keys.live, None),
            What::Edit { of } => {
                let (first, _) = c.keys.get(of).ok_or(NotSealed::NoKey)?;
                edit = edit_key(&self.server, channel, first, &keys.text)
                    .map_err(|_| NotSealed::Invalid)?;
                (&edit, Some(of))
            }
        };
        let content = key
            .seal_text(&bound, &inner, text, nonce)
            .ok_or(NotSealed::Invalid)?;
        let outer = Outer {
            at: keys.at,
            key: hex::encode(keys.name),
            of,
            re,
        };
        Ok(Sealed {
            meta: outer.text(),
            content,
        })
    }

    /// Opens a message, or says why not.
    pub fn open_message(&self, came: Came<'_>) -> Opened {
        match self.opened(came) {
            Ok(opened) => opened,
            Err(why) => Opened::Shut { why },
        }
    }

    fn opened(&self, came: Came<'_>) -> std::result::Result<Opened, Shut> {
        let outer = Outer::read(came.meta).ok_or(Shut::Form)?;
        if outer.of.is_some() != (came.kind == Kind::Edit) {
            return Err(Shut::Form);
        }
        let c = self.channels.get(came.channel).ok_or(Shut::NoKey)?;
        // By the last key there is: a device that lost its place in the group
        // reads on what it could read.
        let last = c.keys.last();
        if last.is_none_or(|last| outer.at > last) && c.ended.is_none() {
            return Ok(Opened::Later);
        }
        if came.new && last.is_some_and(|last| outer.at < last) && came.kind != Kind::Ephemeral {
            return Err(Shut::Old);
        }
        let (text_key, name) = c.keys.get(outer.at).ok_or(Shut::NoKey)?;
        if name != outer.key {
            return Err(Shut::Split);
        }
        let in_at = |at| c.keys.was_in(came.author, at);
        if !in_at(outer.at) || !outer.of.is_none_or(in_at) {
            return Err(Shut::Author);
        }
        let edit;
        let (key, what) = match (came.kind, outer.of) {
            (Kind::Edit, Some(of)) => {
                let (first, _) = c.keys.get(of).ok_or(Shut::NoKey)?;
                edit = edit_key(&self.server, came.channel, first, text_key)
                    .map_err(|_| Shut::Damaged)?;
                (&edit, What::Edit { of })
            }
            (Kind::Ephemeral, _) => {
                let before = c.before.as_ref().map(|(keys, _)| keys);
                let keys = c.now.iter().chain(before).find(|k| k.at == outer.at);
                (&keys.ok_or(Shut::Old)?.live, What::Ephemeral)
            }
            _ => (text_key, What::Message),
        };
        let bound = message::bound(
            &self.server,
            came.channel,
            what,
            outer.at,
            came.author,
            came.id,
        );
        let (inner, text) = key
            .open_text(&bound, came.content)
            .filter(|(_, text)| !blank(text))
            .ok_or(Shut::Damaged)?;
        Ok(Opened::Open {
            meta: message::join(came.meta, &inner).ok_or(Shut::Damaged)?,
            text,
            written: outer.of.unwrap_or(outer.at),
            at: outer.at,
        })
    }

    // ------------------------------------------------------------ being seen

    /// Who can read a channel, with their devices, and who keeps it: out of
    /// the group itself. With it the code two people compare.
    pub fn readers(&self, id: &str) -> Option<(Roster, String)> {
        let c = self.channels.get(id)?;
        let group = c.group.as_ref().filter(|_| c.inside())?;
        Some((group.roster(), group.code()))
    }

    /// The first epoch this device has a key of: what was written before it
    /// stays closed here, so there is no use in asking for more of it.
    pub fn reads_from(&self, id: &str) -> Option<At> {
        self.channels.get(id)?.keys.first()
    }

    /// Which group this device is in, as a server names it
    /// ([`Outside::mark`]).
    pub fn mark(&self, id: &str) -> Option<String> {
        self.channels.get(id)?.group.as_ref()?.mark().ok()
    }

    pub fn status(&self, id: &str) -> Option<Status> {
        self.channels.get(id).map(Channel::status)
    }

    /// The encrypted channels this device has keys or a state of.
    pub fn channels(&self) -> impl Iterator<Item = &str> {
        self.channels.keys().map(String::as_str)
    }

    #[cfg(feature = "testing")]
    pub(crate) fn commit_by_a_liar(
        &mut self,
        id: &str,
        broken: impl Fn(&[u8]) -> bool + Send + Sync,
        now: i64,
    ) -> Out {
        let mut out = Out::default();
        if let Some(c) = self.channels.get_mut(id)
            && let Some(group) = &mut c.group
        {
            let liar = crate::testing::Liar(&self.crypto, broken);
            let from = at_of(group);
            if let Ok(made) = group.commit_by(&liar, &self.device, Wish::default(), true) {
                send_commit(id, c, from, made, None, None, now, &mut out);
            }
        }
        self.finish(now, out)
    }

    /// Gathers what has to be written down and said.
    fn finish(&mut self, now: i64, mut out: Out) -> Out {
        if self.connected && self.stale {
            if let Ok(next) = make_package(&self.crypto, &self.device, now) {
                let last = std::mem::replace(&mut self.package, next);
                self.old
                    .push((now.saturating_add(PACKAGE_KEPT), last.shelf));
                self.old.retain(|(until, _)| now < *until);
                // One that is used at once again and again leaves no more
                // behind than that.
                if self.old.len() > 8 {
                    self.old.remove(0);
                }
                out.store.push(self.saved());
                out.send.push(self.stated());
            }
            self.stale = false;
        }
        let mut wake: Option<i64> = None;
        let mut at = |time: i64| wake = Some(wake.map_or(time, |w| w.min(time)));
        self.old.iter().for_each(|(until, _)| at(*until));
        for (id, c) in &mut self.channels {
            // The keys first: a group that is ahead of its keys has lost an
            // epoch, keys that are ahead are made again.
            if std::mem::take(&mut c.new_keys) {
                out.store.push(Put {
                    key: keys_key(id),
                    value: Some(c.keys.save()),
                });
            }
            if std::mem::take(&mut c.dirty) {
                out.store.push(Put {
                    key: group_key(id),
                    value: Some(c.save()),
                });
            }
            let status = (c.status(), c.at());
            if self.connected && c.said.as_ref() != Some(&status) {
                out.tell.push(Event::Status {
                    channel: id.clone(),
                    status: status.0.clone(),
                    at: status.1,
                });
                c.said = Some(status);
            }
            if let Some(ended) = c.ended {
                at(ended.saturating_add(KEPT));
            }
            if let Some((_, until)) = &c.before {
                at(*until);
            }
            if !self.connected || c.broken.is_some() {
                continue;
            }
            // One thing at a time: what is waited for first, or nothing would
            // come of waking for the others.
            let renew = c.fresh.saturating_add(KEYS_LIFE).max(self.renew_at);
            match (&c.asked, &c.sent) {
                (Some((_, when)), _) => at(when.saturating_add(PATIENCE)),
                (None, Some(sent)) => at(sent.when.saturating_add(PATIENCE)),
                (None, None) if c.not_before > now => at(c.not_before),
                (None, None) if c.inside() => at(renew),
                (None, None) => {}
            }
        }
        // Never in the past: what could not be done yet is not asked for in
        // a circle.
        out.wake = wake.map(|w| w.max(now.saturating_add(100)));
        out
    }
}

impl Channel {
    /// Somebody was taken out at the server. What is signed has to say so
    /// ([`takes_out`]); what nobody signed (a device away for 90 days) is the server's
    /// word, as the removal itself is.
    fn owe(&mut self, server: &str, users: Vec<String>, devices: Vec<String>, act: Option<&Act>) {
        let Some(group) = &self.group else {
            return;
        };
        let channel = &group.place.channel;
        let signed = act.is_none_or(|a| {
            let by = a.user.as_deref().unwrap_or_default();
            proto::one_line(&a.id)
                && proto::verify(by, &proto::act_payload(server, &a.id, a.ts, &a.act), &a.sig)
                && users.iter().all(|user| takes_out(a, channel, user))
        });
        if !signed {
            return;
        }
        // Of those who are in, and so never more than there can be.
        let roster = group.roster();
        let users = users.into_iter().filter(|u| roster.has(u));
        self.owed.extend(users.take(MAX_PEOPLE));
        let here: BTreeSet<&String> = roster.devices.values().map(|d| &d.key).collect();
        let devices = devices.into_iter().filter(|d| here.contains(d));
        self.owed_devices.extend(devices.take(MAX_DEVICES));
        self.dirty = true;
    }
}

/// Whether the action `act` takes `user` out of `channel`: they left, were
/// kicked or banned, or are not on the list of who may see it. That list
/// names who stays.
fn takes_out(act: &Act, channel: &str, user: &str) -> bool {
    let Ok(said) = serde_json::from_str::<serde_json::Value>(&act.act) else {
        return false;
    };
    match said["k"].as_str() {
        Some("leave") => act.user.as_deref() == Some(user),
        Some("kick" | "ban") => said["user"] == user,
        Some("acl_set") => {
            let stays = format!("u:{user}");
            said["channel"] == channel
                && said["perm"] == "view"
                && said["subjects"]
                    .as_array()
                    .is_some_and(|list| !list.iter().any(|s| *s == stays))
        }
        _ => false,
    }
}

/// The commit that takes the devices out for which `goes` holds, and off the
/// keepers' list whoever has none left.
fn take_out(roster: &Roster, goes: impl Fn(&Statement) -> bool) -> Option<Wish> {
    let (out, stay): (Vec<_>, Vec<_>) = roster.devices.iter().partition(|(_, d)| goes(d));
    if out.is_empty() {
        return None;
    }
    let still = |keeper: &String| stay.iter().any(|(_, d)| d.user == *keeper);
    let keepers: BTreeSet<String> = roster
        .keepers
        .iter()
        .filter(|k| still(k))
        .cloned()
        .collect();
    Some(Wish {
        add: Vec::new(),
        remove: out.into_iter().map(|(at, _)| *at).collect(),
        keepers: (keepers != roster.keepers).then_some(keepers),
    })
}

fn people(users: &[String]) -> Result<BTreeSet<String>> {
    let all: BTreeSet<String> = users.iter().cloned().collect();
    match !all.is_empty() && all.len() <= MAX_PEOPLE && all.iter().all(|u| rules::is_user(u)) {
        true => Ok(all),
        false => Err(Error::Invalid),
    }
}

fn ask_log(id: &str, c: &mut Channel, at: At, now: i64, out: &mut Out) {
    c.asked = Some((Ask::Log(at), now));
    out.send.push(Request::MlsLog {
        channel: id.to_owned(),
        generation: at.generation,
        epoch: at.epoch,
    });
}

#[allow(clippy::too_many_arguments)]
fn send_commit(
    id: &str,
    c: &mut Channel,
    from: At,
    made: Made,
    group: Option<Member>,
    act: Option<Act>,
    now: i64,
    out: &mut Out,
) {
    // Everything but adding renews this device's keys as well.
    let fresh = made.welcome.is_none();
    c.sent = Some(Sent {
        from,
        hash: hash(&made.commit),
        group,
        saw: c.outside.is_some(),
        act: act.is_some(),
        fresh,
        when: now,
    });
    c.dirty = true;
    out.send.push(Request::MlsCommit {
        channel: id.to_owned(),
        generation: from.generation,
        epoch: from.epoch,
        commit: made.commit.as_slice().into(),
        info: made.info.as_slice().into(),
        welcome: made.welcome.as_deref().map(Bytes64::from),
        act,
    });
}

/// What is stored of the device: itself, its key package, and those before.
type Mine = (Device, Packed, Vec<(i64, Shelf)>);

fn read_device(bytes: &[u8]) -> Option<Mine> {
    let mut from = Reader(bytes);
    if from.num()? != FORM {
        return None;
    }
    let device = Device::read(&mut from)?;
    let package = Packed {
        made: from.num()?.cast_signed(),
        bytes: from.bytes()?.to_vec(),
        shelf: Shelf::read(&mut from)?,
    };
    let old = (0..from.count()?)
        .map(|_| Some((from.num()?.cast_signed(), Shelf::read(&mut from)?)))
        .collect::<Option<_>>()?;
    from.end()?;
    Some((device, package, old))
}

/// The id of a new encrypted channel: 32 hex digits nobody else will pick.
pub fn new_channel() -> Result<String> {
    let mut id = [0u8; proto::ENC_CHANNEL_ID_LEN / 2];
    getrandom::fill(&mut id).map_err(|_| Error::Random)?;
    Ok(hex::encode(id))
}

#[cfg(test)]
mod tests {
    /// A session runs on whatever thread there is.
    #[test]
    fn it_goes_from_thread_to_thread() {
        fn sends<T: Send>() {}
        sends::<super::Machine>();
    }
}
