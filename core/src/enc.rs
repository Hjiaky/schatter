//! Encrypted channels in a session (docs/design/channel-encryption.md): the
//! machine of `mls/` with a connection, a clock and a disk, and what a
//! program is told of it, in words without MLS ([`crate::wire::News`]).
//!
//! A program gives its sessions a [`crate::Devices`] and reads
//! [`crate::State::encrypted`]; it writes, edits and reads history as in any
//! other channel. What is written while a channel is not ready for it waits
//! here, and what the server says came too late is sealed and sent again,
//! without a word to the person. What came of a press is heard as of any
//! action: [`Frame::Acted`] or a [`Frame::Error`] that names it.
//!
//! All of it happens in the task of the session, one step after the other. A
//! step that changes a group is taken on a thread of its own, since it
//! computes and writes to the disk; what it has to send leaves only when
//! that is done.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::time::Duration;

use schatter_mls::machine::{Came, Kind, NotSealed, Opened, Shut as MlsShut, Why};
use schatter_mls::message::{Outer, What as Form};
use schatter_mls::wire::{Act, Frame as Mls, Request as Ask};
use schatter_mls::{At, Change, Event as Told, Machine, Out, Status};
use schatter_proto as proto;
use serde::Serialize;
use serde_json::{Value, json};

use crate::devices::{Devices, Room, Slot};
use crate::dm::{self, Seal};
use crate::identity::Identity;
use crate::session::now_ms;
use crate::wire::{
    Access, Action, Broken, Channel, Encrypted, Ended, Frame, Gadget, Line, Member, Message, News,
    Reader, Ready, Request, Role, Shut, Trouble, What,
};

/// The feature of a server that has them.
pub const FEATURE: &str = "mls";

/// Messages that wait to be sealed, or for the server to say that it has
/// them.
const MAX_UNSENT: usize = 256;
/// Messages kept until their key is here.
const MAX_LATER: usize = 500;
/// A message that came is shown as closed once it waited for so long (ms).
const LATE: i64 = 30_000;
/// How long the server has to say which encrypted channels there are, and
/// how often what waits is tried again.
const PATIENCE: i64 = 30_000;
/// Encrypted channels there may be: see `MAX_CHANNELS` of the machine.
const MAX_CHANNELS: usize = 100;
/// Moderators known by name. Of more, `@all` is taken from keepers alone.
const MAX_MODS: usize = 4096;
/// Unread messages looked at for who calls this person: of one channel, and
/// of all (§6).
const COUNT_ONE: usize = 200;
const COUNT_ALL: usize = 2000;
/// Messages in a page that is asked for to count: what a server gives.
const PAGE: u32 = 50;
/// How long something written waits for the channel's key (ms). What goes out
/// much later than it was written would surprise whoever wrote it.
const UNSENT_PATIENCE: i64 = 120_000;
/// How long a press waits for its commit to be taken (ms).
const PRESS_PATIENCE: i64 = 120_000;
/// How long a page that was asked for to count is waited for (ms).
const COUNT_PATIENCE: i64 = 10_000;
/// Why a device is not to be used any more, as an error says it.
const TAKEN_BACK: (&str, &str) = ("no_device", "This device was taken back.");
const COPIED: (&str, &str) = (
    "device_copied",
    "Another program uses a copy of this device.",
);
/// How often a device begins anew by itself because another program has a copy
/// of it (ms): a server that lies can bring that about.
const RENEW_AGAIN: i64 = 24 * 60 * 60 * 1000;
/// An action is taken for one of now if it is no older than this before the
/// time it is held against: clocks differ.
const SLACK: i64 = 10 * 60 * 1000;

/// What a program asks of its encrypted channels, through a
/// [`crate::Handle`].
#[derive(Debug, Clone)]
pub(crate) enum Wish {
    Say(Unsent),
    /// Makes one.
    Create {
        act: String,
        channel: String,
        name: String,
    },
    LetIn {
        act: String,
        channel: String,
        users: Vec<String>,
    },
    TakeOut {
        act: String,
        channel: String,
        users: Vec<String>,
    },
    Keepers {
        act: String,
        channel: String,
        keepers: Vec<String>,
    },
    Restart {
        act: String,
        channel: String,
        without: Vec<String>,
    },
    Leave {
        act: String,
        channel: String,
    },
    Accept {
        act: String,
        channel: String,
        strangers: Vec<String>,
    },
    Forget {
        channel: String,
    },
    RemoveDevice {
        key: String,
    },
}

impl Wish {
    /// The id and the channel of a press that waits for those before it.
    fn pressed(&self) -> Option<(&str, &str)> {
        match self {
            Wish::LetIn { act, channel, .. }
            | Wish::TakeOut { act, channel, .. }
            | Wish::Leave { act, channel }
            | Wish::Keepers { act, channel, .. } => Some((act, channel)),
            _ => None,
        }
    }
}

/// Something written, until the server has it.
#[derive(Debug, Clone)]
pub(crate) struct Unsent {
    pub id: String,
    pub channel: String,
    pub meta: Option<String>,
    pub text: String,
    pub what: Written,
    /// Where it was sealed and when, once it went out.
    pub sent: Option<(At, i64)>,
    /// When it was written (ms).
    pub since: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Written {
    Message,
    Edit,
    /// Shown for so many seconds.
    Ephemeral(u32),
}

/// A frame whose message does not open yet, as it came.
struct Later {
    frame: Frame,
    /// It was not passed on yet.
    held: bool,
    since: i64,
}

/// What is done once the server says that an action was taken.
enum Then {
    /// Lets go of a channel: this person left it, or deleted it.
    Forget(String),
    /// Of the whole server.
    Leave,
    /// The channel was to be made.
    Made(String),
}

/// A press that needs a commit, until the server has taken that.
struct Press {
    act: String,
    what: Pressed,
    users: Vec<String>,
    since: i64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pressed {
    LetIn,
    TakeOut,
    Keepers,
    Restart,
}

impl Press {
    /// Whether this is what it was for.
    fn is_done(&self, change: &Change) -> bool {
        match self.what {
            Pressed::LetIn => change.added.iter().any(|d| self.users.contains(&d.user)),
            Pressed::TakeOut => change.gone.iter().any(|u| self.users.contains(u)),
            Pressed::Keepers => change.keepers.is_some(),
            Pressed::Restart => change.joined,
        }
    }
}

/// Who is in a channel, to tell what a change of it means.
#[derive(Default)]
struct Known {
    devices: HashSet<String>,
    keepers: BTreeSet<String>,
}

impl Known {
    fn of(people: &[Reader]) -> Self {
        let devices = people.iter().flat_map(|r| &r.devices);
        let keepers = people.iter().filter(|r| r.keeper);
        Self {
            devices: devices.map(|d| d.key.clone()).collect(),
            keepers: keepers.map(|r| r.user.clone()).collect(),
        }
    }

    /// The lines a change is worth, and how things stand after it. `mine`: it
    /// was made by this device, whose own coming back is no news.
    fn lines(&mut self, change: &Change, mine: bool) -> Vec<What> {
        let by = &change.by.user;
        let mut lines = Vec::new();
        if !change.let_in.is_empty() {
            lines.push(What::LetIn {
                by: by.clone(),
                who: change.let_in.clone(),
            });
        }
        // One that lost its state and came back is the same device.
        let came = change
            .added
            .iter()
            .chain((change.joined && !mine).then_some(&change.by));
        for d in came {
            if self.devices.insert(d.key.clone()) && !change.let_in.contains(&d.user) {
                lines.push(What::Device {
                    user: d.user.clone(),
                    kind: d.kind.clone(),
                });
            }
        }
        if !change.gone.is_empty() {
            lines.push(What::TakenOut {
                who: change.gone.clone(),
            });
        }
        for d in &change.removed {
            self.devices.remove(&d.key);
            if !change.gone.contains(&d.user) {
                lines.push(What::DeviceGone {
                    user: d.user.clone(),
                    kind: d.kind.clone(),
                });
            }
        }
        if let Some(keepers) = &change.keepers {
            let now: BTreeSet<String> = keepers.iter().cloned().collect();
            lines.extend(now.difference(&self.keepers).map(|who| What::Keeper {
                by: by.clone(),
                who: who.clone(),
            }));
            let off = self.keepers.difference(&now);
            let off = off.filter(|who| !change.gone.contains(who));
            lines.extend(off.map(|who| What::KeeperGone { who: who.clone() }));
            self.keepers = now;
        }
        lines
    }
}

/// Empties a message that is not to be read here, and says why.
pub(crate) fn close(m: &mut Message, why: Shut) {
    dm::shut(m);
    m.shut = Some(why);
    m.epoch = None;
}

fn shut_of(why: MlsShut) -> Shut {
    match why {
        MlsShut::Form => Shut::Form,
        MlsShut::NoKey => Shut::NoKey,
        MlsShut::Split => Shut::Split,
        MlsShut::Author => Shut::Author,
        MlsShut::Old => Shut::Old,
        MlsShut::Damaged => Shut::Damaged,
    }
}

/// How `act` ends `channel` for `me`, if it is somebody's signed word that it
/// does: that it is deleted, that they are not on its list, or that they left
/// or were put out of the server.
/// That whoever signed it may do so only the server knows.
fn ended_by(server: &str, me: &str, channel: &str, act: &Act) -> Option<Ended> {
    let by = act.user.as_deref().unwrap_or_default();
    let payload = proto::act_payload(server, &act.id, act.ts, &act.act);
    if !proto::valid_id(&act.id)
        || !proto::one_line(&act.act)
        || !(0..=proto::MAX_TIME_MS).contains(&act.ts)
        || !proto::verify(by, &payload, &act.sig)
    {
        return None;
    }
    let by = by.to_owned();
    let out = Ended::TakenOut {
        by: Some(by.clone()),
    };
    match serde_json::from_str(&act.act).ok()? {
        Action::ChannelDelete { id } => (id == channel).then_some(Ended::Deleted { by }),
        Action::Leave => (by == me).then_some(Ended::Left),
        Action::Kick { user, .. } | Action::Ban { user, .. } => (user == me).then_some(out),
        Action::AclSet {
            channel: of,
            perm,
            subjects: Some(subjects),
        } => {
            let on = subjects.iter().any(|s| s.strip_prefix("u:") == Some(me));
            let ends = of == channel && perm == "view" && !on;
            ends.then(|| if by == me { Ended::Left } else { out })
        }
        _ => None,
    }
}

/// The page that is being waited for to count what is unread.
struct Page {
    channel: String,
    asked: i64,
    /// Only what is older than this, if it is not the first.
    before: Option<i64>,
    looked: usize,
    /// Messages that call this person.
    found: Vec<i64>,
}

#[derive(Default)]
struct Row {
    name: String,
    last: i64,
    read: Option<i64>,
}

pub(crate) struct Enc {
    me: Identity,
    server: String,
    devices: Option<Devices>,
    /// Whether the server has the feature.
    served: bool,
    slot: Option<Slot>,
    /// Which session this is to the slot.
    session: u64,
    /// When the server was asked which channels there are, until it says
    /// so (ms).
    hello: Option<i64>,
    /// It has, or is not waited for any more.
    ready: bool,
    wake: Option<i64>,
    /// When what waits is tried again.
    again: i64,

