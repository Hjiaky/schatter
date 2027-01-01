//! What a client knows about one server: who is there, which channels,
//! who is in voice, and the messages it has seen. Built from `ready` and
//! kept up by applying every frame that follows.
//!
//! It holds no more than the server could make it hold in one frame, plus
//! a bounded log per channel: every count has an end, every text and list
//! the bounds of [`crate::wire`], and what is held of logs, members and
//! voice a budget in bytes. It believes the server only as far as
//! signatures go: an edit is checked against the author of the message it
//! edits, here, where that author is known.

use std::collections::{BTreeMap, HashMap, HashSet};

use schatter_proto::is_enc_channel;

use crate::dm::Seal;
use crate::verify;
use crate::wire::{
    Access, Broken, Channel, ChannelKind, Dm, Encrypted, FileRef, Frame, Gadget, Group, Line,
    MAX_GROUPS, Member, Message, News, ReactionCount, Ready, ServerInfo, Shut, VoiceState,
};
pub use crate::wire::{MAX_EMOJI, MAX_REACTIONS};

/// Messages kept per channel. Older ones are dropped and can be asked for
/// again with `history`.
pub const MAX_LOG: usize = 2000;

/// Channels whose messages are kept at once, as the web client keeps them
/// (`LOGS_MAX`): opening another lets go of the log of the one opened
/// longest ago, and a message for a channel that has no log is kept only
/// while there is room for one. A channel opened again asks for its
/// newest messages again.
pub const MAX_LOGS: usize = 24;

/// The most people, channels and conversations kept. A `ready` is bounded
/// by the size of a frame; these keep a server from growing the state
/// beyond that one frame at a time. They are far above what a server has
/// (500 channels, 50 people in a voice channel).
pub const MAX_MEMBERS: usize = 200_000;
pub const MAX_CHANNELS: usize = 2_000;
pub const MAX_DMS: usize = 10_000;

/// fix-07: bytes held, as [`Message`], [`Member`] and [`VoiceState`] are
/// weighed here. A log holds at most [`MAX_LOG_BYTES`], and all logs
/// together [`MAX_LOGS_BYTES`]; past either, the oldest messages go, as
/// past [`MAX_LOG`]. An honest log of 2000 messages of the longest a server
/// takes is about 40 MB; most are a hundredth of that.
pub const MAX_LOG_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_LOGS_BYTES: usize = 256 * 1024 * 1024;
/// Bytes of members, and of who is in voice. One past it is not taken in,
/// as one past [`MAX_MEMBERS`] is not.
pub const MAX_MEMBERS_BYTES: usize = 128 * 1024 * 1024;
pub const MAX_VOICE_BYTES: usize = 64 * 1024 * 1024;
/// Removals a log remembers ([`Log::removed`]).
pub const MAX_REMOVED: usize = 64;
/// Lines kept of an encrypted channel, the last ones ([`State::lines`]).
pub const MAX_LINES: usize = 200;

/// What a frame changed, so that only that is drawn again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Changed {
    /// Everything: the server sent `ready` again.
    pub all: bool,
    pub server: bool,
    pub members: bool,
    pub channels: bool,
    pub voice: bool,
    /// The log of one or more channels.
    pub messages: bool,
}

impl Changed {
    pub fn any(self) -> bool {
        self != Self::default()
    }
}

/// The messages of one channel that are known, oldest first.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Log {
    pub messages: Vec<Message>,
    /// Whether the server has older messages than the oldest here.
    pub more_before: bool,
    /// Whether the server has newer messages than the newest here: after a
    /// jump, or once scrolling back has let the newest go. Messages that
    /// arrive meanwhile are not put in, which would leave a gap unseen.
    pub more_after: bool,
    /// Whether a page of history was ever taken in.
    pub loaded: bool,
    /// The last messages taken out of this log by `deleted` or `purged`,
    /// oldest first, at most [`MAX_REMOVED`]: whether a removal was signed
    /// is for a client to show. Every removal is applied, signed or not: a
    /// server can withhold a message anyway.
    pub removed: Vec<Removed>,
    /// Bytes of the messages, as [`weigh`] counts them.
    bytes: usize,
}

/// A message taken out of a log, and whether the one named as taking it
/// out signed that. Only a `deleted` its author or a moderator signed is
/// `signed`; a `purged` never is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removed {
    pub id: String,
    pub seq: i64,
    pub author: String,
    /// Who the server says took it out: for a `purged`, nobody it names.
    pub by: Option<String>,
    pub signed: bool,
}

/// What is known of an encrypted channel beside what every channel has.
#[derive(Debug, Clone, PartialEq)]
struct Kept {
    is: Encrypted,
    lines: Vec<Line>,
    /// More unread messages than were looked at for who they call.
    more: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct State {
    pub me: Member,
    pub server: ServerInfo,
    pub channels: Vec<Channel>,
    pub members: BTreeMap<String, Member>,
    pub groups: Vec<Group>,
    pub dms: Vec<Dm>,
    /// What the next `ready` does not take off the list ([`State::hold`]).
    held: HashSet<String>,
    /// Who is in which voice channel, by user.
    pub voice: BTreeMap<String, VoiceState>,
    pub file_key: String,
    /// Which conversations are sealed ([`State::seals`]).
    seals: Option<crate::dm::Seals>,
    /// The encrypted channels this device has to do with, as the session
    /// says: no more than it keeps.
    encrypted: BTreeMap<String, Kept>,
    /// This person's own devices on this server, this one among them.
    pub devices: Vec<Gadget>,
    logs: HashMap<String, Log>,
    /// The channels whose logs were opened ([`State::use_log`]) or paged,
    /// the longest ago first; only channels that have a log.
    log_use: Vec<String>,
    /// Names of people who wrote here and are no longer members.
    former: HashMap<String, String>,
    /// Which of them were bots.
    former_bots: HashSet<String>,
    /// Bytes of `members` and of `voice`, as weighed here.
    members_bytes: usize,
    voice_bytes: usize,
}

impl State {
    pub fn new(ready: Ready) -> Self {
        let mut state = Self {
            me: ready.me.clone(),
            server: ready.server.clone(),
            channels: Vec::new(),
            members: BTreeMap::new(),
            groups: Vec::new(),
            dms: Vec::new(),
            held: HashSet::new(),
            voice: BTreeMap::new(),
            file_key: String::new(),
            seals: None,
            encrypted: BTreeMap::new(),
            devices: Vec::new(),
            logs: HashMap::new(),
            log_use: Vec::new(),
            former: HashMap::new(),
            former_bots: HashSet::new(),
            members_bytes: 0,
            voice_bytes: 0,
        };
        state.ready(ready);
        state
    }

    /// Conversations that stay in the list after the next `ready` whether or
    /// not it names them, for an application that still has something to say
    /// in there: a message that did not get through is shown nowhere else.
    pub fn hold(&mut self, conversations: impl IntoIterator<Item = String>) {
        self.held = conversations.into_iter().collect();
    }

