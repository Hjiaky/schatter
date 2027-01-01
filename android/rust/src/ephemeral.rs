//! Ephemeral messages: handed to whoever is here now and kept by nobody.
//!
//! Everything of them is here, in memory: texts, files, and until when each
//! is shown. Kotlin is given what it draws, and takes the bytes of a file
//! through a door of its own ([`Files`]), so that they pass through no JSON
//! and end up in no log. When a message goes (its time is up, the person
//! puts it away, its server leaves the list), its bytes go with it: nothing
//! holds them but the message.
//!
//! What arrives is a server's. The core has checked the signature and that
//! it is of now; here it is held to what there may be of it, as the other
//! two clients do (`docs/ARCHITECTURE.md`, "Ephemeral messages").

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use schatter_core::ephemeral::{self as eph, Broken, Incoming, Piece, Seen};
use schatter_core::idfile::looks_like_identity;
use schatter_core::wire::{Dm, Ephemeral as Wire, Frame, MAX_CONTENT, Ready};
use schatter_core::{Seal, State};
use schatter_proto::valid_id;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::engine::{self, MAX_SERVERS, Out, Worker, at_once, until};
use crate::{bounds, pure};

/// Messages held of one server.
const ITEMS: usize = 200;
/// Of those, from any one author, so that one cannot take all the room.
const PER_AUTHOR: usize = 20;
/// Bytes of other people's files on their way in, over all servers, and
/// messages whose files are.
const ARRIVING: u64 = 64 * 1024 * 1024;
const TRANSFERS: usize = 32;
/// Bytes of files held at once, whole and arriving, over all servers.
const KEPT: u64 = 128 * 1024 * 1024;
/// How long the server has to say that it passed a message on, or a piece.
const SENT_WITHIN: Duration = Duration::from_secs(15);
const ACK_WITHIN: Duration = Duration::from_secs(30);
/// The time is looked at this often while there is something to end: the
/// clock tokio waits by stands still while the phone sleeps.
const LOOK: Duration = Duration::from_secs(30);
/// Own messages whose late answers are still known as theirs.
const OWN: usize = 32;
/// Conversations there can be, as in the other clients.
const DMS: usize = 1000;
/// Characters of what a server says that are shown.
const WORDS: usize = 200;

/// What someone wrote, which is printed nowhere.
#[derive(Clone, Deserialize)]
#[serde(transparent)]
pub struct Words(String);

impl std::fmt::Debug for Words {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "({} bytes)", self.0.len())
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Cmd {
    /// Says something. Its files come beside it ([`crate::Engine::ephemeral`]).
    /// Answered with [`Update::Said`].
    Say {
        server: String,
        channel: String,
        id: String,
        content: Words,
        /// Seconds it is to be shown.
        ttl: u32,
        #[serde(default)]
        files: Vec<Pick>,
        /// Photos go without where they were taken.
        #[serde(default)]
        strip: bool,
        #[serde(skip)]
        data: Vec<Loaded>,
    },
    /// Stops sending the files of one of ours.
    Stop { server: String, id: String },
    /// Forgets one here and now.
    Dismiss { server: String, id: String },
}

/// A file to go with a message.
#[derive(Debug, Clone, Deserialize)]
pub struct Pick {
    pub name: Words,
    #[serde(default)]
    pub spoiler: bool,
}

/// The bytes of a [`Pick`], and what was worked out of them on the thread
/// that brought them: hashing takes longer than the connections should wait.
pub struct Loaded {
    data: Arc<Vec<u8>>,
    hash: [u8; 32],
    kind: &'static str,
    /// An identity file: it holds a key, and is never sent.
    identity: bool,
}

impl std::fmt::Debug for Loaded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "({} bytes)", self.data.len())
    }
}

/// Puts the bytes of its files beside a message. `Err`: the command is not
/// one that carries them, which is a mistake of the app's.
pub fn load(cmd: &mut engine::Cmd, bytes: Vec<Vec<u8>>) -> Result<(), String> {
    let engine::Cmd::Ephemeral(Cmd::Say {
        files, data, strip, ..
    }) = cmd
    else {
        return Err("not a message with files".into());
    };
    if files.len() != bytes.len() || files.len() > eph::MAX_FILES {
        return Err("not as many files as were named".into());
    }
    *data = files
        .iter()
        .zip(bytes)
        .map(|(pick, bytes)| {
            let plain = strip.then(|| crate::upload::stripped_bytes(&bytes));
            (pick, plain.flatten().unwrap_or(bytes))
        })
        .map(|(pick, bytes)| Loaded {
            hash: eph::hash(&bytes),
            kind: kind_of(&bytes, &pick.name.0),
            identity: std::str::from_utf8(&bytes).is_ok_and(looks_like_identity),
            data: Arc::new(bytes),
        })
        .collect();
    Ok(())
}