    /// To be sent, and to be told, in this order.
    pub send: VecDeque<Value>,
    pub tell: VecDeque<Frame>,

    /// The channels the server lists.
    listed: HashSet<String>,
    missing: HashSet<String>,
    /// Those this person let go of by a press.
    let_go_of: HashSet<String>,
    /// Who was in each, as far as this device has followed.
    known: HashMap<String, Known>,
    /// What was last told of each.
    told: HashMap<String, Encrypted>,
    own: Vec<Gadget>,
    own_changed: bool,
    rows: HashMap<String, Row>,
    /// Who is on the server's list of a channel, as it last said.
    lists: HashMap<String, Vec<String>>,
    mods: HashSet<String>,

    unsent: VecDeque<Unsent>,
    later: VecDeque<Later>,
    /// Lines that are to be written down.
    new_lines: Vec<(String, Line)>,
    acts: HashMap<String, Then>,
    /// Presses that wait for a channel's list, as the server has it now: it is
    /// signed but for what they are about. And since when.
    asking: HashMap<String, (Wish, i64)>,
    presses: HashMap<String, Press>,
    /// This device was taken back from another one: nothing more is written
    /// with it.
    taken_back: Option<(&'static str, &'static str)>,
    /// Another program has a copy of this device, and this one gives way.
    copied: bool,
    /// The session ends: the device began anew, which takes a new connection.
    pub over: bool,
    /// Presses that wait for the one before them, and since when.
    queue: Vec<(String, Wish, i64)>,
    /// The one that is being tried.
    trying: Option<(Wish, i64)>,

    /// Channels whose unread messages are still to be counted, and those
    /// that were.
    to_count: VecDeque<String>,
    counted: HashSet<String>,
    left: usize,
    page: Option<Page>,
    /// Pages a program asked for, by channel: unanswered, and held back
    /// until the one asked for here has come.
    asked: HashMap<String, usize>,
    held: VecDeque<Request>,
}

impl Enc {
    pub fn new(me: &Identity, server: &str, devices: Option<Devices>, ready: &Ready) -> Self {
        let mut enc = Self {
            me: me.clone(),
            server: server.to_owned(),
            devices,
            served: ready.server.has(FEATURE),
            slot: None,
            session: 0,
            hello: None,
            ready: false,
            wake: None,
            again: i64::MAX,
            send: VecDeque::new(),
            tell: VecDeque::new(),
            listed: HashSet::new(),
            missing: HashSet::new(),
            let_go_of: HashSet::new(),
            known: HashMap::new(),
            told: HashMap::new(),
            own: Vec::new(),
            own_changed: false,
            rows: HashMap::new(),
            lists: HashMap::new(),
            mods: HashSet::new(),
            unsent: VecDeque::new(),
            later: VecDeque::new(),
            new_lines: Vec::new(),
            acts: HashMap::new(),
            asking: HashMap::new(),
            presses: HashMap::new(),
            taken_back: None,
            copied: false,
            over: false,
            queue: Vec::new(),
            trying: None,
            to_count: VecDeque::new(),
            counted: HashSet::new(),
            left: COUNT_ALL,
            page: None,
            asked: HashMap::new(),
            held: VecDeque::new(),
        };
        enc.met(ready);
        enc
    }

    /// Opens what this device has, and says which one it is. A server that
    /// does not have the feature (any more) is asked nothing, and the
    /// channels there were are missing.
    pub async fn start(&mut self) {
        let Some(devices) = self.devices.clone() else {
            return;
        };
        let has = devices.has(&self.server, self.me.id());
        if !self.served && !has {
            return;
        }
        let slot = devices.slot(&self.server, self.me.id());
        let mut place = slot.clone().lock_owned().await;
        place.session = place.session.wrapping_add(1);
        self.session = place.session;
        let (me, server) = (self.me.clone(), self.server.clone());
        let opened = tokio::task::spawn_blocking(move || {
            if place.room.is_none() {
                place.room = Some(devices.open(&me, &server, now_ms())?);
            }
            Ok::<_, Trouble>(())
        })
        .await;
        match opened {
            Ok(Ok(())) => self.slot = Some(slot),
            Ok(Err(why)) => return self.trouble(why),
            Err(_) => return self.trouble(Trouble::Storage),
        }
        let lines = self.with(|room| Ok(room.lines())).await;
        let copied = self
            .with(|room| {
                let key = &room.machine.device().key;
                Ok(room.more.copied.as_ref() == Some(key))
            })
            .await;
        if copied == Some(true) {
            // It says nothing, or the two would take each other's place for
            // ever. What the server lists it does not learn.
            self.ready = true;
            self.look_at_all().await;
            for (channel, line) in lines.unwrap_or_default() {
                self.news(News::Line { channel, line });
            }
            return self.take_back(COPIED);
        }
        let served = self.served;
        self.step(move |machine, now| {
            machine.disconnected();
            let out = match served {
                true => machine.connected(now),
                false => Out::default(),
            };
            ((), out)
        })
        .await;
        match served {
            true => self.hello = Some(now_ms()),
            false => {
                self.ready = true;
                self.all_missing().await;
            }
        }
        self.look_at_all().await;
        // After the channels they stand in.
        for (channel, line) in lines.unwrap_or_default() {
            self.news(News::Line { channel, line });
        }
    }

    /// This device is not to be used any more: its person took it back, or it
    /// was copied. What is written from here on is refused, and so is what
    /// waited.
    fn take_back(&mut self, why: (&'static str, &'static str)) {
        let (code, message) = why;
        self.taken_back = Some(why);
        self.refuse("mls_device", code, message);
        self.refuse_all(code, message);
    }

    /// Two programs cannot be one device. This one begins anew by itself, once
    /// a day; past that it waits for its person, as one that was taken back.
    async fn give_way(&mut self) {
        let now = now_ms();
        let may = self
            .with(move |room| {
                let last = room.more.renewed;
                let may = last.is_none_or(|last| now >= last.saturating_add(RENEW_AGAIN));
                let key = room.machine.device().key.clone();
                room.note(|more| match may {
                    true => more.renewed = Some(now),
                    false => more.copied = Some(key),
                })?;
                Ok(may)
            })
            .await;
        if may == Some(true)
            && let Some(devices) = self.devices.clone()
            && devices.renew(&self.server, self.me.id()).await.is_ok()
        {
            self.slot = None;
            self.over = true;
        } else {
            self.take_back(COPIED);
        }
    }

    fn trouble(&mut self, why: Trouble) {
        self.slot = None;
        self.news(News::Trouble { why });
        self.refuse_all("enc_closed", "This device cannot keep its keys.");
    }

    fn refuse_all(&mut self, code: &str, message: &str) {
        let unsent = std::mem::take(&mut self.unsent).into_iter().map(|u| u.id);
        let presses = self.presses.drain().map(|(_, p)| p.act);
        let queue = std::mem::take(&mut self.queue).into_iter();
        let queue = queue.filter_map(|(_, wish, _)| Some(wish.pressed()?.0.to_owned()));
        let asking = self.asking.drain();
        let asking = asking.filter_map(|(_, (wish, _))| Some(wish.pressed()?.0.to_owned()));
        let all: Vec<String> = unsent.chain(presses).chain(queue).chain(asking).collect();
        for id in all {
            self.refuse(&id, code, message);
        }
    }

    fn news(&mut self, news: News) {
        self.tell.push_back(Frame::Encrypted(Box::new(news)));
    }

    /// Says that what has this id came to nothing, as a server would.
    fn refuse(&mut self, id: &str, code: &str, message: &str) {
        self.tell.push_back(Frame::Error {
            code: code.to_owned(),
            message: message.to_owned(),
            reference: Some(id.to_owned()),
            call: None,
        });
    }

    // ----------------------------------------------------- with the machine

    /// Takes one step with the room, on a thread that may compute and write.
    /// `None`: there is none, or it is another session's by now.
    async fn with<T: Send + 'static>(
        &mut self,
        what: impl FnOnce(&mut Room) -> Result<T, Trouble> + Send + 'static,
    ) -> Option<T> {
        let slot = self.slot.clone()?;
        let mut place = slot.lock_owned().await;
        if place.session != self.session {
            self.slot = None;
            return None;
        }
        let done = tokio::task::spawn_blocking(move || {
            let Some(room) = &mut place.room else {
                return Ok(None);
            };
            let done = what(room);
            if done.is_err() {
                // What is in memory is ahead of the disk: begun again from
                // there, by the next session.
                place.room = None;
            }
            done.map(Some)
        })
        .await;
        match done {
            Ok(Ok(done)) => done,
            Ok(Err(why)) => {
                self.trouble(why);
                None
            }
            Err(_) => {
                self.trouble(Trouble::Storage);
                None
            }
        }
    }

    /// Takes a step of the machine, has it written down, and then sent and
    /// told.
    async fn step<T: Send + 'static>(
        &mut self,
        what: impl FnOnce(&mut Machine, i64) -> (T, Out) + Send + 'static,
    ) -> Option<T> {
        let now = now_ms();
        let (answer, out) = self
            .with(move |room| room.step(|machine| what(machine, now)))
            .await?;
        // What the steps after this one lead to is done in `settle`.
        self.take_in(out).await;
        Some(answer)
    }

