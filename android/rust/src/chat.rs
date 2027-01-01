//! Messages: what is said, and the logs that are open.
//!
//! An open log is told whole once and from then on only as what changed
//! ([`difference`]): with two thousand messages held, a reaction would
//! otherwise have all of them read, marked up and written out again.
//!
//! One page of a channel is on its way at a time ([`Fetch`]). A `history`
//! frame does not say what it answers, so this is how it is known. A page
//! that is to stand in place of what is held takes its place when it comes
//! and not when it is asked for: until then the old messages stay on the
//! screen.
//!
//! What was said and is not confirmed ([`Unsent`]) is kept here, so that it
//! outlives the screen it was written on.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Duration;

use schatter_core::new_id;
use schatter_core::state::{Changed, Log, State};
use schatter_core::wire::{ChannelKind, Frame, Line, Message, Request};
use schatter_proto::is_enc_channel;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::time::Instant;

use crate::engine::{self, Worker, at_once, refusal};
use crate::{bounds, encrypted, marks, pure, readmarks};

/// Messages asked for at a time: the most a server gives.
const PAGE: u32 = 50;
/// How long an answer is waited for, to a page as to a message, as in the
/// web client.
const ANSWER: Duration = Duration::from_secs(15);
/// When what the server had no time for is asked for again.
const AGAIN: Duration = Duration::from_secs(1);
/// How often a page further up or down is asked for before it is left to
/// the next time someone gets there.
const TRIES: u32 = 3;
/// Read marks are told once in this time at most: the server takes eight
/// requests of this kind a second, and in a busy channel every message
/// moves the mark.
const READ_EVERY: Duration = Duration::from_secs(1);
/// Messages of one server that may wait to be confirmed or sent again.
const MAX_UNSENT: usize = 100;
/// Live messages kept while a page is on its way that takes the place of
/// what is held.
const MAX_LIVE: usize = 500;
/// People asked after on one connection, and in one request.
const MAX_ASKED: usize = 10_000;
const NAMES: usize = 50;

#[derive(Debug, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Cmd {
    /// The channel is on the screen: its log is told from now on.
    Open { server: String, channel: String },
    /// It no longer is.
    Close { server: String, channel: String },
    /// Older (`before`) or newer messages than those held.
    More {
        server: String,
        channel: String,
        #[serde(default)]
        newer: bool,
    },
    /// The messages around one, unless it is held already.
    Around {
        server: String,
        channel: String,
        id: String,
    },
    /// Back to the newest.
    Newest { server: String, channel: String },
    /// Says something. `id` is made by [`crate::pure`]'s caller, so that a
    /// message can be shown before the server has it; an `error` frame with
    /// it as `ref` says that it was refused.
    Say {
        server: String,
        channel: String,
        #[serde(default)]
        id: Option<String>,
        content: String,
        #[serde(default)]
        meta: Option<String>,
    },
    Edit {
        server: String,
        channel: String,
        id: String,
        content: String,
        #[serde(default)]
        meta: Option<String>,
    },
    Delete {
        server: String,
        channel: String,
        id: String,
    },
    React {
        server: String,
        channel: String,
        id: String,
        emoji: String,
        on: bool,
    },
    /// Read up to here. Further back than before: unread again from there,
    /// here only, as a server's mark never goes back.
    Read {
        server: String,
        channel: String,
        seq: i64,
    },
    /// Where the reader of an open channel is: the oldest message in view,
    /// or nothing at the newest. A log that has to be read anew after a loss
    /// is read from there.
    Place {
        server: String,
        channel: String,
        #[serde(default)]
        seq: Option<i64>,
    },
    /// Sends a message that did not get through again, as a new one.
    Again { server: String, id: String },
    /// Lets go of one.
    Discard { server: String, id: String },
}

#[derive(Debug, Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
// Written out at once: a box would cost an allocation each and buy nothing.
#[allow(clippy::large_enum_variant)]
pub enum Update {
    /// An open log, whole.
    Log {
        server: String,
        channel: String,
        messages: Vec<Shown>,
        more_before: bool,
        more_after: bool,
        /// Whether a page of it has come: before that, empty says nothing.
        loaded: bool,
        /// Of an encrypted channel: what happened in it, between the
        /// messages. Always all of it.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        lines: Vec<Line>,
    },
    /// What changed in an open log since it was told. First the messages
    /// `gone` are taken out, then each of `messages` is put at its place in
    /// `at`, lowest first: over the one with its id if that stands there,
    /// between the others if not. `total` is how many there are then.
    Changes {
        server: String,
        channel: String,
        gone: Vec<String>,
        at: Vec<usize>,
        messages: Vec<Shown>,
        total: usize,
        more_before: bool,
        more_after: bool,
        loaded: bool,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        lines: Vec<Line>,
    },
    /// All messages of a server that are not confirmed.
    Unsent {
        server: String,
        messages: Vec<Unsent>,
    },
    /// A message came, in any channel: for notifications and tones.
    Came { server: String, message: Shown },
}

/// A message with what drawing it needs.
#[derive(Debug, Serialize)]
pub struct Shown {
    #[serde(flatten)]
    pub message: Message,
    /// The text as a tree ([`pure::markup`]).
    pub blocks: Value,
    /// Buttons a bot put under it.
    pub commands: Vec<String>,
}

/// A message on its way, or one that did not get through.
#[derive(Debug, Clone, Serialize)]
pub struct Unsent {
    pub id: String,
    pub channel: String,
    pub content: String,
    pub meta: Option<String>,
    pub ts: i64,
    pub blocks: Value,
    /// Why it did not get through: a key of `client/src/locales`, or what
    /// the server said.
    pub failed: Option<String>,
    #[serde(skip)]
    until: Instant,
    /// Lost with the connection: it may have got through all the same, which
    /// is asked for once there is one again.
    #[serde(skip)]
    lost: bool,
}