#[derive(Debug, Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Update {
    /// All there are of a server, in the order they came.
    List { server: String, items: Vec<Shown> },
    /// How far the files of one are, in the order of the files.
    Progress {
        server: String,
        id: String,
        got: Vec<u64>,
    },
    /// One came from someone else: for marks and notifications, which
    /// outlive it and so are not told what it says.
    Came {
        server: String,
        channel: String,
        author: String,
        id: String,
    },
    /// The answer to [`Cmd::Say`]: it is on its way and in the list, or
    /// `why` it went nowhere (a key of `client/src/locales`, which may name
    /// the `limit` it ran into).
    Said {
        server: String,
        id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        why: Option<&'static str>,
        limit: u64,
    },
}

/// A message as it is drawn.
#[derive(Debug, Serialize)]
pub struct Shown {
    id: String,
    channel: String,
    author: String,
    content: String,
    /// The text as a tree ([`pure::markup`]).
    blocks: Value,
    /// For its place among messages: when the server passed it on, by its
    /// clock; ours, when it was sent.
    at: i64,
    /// When it goes (unix ms, this phone's clock).
    until: i64,
    files: Vec<ShownFile>,
    /// Sent from here.
    mine: bool,
    /// Ours: how many other people the server handed it to.
    #[serde(skip_serializing_if = "Option::is_none")]
    to: Option<u32>,
    /// Ours: it, or its files, are still going out.
    sending: bool,
    /// Ours: why it was not (wholly) sent. A key, or the server's words.
    #[serde(skip_serializing_if = "Option::is_none")]
    failed: Option<String>,
    /// How it came, or went.
    #[serde(skip_serializing_if = "Seal::is_plain")]
    seal: Seal,
}

#[derive(Debug, Serialize)]
pub struct ShownFile {
    name: String,
    size: u64,
    spoiler: bool,
    got: u64,
    /// It can be had from [`Files`].
    whole: bool,
    /// What it is by its bytes, once it is whole.
    kind: &'static str,
    /// A picture that may be shown as one.
    picture: bool,
    /// Why it will not arrive: a key.
    #[serde(skip_serializing_if = "Option::is_none")]
    why: Option<&'static str>,
}

/// The files that are here whole, for whoever draws or saves them. It holds
/// none itself: a message that goes takes its files with it.
#[derive(Clone, Default)]
pub struct Files(Arc<Mutex<Known>>);

/// By server, message and place among its files.
type Known = HashMap<(String, String, usize), Weak<Vec<u8>>>;

impl Files {
    fn put(&self, server: &str, id: &str, file: usize, data: &Arc<Vec<u8>>) {
        let mut known = self.0.lock().unwrap_or_else(|e| e.into_inner());
        known.retain(|_, data| data.strong_count() > 0);
        known.insert(
            (server.to_owned(), id.to_owned(), file),
            Arc::downgrade(data),
        );
    }

    /// Up to `len` bytes from `at`; none at its end, and `None` where there
    /// is no such file, or none any more.
    pub fn read(
        &self,
        server: &str,
        id: &str,
        file: usize,
        at: u64,
        len: usize,
    ) -> Option<Vec<u8>> {
        let data = {
            let known = self.0.lock().unwrap_or_else(|e| e.into_inner());
            known
                .get(&(server.to_owned(), id.to_owned(), file))?
                .upgrade()?
        };
        let from = usize::try_from(at).unwrap_or(usize::MAX).min(data.len());
        let to = from.saturating_add(len).min(data.len());
        data.get(from..to).map(<[u8]>::to_vec)
    }
}

struct File {
    name: String,
    size: u64,
    spoiler: bool,
    /// The type its sender gave: a picture is shown as one only where that
    /// and its bytes agree.
    mime: String,
    /// Bytes that arrived; of ours, that went out.
    got: u64,
    data: Option<Arc<Vec<u8>>>,
    kind: &'static str,
    why: Option<&'static str>,
}

/// The files of one of ours on their way out.
struct Going {
    files: Vec<Arc<Vec<u8>>>,
    /// Where the next piece starts.
    file: usize,
    at: usize,
    piece: usize,
    /// The piece that is out: its file, and where it ends.
    last: Option<(usize, u64)>,
}

struct Item {
    id: String,
    channel: String,
    author: String,
    content: String,
    blocks: Value,
    at: i64,
    /// When it goes, by the clock on the wall and by one nobody can set:
    /// whichever is first.
    until: i64,
    end: Instant,
    files: Vec<File>,
    mine: bool,
    to: Option<u32>,
    sending: bool,
    failed: Option<String>,
    /// Ours: when the server has to have answered.
    due: Option<Instant>,
    going: Option<Going>,
    incoming: Option<Incoming>,
    seal: Seal,
}

impl Item {
    fn fail(&mut self, why: impl Into<String>) {
        if self.sending {
            self.sending = false;
            self.failed = Some(why.into());
        }
        self.due = None;
        self.going = None;
    }