    /// Sends and tells what was written down.
    async fn take_in(&mut self, out: Out) {
        self.wake = out.wake;
        for request in &out.send {
            self.push(request);
        }
        for told in out.tell {
            self.say(told);
        }
        let mut lines: BTreeMap<String, Vec<Line>> = BTreeMap::new();
        for (channel, line) in std::mem::take(&mut self.new_lines) {
            lines.entry(channel).or_default().push(line);
        }
        if std::mem::take(&mut self.own_changed) {
            self.tell_devices().await;
        }
        if !lines.is_empty() {
            self.with(move |room| {
                lines
                    .iter()
                    .try_for_each(|(channel, lines)| room.add_lines(channel, lines))
            })
            .await;
        }
    }

    fn push(&mut self, request: &impl Serialize) {
        if let Ok(value) = serde_json::to_value(request) {
            self.send.push_back(value);
        }
    }

    /// What the machine has to tell, for a person.
    fn say(&mut self, told: Told) {
        match told {
            Told::Status { channel, at, .. } => {
                // Sealed under another epoch than there is now and not
                // confirmed: the server did not take it.
                for u in self.unsent.iter_mut().filter(|u| u.channel == channel) {
                    if u.sent.is_some_and(|(sealed, _)| Some(sealed) != at) {
                        u.sent = None;
                    }
                }
                self.again = 0;
            }
            Told::Change {
                channel,
                at,
                change,
            } => {
                let mine = self.own.iter().any(|d| d.here && d.key == change.by.key);
                let known = self.known.entry(channel.clone()).or_default();
                for what in known.lines(&change, mine) {
                    self.line(&channel, Some(at), what);
                }
                if mine
                    && self
                        .presses
                        .get(&channel)
                        .is_some_and(|p| p.is_done(&change))
                    && let Some(press) = self.presses.remove(&channel)
                {
                    self.tell.push_back(Frame::Acted { id: press.act });
                }
            }
            Told::Restarted { channel, at, by } => {
                self.line(&channel, Some(at), What::Restarted { by });
            }
            Told::Missed { channel } => self.line(&channel, None, What::Missed),
            Told::Missing { channel } => {
                self.listed.remove(&channel);
                self.missing.insert(channel);
            }
            Told::NoDevice { channel, users } => {
                let nobody = self
                    .presses
                    .get(&channel)
                    .filter(|p| p.users.iter().all(|u| users.contains(u)))
                    .map(|p| p.act.clone());
                if let Some(act) = nobody {
                    self.presses.remove(&channel);
                    self.news(News::NoDevice { channel, users });
                    self.refuse(&act, "enc_no_device", "No device can be let in.");
                    return;
                }
                self.news(News::NoDevice { channel, users });
            }
            Told::Bad { channel, user, by } => self.line(&channel, None, What::Bad { user, by }),
            Told::Copied => self.copied = true,
            Told::Device { device, gone } => {
                self.own.retain(|d| d.key != device.key);
                if !gone && self.own.len() < 64 {
                    self.own.push(Gadget {
                        here: false,
                        seen: None,
                        key: device.key,
                        kind: device.kind,
                        ts: device.ts,
                    });
                }
                self.own_changed = true;
            }
        }
    }

    fn line(&mut self, channel: &str, epoch: Option<At>, what: What) {
        let line = Line {
            at: now_ms(),
            after: 0,
            epoch,
            what,
        };
        self.new_lines.push((channel.to_owned(), line.clone()));
        self.news(News::Line {
            channel: channel.to_owned(),
            line,
        });
    }

    /// What follows from a step: how the channels stand, what opens now, what
    /// can go out, what is unread. `channel`: the one it was about, or all.
    async fn settle(&mut self, channel: Option<&str>) {
        // Each round seals or opens something, and a channel says only what
        // changed: this comes to rest by itself. The bound is for a flaw.
        for _ in 0..8 {
            match channel {
                Some(channel) => self.look_at(channel.to_owned()).await,
                None => self.look_at_all().await,
            }
            if self.again > now_ms() {
                break;
            }
            self.again = i64::MAX;
            self.open_later().await;
            self.send_unsent().await;
        }
        self.count_on();
    }

    async fn look_at_all(&mut self) {
        let Some(mut all) = self
            .with(|room| {
                Ok(room
                    .machine
                    .channels()
                    .map(str::to_owned)
                    .collect::<Vec<_>>())
            })
            .await
        else {
            return;
        };
        // Of those that were forgotten something was told as well.
        all.extend(self.told.keys().cloned());
        all.sort_unstable();
        all.dedup();
        for channel in all {
            self.look_at(channel).await;
        }
    }

    /// Says how a channel stands, if that changed.
    async fn look_at(&mut self, channel: String) {
        if !proto::is_enc_channel(&channel) {
            return;
        }
        let row = self.rows.get(&channel).map(|r| r.name.clone());
        let listed = self.listed.contains(&channel);
        let id = channel.clone();
        let seen = self
            .with(move |room| {
                let status = room.machine.status(&id);
                let readers = room.machine.readers(&id);
                let me = room.machine.device().clone();
                let repair = match status.is_some() {
                    true => room.machine.restart_with(&id, &[]).unwrap_or_default(),
                    false => Vec::new(),
                };
                let now = now_ms();
                room.note(|more| match &status {
                    Some(status) => {
                        if let Some(name) = row {
                            more.names.insert(id.clone(), name);
                        }
                        // Since when, anew for whoever was let in again.
                        if matches!(status, Status::Closed) {
                            more.since.remove(&id);
                        } else if listed {
                            more.since.entry(id.clone()).or_insert(now);
                            more.making.remove(&id);
                        }
                    }
                    None => {
                        more.names.remove(&id);
                        more.since.remove(&id);
                        more.making.remove(&id);
                        more.ended.remove(&id);
                    }
                })?;
                let name = room.more.names.get(&id).cloned();
                let ended = room.more.ended.get(&id).map(|(_, why)| why.clone());
                let from = room.machine.reads_from(&id);
                let name = name.unwrap_or_default();
                Ok((status, readers, me, repair, name, ended, from))
            })
            .await;
        let Some((status, readers, me, repair, name, ended, reads_from)) = seen else {
            return;
        };
        if status.is_none() {
            self.missing.remove(&channel);
            if !listed && !self.told.contains_key(&channel) {
                return;
            }
        }
        let missing = self.missing.contains(&channel);
        let access = match status {
            None => Access::Closed {
                why: self.let_go_of.contains(&channel).then_some(Ended::Left),
            },
            Some(Status::Closed) => Access::Closed {
                why: ended.or(Some(Ended::TakenOut { by: None })),
            },
            Some(Status::Waiting { keeper }) => Access::Waiting { keeper },
            // The server has not said yet where it stands, or hides it.
            Some(Status::Open) if !listed => Access::Waiting { keeper: false },
            Some(Status::Open) => Access::Open,
            Some(Status::Unproven { strangers }) => Access::Unproven { strangers },
            Some(Status::Broken { why }) => Access::Broken {
                why: match why {
                    Why::SetBack => Broken::SetBack,
                    Why::Rules => Broken::Rules,
                    Why::Split => Broken::Split,
                    Why::Full => Broken::Full,
                },
            },
        };
        let (roster, code) = readers.unzip();
        let mut people: Vec<Reader> = Vec::new();
        if let Some(roster) = &roster {
            people = roster
                .people()
                .into_iter()
                .map(|user| Reader {
                    user: user.to_owned(),
                    keeper: roster.keepers.contains(user),
                    devices: roster
                        .devices
                        .values()
                        .filter(|d| d.user == user)
                        .map(|d| Gadget {
                            key: d.key.clone(),
                            kind: d.kind.clone(),
                            ts: d.ts,
                            here: d.key == me.key,
                            seen: None,
                        })
                        .collect(),
                })
                .collect();
        }
        if !people.is_empty() {
            self.known.insert(channel.clone(), Known::of(&people));
        }
        let waiting = match (&roster, self.lists.get(&channel)) {
            (Some(roster), Some(list)) => {
                let off = list.iter().filter(|u| !roster.has(u));
                off.cloned().collect()
            }
            _ => Vec::new(),
        };
        let now = Encrypted {
            channel: channel.clone(),
            name,
            access,
            missing,
            keeper: people.iter().any(|r| r.keeper && r.user == me.user),
            readers: people,
            code: code.unwrap_or_default(),
            waiting,
            repair,
            reads_from,
        };
        if self.told.get(&channel) != Some(&now) {
            if now.access == Access::Open && self.counted.insert(channel.clone()) {
                self.to_count.push_back(channel.clone());
            }
            self.told.insert(channel, now.clone());
            self.news(News::Channel(now));
        }
    }

    /// The server lists nothing any more, or says nothing of them.
    async fn all_missing(&mut self) {
        let all = self
            .with(|room| {
                let machine = &room.machine;
                let there = machine
                    .channels()
                    .filter(|c| machine.status(c) != Some(Status::Closed));
                let there = there.filter(|c| !room.more.making.contains(*c));
                Ok(there.map(str::to_owned).collect::<Vec<_>>())
            })
            .await;
        for channel in all.unwrap_or_default() {
            if !self.listed.contains(&channel) {
                self.missing.insert(channel);
            }
        }
    }

    // ------------------------------------------------------- what comes in

    /// Notes what a `ready` says of whoever is there and what was read.
    fn met(&mut self, ready: &Ready) {
        self.mods.clear();
        for member in ready.members.iter().chain([&ready.me]) {
            self.member(member);
        }
        for channel in &ready.channels {
            self.row(channel);
        }
    }

    fn member(&mut self, member: &Member) {
        // A role nobody knows is none, and ranks below all.
        if member.role < Role::Mod || member.gone {
            self.mods.remove(&member.id);
        } else if self.mods.len() < MAX_MODS {
            self.mods.insert(member.id.clone());
        }
    }

    fn row(&mut self, channel: &Channel) {
        let room = self.rows.len() < MAX_CHANNELS || self.rows.contains_key(&channel.id);
        if proto::is_enc_channel(&channel.id) && room {
            let row = self.rows.entry(channel.id.clone()).or_default();
            row.name.clone_from(&channel.name);
            row.last = channel.last_seq;
            row.read = row.read.max(channel.read_seq);
        }
    }