/// What a page is asked for by.
#[derive(Debug, Clone, PartialEq, Eq)]
enum What {
    Newest,
    Around(String),
    /// From this place on, whether there still is a message or not.
    From(i64),
    Before,
    After,
}

impl What {
    /// Whether it takes the place of what is held.
    fn anew(&self) -> bool {
        !matches!(self, What::Before | What::After)
    }
}

/// A page on its way.
struct Fetch {
    what: What,
    tries: u32,
    /// When it is asked for again; without a connection, never.
    at: Option<Instant>,
    /// Asked for since, and sent for after this one.
    then: Option<What>,
    /// What came since: a page that takes the place of what is held may
    /// have been read before it.
    live: Vec<Message>,
}

/// An open log as it was told: each message by id and [`print`], and how
/// long it is as Kotlin is told it.
struct Told {
    messages: Vec<Print>,
    more_before: bool,
    more_after: bool,
    loaded: bool,
    lines: Vec<Line>,
}

struct Print {
    id: String,
    print: u64,
    bytes: usize,
}

/// What a connection remembers for its chat.
#[derive(Default)]
pub(crate) struct Conn {
    /// The channels on the screen.
    open: BTreeSet<String>,
    /// Open logs that changed since they were told.
    changed: BTreeSet<String>,
    told: HashMap<String, Told>,
    fetches: BTreeMap<String, Fetch>,
    /// Where the readers of open channels are who are not at the newest.
    places: HashMap<String, i64>,
    unsent: Vec<Unsent>,
    unsent_changed: bool,
    /// Whose names were asked for on this connection.
    asked: HashSet<String>,
    /// Whose these messages and marks are.
    me: String,
    /// How far each channel is read, as best known here.
    read: HashMap<String, i64>,
    /// Mentions in a channel before the `read` frame that is being taken in.
    mentions: u32,
    /// Marks the server is to be told, and when it was told last.
    owed: BTreeMap<String, i64>,
    read_at: Option<Instant>,
}

impl Conn {
    pub(crate) fn dirty(&self) -> bool {
        !self.changed.is_empty() || self.unsent_changed
    }

    /// The channels on the screen that show their newest message.
    pub(crate) fn at_newest(&self, state: &schatter_core::State) -> Vec<String> {
        let newest = |c: &&String| {
            !self.places.contains_key(*c) && state.log(c).is_none_or(|log| !log.more_after)
        };
        self.open.iter().filter(newest).cloned().collect()
    }

    /// The connection is gone. What was on its way may have got through or
    /// not; a place that was asked for is asked for again on the next one.
    pub(crate) fn down(&mut self) {
        for m in self.unsent.iter_mut().filter(|m| m.failed.is_none()) {
            m.failed = Some("core.conn.lostMessage".into());
            m.lost = true;
            self.unsent_changed = true;
        }
        self.fetches.retain(|_, f| {
            if let Some(then) = f.then.take() {
                f.what = then;
            }
            f.at = None;
            f.live.clear();
            f.what.anew()
        });
        self.asked.clear();
    }

    /// Before a `ready` is taken in: a conversation with something unsent in
    /// it stays, whether or not the server lists it.
    pub(crate) fn hold(&self, state: &mut State) {
        state.hold(self.unsent.iter().map(|m| m.channel.clone()));
    }

    /// The server said everything (anew). Before it is told: what it does
    /// not know of what was read here is put right.
    pub(crate) fn settle(&mut self, state: &mut State) {
        if self.me != state.me.id {
            // Somebody else goes there now: nothing of the one before is theirs.
            self.unsent_changed |= !self.unsent.is_empty();
            self.unsent.clear();
            self.read.clear();
            self.owed.clear();
            self.me = state.me.id.clone();
        }
        let has_read = state.server.has("read");
        let voice_text = state.server.has("voice_text");
        let said: HashMap<String, i64> = state
            .channels
            .iter()
            .filter_map(|c| Some((c.id.clone(), c.read_seq?)))
            .collect();
        let settled = readmarks::settle(
            &mut state.channels,
            &self.read,
            &BTreeMap::new(),
            has_read,
            |c| {
                c.kind == ChannelKind::Text && marks::reads(c)
                    || (c.kind == ChannelKind::Voice && voice_text)
            },
        );
        self.owed.extend(settled.tell);
        for d in &mut state.dms {
            if let Some(ours) = self.read.get(&d.channel)
                && d.read_seq.is_none_or(|seq| seq < *ours)
            {
                self.owed.insert(d.channel.clone(), *ours);
                d.read_seq = Some(*ours);
            }
        }
        for c in &state.channels {
            if let (Some(seq), Some(said)) = (c.read_seq, said.get(&c.id))
                && seq > *said
            {
                self.owed.insert(c.id.clone(), seq);
            }
        }
        if !has_read {
            self.owed.clear();
        }
        self.read = state
            .channels
            .iter()
            .map(|c| (&c.id, c.read_seq))
            .chain(state.dms.iter().map(|d| (&d.channel, d.read_seq)))
            .filter_map(|(id, seq)| Some((id.clone(), seq?)))
            .collect();
        // What waits for a channel that is gone waits for nothing.
        let known = |id: &str| state.channel(id).is_some() || is_dm(state, id);
        self.owed.retain(|id, _| known(id));
        self.fetches.retain(|id, _| known(id));
        let held = self.unsent.len();
        self.unsent.retain(|m| known(&m.channel));
        self.unsent_changed |= self.unsent.len() != held;
    }

    /// When something here is due by itself.
    fn due(&self, up: bool) -> Option<Instant> {
        let read = (up && !self.owed.is_empty())
            .then(|| self.read_at.map_or_else(Instant::now, |at| at + READ_EVERY));
        self.fetches
            .values()
            .filter_map(|f| f.at)
            .chain(
                self.unsent
                    .iter()
                    .filter(|m| m.failed.is_none())
                    .map(|m| m.until),
            )
            .chain(read)
            .min()
    }