    /// Takes in a `ready`: everything is as it says. Logs of channels that
    /// are still there are kept.
    /// Each channel and conversation is taken once, the first time it is
    /// listed; what does not fit the bounds of [`crate::wire`] not at all.
    fn ready(&mut self, ready: Ready) {
        let was_guest = self.is_guest();
        self.seals = ready.seals;
        self.me = ready.me;
        self.me.dm_key = None;
        self.server = ready.server;
        let mut seen = HashSet::new();
        // The first `ready` of a connection cannot name the encrypted ones
        // yet: they stay until the session says what became of them.
        let encrypted = &self.encrypted;
        let before = std::mem::take(&mut self.channels);
        // Who is called there the server cannot count: a later `ready` of the
        // same connection leaves that as it was. The first one does not name
        // them, and after it the session counts anew.
        let mut listed = ready.channels;
        for c in listed.iter_mut().filter(|c| is_enc_channel(&c.id)) {
            let held = before.iter().find(|b| b.id == c.id);
            c.mentions = held.map_or(0, |held| held.mentions);
        }
        let stay = before
            .into_iter()
            .filter(|c| encrypted.get(&c.id).is_some_and(|e| is_there(&e.is)))
            .map(|c| Channel { mentions: 0, ..c });
        self.channels = listed
            .into_iter()
            .chain(stay)
            .filter(|c| c.fits() && seen.insert(c.id.clone()))
            .take(MAX_CHANNELS)
            .collect();
        self.channels
            .sort_by(|a, b| (a.position, &a.id).cmp(&(b.position, &b.id)));
        self.members.clear();
        self.members_bytes = 0;
        for m in ready.members {
            if self.members.len() >= MAX_MEMBERS {
                break;
            }
            self.put_member(m);
        }
        self.groups = ready.groups;
        self.groups.retain(Group::fits);
        self.groups.truncate(MAX_GROUPS);
        let mut seen = HashSet::new();
        // A conversation just opened has nothing in it yet, and a server
        // lists only those that have: it stays for as long as its other
        // person does. So does one that is held.
        let held = std::mem::take(&mut self.held);
        let opened = std::mem::take(&mut self.dms).into_iter().filter(|d| {
            held.contains(&d.channel) || (d.last_seq == 0 && self.members.contains_key(&d.peer))
        });
        self.dms = ready
            .dms
            .into_iter()
            .chain(opened)
            .filter(|d| d.fits() && seen.insert(d.channel.clone()))
            .take(MAX_DMS)
            .collect();
        self.voice.clear();
        self.voice_bytes = 0;
        for v in ready.voice {
            if self.voice.len() >= MAX_MEMBERS {
                break;
            }
            self.put_voice(v);
        }
        self.file_key = ready.file_key;
        let known: HashSet<&str> = self
            .channels
            .iter()
            .map(|c| c.id.as_str())
            .chain(self.dms.iter().map(|d| d.channel.as_str()))
            .collect();
        self.logs.retain(|id, _| known.contains(id.as_str()));
        self.guest_changed(was_guest);
    }

    /// Whether whoever this is, is a guest here ([`ServerInfo::is_guest`]).
    pub fn is_guest(&self) -> bool {
        self.server.is_guest(self.me.role)
    }

    /// Whoever stopped being a guest sees older messages than before, and
    /// whoever became one fewer: what is held of the channels says neither
    /// ("nothing older" is no longer true), so it goes and is read again.
    /// Conversations are the same to a guest and stay. Says whether any
    /// of it went.
    fn guest_changed(&mut self, was_guest: bool) -> bool {
        if was_guest == self.is_guest() {
            return false;
        }
        let dms: HashSet<&str> = self.dms.iter().map(|d| d.channel.as_str()).collect();
        let held = self.logs.len();
        self.logs.retain(|id, _| dms.contains(id.as_str()));
        self.logs.len() != held
    }

    /// Takes in a member, or one again, within [`MAX_MEMBERS_BYTES`].
    fn put_member(&mut self, mut member: Member) {
        if !member.fits() {
            return;
        }
        // For the session, which has read it.
        member.dm_key = None;
        let old = self.members.get(&member.id).map_or(0, weigh_member);
        let bytes = self.members_bytes - old + weigh_member(&member);
        if bytes <= MAX_MEMBERS_BYTES {
            self.members_bytes = bytes;
            self.members.insert(member.id.clone(), member);
        }
    }

    fn take_member(&mut self, id: &str) -> Option<Member> {
        let old = self.members.remove(id)?;
        self.members_bytes -= weigh_member(&old);
        Some(old)
    }

    /// Takes in who is in voice, or again, within [`MAX_VOICE_BYTES`].
    fn put_voice(&mut self, mut state: VoiceState) {
        if state.channel.is_none() || !state.fits() {
            return;
        }
        // Whoever hands this frames may not be a session: a title that
        // cannot be is not kept.
        state.mend();
        let old = self.voice.get(&state.user).map_or(0, weigh_voice);
        let bytes = self.voice_bytes - old + weigh_voice(&state);
        if bytes <= MAX_VOICE_BYTES {
            self.voice_bytes = bytes;
            self.voice.insert(state.user.clone(), state);
        }
    }

    fn take_voice(&mut self, user: &str) -> bool {
        match self.voice.remove(user) {
            Some(old) => {
                self.voice_bytes -= weigh_voice(&old);
                true
            }
            None => false,
        }
    }

    pub fn channel(&self, id: &str) -> Option<&Channel> {
        self.channels.iter().find(|c| c.id == id)
    }

    pub fn channels_of(&self, kind: ChannelKind) -> impl Iterator<Item = &Channel> {
        self.channels.iter().filter(move |c| c.kind == kind)
    }

    /// Whether what is written into this conversation goes out sealed, as
    /// of now; `None` for a channel. Without a session (a state made from
    /// frames alone) nothing is.
    pub fn seals(&self, channel: &str) -> Option<bool> {
        self.dms.iter().find(|d| d.channel == channel)?;
        let of = |seals: &crate::dm::Seals| seals.of(channel);
        Some(self.seals.as_ref().and_then(of).unwrap_or(false))
    }

    /// How an encrypted channel stands, also one that is gone, with the reason
    /// ([`Access::Closed`], [`Encrypted::missing`]), and over a lost
    /// connection: it stays until the server has said which there are. `None`
    /// for one this person was never in, for every other channel, and where
    /// this program keeps no keys ([`schatter_proto::is_enc_channel`] tells
    /// one from the other). What a program does when the open one goes: see
    /// [`Encrypted`].
    pub fn encrypted(&self, channel: &str) -> Option<&Encrypted> {
        self.encrypted.get(channel).map(|e| &e.is)
    }

    /// Whether asking for older messages of an encrypted channel can still
    /// bring one that this device can read.
    /// Not where the oldest that is known is from before this device's first
    /// key.
    pub fn older(&self, channel: &str) -> bool {
        let from = self.encrypted(channel).and_then(|e| e.reads_from);
        let Some(log) = self.logs.get(channel) else {
            return true;
        };
        let oldest = log.messages.iter().find(|m| m.verified);
        let before = oldest.and_then(|m| m.epoch).zip(from);
        log.more_before && before.is_none_or(|(epoch, from)| epoch >= from)
    }

    /// The encrypted channels that are missing ([`Encrypted::missing`]). They
    /// are not among [`State::channels`].
    pub fn missing(&self) -> impl Iterator<Item = &Encrypted> {
        self.encrypted.values().map(|e| &e.is).filter(|e| e.missing)
    }

    /// The lines between the messages of an encrypted channel, oldest first:
    /// who came, went, or uses a new device. The newest [`MAX_LINES`], which
    /// the device keeps with its keys.
    /// One that belongs before what is known of the log is left out until
    /// that is read.
    pub fn lines(&self, channel: &str) -> Vec<Line> {
        let Some(kept) = self.encrypted.get(channel) else {
            return Vec::new();
        };
        let log = self.logs.get(channel);
        let more = log.is_some_and(|l| l.more_before);
        let all = kept.lines.iter().cloned().map(|mut line| {
            let known = log.map_or(&[][..], |log| &log.messages).iter();
            // One that began nothing stands where its time does.
            let before = known.filter(|m| match line.epoch {
                Some(epoch) => is_read(m) && m.epoch.is_some_and(|e| e < epoch),
                None => m.at <= line.at,
            });
            line.after = before.map(|m| m.seq).max().unwrap_or(0);
            line
        });
        all.filter(|l| l.after > 0 || !more).collect()
    }

    /// Whether there may be more mentions in an encrypted channel than its
    /// [`Channel::mentions`] says: to be shown as "200+".
    pub fn more_mentions(&self, channel: &str) -> bool {
        self.encrypted.get(channel).is_some_and(|e| e.more)
    }