    /// What has not arrived will not.
    fn broken(&mut self, why: &'static str) {
        self.incoming = None;
        for f in &mut self.files {
            if f.data.is_none() {
                f.why.get_or_insert(why);
            }
        }
    }

    /// Bytes promised to it that are not here yet.
    fn arriving(&self) -> u64 {
        if self.incoming.is_none() {
            return 0;
        }
        self.files
            .iter()
            .filter(|f| f.data.is_none() && f.why.is_none())
            .fold(0, |n, f| n.saturating_add(f.size))
    }

    fn whole(&self) -> u64 {
        self.files
            .iter()
            .filter_map(|f| f.data.as_ref())
            .fold(0, |n, d| n.saturating_add(d.len() as u64))
    }

    fn over(&self, now_ms: i64, now: Instant) -> bool {
        self.until <= now_ms || self.end <= now
    }

    fn shown(&self) -> Shown {
        Shown {
            id: self.id.clone(),
            channel: self.channel.clone(),
            author: self.author.clone(),
            content: self.content.clone(),
            blocks: self.blocks.clone(),
            at: self.at,
            until: self.until,
            files: self
                .files
                .iter()
                .map(|f| ShownFile {
                    name: f.name.clone(),
                    size: f.size,
                    spoiler: f.spoiler,
                    got: f.got,
                    whole: f.data.is_some(),
                    kind: f.kind,
                    picture: f.mime.starts_with("image/") && is_picture(f.kind),
                    why: f.why,
                })
                .collect(),
            mine: self.mine,
            to: self.to,
            sending: self.sending,
            failed: self.failed.clone(),
            seal: self.seal,
        }
    }
}

/// What a connection has of them. They outlast the connection, not the
/// server's place in the list.
#[derive(Default)]
pub(crate) struct Conn {
    /// Who is there, and on which server: what came for someone else is not
    /// shown to them.
    of: (String, String),
    blocked: BTreeSet<String>,
    items: Vec<Item>,
    /// The last messages of ours, gone or not.
    own: VecDeque<String>,
    changed: bool,
    /// Those of which only how far their files are has changed.
    moved: BTreeSet<String>,
}

impl Conn {
    pub(crate) fn dirty(&self) -> bool {
        self.changed || !self.moved.is_empty()
    }

    fn item(&mut self, id: &str) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    /// The connection is gone: nothing more arrives, and nothing more of
    /// ours goes out.
    pub(crate) fn broke_off(&mut self) {
        for item in &mut self.items {
            if item.sending || item.incoming.is_some() {
                item.fail("core.conn.brokeOff");
                if !item.mine {
                    item.broken("core.conn.brokeOff");
                }
                self.changed = true;
            }
        }
    }

    /// What the server says of who is there, with every `ready`.
    pub(crate) fn ready(&mut self, ready: &Ready) {
        let of = (ready.me.id.clone(), ready.server.id.clone());
        if self.of != of {
            self.changed |= !self.items.is_empty();
            self.items.clear();
            self.of = of;
        }
        self.blocked = ready.blocked.iter().cloned().collect();
    }
}

/// What tells the worker that something of theirs is due.
pub(crate) enum Event {
    /// One of ours, or a piece of it, could not be handed to the server.
    Failed {
        server: String,
        id: String,
        why: String,
    },
    Time,
}

/// Their side of the worker.
pub(crate) struct Ephemeral {
    out: Out,
    pub(crate) files: Files,
    /// Which were taken, by server: it outlasts connections, and a server
    /// that was taken out of the list and put back.
    seen: BTreeMap<String, Seen>,
    tx: mpsc::Sender<Event>,
    rx: mpsc::Receiver<Event>,
    /// When something ends or is due.
    wake: Option<Instant>,
}

impl Ephemeral {
    pub(crate) fn new(out: Out) -> Self {
        let (tx, rx) = mpsc::channel(16);
        Self {
            out,
            files: Files::default(),
            seen: BTreeMap::new(),
            tx,
            rx,
            wake: None,
        }
    }

    pub(crate) async fn next(&mut self) -> Event {
        tokio::select! {
            Some(event) = self.rx.recv() => event,
            () = until(self.wake) => Event::Time,
        }
    }

    /// Whether this one is taken for the first time.
    fn first(&mut self, server: &str, e: &Wire, now: i64) -> bool {
        if !self.seen.contains_key(server)
            && self.seen.len() >= MAX_SERVERS * 2
            && let Some(least) = self
                .seen
                .iter()
                .min_by_key(|(_, seen)| seen.len())
                .map(|(k, _)| k.clone())
        {
            self.seen.remove(&least);
        }
        self.seen
            .entry(server.to_owned())
            .or_default()
            .first(e, now)
    }
}