    /// A frame of the server's, checked: gives it back as it is to be passed
    /// on, if it is.
    pub async fn heard(&mut self, mut frame: Frame) -> Option<Frame> {
        match &mut frame {
            Frame::Mls { .. } => {
                if let Frame::Mls { frame, seen } = frame {
                    self.mls(*frame, &seen).await;
                }
                return None;
            }
            Frame::MlsGone { channel, act } => {
                if proto::is_enc_channel(channel) {
                    self.gone(&std::mem::take(channel), act.take()).await;
                }
                return None;
            }
            Frame::Ready(ready) => {
                self.met(ready);
                let here: HashSet<&str> = ready.channels.iter().map(|c| c.id.as_str()).collect();
                let gone = self.listed.iter().filter(|c| !here.contains(c.as_str()));
                let gone: Vec<String> = gone.cloned().collect();
                for channel in gone {
                    self.listed.remove(&channel);
                    self.missing.insert(channel.clone());
                    self.look_at(channel).await;
                }
            }
            Frame::Member { member } => self.member(member),
            Frame::Channel { channel } => {
                self.row(channel);
                if self.told.contains_key(&channel.id) {
                    self.look_at(channel.id.clone()).await;
                }
            }
            Frame::ChannelDeleted { id } if proto::is_enc_channel(id) => {
                self.gone(&id.clone(), None).await;
            }
            Frame::Read { channel, seq } => self.read(channel, *seq),
            Frame::Acl { channel, lists } if proto::is_enc_channel(channel) => {
                if self.lists.len() < MAX_CHANNELS || self.lists.contains_key(channel) {
                    let people = lists.get("view").into_iter().flatten();
                    let people = people.filter_map(|s| s.strip_prefix("u:"));
                    let people = people.filter(|u| proto::is_hex(u, 64));
                    let people = people.take(schatter_mls::rules::MAX_PEOPLE);
                    let list: Vec<String> = people.map(str::to_owned).collect();
                    self.lists.insert(channel.clone(), list.clone());
                    self.look_at(channel.clone()).await;
                    let channel = channel.clone();
                    if let Some((wish, since)) = self.asking.remove(&channel) {
                        self.with_list(wish, since, list).await;
                        self.settle(Some(&channel)).await;
                        self.next_presses(&channel).await;
                    }
                }
            }
            Frame::Message { m } if proto::is_enc_channel(&m.channel) => {
                // By its own signature: the server cannot make believe that it
                // has what is still to be sent.
                if m.verified && m.author == self.me.id() {
                    let id = &m.id;
                    self.unsent
                        .retain(|u| u.what != Written::Message || u.id != *id);
                }
                let came = m.clone();
                if !self.open_message(m, true, true).await {
                    self.keep(Frame::Message { m: came }, true);
                    return None;
                }
            }
            Frame::History {
                channel, messages, ..
            }
            | Frame::Messages {
                channel, messages, ..
            } if proto::is_enc_channel(channel) => {
                let mut wait = Vec::new();
                let place = channel.clone();
                // None of them belongs to another channel.
                messages.retain(|m| m.channel == place);
                let came = messages.clone();
                for (n, m) in messages.iter_mut().enumerate() {
                    if n >= crate::session::MAX_CHECKED {
                        close(m, Shut::Damaged);
                    } else if !self.open_message(m, false, false).await
                        && let Some(m) = came.get(n)
                    {
                        wait.push(m.clone());
                    }
                }
                if let Frame::History { more, .. } = &frame {
                    let more = *more;
                    if self.page.as_ref().is_some_and(|p| p.channel == place) {
                        let Frame::History { messages, .. } = frame else {
                            return None;
                        };
                        self.counted_page(&messages, more);
                        return None;
                    }
                    if let Some(n) = self.asked.get_mut(&place) {
                        *n = n.saturating_sub(1);
                    }
                }
                for m in wait {
                    self.keep(Frame::Message { m }, false);
                }
            }
            Frame::Edited {
                channel, id, edit, ..
            } if proto::is_enc_channel(channel) => {
                let (id, ts) = (id.clone(), edit.ts);
                self.unsent.retain(|u| {
                    u.what != Written::Edit
                        || u.id != id
                        || u.sent.is_none_or(|(_, sent)| sent != ts)
                });
                if !self.open_edit(&mut frame, true).await {
                    self.keep(frame, true);
                    return None;
                }
            }
            Frame::Eph { e } if proto::is_enc_channel(&e.channel) => {
                if !self.open_ephemeral(&mut frame).await {
                    self.keep(frame, true);
                    return None;
                }
            }
            Frame::EphSent { id, .. } => {
                self.unsent.retain(|u| u.id != *id);
            }
            Frame::Deleted { channel, id, .. } => {
                let (channel, id) = (channel.clone(), id.clone());
                self.later.retain(|l| {
                    !matches!(&l.frame, Frame::Message { m } if m.channel == channel && m.id == id)
                });
            }
            Frame::Purged { user, .. } => {
                let user = user.clone();
                self.later
                    .retain(|l| !matches!(&l.frame, Frame::Message { m } if m.author == user));
            }
            Frame::Acted { id } => {
                if let Some(then) = self.acts.remove(id) {
                    self.acted(then).await;
                }
            }
            Frame::Error { .. } => return self.refused(frame).await,
            _ => {}
        }
        self.count_on();
        Some(frame)
    }

    async fn mls(&mut self, frame: Mls, seen: &[(String, i64)]) {
        let mut about = None;
        match &frame {
            Mls::MlsReady { devices, channels } => {
                self.hello = None;
                self.ready = true;
                let said: HashSet<String> = channels
                    .iter()
                    .filter(|c| proto::is_enc_channel(&c.channel))
                    .take(MAX_CHANNELS)
                    .map(|c| c.channel.clone())
                    .collect();
                self.missing.retain(|c| !said.contains(c));
                self.listed = said;
                self.devices_are(devices, seen).await;
            }
            Mls::MlsState(head) => {
                if !proto::is_enc_channel(&head.channel)
                    || (self.listed.len() >= MAX_CHANNELS && !self.listed.contains(&head.channel))
                {
                    return;
                }
                self.listed.insert(head.channel.clone());
                self.missing.remove(&head.channel);
                about = Some(head.channel.clone());
            }
            Mls::MlsPackages { channel, .. }
            | Mls::MlsGroup { channel, .. }
            | Mls::MlsLog { channel, .. }
            | Mls::MlsCommit { channel, .. }
            | Mls::MlsWelcome { channel, .. }
            | Mls::MlsDue { channel, .. }
            | Mls::MlsStale { channel, .. }
            | Mls::MlsRestart { channel, .. }
            | Mls::MlsBad { channel, .. } => {
                if !self.listed.contains(channel) {
                    return;
                }
                about = Some(channel.clone());
            }
            Mls::MlsDevice { device, gone } => {
                let here = self.own.iter().find(|d| d.here);
                if *gone && here.is_some_and(|d| d.key == device.device.key) {
                    self.take_back(TAKEN_BACK);
                }
            }
        }
        let whole = matches!(frame, Mls::MlsReady { .. });
        self.step(move |machine, now| ((), machine.take(frame, now)))
            .await;
        if std::mem::take(&mut self.copied) {
            return self.give_way().await;
        }
        if whole {
            self.half_made().await;
            self.again = 0;
        }
        self.settle(about.as_deref()).await;
        if let Some(channel) = about {
            self.next_presses(&channel).await;
        }
    }

    /// Channels this device was to make, and the server does not have: what
    /// went out before the last connection ended came to nothing.
    async fn half_made(&mut self) {
        let making = self.with(|room| Ok(room.more.making.clone())).await;
        let under_way: HashSet<String> = self
            .acts
            .values()
            .filter_map(|then| match then {
                Then::Made(channel) => Some(channel.clone()),
                _ => None,
            })
            .collect();
        for channel in making.unwrap_or_default() {
            if !self.listed.contains(&channel) && !under_way.contains(&channel) {
                self.forget(channel).await;
            }
        }
    }

    /// One's own devices, as the server lists them: those whose statement
    /// holds.
    async fn devices_are(&mut self, devices: &[schatter_mls::wire::Own], seen: &[(String, i64)]) {
        let (me, server) = (self.me.id().to_owned(), self.server.clone());
        let theirs: Vec<_> = devices
            .iter()
            .map(|d| d.device.clone())
            .filter(|d| d.user == me && d.holds(&server))
            .collect();
        let seen: HashMap<String, i64> = seen.iter().cloned().collect();
        let told = self
            .with(move |room| {
                let here = room.machine.device().clone();
                let mut all: Vec<Gadget> = vec![Gadget {
                    key: here.key.clone(),
                    kind: here.kind,
                    ts: here.ts,
                    here: true,
                    seen: None,
                }];
                for d in theirs {
                    if all.iter().all(|a| a.key != d.key) {
                        all.push(Gadget {
                            seen: seen.get(&d.key).copied(),
                            key: d.key,
                            kind: d.kind,
                            ts: d.ts,
                            here: false,
                        });
                    }
                }
                Ok(all)
            })
            .await;
        if let Some(all) = told {
            self.own = all;
            self.tell_devices().await;
        }
    }

    /// Says which devices this person has, and which of them they were not
    /// told of yet: each once, also if the server loses it meanwhile.
    async fn tell_devices(&mut self) {
        let devices = self.own.clone();
        let all: Vec<(String, bool)> = devices.iter().map(|d| (d.key.clone(), d.here)).collect();
        let new = self
            .with(move |room| {
                // The first time all there are were there before this one.
                let first = room.more.devices.is_empty();
                let told = &room.more.devices;
                let new = all.iter().filter(|(key, _)| !told.contains(key));
                let (here, new): (Vec<_>, Vec<_>) = new.cloned().partition(|(_, here)| *here);
                let keys = |of: &[(String, bool)]| -> Vec<String> {
                    of.iter().map(|(key, _)| key.clone()).collect()
                };
                let (here, new) = (keys(&here), keys(&new));
                room.note(|more| more.tell_of(here.into_iter().chain(new.clone())))?;
                Ok(if first { Vec::new() } else { new })
            })
            .await;
        if let Some(new) = new {
            self.news(News::Devices { devices, new });
        }
    }