    fn unsent_came(&mut self, m: &Message) {
        let held = self.unsent.len();
        // Another's message under this id is not ours, whatever the server says.
        if m.author == self.me {
            self.unsent
                .retain(|u| u.id != m.id || u.channel != m.channel);
        }
        self.unsent_changed |= self.unsent.len() != held;
    }

    fn unsent_failed(&mut self, id: &str, why: String) {
        if let Some(m) = self
            .unsent
            .iter_mut()
            .find(|m| m.id == id && m.failed.is_none())
        {
            m.failed = Some(why);
            self.unsent_changed = true;
        }
    }

    /// Lets go of a channel's place on the screen.
    fn shut(&mut self, channel: &str) {
        self.open.remove(channel);
        self.changed.remove(channel);
        self.told.remove(channel);
        self.places.remove(channel);
    }
}

fn is_dm(state: &State, channel: &str) -> bool {
    state.dms.iter().any(|d| d.channel == channel)
}

/// The most logs told at once: what is on a screen, and a little more.
const MAX_OPEN: usize = 4;

impl Worker {
    pub(crate) async fn chat_command(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Open { server, channel } => {
                let Some(conn) = self.conns.get_mut(&server) else {
                    return;
                };
                while conn.chat.open.len() >= MAX_OPEN
                    && !conn.chat.open.contains(&channel)
                    && let Some(old) = conn.chat.open.first().cloned()
                {
                    conn.chat.shut(&old);
                }
                conn.chat.open.insert(channel.clone());
                // Whoever opens it is told all of it, once.
                conn.chat.told.remove(&channel);
                conn.chat.changed.insert(channel.clone());
                let loaded = conn.state.as_mut().is_some_and(|state| {
                    state.use_log(&channel);
                    state.log(&channel).is_some_and(|log| log.loaded)
                });
                if !loaded && !conn.chat.fetches.contains_key(&channel) {
                    self.fetch_page(&server, &channel, What::Newest);
                }
                self.flush_soon();
            }
            Cmd::Close { server, channel } => {
                if let Some(conn) = self.conns.get_mut(&server) {
                    conn.chat.shut(&channel);
                }
            }
            Cmd::More {
                server,
                channel,
                newer,
            } => {
                if self.log(&server, &channel).is_some_and(|log| {
                    log.loaded
                        && if newer {
                            log.more_after
                        } else {
                            log.more_before
                        }
                }) {
                    let what = if newer { What::After } else { What::Before };
                    self.fetch_page(&server, &channel, what);
                }
            }
            Cmd::Around {
                server,
                channel,
                id,
            } => {
                let held = self
                    .log(&server, &channel)
                    .is_some_and(|log| log.loaded && log.messages.iter().any(|m| m.id == id));
                if !held {
                    self.fetch_page(&server, &channel, What::Around(id));
                }
            }
            Cmd::Newest { server, channel } => self.newest(&server, &channel),
            Cmd::Say {
                server,
                channel,
                id,
                content,
                meta,
            } => {
                if let Some(id) = id.or_else(|| new_id().ok()) {
                    self.say(&server, id, channel, content, meta).await;
                }
            }
            Cmd::Again { server, id } => {
                let Some(conn) = self.conns.get_mut(&server) else {
                    return;
                };
                let failed = |m: &Unsent| m.id == id && m.failed.is_some();
                let (Some(at), Ok(new)) = (conn.chat.unsent.iter().position(failed), new_id())
                else {
                    return;
                };
                let old = conn.chat.unsent.remove(at);
                // In an encrypted channel the core may still have it, and
                // sends one of an id once.
                let new = if is_enc_channel(&old.channel) {
                    id
                } else {
                    new
                };
                self.say(&server, new, old.channel, old.content, old.meta)
                    .await;
            }
            Cmd::Discard { server, id } => {
                if let Some(conn) = self.conns.get_mut(&server) {
                    conn.chat
                        .unsent
                        .retain(|m| m.id != id || m.failed.is_none());
                    conn.chat.unsent_changed = true;
                    self.flush_soon();
                }
            }
            Cmd::Edit {
                server,
                channel,
                id,
                content,
                meta,
            } => {
                if let Some(handle) = self.handle(&server)
                    && let Err(e) = at_once(handle.edit(&channel, &id, &content, meta.as_deref()))
                {
                    self.out.tell(refusal(&server, Some(id), &e)).await;
                }
            }
            Cmd::Delete {
                server,
                channel,
                id,
            } => {
                if let Some(handle) = self.handle(&server)
                    && let Err(e) = at_once(handle.delete(&channel, &id))
                {
                    self.out.tell(refusal(&server, Some(id), &e)).await;
                }
            }
            Cmd::React {
                server,
                channel,
                id,
                emoji,
                on,
            } => {
                if let Some(handle) = self.handle(&server)
                    && let Err(e) = at_once(handle.react(&channel, &id, &emoji, on))
                {
                    self.out.tell(refusal(&server, Some(id), &e)).await;
                }
            }
            Cmd::Read {
                server,
                channel,
                seq,
            } => self.read_up_to(&server, &channel, seq),
            Cmd::Place {
                server,
                channel,
                seq,
            } => {
                if let Some(conn) = self.conns.get_mut(&server)
                    && conn.chat.open.contains(&channel)
                {
                    match seq {
                        Some(seq) => conn.chat.places.insert(channel, seq),
                        None => conn.chat.places.remove(&channel),
                    };
                }
            }
        }
    }

    fn log(&self, server: &str, channel: &str) -> Option<&Log> {
        self.conns.get(server)?.state.as_ref()?.log(channel)
    }

    // ------------------------------------------------------------- pages

    /// Has a page sent for, after the one that is on its way. A page
    /// further up or down is not queued: whoever is there asks again.
    fn fetch_page(&mut self, server: &str, channel: &str, what: What) {
        let Some(conn) = self.conns.get_mut(server) else {
            return;
        };
        if let Some(on_its_way) = conn.chat.fetches.get_mut(channel) {
            if on_its_way.at.is_none() {
                // Not sent for yet, without a connection.
                if what.anew() {
                    on_its_way.what = what;
                }
            } else if what.anew() && on_its_way.what != what {
                on_its_way.then = Some(what);
            } else if what.anew() {
                on_its_way.then = None;
            }
            return;
        }
        if conn.handle.is_none() && !what.anew() {
            return;
        }
        conn.chat.fetches.insert(
            channel.to_owned(),
            Fetch {
                what,
                tries: 0,
                at: None,
                then: None,
                live: Vec::new(),
            },
        );
        self.send_for(server, channel);
    }

    /// Asks the server for the page that is waited for.
    fn send_for(&mut self, server: &str, channel: &str) {
        let Some(conn) = self.conns.get_mut(server) else {
            return;
        };
        let (Some(fetch), Some(handle)) = (conn.chat.fetches.get_mut(channel), conn.handle.clone())
        else {
            return;
        };
        let log = conn.state.as_ref().and_then(|s| s.log(channel));
        let edge = |newer: bool| {
            let held = log.map(|l| &l.messages)?;
            let m = if newer { held.last() } else { held.first() };
            m.map(|m| m.seq)
        };
        let (mut before, mut after, mut around) = (None, None, None);
        match &fetch.what {
            What::Newest => {}
            What::Around(id) => around = Some(id.clone()),
            What::From(seq) => after = Some(seq.saturating_sub(1)),
            What::Before => before = edge(false),
            What::After => after = edge(true),
        }
        if !fetch.what.anew() && before.or(after).is_none() {
            conn.chat.fetches.remove(channel);
            return;
        }
        fetch.tries += 1;
        fetch.at = Some(Instant::now() + ANSWER);
        let request = Request::History {
            channel: channel.to_owned(),
            before,
            after,
            around,
            limit: Some(PAGE),
        };
        tokio::spawn(async move { handle.request(request).await });
    }

    fn newest(&mut self, server: &str, channel: &str) {
        let there = self
            .log(server, channel)
            .is_some_and(|log| log.loaded && !log.more_after);
        let leaving = self
            .conns
            .get(server)
            .and_then(|c| c.chat.fetches.get(channel))
            .is_some_and(|f| f.what.anew() || f.then.is_some());
        if !there || leaving {
            self.fetch_page(server, channel, What::Newest);
        }
    }

    /// Before a frame changes the state: a page that takes the place of
    /// what is held makes room for itself.
    pub(crate) fn chat_before(&mut self, server: &str, frame: &Frame) -> Vec<Message> {
        if let Frame::Read { channel, .. } = frame
            && let Some(conn) = self.conns.get_mut(server)
        {
            let state = conn.state.as_ref();
            let known = state.and_then(|s| s.channel(channel));
            conn.chat.mentions = known.map_or(0, |c| c.mentions);
        }
        let Frame::History {
            channel,
            messages,
            more_after,
            ..
        } = frame
        else {
            return Vec::new();
        };
        let Some(conn) = self.conns.get_mut(server) else {
            return Vec::new();
        };
        let Some(fetch) = conn.chat.fetches.remove(channel) else {
            return Vec::new();
        };
        let mut live = fetch.live;
        // From a place on there may be nothing left: then what is newest.
        let nothing = matches!(fetch.what, What::From(_)) && messages.is_empty();
        if fetch.what.anew()
            && !nothing
            && let Some(state) = &mut conn.state
        {
            state.clear_log(channel);
            state.use_log(channel);
        }
        let newest = messages.last().map_or(i64::MIN, |m| m.seq);
        live.retain(|m| m.seq > newest && !more_after);
        if let Some(what) = fetch.then.or(nothing.then_some(What::Newest)) {
            self.fetch_page(server, channel, what);
        }
        live
    }

    // ------------------------------------------------------------- saying

    async fn say(
        &mut self,
        server: &str,
        id: String,
        channel: String,
        content: String,
        meta: Option<String>,
    ) {
        let handle = self.handle(server);
        let Some(conn) = self.conns.get_mut(server) else {
            return;
        };
        if conn.chat.unsent.len() >= MAX_UNSENT {
            // The oldest that failed gives way; where all are on their way
            // the server is not keeping up, and is not given more.
            match conn.chat.unsent.iter().position(|m| m.failed.is_some()) {
                Some(at) => drop(conn.chat.unsent.remove(at)),
                None => {
                    let e = schatter_core::Error::Invalid("too many messages wait to be sent");
                    self.out.tell(refusal(server, Some(id), &e)).await;
                    return;
                }
            }
        }
        conn.chat.unsent.push(Unsent {
            id: id.clone(),
            channel: channel.clone(),
            blocks: pure::markup(&content),
            content: content.clone(),
            meta: meta.clone(),
            ts: now_ms(),
            failed: None,
            until: Instant::now() + ANSWER,
            lost: false,
        });
        conn.chat.unsent_changed = true;
        self.flush_soon();
        // Saying something means being back at the newest.
        if self
            .log(server, &channel)
            .is_some_and(|log| log.loaded && log.more_after)
        {
            self.newest(server, &channel);
        }
        let done = match handle {
            Some(handle) => at_once(handle.say_as(&id, &channel, &content, meta.as_deref())),
            None => Err(schatter_core::Error::Closed),
        };
        if let Err(e) = done {
            let why = match e {
                schatter_core::Error::Closed => "core.conn.notConnected".to_owned(),
                schatter_core::Error::Timeout(_) => "core.conn.noResponse".to_owned(),
                schatter_core::Error::InDoubt => "chat.sealed.doubt".to_owned(),
                _ => encrypted::why(&e),
            };
            if let Some(conn) = self.conns.get_mut(server) {
                conn.chat.unsent_failed(&id, why);
            }
            self.out.tell(refusal(server, Some(id), &e)).await;
        }
    }

    // ------------------------------------------------------------- reading

    fn read_up_to(&mut self, server: &str, channel: &str, seq: i64) {
        let Some(conn) = self.conns.get_mut(server) else {
            return;
        };
        let Some(state) = &mut conn.state else { return };
        let before = if let Some(c) = state.channels.iter_mut().find(|c| c.id == channel) {
            if seq >= c.last_seq {
                c.mentions = 0;
            }
            c.read_seq.replace(seq)
        } else if let Some(d) = state.dms.iter_mut().find(|d| d.channel == channel) {
            d.read_seq.replace(seq)
        } else {
            return;
        };
        conn.chat.read.insert(channel.to_owned(), seq);
        if state.server.has("read") && before.is_none_or(|before| seq > before) {
            conn.chat.owed.insert(channel.to_owned(), seq);
        } else if before.is_some_and(|before| seq < before) {
            conn.chat.owed.remove(channel);
        }
        conn.dirty.channels = true;
        self.flush_soon();
    }

    // -------------------------------------------------------------- by time

    /// When something of the chat is due by itself, on any connection.
    pub(crate) fn chat_due(&self) -> Option<Instant> {
        self.conns
            .values()
            .filter_map(|c| {
                // What a connection that ended left to be told.
                if self.flush_at.is_none() && c.chat.dirty() {
                    return Some(Instant::now());
                }
                c.chat.due(c.handle.is_some())
            })
            .min()
    }

    pub(crate) async fn chat_time(&mut self) {
        let now = Instant::now();
        let mut again = Vec::new();
        for (server, conn) in &mut self.conns {
            let chat = &mut conn.chat;
            for m in &mut chat.unsent {
                if m.failed.is_none() && m.until <= now {
                    // The core holds it until the channel has its key, and
                    // sends it then: it is not to be sent by hand as well.
                    if encrypted::waits(conn.state.as_ref(), &m.channel) {
                        m.until = now + ANSWER;
                        continue;
                    }
                    m.failed = Some("core.conn.noResponse".into());
                    m.lost = true;
                    chat.unsent_changed = true;
                }
            }
            chat.fetches.retain(|channel, f| {
                if f.at.is_none_or(|at| at > now) {
                    return true;
                }
                if let Some(then) = f.then.take() {
                    f.what = then;
                    f.tries = 0;
                }
                let on = f.what.anew() || f.tries < TRIES;
                if on {
                    again.push((server.clone(), channel.clone()));
                }
                on
            });
            if let Some(handle) = &conn.handle
                && chat.read_at.is_none_or(|at| at + READ_EVERY <= now)
                && let Some((channel, seq)) = chat.owed.pop_first()
            {
                chat.read_at = Some(now);
                // The next login finds a mark that was not taken.
                let _ = at_once(handle.request(Request::Read { channel, seq }));
            }
        }
        for (server, channel) in again {
            self.send_for(&server, &channel);
        }
        if self.conns.values().any(|c| c.chat.dirty()) {
            self.flush_soon();
        }
    }

    // --------------------------------------------------------------- frames

    /// Connected again: something may have been missed. An open channel is
    /// read anew from where its reader is; the others are let go of and are
    /// read when they are opened.
    pub(crate) async fn chat_up(&mut self, server: &str) {
        let Some(conn) = self.conns.get_mut(server) else {
            return;
        };
        let (Some(state), Some(handle)) = (&mut conn.state, conn.handle.clone()) else {
            return;
        };
        let chat = &mut conn.chat;
        let all: Vec<String> = state
            .channels
            .iter()
            .map(|c| c.id.clone())
            .chain(state.dms.iter().map(|d| d.channel.clone()))
            .collect();
        for channel in all.iter().filter(|c| !chat.open.contains(*c)) {
            state.clear_log(channel);
        }
        let mut lost: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for m in chat.unsent.iter_mut().filter(|m| m.lost) {
            m.lost = false;
            lost.entry(m.channel.clone())
                .or_default()
                .push(m.id.clone());
        }
        let mut wanted: Vec<(String, What)> = Vec::new();
        for channel in &chat.open {
            if chat.fetches.contains_key(channel) {
                continue;
            }
            let place = chat.places.get(channel).copied();
            wanted.push((channel.clone(), place.map_or(What::Newest, What::From)));
        }
        let waiting: Vec<String> = chat.fetches.keys().cloned().collect();
        for channel in waiting {
            self.send_for(server, &channel);
        }
        for (channel, what) in wanted {
            self.fetch_page(server, &channel, what);
        }
        for (channel, ids) in lost {
            for ids in ids.chunks(NAMES) {
                let (channel, ids) = (channel.clone(), ids.to_vec());
                let handle = handle.clone();
                tokio::spawn(
                    async move { handle.request(Request::MessagesGet { channel, ids }).await },
                );
            }
        }
    }

    /// `live`: what [`Worker::chat_before`] gave for this frame.
    pub(crate) async fn chat_frame(
        &mut self,
        server: &str,
        frame: &Frame,
        changed: Changed,
        live: Vec<Message>,
    ) {
        let Some(conn) = self.conns.get_mut(server) else {
            return;
        };
        let Some(state) = &mut conn.state else { return };
        let chat = &mut conn.chat;
        for m in live {
            state.apply(&Frame::Message { m });
        }
        match frame {
            Frame::Ready(_) => chat.settle(state),
            Frame::Message { m } => {
                chat.unsent_came(m);
                if let Some(d) = state.dms.iter_mut().find(|d| d.channel == m.channel) {
                    d.last_seq = d.last_seq.max(m.seq);
                    conn.dirty.channels = true;
                }
                if let Some(f) = chat.fetches.get_mut(&m.channel)
                    && f.what.anew()
                    && m.fits()
                    && f.live.len() < MAX_LIVE
                {
                    f.live.push(m.clone());
                }
            }
            Frame::History { messages, .. } | Frame::Messages { messages, .. } => {
                messages.iter().for_each(|m| chat.unsent_came(m));
            }
            Frame::Deleted { channel, id, .. } => {
                if let Some(f) = chat.fetches.get_mut(channel) {
                    f.live.retain(|m| m.id != *id);
                }
            }
            Frame::Channel { channel } => {
                // One that appears is read as far as it goes; what a change
                // to a known one does not say of its reader still holds.
                if let Some(c) = state.channels.iter_mut().find(|c| c.id == channel.id) {
                    let ours = chat.read.get(&c.id).copied();
                    let seq = c.read_seq.max(ours).unwrap_or(c.last_seq);
                    c.read_seq = Some(seq);
                    chat.read.insert(c.id.clone(), seq);
                }
            }
            Frame::Dm { dm } => {
                if let Some(d) = state.dms.iter_mut().find(|d| d.channel == dm.channel) {
                    d.read_seq = d.read_seq.max(chat.read.get(&d.channel).copied());
                }
            }
            Frame::ChannelDeleted { id } => {
                chat.fetches.remove(id);
                chat.owed.remove(id);
                chat.read.remove(id);
                chat.unsent.retain(|m| m.channel != *id);
                chat.unsent_changed = true;
            }
            Frame::Read { channel, seq } => {
                // Told late, or from a device that is behind: not further
                // back than here.
                let seq = chat.read.get(channel).map_or(*seq, |ours| *seq.max(ours));
                let mut known = false;
                if let Some(c) = state.channels.iter_mut().find(|c| c.id == *channel) {
                    c.read_seq = Some(seq);
                    // Told of a place before the newest, late or from another
                    // device: who was mentioned after it still is.
                    if seq < c.last_seq {
                        c.mentions = chat.mentions;
                    }
                    known = true;
                }
                if let Some(d) = state.dms.iter_mut().find(|d| d.channel == *channel) {
                    d.read_seq = Some(seq);
                    known = true;
                }
                if known {
                    chat.read.insert(channel.clone(), seq);
                    conn.dirty.channels = true;
                }
            }
            Frame::Error {
                code,
                message,
                reference: Some(id),
                ..
            } => {
                let why = if code == "guest" {
                    "core.guest.refused".into()
                } else if message.is_empty() {
                    code.clone()
                } else {
                    message.clone()
                };
                chat.unsent_failed(id, why);
                // The message to go to is gone: what is newest, then.
                let around = What::Around(id.clone());
                if let Some((channel, f)) = chat.fetches.iter_mut().find(|(_, f)| f.what == around)
                {
                    f.what = f.then.take().unwrap_or(What::Newest);
                    f.tries = 0;
                    let channel = channel.clone();
                    self.send_for(server, &channel);
                }
            }
            Frame::Error {
                code,
                reference: None,
                ..
            } if code == "rate_limited" => {
                // It does not say what it had no time for; a page that comes
                // all the same is no harm.
                let soon = Instant::now() + AGAIN;
                for f in chat.fetches.values_mut() {
                    f.at = f.at.map(|at| at.min(soon));
                }
            }
            _ => {}
        }
        self.chat_changed(server, frame, changed);
        if let Frame::Message { m } = frame
            && let Some(state) = self.conns.get(server).and_then(|c| c.state.as_ref())
        {
            let update = Update::Came {
                server: server.to_owned(),
                message: shown(state, m),
            };
            self.out.tell(engine::Update::Chat(update)).await;
        }
    }

    /// Marks the open logs a frame changed, and reads those anew that it
    /// took away.
    fn chat_changed(&mut self, server: &str, frame: &Frame, changed: Changed) {
        let Some(conn) = self.conns.get_mut(server) else {
            return;
        };
        let Some(state) = &conn.state else { return };
        let chat = &mut conn.chat;
        // Whether someone is a bot decides about the buttons under what they said.
        let any = changed.messages || changed.all || matches!(frame, Frame::Member { .. });
        if any {
            // Which log a frame changed it says itself; for the rest, all.
            let of = match frame {
                Frame::Message { m } => Some(m.channel.as_str()),
                Frame::History { channel, .. }
                | Frame::Messages { channel, .. }
                | Frame::Edited { channel, .. }
                | Frame::Deleted { channel, .. }
                | Frame::Reaction { channel, .. }
                | Frame::FileChanged { channel, .. } => Some(channel.as_str()),
                _ => None,
            };
            for channel in &chat.open {
                if of.is_none_or(|of| of == channel) {
                    chat.changed.insert(channel.clone());
                }
            }
        }
        // Whoever becomes a member, or a guest, sees other messages than
        // before: the core let go of what it held.
        let gone: Vec<String> = chat
            .open
            .iter()
            .filter(|c| {
                any && !chat.fetches.contains_key(*c)
                    && (state.channel(c).is_some() || is_dm(state, c))
                    && !state.log(c).is_some_and(|log| log.loaded)
            })
            .cloned()
            .collect();
        for channel in gone {
            self.fetch_page(server, &channel, What::Newest);
        }
        if self
            .conns
            .get(server)
            .is_some_and(|c| c.chat.dirty() || c.dirty.any())
        {
            self.flush_soon();
        }
    }

    pub(crate) async fn chat_flush(&mut self, server: &str) {
        let Some(conn) = self.conns.get_mut(server) else {
            return;
        };
        let changed = std::mem::take(&mut conn.chat.changed);
        let mut updates = Vec::new();
        let mut names = Vec::new();
        if let Some(state) = &conn.state {
            let empty = Log::default();
            for channel in changed {
                let log = state.log(&channel).unwrap_or(&empty);
                let told = conn.chat.told.get(&channel);
                let (now, update) = difference(state, server, &channel, log, told);
                conn.chat.told.insert(channel, now);
                updates.extend(update);
                // Who wrote here and is no member: asked once.
                for m in &log.messages {
                    if !state.members.contains_key(&m.author)
                        && conn.chat.asked.len() < MAX_ASKED
                        && !conn.chat.asked.contains(&m.author)
                    {
                        conn.chat.asked.insert(m.author.clone());
                        if !state.former_names().any(|(id, _)| id == m.author) {
                            names.push(m.author.clone());
                        }
                    }
                }
            }
        }
        if std::mem::take(&mut conn.chat.unsent_changed) {
            updates.push(Update::Unsent {
                server: server.to_owned(),
                messages: conn.chat.unsent.clone(),
            });
        }
        if let Some(handle) = conn.handle.clone().filter(|_| !names.is_empty()) {
            tokio::spawn(async move {
                for ids in names.chunks(NAMES) {
                    let ids = ids.to_vec();
                    if handle.request(Request::MembersGet { ids }).await.is_err() {
                        break;
                    }
                }
            });
        }
        for update in updates {
            self.out.tell(engine::Update::Chat(update)).await;
        }
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

/// What a log is now, and how to tell it to whoever was told `told`: all of
/// it the first time and where messages changed places, otherwise what
/// changed, and nothing where nothing did.
///
/// Of a log with more than a phone can take in ([`bounds::LOG`]) that is a
/// part: without the oldest messages, or in one that was read backwards
/// (newer ones are missing already) without the newest. It says that there
/// are more.
fn difference(
    state: &State,
    server: &str,
    channel: &str,
    log: &Log,
    told: Option<&Told>,
) -> (Told, Option<Update>) {
    let had: HashMap<&str, &Print> = told
        .iter()
        .flat_map(|t| &t.messages)
        .map(|p| (p.id.as_str(), p))
        .collect();
    let mut left = bounds::LOG;
    // Only what is new is marked up and measured.
    let mut take = |m: &Message| {
        let print = print(state, m);
        let (bytes, new) = match had.get(m.id.as_str()) {
            Some(old) if old.print == print => (old.bytes, None),
            _ => {
                let new = shown(state, m);
                (bounds::size(&new), Some(new))
            }
        };
        left = left.checked_sub(bytes)?;
        let id = m.id.clone();
        Some((Print { id, print, bytes }, new))
    };
    let mut held: Vec<(Print, Option<Shown>)> = if log.more_after {
        log.messages.iter().map_while(&mut take).collect()
    } else {
        log.messages.iter().rev().map_while(&mut take).collect()
    };
    if !log.more_after {
        held.reverse();
    }
    let cut = log.messages.len() - held.len();
    let first = if log.more_after { 0 } else { cut };
    let (messages, mut new): (Vec<Print>, Vec<Option<Shown>>) = held.into_iter().unzip();
    let now = Told {
        messages,
        // In an encrypted channel no more than this phone could read.
        more_before: first > 0
            || (log.more_before && (!is_enc_channel(channel) || state.older(channel))),
        more_after: log.more_after,
        loaded: log.loaded,
        lines: encrypted::lines(state, channel),
    };
    // One that was told already is made again only where all of it is told.
    let whole = |now: &Told, new: Vec<Option<Shown>>| Update::Log {
        server: server.to_owned(),
        channel: channel.to_owned(),
        messages: new
            .into_iter()
            .zip(log.messages.iter().skip(first))
            .map(|(new, m)| new.unwrap_or_else(|| shown(state, m)))
            .collect(),
        more_before: now.more_before,
        more_after: now.more_after,
        loaded: now.loaded,
        lines: now.lines.clone(),
    };
    let Some(told) = told else {
        let update = whole(&now, new);
        return (now, Some(update));
    };
    let has: HashSet<&str> = now.messages.iter().map(|p| p.id.as_str()).collect();
    let stayed = told.messages.iter().filter(|p| has.contains(&*p.id));
    let stays = now.messages.iter().filter(|p| had.contains_key(&*p.id));
    if !stayed.map(|p| &p.id).eq(stays.map(|p| &p.id)) {
        let update = whole(&now, new);
        return (now, Some(update));
    }
    let gone: Vec<String> = told
        .messages
        .iter()
        .filter(|p| !has.contains(&*p.id))
        .map(|p| p.id.clone())
        .collect();
    let (at, messages): (Vec<usize>, Vec<Shown>) = new
        .iter_mut()
        .enumerate()
        .filter_map(|(at, new)| Some((at, new.take()?)))
        .unzip();
    let same = (told.more_before, told.more_after, told.loaded, &told.lines)
        == (now.more_before, now.more_after, now.loaded, &now.lines);
    if gone.is_empty() && at.is_empty() && same {
        return (now, None);
    }
    let update = Update::Changes {
        server: server.to_owned(),
        channel: channel.to_owned(),
        gone,
        at,
        messages,
        total: now.messages.len(),
        more_before: now.more_before,
        more_after: now.more_after,
        loaded: now.loaded,
        lines: now.lines.clone(),
    };
    (now, Some(update))
}

/// A number that is another one once a message is to be drawn differently.
fn print(state: &State, m: &Message) -> u64 {
    let mut h = DefaultHasher::new();
    (m.seq, m.ts, m.at, m.ping, m.verified, m.seal, m.shut).hash(&mut h);
    (&m.author, &m.content, &m.meta).hash(&mut h);
    m.edit.as_ref().map(|e| e.ts).hash(&mut h);
    for r in &m.reactions {
        (&r.e, r.n, r.me).hash(&mut h);
    }
    for f in &m.files {
        (&f.id, &f.h, &f.n).hash(&mut h);
    }
    if m.meta.is_some() {
        state
            .members
            .get(&m.author)
            .is_some_and(|m| m.bot)
            .hash(&mut h);
    }
    h.finish()
}

fn shown(state: &State, m: &Message) -> Shown {
    let mut message = bounds::message(m);
    // The server says whom a message calls only when it is read again; its
    // author said so at once.
    message.ping |= m.verified && m.author != state.me.id && marks::pings(m, &state.me.id);
    Shown {
        blocks: pure::markup(&m.content),
        commands: state.commands_of(m),
        message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ME: &str = "aa";
    const HER: &str = "bb";

    fn state(read_seq: Option<i64>) -> State {
        let member = |id: &str| json!({ "id": id, "name": id, "role": "regular", "online": true });
        State::new(
            serde_json::from_value(json!({
                "server": { "id": "s", "name": "S", "open": false, "features": ["read"] },
                "me": member(ME), "members": [member(ME), member(HER)],
                "channels": [{ "id": "c", "name": "general", "kind": "text", "position": 0,
                    "last_seq": 9, "read_seq": read_seq }],
                "voice": [], "file_key": "",
            }))
            .unwrap(),
        )
    }

    fn message(seq: i64, id: &str, author: &str) -> Message {
        serde_json::from_value(
            json!({ "seq": seq, "id": id, "channel": "c", "author": author,
            "content": id, "ts": seq, "at": seq, "sig": "" }),
        )
        .unwrap()
    }

    fn log(ids: &[&str]) -> Log {
        let mut log = Log::default();
        log.messages = (0..).zip(ids).map(|(n, id)| message(n, id, HER)).collect();
        log.loaded = true;
        log
    }

    fn unsent(id: &str) -> Unsent {
        Unsent {
            id: id.into(),
            channel: "c".into(),
            content: String::new(),
            meta: None,
            ts: 0,
            blocks: Value::Null,
            failed: None,
            until: Instant::now() + ANSWER,
            lost: false,
        }
    }

    #[test]
    fn a_log_whose_messages_changed_places_is_told_whole() {
        let s = state(None);
        let (told, first) = difference(&s, "s", "c", &log(&["1", "2", "3"]), None);
        assert!(matches!(first, Some(Update::Log { .. })));
        let next = |ids: &[&str]| difference(&s, "s", "c", &log(ids), Some(&told)).1;
        assert!(next(&["1", "2", "3"]).is_none());
        assert!(matches!(next(&["2", "1", "3"]), Some(Update::Log { .. })));
        let Some(Update::Changes {
            gone, at, total, ..
        }) = next(&["1", "2", "3", "4", "5"])
        else {
            panic!("not what changed");
        };
        assert_eq!((gone.len(), at, total), (0, vec![3, 4], 5));
    }

    #[tokio::test]
    async fn another_s_message_under_our_id_confirms_nothing() {
        let mut chat = Conn {
            me: ME.into(),
            unsent: vec![unsent("1"), unsent("2")],
            ..Conn::default()
        };
        chat.unsent_came(&message(1, "1", HER));
        assert_eq!(chat.unsent.len(), 2);
        chat.unsent_came(&message(1, "1", ME));
        assert_eq!(chat.unsent.len(), 1);
        // Said to be refused twice: the first reason stays.
        chat.unsent_failed("2", "no".into());
        chat.unsent_failed("2", "still no".into());
        assert_eq!(chat.unsent[0].failed.as_deref(), Some("no"));
        assert_eq!(chat.due(true), None);
    }

    #[tokio::test]
    async fn what_was_read_here_holds_and_somebody_else_starts_anew() {
        let mut chat = Conn::default();
        let mut s = state(Some(3));
        chat.settle(&mut s);
        assert!(chat.owed.is_empty());
        chat.read.insert("c".into(), 7);
        chat.unsent.push(unsent("1"));
        // The server did not hear of it: it is told again.
        let mut s = state(Some(3));
        chat.settle(&mut s);
        assert_eq!(s.channels[0].read_seq, Some(7));
        assert_eq!(chat.owed.get("c"), Some(&7));
        assert_eq!(chat.unsent.len(), 1);
        // Never seen by this person: not all of it is unread.
        let mut s = state(None);
        s.me.id = HER.into();
        chat.settle(&mut s);
        assert_eq!(s.channels[0].read_seq, Some(9));
        assert!(chat.unsent.is_empty());
    }

    #[tokio::test]
    async fn an_unsent_message_keeps_its_conversation() {
        let dm = |channel: &str| schatter_core::wire::Dm {
            channel: channel.into(),
            peer: HER.into(),
            last_seq: 4,
            read_seq: Some(4),
            archived: None,
        };
        let mut chat = Conn {
            me: ME.into(),
            unsent: vec![Unsent {
                channel: "talk".into(),
                ..unsent("1")
            }],
            ..Conn::default()
        };
        let mut s = state(Some(3));
        s.dms = vec![dm("talk"), dm("other")];
        let ready = json!({ "t": "ready", "me": s.me, "server": s.server, "channels": [] });
        chat.hold(&mut s);
        s.apply(&Frame::parse(&ready.to_string()).unwrap());
        chat.settle(&mut s);
        assert_eq!(s.dms.len(), 1);
        assert_eq!(chat.unsent.len(), 1);
    }

    #[test]
    fn a_count_kotlin_cannot_hold_is_cut() {
        let mut m = message(1, "1", HER);
        m.reactions = serde_json::from_value(json!([{ "e": "x", "n": u32::MAX }])).unwrap();
        assert_eq!(
            shown(&state(None), &m).message.reactions[0].n,
            i32::MAX as u32
        );
    }
}