impl Worker {
    pub(crate) async fn eph_command(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Say {
                server,
                channel,
                id,
                content,
                ttl,
                files,
                data,
                strip: _,
            } => {
                let text = content.0.trim().to_owned();
                let (why, limit) =
                    match self.eph_say(&server, &channel, &id, text, ttl, files, data) {
                        Ok(()) => (None, 0),
                        Err((why, limit)) => (Some(why), limit),
                    };
                let said = Update::Said {
                    server,
                    id,
                    why,
                    limit,
                };
                self.eph.out.tell(engine::Update::Ephemeral(said)).await;
            }
            Cmd::Stop { server, id } => {
                let stopped = self
                    .conns
                    .get_mut(&server)
                    .and_then(|c| c.eph.item(&id))
                    .filter(|i| i.mine && i.sending)
                    .map(|i| i.fail("chat.eph.stopped"))
                    .is_some();
                if stopped {
                    self.eph_changed(&server);
                    self.eph_cancel(&server, id);
                }
            }
            Cmd::Dismiss { server, id } => {
                let Some(conn) = self.conns.get_mut(&server) else {
                    return;
                };
                let Some(at) = conn.eph.items.iter().position(|i| i.id == id) else {
                    return;
                };
                let gone = conn.eph.items.remove(at);
                self.eph_changed(&server);
                if gone.mine && gone.sending {
                    self.eph_cancel(&server, id);
                }
            }
        }
        self.eph_alarm();
    }

    fn eph_changed(&mut self, server: &str) {
        if let Some(conn) = self.conns.get_mut(server) {
            conn.eph.changed = true;
            self.flush_soon();
        }
    }

    fn eph_cancel(&self, server: &str, id: String) {
        if let Some(handle) = self.handle(server) {
            // One that does not go out ends with the connection.
            let _ = at_once(handle.eph_cancel(&id));
        }
    }

    /// Sends one and shows it here, or says why not. Held to what the
    /// server takes and what others read.
    #[allow(clippy::too_many_arguments)]
    fn eph_say(
        &mut self,
        server: &str,
        channel: &str,
        id: &str,
        text: String,
        ttl: u32,
        picks: Vec<Pick>,
        data: Vec<Loaded>,
    ) -> Result<(), (&'static str, u64)> {
        let handle = self.handle(server).ok_or(("core.conn.notConnected", 0))?;
        let room = KEPT.saturating_sub(self.eph_held().0);
        let conn = self
            .conns
            .get_mut(server)
            .ok_or(("core.conn.notConnected", 0))?;
        let state = conn.state.as_ref().ok_or(("core.conn.notConnected", 0))?;
        let limits = state.server.limits;
        let failed = Err(("core.msg.sendingFailed", 0));
        if !valid_id(id)
            || conn.eph.item(id).is_some()
            || !(eph::MIN_TTL..=eph::MAX_TTL).contains(&ttl)
            || picks.len() != data.len()
            || (text.is_empty() && data.is_empty())
        {
            return failed;
        }
        if text.chars().count() > limits.content {
            return Err(("chat.message.tooLong", limits.content as u64));
        }
        let most = limits.files_per_msg.min(eph::MAX_FILES);
        if data.len() > most {
            return Err(("core.msg.filesPerMsg", most as u64));
        }
        let most = limits.eph_files.min(eph::MAX_BYTES);
        let total = data
            .iter()
            .fold(0u64, |n, d| n.saturating_add(d.data.len() as u64));
        if total > most {
            return Err(("chat.eph.tooLarge", most));
        }
        if data.iter().any(|d| d.data.is_empty()) {
            return Err(("core.file.empty", 0));
        }
        if data.iter().any(|d| d.identity) {
            return Err(("settings.identity.neverSent", 0));
        }
        if data.iter().map(|d| d.hash).collect::<BTreeSet<_>>().len() != data.len() {
            return Err(("chat.file.duplicate", 0));
        }
        let listed: Vec<eph::File> = picks
            .iter()
            .zip(&data)
            .map(|(pick, d)| eph::File {
                name: eph::file_name(&pick.name.0),
                size: d.data.len() as u64,
                hash: d.hash,
                mime: d.kind.to_owned(),
                spoiler: pick.spoiler,
            })
            .collect();
        if !listed.is_empty() && eph::meta(&listed).len() > limits.meta {
            return Err(("core.msg.metaTooBig", 0));
        }

        // Sealed where the conversation is, and then a little larger.
        let datas = data.iter().map(|d| d.data.clone()).collect();
        let packed = handle
            .pack(channel, id, &listed, datas)
            .map_err(|e| match e {
                schatter_core::Error::InDoubt => ("chat.sealed.doubt", 0),
                _ => ("core.msg.sendingFailed", 0),
            })?;
        if !packed.is_empty() && packed.len() > most {
            return Err(("chat.eph.tooLarge", most));
        }
        let seal = match state.seals(channel) {
            Some(true) => Seal::Open,
            _ if schatter_proto::is_enc_channel(channel) => Seal::Open,
            _ => Seal::Plain,
        };

        let now = now_ms();
        let shown = Duration::from_secs(u64::from(ttl));
        // Ours are held to the same room as those that arrive: past it a
        // picture of ours is sent and not shown.
        let keep = total <= room;
        let mut files = Vec::with_capacity(listed.len());
        for (at, (f, d)) in listed.iter().zip(&data).enumerate() {
            if keep {
                self.eph.files.put(server, id, at, &d.data);
            }
            files.push(File {
                name: f.name.clone(),
                size: f.size,
                spoiler: f.spoiler,
                mime: f.mime.clone(),
                got: 0,
                data: keep.then(|| d.data.clone()),
                kind: d.kind,
                why: None,
            });
        }
        if conn.eph.items.len() >= ITEMS {
            conn.eph.items.remove(0);
        }
        if conn.eph.own.len() >= OWN {
            conn.eph.own.pop_front();
        }
        conn.eph.own.push_back(id.to_owned());
        let author = state.me.id.clone();
        // The server has it signed and could hand it back to us.
        self.eph.first(
            server,
            &Wire {
                id: id.to_owned(),
                channel: channel.to_owned(),
                author: author.clone(),
                ts: now.saturating_add(SENT_WITHIN.as_millis() as i64),
                ttl,
                content: String::new(),
                meta: None,
                sig: String::new(),
                at: now,
                seal,
                parts: None,
            },
            now,
        );
        conn.eph.items.push(Item {
            id: id.to_owned(),
            channel: channel.to_owned(),
            author,
            blocks: pure::markup(&text),
            content: text.clone(),
            at: now,
            until: now.saturating_add(i64::from(ttl).saturating_mul(1000)),
            end: Instant::now() + shown,
            files,
            mine: true,
            to: None,
            sending: true,
            failed: None,
            due: Some(Instant::now() + SENT_WITHIN),
            going: (!data.is_empty()).then(|| Going {
                files: packed.data().to_vec(),
                file: 0,
                at: 0,
                piece: limits.eph_piece.clamp(1024, eph::MAX_PIECE),
                last: None,
            }),
            incoming: None,
            seal,
        });
        conn.eph.changed = true;
        let tx = self.eph.tx.clone();
        let (server, channel, id) = (server.to_owned(), channel.to_owned(), id.to_owned());
        tokio::spawn(async move {
            let sent = handle
                .ephemeral_as(&id, &channel, &text, &packed, ttl)
                .await;
            if let Err(e) = sent {
                let why = match e {
                    schatter_core::Error::InDoubt => "chat.sealed.doubt".to_owned(),
                    e => crate::encrypted::why(&e),
                };
                let _ = tx.send(Event::Failed { server, id, why }).await;
            }
        });
        self.flush_soon();
        Ok(())
    }

    /// Whether a frame was about them: then nobody else hears of it.
    pub(crate) async fn eph_frame(&mut self, server: &str, frame: &Frame) -> bool {
        match frame {
            Frame::Eph { e } => self.eph_came(server, e).await,
            Frame::EphPiece { id, file, at, data } => self.eph_piece(server, id, *file, *at, data),
            Frame::EphSent { id, to, relay } => {
                let Some(conn) = self.conns.get_mut(server) else {
                    return true;
                };
                let own = conn.eph.own.contains(id);
                let waiting = |i: &&mut Item| i.mine && i.sending && i.to.is_none();
                let Some(item) = conn.eph.item(id).filter(waiting) else {
                    // Stopped or put away before the server had it, and the
                    // cancel came too early to stop anything: whoever got it
                    // would wait for files that do not come.
                    let stopped = conn.eph.item(id).is_none_or(|i| !i.sending);
                    if own && *relay && stopped {
                        self.eph_cancel(server, id.clone());
                    }
                    return true;
                };
                item.to = Some(u32::try_from(*to).unwrap_or(u32::MAX).min(i32::MAX as u32));
                item.due = None;
                if !*relay || item.going.is_none() {
                    item.sending = false;
                    item.going = None;
                }
                self.eph_changed(server);
                if *relay {
                    self.eph_next(server, id);
                }
            }
            Frame::EphAck { id } => {
                let waited = self
                    .conns
                    .get_mut(server)
                    .and_then(|c| c.eph.item(id))
                    .and_then(|i| i.going.as_ref())
                    .is_some_and(|g| g.last.is_some());
                if waited {
                    self.eph_next(server, id);
                }
            }
            Frame::EphEnd { id, reason } => {
                if let Some(item) = self.conns.get_mut(server).and_then(|c| c.eph.item(id)) {
                    let why = ended(reason, item.mine);
                    if item.mine {
                        item.fail(why);
                    } else {
                        item.broken(why);
                    }
                    self.eph_changed(server);
                }
            }
            Frame::Error {
                code,
                message,
                reference: Some(id),
                ..
            } => {
                let Some(conn) = self.conns.get_mut(server) else {
                    return false;
                };
                if !conn.eph.own.contains(id) {
                    return false;
                }
                if let Some(item) = conn.eph.item(id).filter(|i| i.mine && i.sending) {
                    item.fail(match (code.as_str(), message.is_empty()) {
                        ("guest", _) => "core.guest.refused".to_owned(),
                        (code, true) => code.chars().take(WORDS).collect(),
                        _ => message.chars().take(WORDS).collect(),
                    });
                    self.eph_changed(server);
                }
            }
            Frame::Ready(ready) => {
                if let Some(conn) = self.conns.get_mut(server) {
                    conn.eph.ready(ready);
                }
                return false;
            }
            Frame::DmSettings { blocked, .. } => {
                if let Some(conn) = self.conns.get_mut(server) {
                    conn.eph.blocked = blocked.iter().cloned().collect();
                }
                return false;
            }
            _ => return false,
        }
        self.eph_alarm();
        true
    }

    /// Bytes of files held or promised, those of them still on their way,
    /// and to how many messages, over all servers.
    fn eph_held(&self) -> (u64, u64, usize) {
        let items = self.conns.values().flat_map(|c| &c.eph.items);
        items.fold((0, 0, 0), |(all, arriving, transfers), i| {
            let coming = i.arriving();
            (
                all.saturating_add(i.whole()).saturating_add(coming),
                arriving.saturating_add(coming),
                transfers + usize::from(i.incoming.is_some()),
            )
        })
    }

    /// Someone's message arrived. Its author signed it, for now, or the core
    /// would not have passed it on.
    async fn eph_came(&mut self, server: &str, e: &Wire) {
        let now = now_ms();
        let left = eph::until(e, now).saturating_sub(now);
        // A list of files nobody can read is no message.
        let Some(files) = eph::files(e.meta.as_deref()) else {
            return;
        };
        // Anyone can sign, and so say as much as a frame holds: here no more
        // than a message has room for.
        let long = e.content.len() > MAX_CONTENT || e.author.len() > 64 || e.channel.len() > 64;
        if left <= 0
            || long
            || !valid_id(&e.id)
            || (e.content.trim().is_empty() && files.is_empty() && e.seal != Seal::Shut)
        {
            return;
        }
        let (held, arriving, transfers) = self.eph_held();
        let Some(conn) = self.conns.get_mut(server) else {
            return;
        };
        let Some(state) = conn.state.as_mut() else {
            return;
        };
        let theirs = |i: &&Item| !i.mine && i.author == e.author;
        if conn.eph.blocked.contains(&e.author)
            || conn.eph.items.iter().any(|i| i.id == e.id)
            || conn.eph.items.len() >= ITEMS
            || conn.eph.items.iter().filter(theirs).count() >= PER_AUTHOR
        {
            return;
        }
        let known =
            state.channel(&e.channel).is_some() || state.dms.iter().any(|d| d.channel == e.channel);
        if !known && !begins(state, e) {
            return;
        }
        // Once, whatever became of it: a server holds the signed message and
        // could hand it out again after it was read and put away.
        if !self.eph.first(server, e, now) {
            return;
        }
        if !known {
            state.dms.push(Dm {
                channel: e.channel.clone(),
                peer: e.author.clone(),
                last_seq: 0,
                read_seq: Some(0),
                archived: None,
            });
            conn.dirty.channels = true;
        }
        let total = files.iter().fold(0u64, |n, f| n.saturating_add(f.size));
        let room = total <= state.server.limits.eph_files.min(eph::MAX_BYTES)
            && arriving.saturating_add(total) <= ARRIVING
            && held.saturating_add(total) <= KEPT
            && transfers < TRANSFERS;
        let theirs = e.author != state.me.id;
        conn.eph.items.push(Item {
            id: e.id.clone(),
            channel: e.channel.clone(),
            author: e.author.clone(),
            content: e.content.clone(),
            blocks: pure::markup(&e.content),
            at: e.at,
            until: now.saturating_add(left),
            end: Instant::now() + Duration::from_millis(left.unsigned_abs()),
            incoming: (room && !files.is_empty()).then(|| Incoming::of(e, &files)),
            files: files
                .into_iter()
                .map(|f| File {
                    name: f.name,
                    size: f.size,
                    spoiler: f.spoiler,
                    mime: f.mime,
                    got: 0,
                    data: None,
                    kind: "",
                    why: (!room).then_some("chat.eph.tooMuch"),
                })
                .collect(),
            // Even from another device of ours it arrived here.
            mine: false,
            to: None,
            sending: false,
            failed: None,
            due: None,
            going: None,
            seal: e.seal,
        });
        self.eph_changed(server);
        if theirs {
            let came = Update::Came {
                server: server.to_owned(),
                channel: e.channel.clone(),
                author: e.author.clone(),
                id: e.id.clone(),
            };
            self.eph.out.tell(engine::Update::Ephemeral(came)).await;
        }
    }

    fn eph_piece(&mut self, server: &str, id: &str, file: u32, at: u64, data: &str) {
        let Some(conn) = self.conns.get_mut(server) else {
            return;
        };
        let Some(item) = conn.eph.items.iter_mut().find(|i| i.id == id && !i.mine) else {
            return;
        };
        let Some(incoming) = item.incoming.as_mut() else {
            return;
        };
        match incoming.take(file, at, data) {
            Ok(Piece::More) => {
                let file = usize::try_from(file).unwrap_or(usize::MAX);
                if let Some(f) = item.files.get_mut(file) {
                    f.got = incoming.got(file);
                }
                conn.eph.moved.insert(id.to_owned());
            }
            Ok(Piece::Whole { file, data }) => {
                if let Some(f) = item.files.get_mut(file) {
                    let data = Arc::new(data);
                    self.eph.files.put(server, id, file, &data);
                    f.got = f.size;
                    f.kind = kind_of(&data, &f.name);
                    f.data = Some(data);
                }
                conn.eph.changed = true;
            }
            Err((file, broken)) => {
                // One that is over stays what it was.
                if let Some(f) = item.files.get_mut(file)
                    && f.data.is_none()
                    && f.why.is_none()
                {
                    f.why = Some(match broken {
                        Broken::OutOfOrder => "chat.eph.damaged",
                        Broken::NotSigned => "core.file.notSigned",
                    });
                    conn.eph.changed = true;
                }
            }
        }
        if incoming.over() {
            item.incoming = None;
        }
        if conn.eph.dirty() {
            self.flush_soon();
        }
    }

    /// The last piece of ours went through, or the message did: the next.
    fn eph_next(&mut self, server: &str, id: &str) {
        let Some(handle) = self.handle(server) else {
            return;
        };
        let Some(conn) = self.conns.get_mut(server) else {
            return;
        };
        let Some(item) = conn.eph.items.iter_mut().find(|i| i.id == id && i.mine) else {
            return;
        };
        let Some(going) = item.going.as_mut() else {
            return;
        };
        if let Some((file, end)) = going.last.take()
            && let Some(f) = item.files.get_mut(file)
        {
            // Of a sealed file a little more goes out than it has.
            f.got = end.min(f.size);
            conn.eph.moved.insert(id.to_owned());
        }
        while going
            .files
            .get(going.file)
            .is_some_and(|f| going.at >= f.len())
        {
            going.file += 1;
            going.at = 0;
        }
        let next = going.files.get(going.file).and_then(|data| {
            let end = going.at.saturating_add(going.piece).min(data.len());
            Some((end, data.get(going.at..end)?.to_vec()))
        });
        let Some((end, piece)) = next else {
            item.sending = false;
            item.due = None;
            item.going = None;
            conn.eph.changed = true;
            self.flush_soon();
            return;
        };
        let (file, at) = (going.file, going.at);
        going.at = end;
        going.last = Some((file, end as u64));
        item.due = Some(Instant::now() + ACK_WITHIN);
        let tx = self.eph.tx.clone();
        let (server, id) = (server.to_owned(), id.to_owned());
        tokio::spawn(async move {
            let file = u32::try_from(file).unwrap_or(u32::MAX);
            if let Err(e) = handle.eph_piece(&id, file, at as u64, &piece).await {
                let why = e.to_string();
                let _ = tx.send(Event::Failed { server, id, why }).await;
            }
        });
        self.flush_soon();
    }

    pub(crate) fn eph_event(&mut self, event: Event) {
        match event {
            Event::Failed { server, id, why } => {
                if let Some(item) = self.conns.get_mut(&server).and_then(|c| c.eph.item(&id)) {
                    item.fail(why);
                    self.eph_changed(&server);
                }
                self.eph_alarm();
            }
            Event::Time => self.eph_sweep(),
        }
    }

    /// What has had its time goes, and what the server did not answer in
    /// time has failed.
    pub(crate) fn eph_sweep(&mut self) {
        let (now_ms, now) = (now_ms(), Instant::now());
        let mut stop = Vec::new();
        let mut any = false;
        for (server, conn) in &mut self.conns {
            let before = conn.eph.items.len();
            conn.eph.items.retain(|i| {
                let over = i.over(now_ms, now);
                if over && i.mine && i.sending {
                    stop.push((server.clone(), i.id.clone()));
                }
                !over
            });
            conn.eph.changed |= conn.eph.items.len() != before;
            for item in &mut conn.eph.items {
                if item.due.is_some_and(|due| due <= now) {
                    item.fail("core.conn.noResponse");
                    conn.eph.changed = true;
                }
            }
            any |= conn.eph.changed;
        }
        for (server, id) in stop {
            self.eph_cancel(&server, id);
        }
        if any {
            self.flush_soon();
        }
        self.eph_alarm();
    }

    /// Sets when [`Ephemeral::next`] has to look again.
    fn eph_alarm(&mut self) {
        let items = self.conns.values().flat_map(|c| &c.eph.items);
        self.eph.wake = items
            .flat_map(|i| [Some(i.end), i.due])
            .flatten()
            .min()
            .map(|at| at.min(Instant::now() + LOOK));
    }

    pub(crate) async fn eph_flush(&mut self, server: &str) {
        let Some(conn) = self.conns.get_mut(server) else {
            return;
        };
        let moved = std::mem::take(&mut conn.eph.moved);
        let mut updates = Vec::new();
        if std::mem::take(&mut conn.eph.changed) {
            // What there is no room for in an update are the oldest.
            let mut items = bounds::fit(conn.eph.items.iter().rev().map(Item::shown), bounds::LOG);
            items.reverse();
            updates.push(Update::List {
                server: server.to_owned(),
                items,
            });
        } else {
            for item in conn.eph.items.iter().filter(|i| moved.contains(&i.id)) {
                updates.push(Update::Progress {
                    server: server.to_owned(),
                    id: item.id.clone(),
                    got: item.files.iter().map(|f| f.got).collect(),
                });
            }
        }
        for update in updates {
            self.eph.out.tell(engine::Update::Ephemeral(update)).await;
        }
    }
}