    /// The server says that an encrypted channel is gone. Believed where a
    /// signed action says so.
    async fn gone(&mut self, id: &str, act: Option<Act>) {
        self.listed.remove(id);
        self.rows.remove(id);
        self.lists.remove(id);
        let mine = self
            .acts
            .iter()
            .any(|(_, then)| matches!(then, Then::Forget(channel) if channel == id));
        if mine {
            // By this person's own press: nothing of it is kept.
            self.acts
                .retain(|_, then| !matches!(then, Then::Forget(channel) if channel == id));
            return self.let_go(id.to_owned()).await;
        }
        let channel = id.to_owned();
        let (me, server) = (self.me.id().to_owned(), self.server.clone());
        let signed = self
            .with(move |room| {
                // One from before this person came in is no answer: every
                // list of then lacks them.
                let since = room.more.since.get(&channel).copied();
                let since = since.unwrap_or(0).saturating_sub(SLACK);
                // One that ended already is not missing.
                let status = room.machine.status(&channel);
                let there = status.is_some_and(|s| s != Status::Closed);
                let last = room.more.ended.get(&channel).map(|(ts, _)| *ts);
                let known = room.machine.status(&channel).is_some();
                let act = act.filter(|a| known && a.ts >= since && Some(a.ts) > last);
                let how = act.and_then(|a| Some((a.ts, ended_by(&server, &me, &channel, &a)?)));
                let signed = how.is_some();
                if let Some(how) = how {
                    room.note(|more| {
                        more.ended.insert(channel.clone(), how);
                    })?;
                }
                Ok(there.then_some(signed))
            })
            .await
            .flatten();
        let channel = id.to_owned();
        match signed {
            None => {}
            Some(true) => {
                self.missing.remove(&channel);
                self.step(move |machine, now| ((), machine.ended(&channel, now)))
                    .await;
            }
            Some(false) => {
                self.missing.insert(channel);
            }
        }
        self.look_at(id.to_owned()).await;
    }

    async fn acted(&mut self, then: Then) {
        match then {
            Then::Made(_) => {}
            Then::Forget(channel) => self.let_go(channel).await,
            Then::Leave => {
                self.slot = None;
                self.told.clear();
                if let Some(devices) = &self.devices {
                    let _ = devices.forget(&self.server, self.me.id()).await;
                }
            }
        }
    }

    /// By this person's own press.
    async fn let_go(&mut self, channel: String) {
        self.let_go_of.insert(channel.clone());
        self.forget(channel).await;
    }

    async fn forget(&mut self, channel: String) {
        self.missing.remove(&channel);
        self.listed.remove(&channel);
        let id = channel.clone();
        self.step(move |machine, now| ((), machine.forget(&id, now)))
            .await;
        self.look_at(channel.clone()).await;
        self.told.remove(&channel);
        self.known.remove(&channel);
        self.counted.remove(&channel);
    }

    /// An `error`: of a commit, of a message, of an action, or of a page that
    /// was asked for here.
    async fn refused(&mut self, mut frame: Frame) -> Option<Frame> {
        let Frame::Error {
            code, reference, ..
        } = &mut frame
        else {
            return Some(frame);
        };
        let Some(id) = reference.clone() else {
            if code == "rate_limited" && self.page.is_some() {
                self.stop_counting();
                return None;
            }
            return Some(frame);
        };
        if proto::is_enc_channel(&id) {
            if let Some(press) = self.presses.remove(&id) {
                *reference = Some(press.act);
            }
            let channel = id.clone();
            self.step(move |machine, now| ((), machine.refused(&channel, now)))
                .await;
            self.look_at(id).await;
            return Some(frame);
        }
        if id == "mls_device" && code == "no_device" {
            self.take_back(TAKEN_BACK);
            return None;
        }
        // Of what goes on between the groups and the server a person hears
        // nothing. That a device is one too many they do.
        if id.starts_with("mls_") && !id.starts_with("mls_device") {
            return None;
        }
        if let Some(at) = self.unsent.iter().position(|u| u.id == id) {
            if code == "mls_stale" {
                return None;
            }
            self.unsent.remove(at);
        }
        if let Some(Then::Made(channel)) = self.acts.remove(&id) {
            self.forget(channel).await;
        }
        Some(frame)
    }

    // ------------------------------------------------------------- opening

    /// Opens what came in a channel. False: its key is still to come, and
    /// what there is of it is shut. `new`: it is of now. `call`: whoever it
    /// calls by `@here` is here.
    async fn open_message(&mut self, m: &mut Message, new: bool, call: bool) -> bool {
        m.ping = false;
        let came = Came {
            channel: &m.channel,
            author: &m.author,
            id: &m.id,
            meta: m.meta.as_deref().unwrap_or_default(),
            content: &m.content,
            kind: match m.edit {
                None => Kind::Message,
                Some(_) => Kind::Edit,
            },
            new: new && m.edit.is_none(),
        };
        let mine = m.verified && m.author == self.me.id();
        let opened = match &self.slot {
            None => Opened::Shut {
                why: MlsShut::NoKey,
            },
            Some(slot) => {
                let mut place = slot.lock().await;
                match &mut place.room {
                    None => Opened::Shut {
                        why: MlsShut::NoKey,
                    },
                    Some(room) => {
                        let opened = room.machine.open_message(came);
                        if let Opened::Open { written, .. } = &opened
                            && mine
                        {
                            room.written.note(&m.id, *written);
                        }
                        opened
                    }
                }
            }
        };
        match opened {
            Opened::Open {
                text,
                meta,
                written,
                at: _,
            } => {
                let (meta, calls) = self.calls(&m.channel, &m.author, meta, call);
                m.content = text;
                m.meta = meta;
                m.seal = Seal::Open;
                m.shut = None;
                m.epoch = Some(written);
                m.ping = calls && m.verified && m.author != self.me.id();
                true
            }
            Opened::Later => {
                close(m, Shut::Wait);
                false
            }
            Opened::Shut { why } => {
                let outer = m.meta.as_deref().and_then(Outer::read);
                close(m, shut_of(why));
                if why == MlsShut::NoKey {
                    m.epoch = outer.map(|o| o.of.unwrap_or(o.at));
                }
                true
            }
        }
    }

    /// Whether a message calls this person, and its `meta` without a call to
    /// all from somebody who may not make one: the server cannot look.
    fn calls(
        &self,
        channel: &str,
        author: &str,
        meta: Option<String>,
        here: bool,
    ) -> (Option<String>, bool) {
        let Some(mut map) = meta.as_deref().and_then(schatter_mls::seal::object) else {
            return (meta, false);
        };
        let may = self.mods.contains(author)
            || self
                .told
                .get(channel)
                .is_some_and(|c| c.readers.iter().any(|r| r.keeper && r.user == author));
        let mut meta = meta;
        if !may {
            let all = map.remove("all").is_some();
            if map.remove("here").is_some() || all {
                meta = schatter_mls::seal::meta_of(map.clone());
            }
        }
        let is = |key: &str| map.get(key) == Some(&Value::Bool(true));
        let named = map
            .get("at")
            .and_then(Value::as_array)
            .is_some_and(|at| at.iter().any(|id| id == self.me.id()));
        let calls = named || is("all") || (here && is("here"));
        (meta, calls)
    }

    /// Opens an edit. Its frame does not say who wrote the message: whoever
    /// of those in the channel it opens as. False: its key is still to come.
    async fn open_edit(&mut self, frame: &mut Frame, new: bool) -> bool {
        let Frame::Edited {
            channel,
            id,
            content,
            meta,
            opened,
            ..
        } = frame
        else {
            return true;
        };
        *opened = None;
        let mut found = None;
        if let Some(slot) = &self.slot {
            let place = slot.lock().await;
            let Some(room) = &place.room else {
                return true;
            };
            let roster = room.machine.readers(channel).map(|(roster, _)| roster);
            let people = match &roster {
                Some(roster) => roster.people().into_iter().collect(),
                None => vec![self.me.id()],
            };
            for author in people {
                let came = Came {
                    channel,
                    author,
                    id,
                    meta: meta.as_deref().unwrap_or_default(),
                    content,
                    kind: Kind::Edit,
                    new,
                };
                match room.machine.open_message(came) {
                    Opened::Open { text, meta, .. } => {
                        found = Some((author.to_owned(), text, meta));
                        break;
                    }
                    Opened::Later => return false,
                    Opened::Shut { .. } => {}
                }
            }
        }
        if let Some((author, content, meta)) = found {
            let (meta, _) = self.calls(channel, &author, meta, false);
            *opened = Some(dm::Opened {
                author,
                content,
                meta,
            });
        }
        true
    }

    async fn open_ephemeral(&mut self, frame: &mut Frame) -> bool {
        let Frame::Eph { e } = frame else { return true };
        let came = Came {
            channel: &e.channel,
            author: &e.author,
            id: &e.id,
            meta: e.meta.as_deref().unwrap_or_default(),
            content: &e.content,
            kind: Kind::Ephemeral,
            new: true,
        };
        let opened = match &self.slot {
            None => None,
            Some(slot) => {
                let place = slot.lock().await;
                let room = place.room.as_ref();
                room.map(|room| room.machine.open_message(came))
            }
        };
        match opened {
            Some(Opened::Later) => return false,
            // No files go with one here yet, and nothing else is in a `meta`
            // of its kind.
            Some(Opened::Open { text, .. }) => {
                e.content = text;
                e.seal = Seal::Open;
            }
            _ => {
                e.content = String::new();
                e.seal = Seal::Shut;
            }
        }
        e.meta = None;
        true
    }

    /// Keeps a frame until its key is here. Past the bound the oldest is
    /// passed on as it is: closed.
    fn keep(&mut self, frame: Frame, held: bool) {
        // Shown as closed already, and asked for a second time.
        if !held && let Frame::Message { m } = &frame {
            let id = m.id.clone();
            self.later
                .retain(|l| l.held || !matches!(&l.frame, Frame::Message { m } if m.id == id));
        }
        self.later.push_back(Later {
            frame,
            held,
            since: now_ms(),
        });
        if self.later.len() > MAX_LATER
            && let Some(old) = self.later.pop_front()
        {
            self.give_up(old, Shut::NoKey);
        }
    }