    /// What a session says of encrypted channels.
    fn news(&mut self, news: &News) -> Changed {
        let mut changed = Changed::default();
        match news {
            News::Channel(is) => {
                let id = is.channel.clone();
                if !is_there(is) {
                    // Its row went with the server's word that it is gone, or
                    // goes now.
                    if is.missing {
                        self.channels.retain(|c| c.id != id);
                        self.logs.remove(&id);
                    } else if is.access == (Access::Closed { why: None })
                        && !self.channels.iter().any(|c| c.id == id)
                    {
                        self.encrypted.remove(&id);
                        changed.channels = true;
                        return changed;
                    }
                }
                let room = self.encrypted.len() < MAX_CHANNELS;
                match self.encrypted.get_mut(&id) {
                    Some(kept) => kept.is = is.clone(),
                    None if room => {
                        let kept = Kept {
                            is: is.clone(),
                            lines: Vec::new(),
                            more: false,
                        };
                        self.encrypted.insert(id, kept);
                    }
                    None => {}
                }
                changed.channels = true;
            }
            News::Line { channel, line } => {
                if let Some(kept) = self.encrypted.get_mut(channel)
                    && !kept.lines.contains(line)
                {
                    if kept.lines.len() >= MAX_LINES {
                        kept.lines.remove(0);
                    }
                    kept.lines.push(line.clone());
                    changed.messages = true;
                }
            }
            News::Opened { channel, messages } => {
                if let Some(log) = self.logs.get_mut(channel) {
                    for m in messages {
                        let held = log.messages.iter_mut().find(|held| held.id == m.id);
                        // Not one that was edited since it was asked for.
                        if let Some(held) = held.filter(|h| h.sig == m.sig && h.edit == m.edit) {
                            let reactions = std::mem::take(&mut held.reactions);
                            *held = m.clone();
                            held.reactions = reactions;
                            changed.messages = true;
                        }
                    }
                    self.settle(channel);
                }
            }
            News::Unread {
                channel,
                mentions,
                more,
            } => {
                if let Some(c) = self.channels.iter_mut().find(|c| c.id == *channel) {
                    c.mentions = c.mentions.saturating_add(*mentions);
                    changed.channels = true;
                }
                if let Some(kept) = self.encrypted.get_mut(channel) {
                    kept.more = *more;
                }
            }
            News::Devices { devices, .. } => {
                self.devices.clone_from(devices);
                changed.server = true;
            }
            // Nothing can be read or written there until a connection that
            // finds its keys.
            News::Trouble { .. } => {
                for kept in self.encrypted.values_mut() {
                    kept.is.access = Access::Broken {
                        why: Broken::Storage,
                    };
                    changed.channels = true;
                }
            }
            News::NoDevice { .. } => {}
        }
        changed
    }

    /// The messages known of a channel.
    pub fn log(&self, channel: &str) -> Option<&Log> {
        self.logs.get(channel)
    }

    /// What to call someone: their name, their former name, or the start
    /// of their key.
    pub fn name_of(&self, user: &str) -> String {
        if let Some(member) = self.members.get(user) {
            return member.name.clone();
        }
        if let Some(name) = self.former.get(user) {
            return name.clone();
        }
        user.chars().take(8).collect()
    }

    /// Whether this is, or was when they left, a program and not a person,
    /// as an admin of this server said.
    pub fn is_bot(&self, user: &str) -> bool {
        match self.members.get(user) {
            Some(member) => member.bot,
            None => self.former_bots.contains(user),
        }
    }

    /// The commands to offer as buttons under a message: those a bot, who
    /// is one here now, signed. Pressing one is to send exactly its text,
    /// so that nobody is made to say what they did not see.
    pub fn commands_of(&self, message: &Message) -> Vec<String> {
        if message.verified && self.members.get(&message.author).is_some_and(|m| m.bot) {
            crate::wire::commands_in(message.meta.as_deref())
        } else {
            Vec::new()
        }
    }

    /// The names of people who are no longer members, by key: what an old
    /// message's author was called. With the members' they tell people of
    /// one name apart.
    pub fn former_names(&self) -> impl Iterator<Item = (&str, &str)> {
        self.former
            .iter()
            .map(|(id, name)| (id.as_str(), name.as_str()))
    }

    /// A channel is opened: its log is kept, and of the others those
    /// opened longest ago go past [`MAX_LOGS`] (a log only messages made,
    /// that nobody opened, first).
    pub fn use_log(&mut self, channel: &str) {
        if !self.knows_channel(channel) {
            return;
        }
        self.log_use.retain(|c| c != channel);
        self.log_use.push(channel.to_owned());
        self.logs.entry(channel.to_owned()).or_default();
        self.make_room(channel);
    }

    /// Lets go of logs past [`MAX_LOGS`], never `keep`'s.
    fn make_room(&mut self, keep: &str) {
        while self.logs.len() > MAX_LOGS {
            let unused = self
                .logs
                .keys()
                .find(|c| *c != keep && !self.log_use.contains(c))
                .cloned();
            let old = unused.or_else(|| self.log_use.iter().find(|c| *c != keep).cloned());
            let Some(old) = old else { break };
            self.logs.remove(&old);
            self.log_use.retain(|c| *c != old);
        }
        let logs = &self.logs;
        self.log_use.retain(|c| logs.contains_key(c));
    }

    /// Forgets the messages of a channel, to read it again from another
    /// place (an old message, or the newest after one).
    pub fn clear_log(&mut self, channel: &str) {
        self.logs.remove(channel);
    }

    /// Who is in a voice channel.
    pub fn voices_in<'a>(&'a self, channel: &'a str) -> impl Iterator<Item = &'a VoiceState> {
        self.voice
            .values()
            .filter(move |v| v.channel.as_deref() == Some(channel))
    }

