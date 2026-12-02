//! What a client knows about one server: who is there, which channels,
//! who is in voice, and the messages it has seen. Built from `ready` and
//! kept up by applying every frame that follows.
//!
//! It holds no more than the server could make it hold in one frame, plus
//! a bounded log per channel; and it believes the server only as far as
//! signatures go: an edit is checked against the author of the message it
//! edits, here, where that author is known.

use std::collections::{BTreeMap, HashMap};

use crate::verify;
use crate::wire::{
    Channel, ChannelKind, Dm, Frame, Group, Member, Message, ReactionCount, Ready, ServerInfo,
    VoiceState,
};

/// Messages kept per channel. Older ones are dropped and can be asked for
/// again with `history`.
pub const MAX_LOG: usize = 2000;

/// The most people, channels and conversations kept. A `ready` is bounded
/// by the size of a frame; these keep a server from growing the state
/// beyond that one frame at a time. They are far above what a server has
/// (500 channels, 50 people in a voice channel).
pub const MAX_MEMBERS: usize = 200_000;
pub const MAX_CHANNELS: usize = 2_000;
pub const MAX_DMS: usize = 10_000;
/// Different reactions kept on one message. A server takes 20; one that
/// sends more has the rest left off.
pub const MAX_REACTIONS: usize = 64;
/// The longest reaction kept, in bytes: an emoji is a few.
pub const MAX_EMOJI: usize = 64;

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
}