    /// Passes on what does not open, closed.
    fn give_up(&mut self, later: Later, why: Shut) {
        match later.frame {
            Frame::Message { mut m } => {
                close(&mut m, why);
                if later.held {
                    self.tell.push_back(Frame::Message { m });
                } else if why != Shut::Wait {
                    self.news(News::Opened {
                        channel: m.channel.clone(),
                        messages: vec![m],
                    });
                }
            }
            edited @ Frame::Edited { .. } => self.tell.push_back(edited),
            // An ephemeral message that nobody can read is nothing.
            _ => {}
        }
    }

    /// Opens what its key has come for.
    async fn open_later(&mut self) {
        let now = now_ms();
        let mut done: HashMap<String, Vec<Message>> = HashMap::new();
        for mut later in std::mem::take(&mut self.later) {
            // It was of now when it came: that an epoch went by since is no
            // mark against it.
            match &mut later.frame {
                Frame::Message { m } => {
                    let mut opened = m.clone();
                    if !self.open_message(&mut opened, false, later.held).await {
                        self.later.push_back(later);
                    } else if later.held {
                        self.tell.push_back(Frame::Message { m: opened });
                    } else {
                        done.entry(opened.channel.clone()).or_default().push(opened);
                    }
                }
                Frame::Edited { .. } => match self.open_edit(&mut later.frame, false).await {
                    true => self.tell.push_back(later.frame),
                    false => self.later.push_back(later),
                },
                Frame::Eph { e } => {
                    if !crate::ephemeral::fresh(e, now) {
                        continue;
                    }
                    match self.open_ephemeral(&mut later.frame).await {
                        true => self.tell.push_back(later.frame),
                        false => self.later.push_back(later),
                    }
                }
                _ => {}
            }
        }
        for (channel, messages) in done {
            self.news(News::Opened { channel, messages });
        }
    }

    /// Messages that came and have waited long: shown closed meanwhile.
    fn show_late(&mut self, now: i64) {
        for n in 0..self.later.len() {
            if let Some(later) = self.later.get_mut(n)
                && later.held
                && now >= later.since.saturating_add(LATE)
                && let Frame::Message { m } = &later.frame
            {
                later.held = false;
                let mut m = m.clone();
                close(&mut m, Shut::Wait);
                self.tell.push_back(Frame::Message { m });
            }
        }
    }

    // ------------------------------------------------------------- writing

    /// What a program wants. Presses of one channel are done one after the
    /// other.
    pub async fn wish(&mut self, wish: Wish) {
        if let Some((_, channel)) = wish.pressed() {
            let channel = channel.to_owned();
            // What it does is worked out from who is in by then.
            let busy = self.is_busy(&channel);
            if busy && self.queue.len() < MAX_UNSENT {
                self.queue.push((channel, wish, now_ms()));
                return;
            }
        }
        self.try_wish(wish, now_ms()).await;
    }

    fn is_busy(&self, channel: &str) -> bool {
        self.presses.contains_key(channel)
            || self.asking.contains_key(channel)
            || self.queue.iter().any(|(of, ..)| of == channel)
    }

    /// Goes on with the presses that waited for a channel.
    async fn next_presses(&mut self, channel: &str) {
        let all = std::mem::take(&mut self.queue);
        let (now, later) = all.into_iter().partition(|(of, ..)| of == channel);
        self.queue = later;
        let now: Vec<_> = now;
        for (of, wish, since) in now {
            match self.is_busy(&of) {
                true => self.queue.push((of, wish, since)),
                false => self.try_wish(wish, since).await,
            }
        }
    }

    async fn try_wish(&mut self, wish: Wish, since: i64) {
        let id = match &wish {
            Wish::Say(unsent) => Some(&unsent.id),
            Wish::Create { act, .. } | Wish::Restart { act, .. } => Some(act),
            _ => None,
        };
        if let Some((code, message)) = self.taken_back
            && let Some(id) = id.map(String::as_str).or(wish.pressed().map(|p| p.0))
        {
            let id = id.to_owned();
            return self.refuse(&id, code, message);
        }
        if let Some((act, channel)) = wish.pressed() {
            let told = self.told.get(channel).map(|c| &c.access);
            let leaves = matches!(wish, Wish::Leave { .. });
            if !leaves && matches!(told, Some(Access::Unproven { .. })) {
                let act = act.to_owned();
                return self.refuse(&act, "enc_not_now", "Look at who is new first.");
            }
        }
        self.trying = wish.pressed().is_some().then(|| (wish.clone(), since));
        let about = match wish {
            Wish::Say(unsent) => {
                // Said again under the same id: once is enough.
                self.unsent
                    .retain(|u| u.id != unsent.id || u.what != unsent.what);
                if self.unsent.len() >= MAX_UNSENT {
                    return self.refuse(&unsent.id, "enc_closed", "Too many messages wait.");
                }
                let channel = unsent.channel.clone();
                self.unsent.push_back(unsent);
                self.send_unsent().await;
                channel
            }
            Wish::Create { act, channel, name } => {
                self.create(act, channel.clone(), name).await;
                channel
            }
            Wish::LetIn { .. } | Wish::TakeOut { .. } | Wish::Leave { .. } => {
                return self.ask_list(wish, since);
            }
            Wish::Keepers {
                act,
                channel,
                keepers,
            } => {
                let id = channel.clone();
                let list = keepers.clone();
                self.press(
                    act,
                    &channel,
                    Pressed::Keepers,
                    keepers,
                    move |machine, now| machine.name_keepers(&id, &list, now),
                )
                .await;
                channel
            }
            Wish::Restart {
                act,
                channel,
                without,
            } => {
                self.restart(act, channel.clone(), without).await;
                channel
            }
            Wish::Accept {
                act,
                channel,
                strangers,
            } => {
                self.look_at(channel.clone()).await;
                let now = self.told.get(&channel).map(|c| &c.access);
                let all = match now {
                    Some(Access::Unproven { strangers: now }) => {
                        now.iter().all(|u| strangers.contains(u))
                    }
                    _ => false,
                };
                if !all {
                    return self.refuse(&act, "enc_not_now", "Somebody else is new as well.");
                }
                let id = channel.clone();
                let done = self
                    .step(
                        move |machine, now| match machine.accept(&id, &strangers, now) {
                            Ok(out) => (true, out),
                            Err(_) => (false, Out::default()),
                        },
                    )
                    .await;
                match done {
                    Some(false) => {
                        self.refuse(&act, "enc_not_now", "Somebody else is new as well.")
                    }
                    Some(true) => self.tell.push_back(Frame::Acted { id: act }),
                    None => self.refuse(&act, "enc_closed", "This device cannot keep that."),
                }
                channel
            }
            Wish::Forget { channel } => return self.let_go(channel).await,
            Wish::RemoveDevice { key } => {
                let ts = now_ms();
                let sig = self
                    .me
                    .sign(&proto::device_del_payload(&self.server, &key, ts));
                return self.push(&Ask::MlsDeviceDel { key, ts, sig });
            }
        };
        self.settle(Some(&about)).await;
    }

    /// Asks for the list a press changes.
    fn ask_list(&mut self, wish: Wish, since: i64) {
        let Some((act, channel)) = wish.pressed() else {
            return;
        };
        let (act, channel) = (act.to_owned(), channel.to_owned());
        let me = self.me.id();
        let told = self.told.get(&channel);
        let may = match &wish {
            Wish::LetIn { .. } => told.is_some_and(|c| c.keeper),
            // Nobody can take themselves out of a group: that is to leave.
            Wish::TakeOut { users, .. } => {
                told.is_some_and(|c| c.keeper) && !users.iter().any(|u| u == me)
            }
            _ => told.is_some_and(|c| !c.readers.is_empty()),
        };
        if !may {
            return self.refuse(&act, "enc_not_now", "That is not possible as things stand.");
        }
        self.push(&Request::AclGet {
            channel: channel.clone(),
        });
        self.asking.insert(channel, (wish, since));
    }

    /// The list a press waited for is here. It is signed but for what the
    /// press is about, and not at all where it lacks somebody who is in: that
    /// would take them out with this person's signature.
    async fn with_list(&mut self, wish: Wish, since: i64, mut list: Vec<String>) {
        let (act, channel, users, come) = match &wish {
            Wish::LetIn {
                act,
                channel,
                users,
            } => (act, channel, users.clone(), true),
            Wish::TakeOut {
                act,
                channel,
                users,
            } => (act, channel, users.clone(), false),
            Wish::Leave { act, channel } => (act, channel, vec![self.me.id().to_owned()], false),
            _ => return,
        };
        let (act, channel) = (act.clone(), channel.clone());
        let readers = self.told.get(&channel).map_or(&[][..], |c| &c.readers);
        let goes = |user: &String| !come && users.contains(user);
        let whole = readers
            .iter()
            .all(|r| goes(&r.user) || list.contains(&r.user));
        if readers.is_empty() || !whole {
            return self.refuse(&act, "enc_not_now", "Try again in a moment.");
        }
        let inside = |user: &String| readers.iter().any(|r| r.user == *user);
        let only_list = users.iter().all(|u| inside(u) == come);
        if come {
            list.extend(users.iter().cloned());
        } else {
            list.retain(|u| !users.contains(u));
        }
        let signed = self.sign_list(&act, &channel, &list);
        if matches!(wish, Wish::Leave { .. }) {
            self.acts.insert(act, Then::Forget(channel));
            return self.send_act(signed, None);
        }
        // Where nobody in the group changes, the list alone.
        if only_list {
            return self.send_act(signed, None);
        }
        let (id, people) = (channel.clone(), users.clone());
        let what = match come {
            true => Pressed::LetIn,
            false => Pressed::TakeOut,
        };
        self.trying = Some((wish, since));
        self.press(act, &channel, what, users, move |machine, now| match come {
            true => machine.let_in(&id, &people, signed, now),
            false => machine.take_out(&id, &people, signed, now),
        })
        .await;
    }

    /// The signed action that makes the server's list what it is to be.
    fn sign_list(&self, id: &str, channel: &str, people: &[String]) -> Act {
        let mut subjects: Vec<String> = people.iter().map(|u| format!("u:{u}")).collect();
        subjects.sort_unstable();
        subjects.dedup();
        let act = Action::AclSet {
            channel: channel.to_owned(),
            perm: "view".to_owned(),
            subjects: Some(subjects),
        };
        self.sign_act(id, serde_json::to_string(&act).unwrap_or_default())
    }