    /// Takes in a frame. Frames that are answers to questions this state
    /// does not keep (lists of invites, bans, the audit log, …) change
    /// nothing here.
    pub fn apply(&mut self, frame: &Frame) -> Changed {
        let mut changed = Changed::default();
        match frame {
            Frame::Ready(ready) => {
                // Again the same server, for the same person: one that is
                // another would make what was signed for one verify for
                // the other.
                if ready.server.id == self.server.id && ready.me.id == self.me.id {
                    self.ready((**ready).clone());
                    changed.all = true;
                }
            }
            Frame::Server { server } => {
                // A server is its key; one that changes it in passing is
                // not believed.
                if server.id == self.server.id {
                    let was_guest = self.is_guest();
                    self.server = server.clone();
                    changed.server = true;
                    changed.messages = self.guest_changed(was_guest);
                }
            }
            Frame::Member { member } if !member.fits() => {}
            Frame::Member { member } => {
                if member.gone {
                    if let Some(old) = self.take_member(&member.id) {
                        self.remember(&old.id, &old.name, old.bot);
                    }
                    changed.voice = self.take_voice(&member.id);
                } else if self.members.len() < MAX_MEMBERS || self.members.contains_key(&member.id)
                {
                    if member.id == self.me.id {
                        let was_guest = self.is_guest();
                        self.me = member.clone();
                        self.me.dm_key = None;
                        changed.messages = self.guest_changed(was_guest);
                    }
                    self.put_member(member.clone());
                }
                changed.members = true;
            }
            Frame::Members { members } => {
                for m in members {
                    if m.id.len() <= crate::wire::MAX_ID && m.name.len() <= crate::wire::MAX_NAME {
                        self.remember(&m.id, &m.name, m.bot);
                    }
                }
                changed.members = true;
            }
            Frame::Channel { channel } if !channel.fits() => {}
            Frame::Channel { channel } => {
                let room = self.channels.len() < MAX_CHANNELS;
                match self.channels.iter_mut().find(|c| c.id == channel.id) {
                    // What may be done in it comes with `ready`; a bare
                    // `channel` frame does not say, and must not take it away.
                    Some(known) => {
                        let can = std::mem::take(&mut known.can);
                        *known = channel.clone();
                        if known.can.is_empty() {
                            known.can = can;
                        }
                    }
                    None if room => self.channels.push(channel.clone()),
                    None => {}
                }
                self.channels
                    .sort_by(|a, b| (a.position, &a.id).cmp(&(b.position, &b.id)));
                changed.channels = true;
            }
            Frame::Encrypted(news) => return self.news(news),
            Frame::ChannelDeleted { id } => {
                // One nobody here has changes nothing, and says so.
                let known = self.channels.len();
                self.channels.retain(|c| c.id != *id);
                let had_log = self.logs.remove(id).is_some();
                let gone: Vec<String> = self
                    .voice
                    .values()
                    .filter(|v| v.channel.as_deref() == Some(id))
                    .map(|v| v.user.clone())
                    .collect();
                changed.voice = !gone.is_empty();
                for user in gone {
                    self.take_voice(&user);
                }
                changed.channels = self.channels.len() != known || had_log;
            }
            Frame::Dm { dm } if !dm.fits() => {}
            Frame::Dm { dm } => {
                let room = self.dms.len() < MAX_DMS;
                match self.dms.iter_mut().find(|d| d.channel == dm.channel) {
                    Some(known) => *known = dm.clone(),
                    None if room => self.dms.push(dm.clone()),
                    None => {}
                }
                changed.channels = true;
            }
            Frame::VoiceState { state } if !state.fits() => {}
            Frame::VoiceState { state } => {
                if state.channel.is_some() {
                    if self.voice.len() < MAX_MEMBERS || self.voice.contains_key(&state.user) {
                        self.put_voice(state.clone());
                    }
                } else {
                    self.take_voice(&state.user);
                }
                changed.voice = true;
            }
            Frame::Read { channel, seq } => {
                if let Some(kept) = self.encrypted.get_mut(channel) {
                    kept.more = false;
                }
                if let Some(c) = self.channels.iter_mut().find(|c| c.id == *channel) {
                    c.read_seq = Some(*seq);
                    c.mentions = 0;
                    changed.channels = true;
                } else if let Some(d) = self.dms.iter_mut().find(|d| d.channel == *channel) {
                    d.read_seq = Some(*seq);
                    changed.channels = true;
                }
            }
            Frame::Message { m } => {
                if m.fits() && self.knows_channel(&m.channel) {
                    if let Some(c) = self.channels.iter_mut().find(|c| c.id == m.channel) {
                        c.last_seq = c.last_seq.max(m.seq);
                        changed.channels = true;
                    } else if let Some(d) = self.dms.iter_mut().find(|d| d.channel == m.channel) {
                        // What brings it back from the archive, too.
                        d.last_seq = d.last_seq.max(m.seq);
                        changed.channels = true;
                    }
                    // A channel without a log gets one only while there
                    // is room: its messages are asked for when it opens.
                    if !self.logs.contains_key(&m.channel) && self.logs.len() >= MAX_LOGS {
                        return changed;
                    }
                    let log = self.logs.entry(m.channel.clone()).or_default();
                    if !log.more_after {
                        insert(log, m.clone());
                        trim(log);
                        self.settle(&m.channel);
                        changed.messages = true;
                    }
                }
            }
            Frame::History {
                channel,
                messages,
                more,
                more_after,
            } => {
                if self.knows_channel(channel) {
                    // A page counts as opening the log, as on the web.
                    if !self.log_use.contains(channel) {
                        self.log_use.push(channel.clone());
                    }
                    self.logs.entry(channel.clone()).or_default();
                    self.make_room(channel);
                    let Some(log) = self.logs.get_mut(channel) else {
                        return changed;
                    };
                    let oldest_before = log.messages.first().map(|m| m.seq);
                    let newest_before = log.messages.last().map(|m| m.seq);
                    let was_loaded = log.loaded;
                    // A page belongs to the channel it was asked for, and
                    // holds only what fits.
                    let mut page: Vec<&Message> = messages
                        .iter()
                        .filter(|m| m.channel == *channel && m.fits())
                        .collect();
                    // Of a page longer than a log, what the bound below
                    // would drop anyway is left out before: each message is
                    // put in by itself, and a frame can hold hundreds of
                    // thousands.
                    let went_back = match (oldest_before, page.iter().map(|m| m.seq).min()) {
                        (Some(oldest), Some(first)) => was_loaded && first < oldest,
                        _ => false,
                    };
                    let mut cut = false;
                    if page.len() > MAX_LOG {
                        page.sort_by_key(|m| m.seq);
                        cut = true;
                        if went_back {
                            page.truncate(MAX_LOG);
                        } else {
                            page.drain(..page.len() - MAX_LOG);
                        }
                    }
                    for m in page {
                        insert(log, m.clone());
                    }
                    // `more` speaks of what lies before this page; it
                    // counts when the page reaches further back than what
                    // was known.
                    let oldest_now = log.messages.first().map(|m| m.seq);
                    let newest_now = log.messages.last().map(|m| m.seq);
                    if !log.loaded || oldest_now != oldest_before || messages.is_empty() {
                        log.more_before = *more;
                    }
                    // `more_after` speaks of what lies after this page; it
                    // counts when the page reaches further forward.
                    if !was_loaded || newest_now > newest_before {
                        log.more_after = *more_after;
                    }
                    log.loaded = true;
                    // Over the bound: a page from further back lets the
                    // newest go, any other the oldest. Either way the log
                    // says what is no longer in it.
                    if went_back {
                        if trim_newest(log) || cut {
                            log.more_after = true;
                        }
                    } else if trim(log) || cut {
                        log.more_before = true;
                    }
                    self.settle_back(channel, Some(went_back));
                    changed.messages = true;
                }
            }
            Frame::Edited {
                channel,
                id,
                content,
                meta,
                edit,
                opened,
            } => {
                let server_id = self.server.id.clone();
                let fits = frame.fits();
                if let Some(m) = self.message_mut(channel, id)
                    && fits
                    && !older_edit(m, edit.ts)
                {
                    m.content = content.clone();
                    m.meta = meta.clone();
                    m.edit = Some(edit.clone());
                    // Here the author is known, so here it is checked.
                    m.verified = verify::message(&server_id, m);
                    // What was signed is what came. What is read is what
                    // was inside, if it is this author's.
                    m.seal = Seal::Plain;
                    let encrypted = is_enc_channel(channel);
                    if encrypted || crate::dm::is_sealed(meta.as_deref()) {
                        match opened.as_ref().filter(|o| o.author == m.author) {
                            Some(opened) => {
                                m.content = opened.content.clone();
                                m.meta = opened.meta.clone();
                                m.seal = Seal::Open;
                                m.shut = None;
                            }
                            None if encrypted => {
                                let why = m.shut.unwrap_or(Shut::Damaged);
                                crate::enc::close(m, why);
                            }
                            None => crate::dm::shut(m),
                        }
                    }
                    self.settle(channel);
                    changed.messages = true;
                }
            }
            Frame::Deleted {
                channel,
                id,
                by,
                verified,
                ..
            } => {
                if let Some(log) = self.logs.get_mut(channel)
                    && let Some(at) = log.messages.iter().position(|m| m.id == *id)
                {
                    // The message goes whoever the server names: that is
                    // the server's to do. Who took it out is kept, 64 times
                    // a log, so a name no key has is not (R2-13-1).
                    let m = log.messages.remove(at);
                    match crate::wire::id_fits(by) {
                        true => removed(log, &m, Some(by), *verified),
                        false => removed(log, &m, None, false),
                    }
                    self.settle(channel);
                    changed.messages = true;
                }
            }
            Frame::Purged { user, since_seq } => {
                // What they wrote in channels; a conversation between two
                // is not a moderator's to reach into.
                let dms: HashSet<&str> = self.dms.iter().map(|d| d.channel.as_str()).collect();
                let mut touched = Vec::new();
                for (channel, log) in &mut self.logs {
                    if dms.contains(channel.as_str()) {
                        continue;
                    }
                    let gone: Vec<Message> = log
                        .messages
                        .extract_if(.., |m| m.author == *user && m.seq > *since_seq)
                        .collect();
                    for m in &gone {
                        removed(log, m, None, false);
                    }
                    if !gone.is_empty() {
                        touched.push(channel.clone());
                    }
                }
                for channel in touched {
                    self.settle(&channel);
                }
                changed.messages = true;
            }
            Frame::FileChanged { .. } if !frame.fits() => {}
            Frame::FileChanged {
                channel,
                msg,
                files,
            } => {
                if let Some(m) = self.message_mut(channel, msg) {
                    m.files = files.clone();
                    self.settle(channel);
                    changed.messages = true;
                }
            }
            Frame::Reaction {
                channel,
                id,
                user,
                emoji,
                on,
                ..
            } => {
                let mine = *user == self.me.id;
                if let Some(m) = self.message_mut(channel, id) {
                    react(&mut m.reactions, emoji, *on, mine);
                    self.settle(channel);
                    changed.messages = true;
                }
            }
            _ => {}
        }
        changed
    }