#[derive(Debug, Clone, PartialEq)]
pub struct State {
    pub me: Member,
    pub server: ServerInfo,
    pub channels: Vec<Channel>,
    pub members: BTreeMap<String, Member>,
    pub groups: Vec<Group>,
    pub dms: Vec<Dm>,
    /// Who is in which voice channel, by user.
    pub voice: BTreeMap<String, VoiceState>,
    pub file_key: String,
    logs: HashMap<String, Log>,
    /// Names of people who wrote here and are no longer members.
    former: HashMap<String, String>,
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
            voice: BTreeMap::new(),
            file_key: String::new(),
            logs: HashMap::new(),
            former: HashMap::new(),
        };
        state.ready(ready);
        state
    }

    /// Takes in a `ready`: everything is as it says. Logs of channels that
    /// are still there are kept.
    fn ready(&mut self, ready: Ready) {
        self.me = ready.me;
        self.server = ready.server;
        self.channels = ready.channels;
        self.channels.truncate(MAX_CHANNELS);
        self.channels
            .sort_by(|a, b| (a.position, &a.id).cmp(&(b.position, &b.id)));
        self.members = ready
            .members
            .into_iter()
            .take(MAX_MEMBERS)
            .map(|m| (m.id.clone(), m))
            .collect();
        self.groups = ready.groups;
        self.dms = ready.dms;
        self.dms.truncate(MAX_DMS);
        self.voice = ready
            .voice
            .into_iter()
            .filter(|v| v.channel.is_some())
            .take(MAX_MEMBERS)
            .map(|v| (v.user.clone(), v))
            .collect();
        self.file_key = ready.file_key;
        let (channels, dms) = (&self.channels, &self.dms);
        self.logs.retain(|id, _| {
            channels.iter().any(|c| c.id == *id) || dms.iter().any(|d| d.channel == *id)
        });
    }

    pub fn channel(&self, id: &str) -> Option<&Channel> {
        self.channels.iter().find(|c| c.id == id)
    }

    pub fn channels_of(&self, kind: ChannelKind) -> impl Iterator<Item = &Channel> {
        self.channels.iter().filter(move |c| c.kind == kind)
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
                    self.server = server.clone();
                    changed.server = true;
                }
            }
            Frame::Member { member } => {
                if member.gone {
                    if let Some(old) = self.members.remove(&member.id) {
                        self.remember(&old.id, &old.name);
                    }
                    changed.voice = self.voice.remove(&member.id).is_some();
                } else if self.members.len() < MAX_MEMBERS || self.members.contains_key(&member.id)
                {
                    if member.id == self.me.id {
                        self.me = member.clone();
                    }
                    self.members.insert(member.id.clone(), member.clone());
                }
                changed.members = true;
            }
            Frame::Members { members } => {
                for m in members {
                    self.remember(&m.id, &m.name);
                }
                changed.members = true;
            }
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
            Frame::ChannelDeleted { id } => {
                self.channels.retain(|c| c.id != *id);
                self.logs.remove(id);
                self.voice.retain(|_, v| v.channel.as_deref() != Some(id));
                changed.channels = true;
                changed.voice = true;
            }
            Frame::Dm { dm } => {
                let room = self.dms.len() < MAX_DMS;
                match self.dms.iter_mut().find(|d| d.channel == dm.channel) {
                    Some(known) => *known = dm.clone(),
                    None if room => self.dms.push(dm.clone()),
                    None => {}
                }
                changed.channels = true;
            }
            Frame::VoiceState { state } => {
                if state.channel.is_some() {
                    if self.voice.len() < MAX_MEMBERS || self.voice.contains_key(&state.user) {
                        self.voice.insert(state.user.clone(), state.clone());
                    }
                } else {
                    self.voice.remove(&state.user);
                }
                changed.voice = true;
            }
            Frame::Read { channel, seq } => {
                if let Some(c) = self.channels.iter_mut().find(|c| c.id == *channel) {
                    c.read_seq = Some(*seq);
                    c.mentions = 0;
                    changed.channels = true;
                }
            }
            Frame::Message { m } => {
                if self.knows_channel(&m.channel) {
                    if let Some(c) = self.channels.iter_mut().find(|c| c.id == m.channel) {
                        c.last_seq = c.last_seq.max(m.seq);
                        changed.channels = true;
                    }
                    let log = self.logs.entry(m.channel.clone()).or_default();
                    if !log.more_after {
                        insert(log, m.clone());
                        trim(log);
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
                    let log = self.logs.entry(channel.clone()).or_default();
                    let oldest_before = log.messages.first().map(|m| m.seq);
                    let newest_before = log.messages.last().map(|m| m.seq);
                    let was_loaded = log.loaded;
                    // A page belongs to the channel it was asked for.
                    let mut page: Vec<&Message> =
                        messages.iter().filter(|m| m.channel == *channel).collect();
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
                    changed.messages = true;
                }
            }
            Frame::Edited {
                channel,
                id,
                content,
                meta,
                edit,
            } => {
                let server_id = self.server.id.clone();
                if let Some(m) = self.message_mut(channel, id) {
                    m.content = content.clone();
                    m.meta = meta.clone();
                    m.edit = Some(edit.clone());
                    // Here the author is known, so here it is checked.
                    m.verified = verify::message(&server_id, m);
                    changed.messages = true;
                }
            }
            Frame::Deleted { channel, id, .. } => {
                if let Some(log) = self.logs.get_mut(channel) {
                    let before = log.messages.len();
                    log.messages.retain(|m| m.id != *id);
                    changed.messages = log.messages.len() != before;
                }
            }
            Frame::Purged { user, since_seq } => {
                // What they wrote in channels; a conversation between two
                // is not a moderator's to reach into.
                let dms = &self.dms;
                for (channel, log) in &mut self.logs {
                    if dms.iter().any(|d| d.channel == *channel) {
                        continue;
                    }
                    log.messages
                        .retain(|m| m.author != *user || m.seq <= *since_seq);
                }
                changed.messages = true;
            }
            Frame::FileChanged {
                channel,
                msg,
                files,
            } => {
                if let Some(m) = self.message_mut(channel, msg) {
                    m.files = files.clone();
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

    fn remember(&mut self, id: &str, name: &str) {
        // As many former names as there are authors in the logs at most;
        // the bound keeps a server from growing it by naming strangers.
        if self.former.len() < 10_000 || self.former.contains_key(id) {
            self.former.insert(id.to_owned(), name.to_owned());
        }
    }
}

/// Puts a message where its `seq` says; one that is there already (by id)
/// is replaced, so a message heard live and again in a page is one.
fn insert(log: &mut Log, mut m: Message) {
    // As for reactions heard one at a time (`react`): the rest is left off.
    m.reactions
        .retain(|r| !r.e.is_empty() && r.e.len() <= MAX_EMOJI);
    m.reactions.truncate(MAX_REACTIONS);
    if let Some(at) = log.messages.iter().position(|known| known.id == m.id) {
        log.messages.remove(at);
    }
    let at = log.messages.partition_point(|known| known.seq < m.seq);
    log.messages.insert(at, m);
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
            muted_until: None,
            groups: vec![],
            avatar: None,
            card: None,
            skin: None,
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
                },
            });
        }
        assert_eq!(state.dms.len(), MAX_DMS);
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

        let edit = |by: &Identity, content: &str| Frame::Edited {
            channel: "general".into(),
            id: id.clone(),
            content: content.into(),
            meta: None,
            edit: Edit {
                ts: 2,
                sig: by.sign(&proto::edit_payload(SERVER, "general", &id, 2, "", content)),
            },
        };
        // Her own edit holds.
        state.apply(&edit(&me, "what I meant"));
        let m = &state.log("general").unwrap().messages[0];
        assert_eq!(m.content, "what I meant");
        assert!(m.verified);
        // One signed by someone else is shown for what it is.
        state.apply(&edit(&other, "what I never said"));
        assert!(!state.log("general").unwrap().messages[0].verified);
        // An edit of nothing changes nothing.
        let mut nothing = edit(&me, "x");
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