/// Whether one from a channel nobody here knows begins a conversation: it is
/// ours with its author if its id says so.
fn begins(state: &State, e: &Wire) -> bool {
    let me = &state.me.id;
    e.author != *me
        && state.dms.len() < DMS
        && schatter_proto::dm_channel_id(&state.server.id, me, &e.author) == e.channel
}

/// Why the server ended a transfer.
fn ended(reason: &str, mine: bool) -> &'static str {
    match reason {
        "gone" if mine => "chat.eph.stopped",
        "gone" => "chat.eph.senderGone",
        "behind" => "chat.eph.behind",
        "access" if mine => "chat.eph.nobody",
        "access" => "chat.eph.access",
        "damaged" => "chat.eph.damaged",
        "nobody" => "chat.eph.nobody",
        _ => "chat.eph.stalled",
    }
}

/// What a file is by its first bytes, or else by its name.
fn kind_of(data: &[u8], name: &str) -> &'static str {
    let starts = |magic: &[u8]| data.starts_with(magic);
    let form = |of: &[u8]| starts(b"RIFF") && data.get(8..12) == Some(of);
    if starts(b"\x89PNG\r\n\x1a\n") {
        return "image/png";
    } else if starts(b"\xff\xd8\xff") {
        return "image/jpeg";
    } else if starts(b"GIF87a") || starts(b"GIF89a") {
        return "image/gif";
    } else if form(b"WEBP") {
        return "image/webp";
    } else if starts(b"%PDF-") {
        return "application/pdf";
    } else if starts(b"OggS") {
        return "audio/ogg";
    } else if starts(b"ID3") || starts(b"\xff\xfb") {
        return "audio/mpeg";
    } else if form(b"WAVE") {
        return "audio/wav";
    } else if data.get(4..8) == Some(b"ftyp") {
        return "video/mp4";
    } else if starts(b"\x1a\x45\xdf\xa3") {
        return "video/webm";
    }
    let ending = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ending.as_str() {
        "txt" | "md" | "log" => "text/plain",
        "json" => "application/json",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

fn is_picture(kind: &str) -> bool {
    matches!(
        kind,
        "image/png" | "image/jpeg" | "image/gif" | "image/webp"
    )
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_photo_goes_without_its_place() {
        // A JPEG of nothing but an APP1 segment and an empty scan.
        let photo = b"\xff\xd8\xff\xe1\x00\x08Exif51\xff\xda\x00\x02\x01\xff\xd9".to_vec();
        for (strip, there) in [(true, false), (false, true)] {
            let mut cmd: engine::Cmd = serde_json::from_value(serde_json::json!({
                "area": "ephemeral", "t": "say", "server": "s", "channel": "c", "id": "i",
                "content": "", "ttl": 30, "strip": strip, "files": [{ "name": "a.jpg" }],
            }))
            .unwrap();
            load(&mut cmd, vec![photo.clone()]).unwrap();
            let engine::Cmd::Ephemeral(Cmd::Say { data, .. }) = cmd else {
                panic!()
            };
            assert_eq!(data[0].data.windows(4).any(|w| w == b"Exif"), there);
            assert_eq!(data[0].hash, eph::hash(&data[0].data));
        }
    }
}