    fn knows_channel(&self, id: &str) -> bool {
        self.channels.iter().any(|c| c.id == id) || self.dms.iter().any(|d| d.channel == id)
    }

    fn message_mut(&mut self, channel: &str, id: &str) -> Option<&mut Message> {
        self.logs
            .get_mut(channel)?
            .messages
            .iter_mut()
            .find(|m| m.id == id)
    }

    /// Weighs a log again after it changed, and holds it and all logs to
    /// their budgets: the oldest messages go, of this log past its own, of
    /// the largest of the others past all of them (of this one only when
    /// there is no other). A log that lets messages go says so.
    fn settle(&mut self, channel: &str) {
        self.settle_back(channel, None);
    }

    /// The same, with whether the log is being read backwards (a page
    /// from further back came): then its newest go, as with `trim_newest`,
    /// so that what was asked for is kept. `None`: as the log says.
    fn settle_back(&mut self, channel: &str, back: Option<bool>) {
        let Some(log) = self.logs.get_mut(channel) else {
            return;
        };
        if is_enc_channel(channel) {
            in_order(log);
        }
        log.bytes = log.messages.iter().map(weigh).sum();
        if log.bytes > MAX_LOG_BYTES {
            let went_back = back.unwrap_or(log.more_after);
            let over = log.bytes - MAX_LOG_BYTES;
            if went_back {
                let mut freed = 0;
                while freed < over
                    && let Some(m) = log.messages.pop()
                {
                    freed += weigh(&m);
                }
                log.bytes -= freed;
                log.more_after = true;
            } else {
                drop_oldest(log, over);
            }
        }
        let mut total: usize = self.logs.values().map(|l| l.bytes).sum();
        while total > MAX_LOGS_BYTES {
            let other = self
                .logs
                .iter()
                .filter(|(id, l)| *id != channel && !l.messages.is_empty())
                .max_by_key(|(_, l)| l.bytes)
                .map(|(id, _)| id.clone());
            let Some(largest) = self.logs.get_mut(other.as_deref().unwrap_or(channel)) else {
                break;
            };
            let before = largest.bytes;
            let over = (total - MAX_LOGS_BYTES).max(before / 2);
            drop_oldest(largest, over);
            if largest.bytes == before {
                break;
            }
            total -= before - largest.bytes;
        }
    }