    fn sign_act(&self, id: &str, act: String) -> Act {
        let ts = now_ms();
        let sig = self
            .me
            .sign(&proto::act_payload(&self.server, id, ts, &act));
        Act {
            user: None,
            id: id.to_owned(),
            ts,
            act,
            sig,
        }
    }

    /// An action by itself, with what goes beside it in the frame.
    fn send_act(&mut self, act: Act, state: Option<&schatter_mls::wire::State>) {
        let mut frame = json!({
            "t": "act", "id": act.id, "ts": act.ts, "act": act.act, "sig": act.sig,
        });
        if let (Value::Object(map), Some(state)) = (&mut frame, state) {
            map.insert("state".into(), json!(state));
        }
        self.send.push_back(frame);
    }

    async fn create(&mut self, act: String, channel: String, name: String) {
        let id = channel.clone();
        let made = self
            .with(move |room| {
                room.note(|more| {
                    more.making.insert(id.clone());
                    more.names.insert(id.clone(), name.clone());
                })?;
                let (state, out) = room.step(|machine| match machine.create(&id, now_ms()) {
                    Ok((state, out)) => (Some(state), out),
                    Err(_) => (None, Out::default()),
                })?;
                Ok((state, out, name))
            })
            .await;
        let Some((Some(state), out, name)) = made else {
            return self.refuse(&act, "enc_closed", "No channel can be made here.");
        };
        self.take_in(out).await;
        let Ok(hash) = schatter_mls::Founding::hash(&state) else {
            return self.refuse(&act, "enc_closed", "No channel can be made here.");
        };
        let text = json!({
            "k": "channel_create", "name": name, "kind": "text", "enc": proto::CHANNEL_ENC,
            "id": channel, "state": hash,
        });
        let signed = self.sign_act(&act, text.to_string());
        self.acts.insert(act, Then::Made(channel));
        self.send_act(signed, Some(&state));
    }

    async fn restart(&mut self, act: String, channel: String, without: Vec<String>) {
        let (id, but) = (channel.clone(), without.clone());
        let stay = self
            .with(move |room| Ok(room.machine.restart_with(&id, &but)))
            .await
            .flatten();
        let Some(mut stay) = stay else {
            return self.refuse(&act, "enc_not_now", "Only a keeper can do that.");
        };
        stay.push(self.me.id().to_owned());
        let signed = self.sign_list(&act, &channel, &stay);
        let id = channel.clone();
        self.press(
            act,
            &channel,
            Pressed::Restart,
            Vec::new(),
            move |machine, now| machine.restart(&id, &without, Some(signed), now),
        )
        .await;
    }

    async fn press(
        &mut self,
        act: String,
        channel: &str,
        what: Pressed,
        users: Vec<String>,
        press: impl FnOnce(&mut Machine, i64) -> schatter_mls::Result<Out> + Send + 'static,
    ) {
        let before = self.presses.insert(
            channel.to_owned(),
            Press {
                act: act.clone(),
                what,
                users,
                since: now_ms(),
            },
        );
        let done = self
            .step(move |machine, now| match press(machine, now) {
                Ok(out) => (true, out),
                Err(_) => (false, Out::default()),
            })
            .await;
        if done != Some(true) {
            // Where the disk failed, all that waited was answered with that.
            if !self.presses.contains_key(channel) {
                return;
            }
            match before {
                Some(before) => self.presses.insert(channel.to_owned(), before),
                None => self.presses.remove(channel),
            };
            // A keeper in an open channel is refused for one reason: the
            // group is still at work on the press before.
            let told = self.told.get(channel);
            let can = told.is_some_and(|c| c.keeper && c.access == Access::Open);
            let can = can && self.slot.is_some();
            if let Some((wish, since)) = self.trying.take()
                && can
                && now_ms() < since.saturating_add(PRESS_PATIENCE)
            {
                self.queue.push((channel.to_owned(), wish, since));
                return;
            }
            self.refuse(&act, "enc_not_now", "That is not possible as things stand.");
        } else if let Some(before) = before {
            self.refuse(&before.act, "enc_not_now", "Another press took its place.");
        }
    }

    /// Seals and sends what waits, in its order.
    async fn send_unsent(&mut self) {
        let mut waits: HashSet<String> = HashSet::new();
        for mut u in std::mem::take(&mut self.unsent) {
            let late = u.since.saturating_add(UNSENT_PATIENCE) <= now_ms();
            if u.sent.is_some() || late || waits.contains(&u.channel) {
                self.unsent.push_back(u);
                continue;
            }
            if self.slot.is_none() || self.missing.contains(&u.channel) {
                self.refuse(
                    &u.id,
                    "enc_closed",
                    "This channel cannot be written in now.",
                );
                continue;
            }
            if !self.listed.contains(&u.channel) && !self.ready {
                self.unsent.push_back(u);
                continue;
            }
            let un = u.clone();
            let now = now_ms();
            let sealed = self
                .with(move |room| {
                    let what = match un.what {
                        Written::Message => Form::Message,
                        Written::Ephemeral(_) => Form::Ephemeral,
                        Written::Edit => match room.written.get(&un.id) {
                            Some(of) => Form::Edit { of },
                            None => return Ok((Err(NotSealed::NoKey), Out::default())),
                        },
                    };
                    room.step(|machine| {
                        let meta = un.meta.as_deref();
                        machine.seal(&un.channel, what, &un.id, meta, &un.text, now)
                    })
                })
                .await;
            let Some((sealed, out)) = sealed else {
                self.refuse(
                    &u.id,
                    "enc_closed",
                    "This channel cannot be written in now.",
                );
                continue;
            };
            let later = self.again;
            self.take_in(out).await;
            match sealed {
                Ok(sealed) => {
                    let at = Outer::read(&sealed.meta).map(|o| o.at);
                    let Some(at) = at else { continue };
                    u.sent = Some((at, now));
                    let request = self.request(&u, sealed.meta, sealed.content, now);
                    self.push(&request);
                    self.unsent.push_back(u);
                }
                Err(NotSealed::Wait) => {
                    // Those after it wait behind it. Tried again when the
                    // channel says something, or after a while.
                    waits.insert(u.channel.clone());
                    self.again = later.min(now.saturating_add(PATIENCE));
                    self.unsent.push_back(u);
                }
                Err(why) => {
                    let (code, message) = match why {
                        NotSealed::NoKey => (
                            "enc_no_key",
                            "This device cannot edit this message: it was written before it was here.",
                        ),
                        NotSealed::Invalid => ("enc_invalid", "This cannot be sent here."),
                        _ => ("enc_closed", "This channel cannot be written in now."),
                    };
                    self.refuse(&u.id, code, message);
                }
            }
        }
    }

    fn request(&self, u: &Unsent, meta: String, content: String, ts: i64) -> Request {
        let (server, channel, id) = (&self.server, u.channel.clone(), u.id.clone());
        match u.what {
            Written::Message => {
                let payload = proto::message_payload_v2(server, &channel, &id, ts, &meta, &content);
                Request::Send {
                    sig: self.me.sign(&payload),
                    meta: Some(meta),
                    channel,
                    id,
                    ts,
                    content,
                }
            }
            Written::Edit => {
                let payload = proto::edit_payload(server, &channel, &id, ts, &meta, &content);
                Request::Edit {
                    sig: self.me.sign(&payload),
                    meta: Some(meta),
                    channel,
                    id,
                    ts,
                    content,
                }
            }
            Written::Ephemeral(ttl) => {
                let payload =
                    proto::ephemeral_payload(server, &channel, &id, ts, ttl, &meta, &content);
                Request::Eph {
                    sig: self.me.sign(&payload),
                    meta: Some(meta),
                    channel,
                    id,
                    ts,
                    ttl,
                    content,
                }
            }
        }
    }

    // ------------------------------------------------- what a program sends

    /// Looks at a request of the program's own as it leaves. `None`: it is
    /// kept until a page that was asked for here has come, or the two
    /// answers could not be told apart.
    pub fn leaving(&mut self, request: Request) -> Option<Request> {
        match &request {
            Request::History { channel, .. } if proto::is_enc_channel(channel) => {
                if self.page.as_ref().is_some_and(|p| p.channel == *channel)
                    && self.held.len() < MAX_UNSENT
                {
                    self.held.push_back(request);
                    return None;
                }
                let room = self.asked.len() < MAX_CHANNELS || self.asked.contains_key(channel);
                if room {
                    let n = self.asked.entry(channel.clone()).or_default();
                    *n = n.saturating_add(1);
                }
            }
            Request::Read { channel, seq } => self.read(channel, *seq),
            Request::Act { id, act, .. } if self.acts.len() < MAX_UNSENT => {
                let then = match serde_json::from_str(act) {
                    Ok(Action::Leave) => Some(Then::Leave),
                    Ok(Action::ChannelDelete { id }) if proto::is_enc_channel(&id) => {
                        Some(Then::Forget(id))
                    }
                    _ => None,
                };
                if let Some(then) = then {
                    self.acts.insert(id.clone(), then);
                }
            }
            _ => {}
        }
        Some(request)
    }

    // ------------------------------------------------------------ counting

    fn read(&mut self, channel: &str, seq: i64) {
        if let Some(row) = self.rows.get_mut(channel) {
            row.read = row.read.max(Some(seq));
        }
    }

    /// Asks for the next page to count what is unread, one at a time.
    fn count_on(&mut self) {
        if self.page.is_some() {
            return;
        }
        for _ in 0..self.to_count.len() {
            let Some(channel) = self.to_count.pop_front() else {
                return;
            };
            if self.asked.get(&channel).is_some_and(|n| *n > 0) {
                // The program reads there just now: its answer first.
                self.to_count.push_back(channel);
                continue;
            }
            let Some(row) = self.rows.get(&channel) else {
                continue;
            };
            // One never read counts as read, as everywhere.
            if row.read.is_none_or(|read| read >= row.last) {
                continue;
            }
            if self.left == 0 {
                self.news(News::Unread {
                    channel,
                    mentions: 0,
                    more: true,
                });
                continue;
            }
            self.ask_page(Page {
                channel,
                asked: 0,
                before: None,
                looked: 0,
                found: Vec::new(),
            });
            return;
        }
    }