    fn remember(&mut self, id: &str, name: &str, bot: bool) {
        // As many former names as there are authors in the logs at most;
        // the bound keeps a server from growing it by naming strangers.
        if self.former.len() < 10_000 || self.former.contains_key(id) {
            self.former.insert(id.to_owned(), name.to_owned());
            // No more of these than of the names.
            if bot {
                self.former_bots.insert(id.to_owned());
            } else {
                self.former_bots.remove(id);
            }
        }
    }
}

/// Whether an encrypted channel has its place in the list: one that is closed
/// or missing has not.
fn is_there(is: &Encrypted) -> bool {
    !is.missing && !matches!(is.access, Access::Closed { .. })
}

/// Whether the stretch a message of an encrypted channel was written in is
/// known, and not only what its author says.
fn is_read(m: &Message) -> bool {
    m.verified && m.seal == Seal::Open && m.epoch.is_some()
}

/// Closes what stands in an encrypted channel where it cannot: a message
/// written in an earlier stretch of its life than one before it was put there
/// later, by somebody who had an old key (§4.4 of the design). Looked at
/// anew whenever the log changes, since the older page may come last.
fn in_order(log: &mut Log) {
    let mut highest = None;
    for m in log.messages.iter_mut().filter(|m| is_read(m)) {
        if m.epoch < highest {
            crate::enc::close(m, Shut::Old);
        } else {
            highest = m.epoch;
        }
    }
}

/// Puts a message where its `seq` says; one that is there already (by id)
/// is replaced, so a message heard live and again in a page is one.
fn insert(log: &mut Log, mut m: Message) {
    m.mend();
    // A session opened it or said that it does not open. Whoever hands this
    // frames may not be one: what is sealed is not kept as a text.
    if m.seal == Seal::Plain {
        if is_enc_channel(&m.channel) {
            crate::enc::close(&mut m, Shut::Form);
        } else if crate::dm::is_sealed(m.meta.as_deref()) {
            crate::dm::shut(&mut m);
        }
    }
    if let Some(at) = log.messages.iter().position(|known| known.id == m.id) {
        log.messages.remove(at);
    }
    let at = log.messages.partition_point(|known| known.seq < m.seq);
    log.messages.insert(at, m);
}

/// Drops the oldest messages of a log until `bytes` are freed, and says
/// that there are older ones.
fn drop_oldest(log: &mut Log, bytes: usize) {
    let mut freed = 0;
    let mut n = 0;
    for m in &log.messages {
        if freed >= bytes {
            break;
        }
        freed += weigh(m);
        n += 1;
    }
    if n > 0 {
        log.messages.drain(..n);
        log.bytes -= freed;
        log.more_before = true;
    }
}

/// What a message takes in memory, near enough: its texts and lists and
/// what each of them costs to hold.
pub fn weigh(m: &Message) -> usize {
    std::mem::size_of::<Message>()
        + m.id.len()
        + m.channel.len()
        + m.author.len()
        + m.content.len()
        + m.meta.as_ref().map_or(0, String::len)
        + m.sig.len()
        + m.edit.as_ref().map_or(0, |e| e.sig.len())
        + m.files
            .iter()
            .map(|f| std::mem::size_of::<FileRef>() + f.id.len() + f.h.len() + f.n.len())
            .sum::<usize>()
        + m.reactions
            .iter()
            .map(|r| std::mem::size_of::<ReactionCount>() + r.e.len())
            .sum::<usize>()
}

fn weigh_member(m: &Member) -> usize {
    std::mem::size_of::<Member>()
        + 2 * m.id.len()
        + m.name.len()
        + m.groups
            .iter()
            .map(|g| std::mem::size_of::<String>() + g.len())
            .sum::<usize>()
        + m.avatar.as_ref().map_or(0, String::len)
        + m.card.as_ref().map_or(0, String::len)
}

fn weigh_voice(v: &VoiceState) -> usize {
    std::mem::size_of::<VoiceState>()
        + 2 * v.user.len()
        + v.channel.as_ref().map_or(0, String::len)
        + v.title.as_ref().map_or(0, String::len)
        + v.viewers
            .iter()
            .chain(&v.camera_viewers)
            .map(|u| std::mem::size_of::<String>() + u.len())
            .sum::<usize>()
}

/// Whether an edit is older than the one a message holds, by the time its
/// author signed. Only a verified message's edit is held to: one the server
/// made up with a time far ahead must not keep the author's own out.
fn older_edit(m: &Message, ts: i64) -> bool {
    m.verified && m.edit.as_ref().is_some_and(|held| ts <= held.ts)
}

/// Remembers that a message was taken out of a log.
fn removed(log: &mut Log, m: &Message, by: Option<&String>, signed: bool) {
    if log.removed.len() >= MAX_REMOVED {
        log.removed.remove(0);
    }
    log.removed.push(Removed {
        id: m.id.clone(),
        seq: m.seq,
        author: m.author.clone(),
        by: by.cloned(),
        signed,
    });
}

/// Drops the newest messages beyond [`MAX_LOG`]. Says whether it did.
fn trim_newest(log: &mut Log) -> bool {
    let over = log.messages.len().saturating_sub(MAX_LOG);
    log.messages.truncate(log.messages.len() - over);
    over > 0
}

/// Drops the oldest messages beyond [`MAX_LOG`]. Says whether it did.
fn trim(log: &mut Log) -> bool {
    let over = log.messages.len().saturating_sub(MAX_LOG);
    log.messages.drain(..over);
    over > 0
}

fn react(reactions: &mut Vec<ReactionCount>, emoji: &str, on: bool, mine: bool) {
    if emoji.is_empty() || emoji.len() > MAX_EMOJI {
        return;
    }
    let at = reactions.iter().position(|r| r.e == emoji);
    match (on, at) {
        (true, Some(at)) => {
            reactions[at].n = reactions[at].n.saturating_add(1);
            reactions[at].me |= mine;
        }
        (true, None) if reactions.len() < MAX_REACTIONS => reactions.push(ReactionCount {
            e: emoji.to_owned(),
            n: 1,
            me: mine,
        }),
        (true, None) => {}
        (false, Some(at)) => {
            if reactions[at].n <= 1 {
                reactions.remove(at);
            } else {
                reactions[at].n -= 1;
                reactions[at].me &= !mine;
            }
        }
        (false, None) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Identity;
    use crate::dm::Seal;
    use crate::wire::{Edit, Role};
    use schatter_proto as proto;

    const SERVER: &str = "5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e";

    fn member(id: &str, name: &str) -> Member {
        Member {
            id: id.into(),
            name: name.into(),
            role: Role::Member,
            online: true,
            gone: false,
            bot: false,
            muted_until: None,
            groups: vec![],
            avatar: None,
            card: None,
            skin: None,
            dm_key: None,
        }
    }

    fn channel(id: &str, kind: ChannelKind, position: i64) -> Channel {
        Channel {
            id: id.into(),
            name: id.into(),
            kind,
            position,
            last_seq: 0,
            read_seq: None,
            mentions: 0,
            topic: String::new(),
            can: vec!["view".into(), "send".into()],
            restricted: false,
            guests: false,
        }
    }

    fn ready(me: &Identity) -> Ready {
        let frame = format!(
            r#"{{"t":"ready","me":{{"id":"{}","name":"Olivia","role":"owner"}},"server":{{"id":"{SERVER}","name":"S"}}}}"#,
            me.id()
        );
        let Ok(Frame::Ready(mut ready)) = Frame::parse(&frame) else {
            panic!()
        };
        ready.channels = vec![
            channel("voice", ChannelKind::Voice, 2),
            channel("general", ChannelKind::Text, 1),
        ];
        ready.members = vec![member(me.id(), "Olivia")];
        *ready
    }

    fn message(author: &Identity, channel: &str, seq: i64, content: &str) -> Message {
        let id = format!("msg{seq:017}");
        let sig = author.sign(&proto::message_payload(SERVER, channel, &id, seq, content));
        let mut m = Message {
            seq,
            id,
            channel: channel.into(),
            author: author.id().into(),
            content: content.into(),
            meta: None,
            ts: seq,
            at: seq,
            sig,
            edit: None,
            reactions: vec![],
            ping: false,
            files: vec![],
            verified: false,
            seal: Seal::Plain,
            shut: None,
            epoch: None,
        };
        m.verified = verify::message(SERVER, &m);
        m
    }

    #[test]
    fn messages_keep_their_order_and_are_one_each() {
        let me = Identity::generate("Olivia").unwrap();
        let mut state = State::new(ready(&me));
        assert_eq!(state.channels[0].id, "general", "sorted by position");

        for seq in [5, 3, 4] {
            let m = message(&me, "general", seq, "x");
            assert!(state.apply(&Frame::Message { m }).messages);
        }
        // The same again in a page of history, with older ones.
        let page = (1..=4)
            .map(|seq| message(&me, "general", seq, "x"))
            .collect();
        state.apply(&Frame::History {
            channel: "general".into(),
            messages: page,
            more: true,
            more_after: false,
        });
        let log = state.log("general").unwrap();
        let seqs: Vec<i64> = log.messages.iter().map(|m| m.seq).collect();
        assert_eq!(seqs, [1, 2, 3, 4, 5]);
        assert!(log.more_before && log.loaded);
        assert_eq!(state.channel("general").unwrap().last_seq, 5);

        // A message for a channel that is not there goes nowhere, and a
        // page cannot smuggle one into another channel.
        let stray = message(&me, "elsewhere", 9, "x");
        assert!(!state.apply(&Frame::Message { m: stray.clone() }).any());
        state.apply(&Frame::History {
            channel: "general".into(),
            messages: vec![stray],
            more: false,
            more_after: false,
        });
        assert_eq!(state.log("general").unwrap().messages.len(), 5);
        assert!(state.log("elsewhere").is_none());
    }

    #[test]
    fn who_stops_being_a_guest_reads_the_channels_again() {
        let me = Identity::generate("Mia").unwrap();
        let mut first = ready(&me);
        first.me.role = Role::Member;
        first.server.features = vec!["guests".into()];
        first.server.guests = true;
        first.members = vec![first.me.clone()];
        first.dms = vec![Dm {
            channel: "dm".into(),
            peer: "p".into(),
            last_seq: 1,
            read_seq: None,
            archived: None,
        }];
        let mut state = State::new(first.clone());
        assert!(state.is_guest());
        // What a guest is told is all there is: nothing older.
        let hold = |state: &mut State| {
            for id in ["general", "dm"] {
                state.apply(&Frame::History {
                    channel: id.into(),
                    messages: vec![message(&me, id, 7, "x")],
                    more: false,
                    more_after: false,
                });
            }
        };
        hold(&mut state);
        // The same `ready` again changes nothing about that.
        state.apply(&Frame::Ready(Box::new(first.clone())));
        assert!(state.log("general").is_some());

        let mut regular = first.me.clone();
        regular.role = Role::Regular;
        let changed = state.apply(&Frame::Member {
            member: regular.clone(),
        });
        assert!(changed.messages && !state.is_guest());
        assert!(state.log("general").is_none(), "stale: it says none older");
        assert!(state.log("dm").is_some(), "a conversation is no channel");

        // Back again, by a `ready` alone, as after a lost connection.
        hold(&mut state);
        state.apply(&Frame::Ready(Box::new(first.clone())));
        assert!(state.is_guest() && state.log("general").is_none());

        // The mode switched off for everyone.
        hold(&mut state);
        let mut off = first.server.clone();
        off.guests = false;
        assert!(state.apply(&Frame::Server { server: off }).messages);
        assert!(!state.is_guest() && state.log("general").is_none());

        // Nobody is a guest on a server that does not have them, whatever
        // else it says.
        let mut older = first.server.clone();
        older.features.clear();
        state.apply(&Frame::Server { server: older });
        assert!(!state.is_guest());
    }

    /// A message that did not get through is shown in its conversation and
    /// nowhere else, so that stays though the server does not list it.
    #[test]
    fn a_conversation_that_is_held_stays_in_the_list() {
        let me = Identity::generate("Mia").unwrap();
        let mut first = ready(&me);
        first.dms = ["one", "two"]
            .map(|channel| Dm {
                channel: channel.into(),
                peer: "gone".into(),
                last_seq: 3,
                read_seq: None,
                archived: None,
            })
            .to_vec();
        let mut state = State::new(first.clone());
        let listed = |state: &State| -> Vec<String> {
            state.dms.iter().map(|d| d.channel.clone()).collect()
        };
        let mut next = first.clone();
        next.dms.clear();
        state.hold(["two".to_owned(), "never heard of".to_owned()]);
        state.apply(&Frame::Ready(Box::new(next.clone())));
        assert_eq!(listed(&state), ["two"]);
        // Listed as well it is there once; and it is held for one `ready`.
        state.hold(["two".to_owned()]);
        state.apply(&Frame::Ready(Box::new(first)));
        assert_eq!(listed(&state), ["one", "two"]);
        state.apply(&Frame::Ready(Box::new(next)));
        assert!(state.dms.is_empty());
    }

    /// A line stands before the messages of the stretch it began, wherever
    /// the log is read, and there are only so many.
    #[test]
    fn a_line_stands_between_the_messages_it_belongs_to() {
        use crate::wire::{Line, What};
        let me = Identity::generate("Olivia").unwrap();
        let c = "ab".repeat(16);
        let mut first = ready(&me);
        first.channels = vec![channel(&c, ChannelKind::Text, 1)];
        let mut state = State::new(first.clone());
        let at = |epoch| {
            Some(schatter_mls::At {
                generation: 1,
                epoch,
            })
        };
        let is = Encrypted {
            channel: c.clone(),
            name: "plans".into(),
            access: Access::Open,
            missing: false,
            readers: Vec::new(),
            code: String::new(),
            keeper: false,
            waiting: Vec::new(),
            repair: Vec::new(),
            reads_from: at(1),
        };
        let news = |news| Frame::Encrypted(Box::new(news));
        state.apply(&news(News::Channel(is.clone())));
        let line = |epoch| {
            news(News::Line {
                channel: c.clone(),
                line: Line {
                    at: 1,
                    after: 0,
                    epoch: at(epoch),
                    what: What::Missed,
                },
            })
        };
        let at_time = |at| {
            let line = Line {
                at,
                after: 0,
                epoch: None,
                what: What::Missed,
            };
            let channel = c.clone();
            news(News::Line { channel, line })
        };
        let page = |from: i64, more| {
            let messages = (from..from + 3).map(|seq| {
                let mut m = message(&me, &c, seq, "x");
                // Three of each stretch.
                (m.seal, m.epoch) = (Seal::Open, at(seq.cast_unsigned() / 3));
                m
            });
            Frame::History {
                channel: c.clone(),
                messages: messages.collect(),
                more,
                more_after: false,
            }
        };
        state.apply(&page(6, true));
        for epoch in [1, 2, 3] {
            state.apply(&line(epoch));
        }
        let after = |state: &State| state.lines(&c).iter().map(|l| l.after).collect::<Vec<_>>();
        assert_eq!(after(&state), [8], "the others stand before what is read");
        assert!(state.older(&c), "from its second stretch on");
        state.apply(&page(3, false));
        assert_eq!(after(&state), [0, 5, 8]);
        // Told once more it is there once; one that began nothing goes by
        // its time.
        state.apply(&line(3));
        state.apply(&at_time(4));
        assert_eq!(after(&state), [0, 5, 8, 4]);
        for at in 0..MAX_LINES as i64 + 10 {
            state.apply(&at_time(at));
        }
        assert_eq!(state.lines(&c).len(), MAX_LINES);

        // Before its first key there is nothing it could read, though the
        // server has more.
        let mut early = message(&me, &c, 1, "x");
        crate::enc::close(&mut early, Shut::NoKey);
        early.epoch = at(0);
        state.apply(&Frame::History {
            channel: c.clone(),
            messages: vec![early],
            more: true,
            more_after: false,
        });
        assert!(state.log(&c).unwrap().more_before && !state.older(&c));

        // The `ready` at the next login cannot name it, and it stays; not one
        // that is closed.
        first.channels.clear();
        state.apply(&Frame::Ready(Box::new(first.clone())));
        assert!(state.channel(&c).is_some() && state.log(&c).is_some());
        let trouble = News::Trouble {
            why: crate::wire::Trouble::Storage,
        };
        state.apply(&news(trouble));
        let why = Broken::Storage;
        assert_eq!(state.encrypted(&c).unwrap().access, Access::Broken { why });
        let why = Some(crate::wire::Ended::Left);
        let access = Access::Closed { why };
        state.apply(&news(News::Channel(Encrypted { access, ..is })));
        state.apply(&Frame::Ready(Box::new(first)));
        assert!(state.channel(&c).is_none() && state.encrypted(&c).is_some());
    }

    #[test]
    fn a_server_cannot_grow_it_one_frame_at_a_time() {
        let me = Identity::generate("Olivia").unwrap();
        let mut state = State::new(ready(&me));
        for n in 0..MAX_CHANNELS + 50 {
            state.apply(&Frame::Channel {
                channel: channel(&format!("c{n}"), ChannelKind::Text, n as i64),
            });
        }
        assert_eq!(state.channels.len(), MAX_CHANNELS);
        // One that is known is still kept up.
        let mut known = channel("general", ChannelKind::Text, 1);
        known.topic = "still here".into();
        state.apply(&Frame::Channel { channel: known });
        assert_eq!(state.channel("general").unwrap().topic, "still here");
        for n in 0..MAX_DMS + 50 {
            state.apply(&Frame::Dm {
                dm: Dm {
                    channel: format!("d{n}"),
                    peer: "p".into(),
                    last_seq: 0,
                    read_seq: None,
                    archived: None,
                },
            });
        }
        assert_eq!(state.dms.len(), MAX_DMS);
    }

    /// Logs of at most [`MAX_LOGS`] channels are kept, as the web client
    /// keeps them: the one opened longest ago goes, never the one opened
    /// now; a message for a channel without a log is kept only while there
    /// is room for one; a page of history counts as opening.
    #[test]
    fn logs_of_so_many_channels_are_kept() {
        let me = Identity::generate("Olivia").unwrap();
        let mut ready = ready(&me);
        ready.channels = (0..60)
            .map(|n| channel(&format!("c{n}"), ChannelKind::Text, n))
            .collect();
        let mut state = State::new(ready);
        let say = |state: &mut State, channel: &str, seq: i64| {
            let mut m = message(&me, channel, seq, "x");
            m.sig.clear();
            state.apply(&Frame::Message { m });
        };
        // Messages for every channel: logs for the first so many.
        for n in 0..60 {
            say(&mut state, &format!("c{n}"), 1);
        }
        assert_eq!(state.logs.len(), MAX_LOGS);
        assert!(state.log("c30").is_none());
        // Opening one lets go of a log nobody opened.
        state.use_log("c30");
        assert_eq!(state.logs.len(), MAX_LOGS);
        assert!(state.log("c30").is_some());
        // Opening more than are kept: the one opened first goes.
        for n in 31..31 + MAX_LOGS {
            state.use_log(&format!("c{n}"));
        }
        assert_eq!(state.logs.len(), MAX_LOGS);
        assert!(state.log("c30").is_none(), "opened longest ago");
        assert!(state.log(&format!("c{}", 30 + MAX_LOGS)).is_some());
        // A page for a channel with no log takes the place of the oldest.
        state.apply(&Frame::History {
            channel: "c0".into(),
            messages: Vec::new(),
            more: false,
            more_after: false,
        });
        assert!(state.log("c0").is_some_and(|l| l.loaded));
        assert!(state.log("c31").is_none());
        assert_eq!(state.logs.len(), MAX_LOGS);
        // A channel that is not there is not opened.
        state.use_log("nowhere");
        assert!(state.log("nowhere").is_none());
        assert!(state.log_use.len() <= MAX_LOGS);
    }

    #[test]
    fn a_log_has_an_end() {
        let me = Identity::generate("Olivia").unwrap();
        let mut state = State::new(ready(&me));
        for seq in 1..=(MAX_LOG as i64 + 50) {
            let mut m = message(&me, "general", seq, "x");
            m.sig.clear();
            state.apply(&Frame::Message { m });
        }
        let log = state.log("general").unwrap();
        assert_eq!(log.messages.len(), MAX_LOG);
        assert_eq!(log.messages[0].seq, 51);
    }

    /// Scrolling back moves the log's window: past the bound the newest go
    /// and the log says so; while they are missing, a new message is not
    /// put in; pages forward move it back.
    #[test]
    fn scrolling_back_moves_the_window_and_forward_again() {
        let me = Identity::generate("Olivia").unwrap();
        let mut state = State::new(ready(&me));
        let page = |from: i64, to: i64| -> Vec<Message> {
            (from..=to)
                .map(|seq| {
                    let mut m = message(&me, "general", seq, "x");
                    m.sig.clear();
                    m
                })
                .collect()
        };
        let total = MAX_LOG as i64 + 500;
        let history = |messages, more, more_after| Frame::History {
            channel: "general".into(),
            messages,
            more,
            more_after,
        };
        // The newest page, then pages further back, 100 at a time.
        state.apply(&history(page(total - 99, total), true, false));
        let mut oldest = total - 99;
        while oldest > 1 {
            let from = (oldest - 100).max(1);
            state.apply(&history(page(from, oldest - 1), from > 1, false));
            oldest = from;
        }
        let log = state.log("general").unwrap();
        assert_eq!(log.messages.len(), MAX_LOG);
        assert_eq!(log.messages[0].seq, 1, "back to the first message");
        assert!(!log.more_before);
        assert!(log.more_after, "the newest were let go");
        // Written meanwhile: not put in after a gap.
        let mut m = message(&me, "general", total + 1, "new");
        m.sig.clear();
        state.apply(&Frame::Message { m });
        let log = state.log("general").unwrap();
        assert_eq!(log.messages.last().unwrap().seq, MAX_LOG as i64);
        // Forward again, page by page, to the newest.
        let mut newest = MAX_LOG as i64;
        while newest < total + 1 {
            let to = (newest + 100).min(total + 1);
            state.apply(&history(page(newest + 1, to), true, to < total + 1));
            newest = to;
        }
        let log = state.log("general").unwrap();
        assert_eq!(log.messages.len(), MAX_LOG);
        assert_eq!(log.messages.last().unwrap().seq, total + 1);
        assert!(!log.more_after);
        assert!(log.more_before);
    }

    #[test]
    fn an_edit_is_checked_against_the_author_of_the_message() {
        let me = Identity::generate("Olivia").unwrap();
        let other = Identity::generate("Mallory").unwrap();
        let mut state = State::new(ready(&me));
        let m = message(&me, "general", 1, "what I said");
        let id = m.id.clone();
        state.apply(&Frame::Message { m });

        let edit = |by: &Identity, ts: i64, content: &str| Frame::Edited {
            channel: "general".into(),
            id: id.clone(),
            content: content.into(),
            meta: None,
            edit: Edit {
                ts,
                sig: by.sign(&proto::edit_payload(
                    SERVER, "general", &id, ts, "", content,
                )),
            },
            opened: None,
        };
        // Her own edit holds.
        state.apply(&edit(&me, 2, "what I meant"));
        let m = &state.log("general").unwrap().messages[0];
        assert_eq!(m.content, "what I meant");
        assert!(m.verified);
        // One signed by someone else is shown for what it is.
        state.apply(&edit(&other, 3, "what I never said"));
        assert!(!state.log("general").unwrap().messages[0].verified);
        // An edit of nothing changes nothing.
        let mut nothing = edit(&me, 4, "x");
        if let Frame::Edited { id, .. } = &mut nothing {
            *id = "msg99999999999999999".into();
        }
        assert!(!state.apply(&nothing).any());
    }

    #[test]
    fn people_come_go_talk_and_react() {
        let me = Identity::generate("Olivia").unwrap();
        let mo = Identity::generate("Mo").unwrap();
        let mut state = State::new(ready(&me));
        state.apply(&Frame::Member {
            member: member(mo.id(), "Mo"),
        });
        assert_eq!(state.name_of(mo.id()), "Mo");

        let voice = |channel: Option<&str>| Frame::VoiceState {
            state: VoiceState {
                user: mo.id().into(),
                channel: channel.map(str::to_owned),
                muted: false,
                deafened: false,
                screen: true,
                gagged: false,
                listen_only: false,
                viewers: vec![],
                title: None,
                camera: false,
                camera_viewers: Vec::new(),
            },
        };
        assert!(state.apply(&voice(Some("voice"))).voice);
        assert_eq!(state.voices_in("voice").count(), 1);
        state.apply(&voice(None));
        assert_eq!(state.voices_in("voice").count(), 0);
        state.apply(&voice(Some("voice")));

        let m = message(&mo, "general", 1, "hi");
        let id = m.id.clone();
        state.apply(&Frame::Message { m });
        let reaction = |user: &str, on: bool| Frame::Reaction {
            channel: "general".into(),
            id: id.clone(),
            user: user.into(),
            emoji: "👍".into(),
            on,
            ts: 1,
            sig: String::new(),
        };
        state.apply(&reaction(me.id(), true));
        state.apply(&reaction(mo.id(), true));
        let r = state.log("general").unwrap().messages[0].reactions[0].clone();
        assert_eq!((r.n, r.me), (2, true));
        state.apply(&reaction(me.id(), false));
        state.apply(&reaction(mo.id(), false));
        assert!(
            state.log("general").unwrap().messages[0]
                .reactions
                .is_empty()
        );
        // Taking back what was never given does not go below nothing.
        state.apply(&reaction(mo.id(), false));

        // He leaves the server: gone from the list and from voice, but
        // what he wrote keeps his name.
        let mut gone = member(mo.id(), "Mo");
        gone.gone = true;
        let changed = state.apply(&Frame::Member { member: gone });
        assert!(changed.members && changed.voice);
        assert!(!state.members.contains_key(mo.id()));
        assert_eq!(state.voices_in("voice").count(), 0);
        assert_eq!(state.name_of(mo.id()), "Mo");
        assert_eq!(state.name_of(&"ab".repeat(32)), "abababab");

        // A moderator purges what he wrote after message 0.
        state.apply(&Frame::Purged {
            user: mo.id().into(),
            since_seq: 0,
        });
        assert!(state.log("general").unwrap().messages.is_empty());
    }

    #[test]
    fn ready_again_replaces_everything_but_the_logs_of_what_is_left() {
        let me = Identity::generate("Olivia").unwrap();
        let mut state = State::new(ready(&me));
        state.apply(&Frame::Message {
            m: message(&me, "general", 1, "x"),
        });
        state.apply(&Frame::Channel {
            channel: channel("plans", ChannelKind::Text, 3),
        });
        state.apply(&Frame::Message {
            m: message(&me, "plans", 2, "x"),
        });

        // A bare `channel` frame does not take away what may be done there.
        let mut bare = channel("general", ChannelKind::Text, 1);
        bare.can.clear();
        bare.topic = "new".into();
        state.apply(&Frame::Channel { channel: bare });
        assert!(state.channel("general").unwrap().can("send"));
        assert_eq!(state.channel("general").unwrap().topic, "new");

        // Sent everything again, without `plans`: its log goes with it.
        assert!(state.apply(&Frame::Ready(Box::new(ready(&me)))).all);
        assert!(state.log("general").is_some());
        assert!(state.log("plans").is_none());
        assert_eq!(state.channels.len(), 2);

        // A server cannot become another in passing.
        let mut other = state.server.clone();
        other.id = "ab".repeat(32);
        other.name = "Other".into();
        assert!(!state.apply(&Frame::Server { server: other }).any());
        assert_eq!(state.server.name, "S");

        state.apply(&Frame::ChannelDeleted {
            id: "general".into(),
        });
        assert!(state.log("general").is_none());
    }
}