    fn ask_page(&mut self, page: Page) {
        self.push(&Request::History {
            channel: page.channel.clone(),
            before: page.before,
            after: None,
            around: None,
            limit: Some(PAGE),
        });
        self.page = Some(Page {
            asked: now_ms(),
            ..page
        });
    }

    fn counted_page(&mut self, messages: &[Message], more: bool) {
        let Some(mut page) = self.page.take() else {
            return;
        };
        let row = self.rows.get(&page.channel);
        let (last, read) = row.map_or((0, 0), |r| (r.last, r.read.unwrap_or(0)));
        let unread = messages.iter().filter(|m| m.seq > read && m.seq <= last);
        for m in unread {
            page.looked = page.looked.saturating_add(1);
            self.left = self.left.saturating_sub(1);
            if m.ping && !page.found.contains(&m.seq) {
                page.found.push(m.seq);
            }
        }
        let oldest = messages.iter().map(|m| m.seq).min();
        // Each page has to lead further back, or this would go on for ever.
        let on = oldest.filter(|o| {
            more && o.saturating_sub(1) > read && page.before.is_none_or(|before| *o < before)
        });
        match on {
            Some(oldest) if page.looked < COUNT_ONE && self.left > 0 => {
                page.before = Some(oldest);
                self.ask_page(page);
                return;
            }
            _ => self.page_done(page, on.is_some()),
        }
        self.release();
    }

    fn page_done(&mut self, page: Page, more: bool) {
        // What was read meanwhile does not count.
        let read = self.rows.get(&page.channel).and_then(|r| r.read);
        let found = page.found.iter().filter(|seq| Some(**seq) > read).count();
        let mentions = u32::try_from(found).unwrap_or(u32::MAX);
        if mentions > 0 || more {
            self.news(News::Unread {
                channel: page.channel,
                mentions,
                more,
            });
        }
    }

    /// The server does not give what is asked for: it is not asked again.
    fn stop_counting(&mut self) {
        self.to_count.clear();
        if let Some(page) = self.page.take() {
            self.page_done(page, true);
        }
        self.release();
    }

    /// Lets go what a program asked for meanwhile.
    fn release(&mut self) {
        for request in std::mem::take(&mut self.held) {
            if let Some(request) = self.leaving(request) {
                self.push(&request);
            }
        }
    }

    // ---------------------------------------------------------------- time

    /// How long until there is something to do by itself.
    pub fn rest(&self) -> Option<Duration> {
        let slot = self.slot.is_some();
        let late = self.later.iter().filter(|l| l.held).map(|l| l.since);
        let asking = self.asking.values().map(|(_, since)| *since);
        let unsent = self.unsent.iter().filter(|u| u.sent.is_none());
        let pressed = self.presses.values().map(|p| p.since).chain(asking);
        let pressed = pressed.chain(self.queue.iter().map(|(.., since)| *since));
        let next = [
            self.wake.filter(|_| slot),
            self.hello.map(|at| at.saturating_add(PATIENCE)),
            (self.again != i64::MAX).then_some(self.again),
            self.page
                .as_ref()
                .map(|p| p.asked.saturating_add(COUNT_PATIENCE)),
            late.min().map(|at| at.saturating_add(LATE)),
            pressed.min().map(|at| at.saturating_add(PRESS_PATIENCE)),
            unsent
                .map(|u| u.since)
                .min()
                .map(|at| at.saturating_add(UNSENT_PATIENCE)),
        ];
        let next = next.into_iter().flatten().min()?;
        let wait = next.saturating_sub(now_ms()).max(0);
        Some(Duration::from_millis(u64::try_from(wait).unwrap_or(0)))
    }

    pub async fn tick(&mut self) {
        let now = now_ms();
        if self
            .hello
            .is_some_and(|at| now >= at.saturating_add(PATIENCE))
        {
            // It lists the feature and says nothing of the channels.
            self.hello = None;
            self.ready = true;
            self.again = 0;
            self.all_missing().await;
        }
        // Before anything is sealed: not one that is too late goes out now.
        let late = |u: &Unsent| u.sent.is_none() && now >= u.since.saturating_add(UNSENT_PATIENCE);
        let (late, wait) = std::mem::take(&mut self.unsent).into_iter().partition(late);
        self.unsent = wait;
        let late: VecDeque<Unsent> = late;
        for u in late {
            self.refuse(
                &u.id,
                "enc_late",
                "This channel did not finish changing its keys.",
            );
        }
        let old: Vec<String> = self
            .presses
            .iter()
            .filter(|(_, p)| now >= p.since.saturating_add(PRESS_PATIENCE))
            .map(|(channel, _)| channel.clone())
            .collect();
        let patience = |since: i64| now >= since.saturating_add(PRESS_PATIENCE);
        let late = self.asking.extract_if(|_, (_, since)| patience(*since));
        let mut waited: Vec<Wish> = late.map(|(_, (wish, _))| wish).collect();
        let late = self.queue.extract_if(.., |(.., since)| patience(*since));
        waited.extend(late.map(|(_, wish, _)| wish));
        for wish in waited {
            if let Some((act, _)) = wish.pressed() {
                self.refuse(act, "enc_not_now", "The server did not take it.");
            }
        }
        for channel in old {
            if let Some(press) = self.presses.remove(&channel) {
                self.refuse(&press.act, "enc_not_now", "The server did not take it.");
            }
        }
        if self
            .page
            .as_ref()
            .is_some_and(|p| now >= p.asked.saturating_add(COUNT_PATIENCE))
        {
            self.stop_counting();
        }
        self.show_late(now);
        if self.wake.is_some_and(|at| now >= at) {
            self.wake = None;
            self.step(|machine, now| ((), machine.tick(now))).await;
        }
        self.settle(None).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(channel: &str, seq: i64) -> Message {
        let m = json!({"seq": seq, "id": format!("msg{seq:017}"), "channel": channel,
            "author": "ab".repeat(32), "content": "", "ts": 1, "at": 1, "sig": ""});
        serde_json::from_value(m).unwrap()
    }

    /// What is waited for has an end: a server that lists the feature and
    /// says nothing of the channels hides them, a message whose key does not
    /// come is shown closed, and of those that wait only so many are kept.
    #[tokio::test]
    async fn waiting_has_an_end() {
        let me = Identity::generate("x").unwrap();
        let dir = std::env::temp_dir().join(format!("schatter-enc-{}", crate::new_id().unwrap()));
        let devices = Devices::new("native", &dir, None);
        let server = "5e".repeat(32);
        let ready = json!({"me": {"id": me.id(), "name": "x", "role": "member"},
            "server": {"id": server, "name": "S", "features": [FEATURE]}});
        let ready: Ready = serde_json::from_value(ready).unwrap();
        let c = "ab".repeat(16);
        let mut enc = Enc::new(&me, &server, Some(devices.clone()), &ready);
        enc.start().await;
        assert_eq!(enc.send.len(), 1, "it says which device it is");
        let id = c.clone();
        enc.step(move |machine, now| {
            let (_, out) = machine.create(&id, now).unwrap();
            ((), out)
        })
        .await;
        enc.tell.clear();
        assert!(enc.rest().unwrap() > Duration::from_secs(20));
        let old = now_ms() - PATIENCE;
        enc.hello = Some(old);
        enc.unsent.push_back(Unsent {
            id: "msg00000000000000001".into(),
            channel: c.clone(),
            meta: None,
            text: "x".into(),
            what: Written::Message,
            sent: None,
            since: now_ms(),
        });
        assert_eq!(enc.rest(), Some(Duration::ZERO));
        enc.tick().await;
        assert!(enc.told[&c].missing);
        let refused = |f: &Frame| matches!(f, Frame::Error { code, .. } if code == "enc_closed");
        assert!(enc.tell.iter().any(refused) && enc.unsent.is_empty());

        enc.tell.clear();
        for seq in 0..MAX_LATER as i64 + 3 {
            enc.keep(
                Frame::Message {
                    m: message(&c, seq),
                },
                true,
            );
        }
        assert_eq!((enc.later.len(), enc.tell.len()), (MAX_LATER, 3));
        enc.tell.clear();
        enc.later.truncate(1);
        enc.later[0].since = old;
        enc.show_late(now_ms());
        let Some(Frame::Message { m }) = enc.tell.pop_front() else {
            panic!("not shown")
        };
        assert_eq!((m.seal, m.shut), (Seal::Shut, Some(Shut::Wait)));
        // Once, and its key may still come.
        enc.show_late(now_ms());
        assert!(enc.tell.is_empty() && enc.later.len() == 1);

        // Something written waits for its key, and not for ever: also if that
        // came at the last moment.
        enc.slot = None;
        enc.tell.clear();
        enc.ready = false;
        enc.missing.clear();
        for (n, since) in [now_ms() - UNSENT_PATIENCE, now_ms()]
            .into_iter()
            .enumerate()
        {
            enc.unsent.push_back(Unsent {
                id: format!("msg{n:017}"),
                channel: c.clone(),
                meta: None,
                text: "x".into(),
                what: Written::Message,
                sent: None,
                since,
            });
        }
        enc.unsent[1].sent = Some((
            At {
                generation: 1,
                epoch: 1,
            },
            1,
        ));
        enc.send_unsent().await;
        assert!(enc.unsent.len() == 2 && enc.tell.is_empty());
        enc.tick().await;
        let late = |f: &Frame| matches!(f, Frame::Error { code, .. } if code == "enc_late");
        assert_eq!(enc.tell.iter().filter(|f| late(f)).count(), 1);
        assert_eq!(
            enc.unsent.len(),
            1,
            "one that went out is the server's to answer"
        );
        // Nor is a press waited for without end, or a page.
        enc.presses.insert(
            c.clone(),
            Press {
                act: "act".into(),
                what: Pressed::LetIn,
                users: Vec::new(),
                since: now_ms() - PRESS_PATIENCE,
            },
        );
        enc.ask_page(Page {
            channel: c,
            asked: 0,
            before: None,
            looked: 0,
            found: Vec::new(),
        });
        enc.page.as_mut().unwrap().asked = now_ms() - COUNT_PATIENCE;
        enc.tick().await;
        assert!(enc.presses.is_empty() && enc.page.is_none());
        drop(enc);
        devices.forget(&server, me.id()).await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
