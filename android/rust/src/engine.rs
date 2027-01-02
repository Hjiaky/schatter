//! The connections to the servers, on threads of their own.
//!
//! Every server in the list has a connection, all at once, as in the other
//! clients. A server is known by its address in one spelling
//! ([`crate::pure::canonical`]). Kotlin sends [`Cmd`]s and is given
//! [`Update`]s; it holds no state of its own that this side has.
//!
//! The server is not trusted: the core checks what it says, a flood waits
//! in the bounded queues between here and there, and whatever fails ends a
//! connection, which is then made again, and nothing else.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc as std_mpsc;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use schatter_core::state::Changed;
use schatter_core::wire::{
    Action, CaseState, Channel, Dm, Frame, Group, Member, Ready, Request, ServerInfo, Soundboard,
    Storage, VoiceState,
};
use schatter_core::{
    Address, Closed, Error, Event, Handle, Identity, Options, Pins, Session, State, Timeouts,
};
use serde::{Deserialize, Serialize};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::pure::canonical;
use crate::{bounds, chat, encrypted, ephemeral, marks, media, retry, sounds, upload, voice};

/// The most servers there can be, as in the native client.
pub const MAX_SERVERS: usize = 64;
/// The most identities.
const MAX_IDENTITIES: usize = 32;
/// Updates that may wait for Kotlin, in [`bounds::WAITING`] bytes at most.
/// Past either the connections wait.
const UPDATES: usize = 256;
/// Events of one connection that may wait for the worker, or be with it:
/// however much a server says, another one's turn comes after so few.
const TURNS: usize = 2;
/// After its changes were told, a server's next ones wait this many times
/// as long as that took: one whose state is huge, or changes without end,
/// leaves most of the time to the others.
const REST: u32 = 4;
/// How many times a server is being told something nobody waits for, and how
/// much of it goes into its queue at a time.
const TELLS: usize = 8;
const TELLS_AT_ONCE: usize = 64;
/// How long changes are gathered before they are told: a frame of a screen.
const GATHER: Duration = Duration::from_millis(16);
/// How long a connection has to hold before a loss starts the waits anew.
const HELD: Duration = Duration::from_secs(30);

/// What the app starts with: what Kotlin has kept.
#[derive(Debug, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub identities: Vec<Own>,
    #[serde(default)]
    pub servers: Vec<Kept>,
    /// A folder of the app's own for what can be fetched again.
    pub cache: String,
    /// One for what cannot: whom nothing is written to in the clear any
    /// more ([`Pins`]). Without it that is known until the app ends.
    #[serde(default)]
    pub keep: Option<String>,
    /// This phone as a device in encrypted channels, and where it keeps
    /// what that takes: made with the key, which is in no text. Without it
    /// there are none.
    #[serde(skip)]
    pub devices: Option<encrypted::Kept>,
    /// How long a server is waited for; a test waits less.
    #[serde(skip)]
    pub timeouts: Timeouts,
}

/// One of the person's identities. The first is the one used where none is
/// named.
#[derive(Clone, Deserialize)]
pub struct Own {
    pub secret: String,
    #[serde(default)]
    pub name: String,
}

/// Never the secret, wherever it ends up being printed.
impl std::fmt::Debug for Own {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Own")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// A server as it was kept.
#[derive(Debug, Clone, Deserialize)]
pub struct Kept {
    pub address: String,
    /// The key it had: another one at this address is not let in.
    #[serde(default)]
    pub pin: Option<String>,
    /// Whose id goes there.
    #[serde(default)]
    pub who: Option<String>,
}

/// What Kotlin asks for, by area. On the wire: `{"area": "chat", "t": "say", …}`.
#[derive(Debug, Deserialize)]
#[serde(tag = "area", rename_all = "snake_case")]
pub enum Cmd {
    Server(ServerCmd),
    Chat(chat::Cmd),
    Voice(voice::Cmd),
    Media(media::Cmd),
    Sounds(sounds::Cmd),
    Upload(upload::Cmd),
    Ephemeral(ephemeral::Cmd),
    Encrypted(encrypted::Cmd),
}

#[derive(Debug, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ServerCmd {
    /// Adds a server, or goes to it again with an invite or as another.
    Add {
        address: String,
        #[serde(default)]
        invite: Option<String>,
        #[serde(default)]
        claim: Option<String>,
        #[serde(default)]
        who: Option<String>,
    },
    Remove {
        server: String,
    },
    /// Tries again now. `trust`: the person takes the key the server has.
    Retry {
        server: String,
        #[serde(default)]
        trust: bool,
    },
    /// The network is back, or the app is: whatever waits tries now.
    Wake,
    /// Whether the app is in front of the person. While it is not, what
    /// comes into an open channel is not seen, and counts.
    Front {
        on: bool,
    },
    /// The identities as they are now (made, taken in, renamed, removed).
    Identities {
        identities: Vec<Own>,
    },
    /// Any request that is not signed, as the protocol writes it
    /// (`core/src/wire.rs`, `Request`). The answer comes as
    /// [`Update::Frame`].
    Ask {
        server: String,
        request: Request,
    },
    /// Anything a moderator or admin does (`Action`), signed here. `id`
    /// comes back in the frame `acted`, or as `ref` of an `error`.
    Act {
        server: String,
        #[serde(default)]
        id: Option<String>,
        action: Action,
    },
    /// `id` comes back in the frame `poked`, or as `ref` of an `error`.
    Poke {
        server: String,
        #[serde(default)]
        id: Option<String>,
        user: String,
        #[serde(default)]
        text: String,
    },
}

/// What Kotlin is told, by area.
#[derive(Debug, Serialize)]
#[serde(tag = "area", rename_all = "snake_case")]
pub enum Update {
    Server(ServerUpdate),
    Chat(chat::Update),
    Voice(voice::Update),
    Media(media::Update),
    Sounds(sounds::Update),
    Upload(upload::Update),
    Ephemeral(ephemeral::Update),
    Encrypted(encrypted::Update),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Connecting,
    Ready,
    /// Lost, and tried again by itself.
    Offline,
    /// Not back after the quick attempts: tried every few minutes.
    Unreachable,
    NeedsInvite,
    Failed,
}

#[derive(Debug, Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
// Written out at once: a box would cost an allocation each and buy nothing.
#[allow(clippy::large_enum_variant)]
pub enum ServerUpdate {
    /// How the connection does. `why` is a key of `client/src/locales`.
    Status {
        server: String,
        status: Status,
        #[serde(skip_serializing_if = "Option::is_none")]
        why: Option<&'static str>,
        /// What the server or the system said about it.
        #[serde(skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
        /// Which attempt comes next.
        tries: u32,
        /// It answered with another key than before.
        changed: bool,
    },
    /// Logged in: keep the key with the address. Also what comes with a
    /// login and is not part of [`ServerUpdate::State`]; told again
    /// whenever the server says everything anew.
    Online {
        server: String,
        /// The server's key.
        id: String,
        who: String,
        prefs: BTreeMap<String, String>,
        blocked: Vec<String>,
        dm_open: bool,
        soundboard: Soundboard,
        storage: Option<Storage>,
        cases: Option<CaseState>,
        cases_group: Option<String>,
    },
    /// What is known of a server. Only what changed is there.
    State {
        server: String,
        #[serde(flatten)]
        state: Box<View>,
    },
    Removed {
        server: String,
    },
    /// A frame that is an answer, or news no part of the state holds: every
    /// frame of the protocol (`Frame`) but new messages, history, voice and
    /// `ready`.
    Frame {
        server: String,
        frame: Box<Frame>,
    },
    /// The server passed on something as `user`'s that they did not sign.
    Forged {
        server: String,
        what: &'static str,
        user: String,
    },
}

#[derive(Debug, Default, Serialize)]
pub struct View {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub me: Option<Member>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub info: Option<ServerInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channels: Option<Vec<Channel>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dms: Option<Vec<Dm>>,
    /// The conversations that are sealed, by channel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sealed: Option<Vec<String>>,
    /// How many messages wait in conversations, by channel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dm_mentions: Option<BTreeMap<String, u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub groups: Option<Vec<Group>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub members: Option<Vec<Member>>,
    /// Names of people who are gone, by id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub former: Option<BTreeMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice: Option<Vec<VoiceState>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encrypted: Option<encrypted::View>,
}

/// An update written out, and the room it takes until Kotlin has it.
type Told = (String, OwnedSemaphorePermit);

/// Where updates go: a queue Kotlin takes from.
#[derive(Clone)]
pub struct Out {
    queue: mpsc::Sender<Told>,
    /// Bytes that may still wait.
    room: Arc<Semaphore>,
}

impl Out {
    pub(crate) fn new() -> (Out, mpsc::Receiver<Told>) {
        let (queue, updates) = mpsc::channel(UPDATES);
        let room = Arc::new(Semaphore::new(bounds::WAITING));
        (Out { queue, room }, updates)
    }

    /// Tells, and waits while Kotlin has as much as it can hold: this is
    /// where a server that floods is made to wait.
    pub async fn tell(&self, update: Update) {
        let Some(text) = bounds::write(&update) else {
            return;
        };
        let bytes = u32::try_from(text.len()).unwrap_or(u32::MAX);
        if let Ok(room) = self.room.clone().acquire_many_owned(bytes).await {
            let _ = self.queue.send((text, room)).await;
        }
    }
}

/// The running engine. Dropping it ends every connection.
pub struct Engine {
    cmds: mpsc::UnboundedSender<Cmd>,
    updates: Mutex<std_mpsc::Receiver<Told>>,
    pub sound: voice::Sound,
    /// The files of ephemeral messages that are here whole.
    pub files: ephemeral::Files,
    runtime: Option<tokio::runtime::Runtime>,
}

impl Drop for Engine {
    fn drop(&mut self) {
        // Without waiting: whoever drops this may be a thread that must not.
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

impl Engine {
    pub fn start(config: Config) -> Result<Engine, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("schatter-net")
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let (cmds, cmd_rx) = mpsc::unbounded_channel();
        let (out, mut out_rx) = Out::new();
        // Handed over one at a time by a thread of its own: a slow taker
        // holds up this queue, then `out`, then the servers.
        let (text_tx, updates) = std_mpsc::sync_channel::<Told>(16);
        std::thread::Builder::new()
            .name("schatter-updates".into())
            .spawn(move || {
                while let Some(told) = out_rx.blocking_recv() {
                    if text_tx.send(told).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        let sound = voice::Sound::new();
        let worker = Worker::new(config, out, sound.clone());
        let files = worker.eph.files.clone();
        runtime.spawn(worker.run(cmd_rx));
        Ok(Engine {
            cmds,
            updates: Mutex::new(updates),
            sound,
            files,
            runtime: Some(runtime),
        })
    }

    pub fn send(&self, cmd: Cmd) {
        let _ = self.cmds.send(cmd);
    }

    /// [`Engine::send`] for an ephemeral message with files, whose bytes come
    /// beside it: in JSON they would be a third larger, and in more places.
    pub fn ephemeral(&self, mut cmd: Cmd, files: Vec<Vec<u8>>) -> Result<(), String> {
        ephemeral::load(&mut cmd, files)?;
        self.send(cmd);
        Ok(())
    }

    /// The next update, as JSON; `None` if none came in time. For one
    /// taker at a time.
    pub fn next(&self, within: Duration) -> Option<String> {
        let updates = self.updates.lock().unwrap_or_else(|e| e.into_inner());
        updates.recv_timeout(within).ok().map(|(text, _)| text)
    }
}

/// Whom nothing is written to in the clear any more, from `sealed-dms` in
/// the folder that is kept, and written there each time someone comes to it.
fn kept_pins(keep: Option<&str>) -> Pins {
    let Some(path) = keep.map(|dir| std::path::Path::new(dir).join("sealed-dms")) else {
        return Pins::new();
    };
    // As bytes: one that is damaged counts as far as it can be read.
    let kept = std::fs::read(&path).unwrap_or_default();
    let pins = Pins::read(&String::from_utf8_lossy(&kept));
    pins.on_change(move |text| {
        // Beside it and over it, so that a stop halfway leaves the old one.
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    });
    pins
}

/// What a connection's task sends the worker.
#[allow(clippy::large_enum_variant)]
pub(crate) enum Net {
    Up(Box<Result<(Session, Ready), Error>>),
    /// With its turn, which is over when the worker is done with it.
    Event(Event, OwnedSemaphorePermit),
}

/// One server.
pub(crate) struct Conn {
    /// Whose id goes there; empty for the first identity.
    who: String,
    pub(crate) pin: Option<String>,
    invite: Option<String>,
    claim: Option<String>,
    pub(crate) handle: Option<Handle>,
    pub(crate) state: Option<State>,
    task: Option<JoinHandle<()>>,
    /// Tells the events of this connection from those of one before it.
    generation: u64,
    pub(crate) retry_at: Option<Instant>,
    up_at: Option<Instant>,
    failures: u32,
    /// The server had this one removed, and said why: it is not gone to
    /// again by itself.
    removed: Option<String>,
    /// What changed since it was last told.
    pub(crate) dirty: Changed,
    /// How much of [`Pins`] what it was told goes by.
    pins: u64,
    /// Until when its changes wait ([`REST`]).
    rests: Option<Instant>,
    /// See [`tell_server`].
    telling: Arc<Semaphore>,
    pub(crate) chat: chat::Conn,
    marks: marks::Marks,
    pub(crate) eph: ephemeral::Conn,
    pub(crate) enc: encrypted::Conn,
}

impl Conn {
    fn new(kept: Kept) -> Self {
        Self {
            who: kept.who.unwrap_or_default(),
            pin: kept.pin,
            invite: None,
            claim: None,
            handle: None,
            state: None,
            task: None,
            generation: 0,
            retry_at: None,
            up_at: None,
            failures: 0,
            removed: None,
            dirty: Changed::default(),
            pins: 0,
            rests: None,
            telling: Arc::new(Semaphore::new(TELLS)),
            chat: chat::Conn::default(),
            marks: marks::Marks::default(),
            eph: ephemeral::Conn::default(),
            enc: encrypted::Conn::default(),
        }
    }

    fn close(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
        self.handle = None;
        self.removed = None;
        self.retry_at = None;
        self.up_at = None;
        self.eph.broke_off();
        self.generation += 1;
        self.chat.down();
        self.enc.down();
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        self.close();
    }
}

pub(crate) struct Worker {
    pub(crate) identities: Vec<Identity>,
    timeouts: Timeouts,
    pins: Pins,
    /// One for all servers and for as long as the app runs.
    pub(crate) devices: Option<encrypted::Kept>,
    pub(crate) conns: BTreeMap<String, Conn>,
    kept: Vec<Kept>,
    pub(crate) out: Out,
    net_tx: mpsc::Sender<(String, u64, Net)>,
    net_rx: mpsc::Receiver<(String, u64, Net)>,
    /// When what changed is told next.
    pub(crate) flush_at: Option<Instant>,
    /// The app is in front of the person.
    front: bool,
    pub(crate) voice: voice::Voice,
    pub(crate) media: media::Media,
    pub(crate) sounds: sounds::Sounds,
    pub(crate) uploads: upload::Uploads,
    pub(crate) eph: ephemeral::Ephemeral,
}

impl Worker {
    pub(crate) fn new(config: Config, out: Out, sound: voice::Sound) -> Self {
        let (net_tx, net_rx) = mpsc::channel(64);
        Self {
            identities: identities(config.identities),
            timeouts: config.timeouts,
            pins: kept_pins(config.keep.as_deref()),
            devices: config.devices,
            conns: BTreeMap::new(),
            kept: config.servers,
            sounds: sounds::Sounds::new(out.clone(), sound.clone()),
            voice: voice::Voice::new(out.clone(), sound),
            media: media::Media::new(out.clone(), config.cache),
            uploads: upload::Uploads::new(out.clone()),
            eph: ephemeral::Ephemeral::new(out.clone()),
            out,
            net_tx,
            net_rx,
            flush_at: None,
            front: true,
        }
    }

    async fn run(mut self, mut cmds: mpsc::UnboundedReceiver<Cmd>) {
        for kept in std::mem::take(&mut self.kept) {
            if self.conns.len() >= MAX_SERVERS {
                break;
            }
            let Ok(address) = canonical(&kept.address) else {
                self.status(
                    &kept.address,
                    Status::Failed,
                    Some(no_address(&kept.address)),
                    None,
                )
                .await;
                continue;
            };
            self.conns.insert(address.clone(), Conn::new(kept));
            self.connect(&address).await;
        }
        loop {
            let retry = self.conns.values().filter_map(|c| c.retry_at).min();
            let chat = self.chat_due();
            tokio::select! {
                cmd = cmds.recv() => match cmd {
                    Some(cmd) => self.command(cmd).await,
                    // The app is gone.
                    None => break,
                },
                Some((server, generation, net)) = self.net_rx.recv() => {
                    // From a connection that was closed since: not heard.
                    if self.conns.get(&server).is_some_and(|c| c.generation == generation) {
                        match net {
                            Net::Up(up) => match *up {
                                Ok((session, ready)) => self.up(server, session, ready).await,
                                Err(e) => self.refused(&server, e).await,
                            },
                            Net::Event(event, _turn) => self.event(server, event).await,
                        }
                    }
                }
                event = self.voice.next() => self.voice_event(event).await,
                event = self.eph.next() => self.eph_event(event),
                () = until(retry) => {
                    let now = Instant::now();
                    let due: Vec<String> = self.conns.iter()
                        .filter(|(_, c)| c.retry_at.is_some_and(|at| at <= now))
                        .map(|(k, _)| k.clone())
                        .collect();
                    for server in due {
                        self.connect(&server).await;
                    }
                }
                () = until(self.flush_at) => self.flush().await,
                () = until(chat) => self.chat_time().await,
            }
        }
    }

    async fn command(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Server(cmd) => self.server_command(cmd).await,
            Cmd::Chat(cmd) => self.chat_command(cmd).await,
            Cmd::Voice(cmd) => self.voice_command(cmd).await,
            Cmd::Media(cmd) => self.media_command(cmd).await,
            Cmd::Sounds(cmd) => self.sounds_command(cmd).await,
            Cmd::Upload(cmd) => self.upload_command(cmd).await,
            Cmd::Ephemeral(cmd) => self.eph_command(cmd).await,
            Cmd::Encrypted(cmd) => self.encrypted_command(cmd).await,
        }
    }

    async fn server_command(&mut self, cmd: ServerCmd) {
        match cmd {
            ServerCmd::Add {
                address,
                invite,
                claim,
                who,
            } => {
                let Ok(address) = canonical(&address) else {
                    self.status(&address, Status::Failed, Some(no_address(&address)), None)
                        .await;
                    return;
                };
                if !self.conns.contains_key(&address) && self.conns.len() >= MAX_SERVERS {
                    return;
                }
                let conn = self.conns.entry(address.clone()).or_insert_with(|| {
                    Conn::new(Kept {
                        address: address.clone(),
                        pin: None,
                        who: None,
                    })
                });
                let same = who.as_ref().is_none_or(|who| *who == conn.who);
                if same && invite.is_none() && claim.is_none() && conn.handle.is_some() {
                    return;
                }
                if let Some(who) = who {
                    conn.who = who;
                }
                conn.invite = invite;
                conn.claim = claim;
                conn.failures = 0;
                self.connect(&address).await;
            }
            ServerCmd::Remove { server } => {
                // What was read in encrypted channels there stays: one may add
                // the server again. Leaving it takes that along (the core).
                if self.conns.remove(&server).is_some() {
                    self.uploads.forget(&server);
                    self.voice_server_gone(&server).await;
                    self.media_gone(&server);
                }
                // Also where nothing ran: an address that could not be
                // gone to stands in the list like any other.
                self.out
                    .tell(Update::Server(ServerUpdate::Removed { server }))
                    .await;
            }
            ServerCmd::Retry { server, trust } => {
                if let Some(conn) = self.conns.get_mut(&server) {
                    if trust {
                        conn.pin = None;
                    }
                    conn.failures = 0;
                    self.connect(&server).await;
                }
            }
            ServerCmd::Front { on } => self.front = on,
            ServerCmd::Wake => {
                self.eph_sweep();
                let waiting: Vec<String> = self
                    .conns
                    .iter_mut()
                    .filter(|(_, c)| c.retry_at.is_some())
                    .map(|(k, c)| {
                        c.failures = 0;
                        k.clone()
                    })
                    .collect();
                for server in waiting {
                    self.connect(&server).await;
                }
            }
            ServerCmd::Identities { identities: own } => {
                let before: BTreeMap<String, String> = self.used_ids();
                self.identities = identities(own);
                let after = self.used_ids();
                for (server, id) in after {
                    if before.get(&server) != Some(&id)
                        || self.conns.get(&server).is_some_and(|c| c.handle.is_none())
                    {
                        self.connect(&server).await;
                    }
                }
            }
            // What these send goes at once or not at all, as in a chat.
            ServerCmd::Ask { server, request } => {
                if let Some(handle) = self.handle(&server) {
                    // A press on "Message" that asks for nothing says why.
                    // So does what may not go into an encrypted channel.
                    let why = match at_once(handle.request(request)) {
                        Err(Error::ManyTalks) => "sidebar.dm.full",
                        Err(Error::Unsealed) => "encrypted.stopped",
                        _ => return,
                    };
                    self.out.tell(said(&server, why)).await;
                }
            }
            ServerCmd::Act { server, id, action } => {
                let Some(handle) = self.handle(&server) else {
                    return;
                };
                let signed = self
                    .conns
                    .get(&server)
                    .and_then(|c| c.state.as_ref())
                    .is_some_and(|s| s.server.has("act"));
                let done = match (signed, &id) {
                    (false, _) => at_once(handle.act_unsigned(&action)),
                    (true, Some(id)) => at_once(handle.act_as(id, &action)),
                    (true, None) => at_once(async { handle.act(&action).await.map(drop) }),
                };
                if let Err(e) = done {
                    self.out.tell(refusal(&server, id, &e)).await;
                }
            }
            ServerCmd::Poke {
                server,
                id,
                user,
                text,
            } => {
                if let Some(handle) = self.handle(&server) {
                    let done = match &id {
                        Some(id) => at_once(handle.poke_as(id, &user, &text)),
                        None => at_once(async { handle.poke(&user, &text).await.map(drop) }),
                    };
                    if let Err(e) = done {
                        self.out.tell(refusal(&server, id, &e)).await;
                    }
                }
            }
        }
    }

    pub(crate) fn handle(&self, server: &str) -> Option<Handle> {
        self.conns.get(server)?.handle.clone()
    }

    /// The identity that goes to a server: the first where none is chosen,
    /// and nobody where the one chosen is not there (it did not open). Never
    /// another in its place, which would tell the server whose both are.
    fn identity(&self, who: &str) -> Option<&Identity> {
        if who.is_empty() {
            return self.identities.first();
        }
        self.identities.iter().find(|i| i.id() == who)
    }

    fn used_ids(&self) -> BTreeMap<String, String> {
        self.conns
            .iter()
            .filter_map(|(k, c)| Some((k.clone(), self.identity(&c.who)?.id().to_owned())))
            .collect()
    }

    async fn status(
        &self,
        server: &str,
        status: Status,
        why: Option<&'static str>,
        detail: Option<String>,
    ) {
        let tries = self.conns.get(server).map_or(1, |c| c.failures + 1);
        self.out
            .tell(Update::Server(ServerUpdate::Status {
                server: server.to_owned(),
                status,
                why,
                detail,
                tries,
                changed: why == Some("core.conn.identityChanged"),
            }))
            .await;
    }

    pub(crate) async fn connect(&mut self, server: &str) {
        self.voice_down(server).await;
        let Some(conn) = self.conns.get_mut(server) else {
            return;
        };
        conn.close();
        self.uploads.line(server, None);
        let who = conn.who.clone();
        let mut options = Options::new(server);
        options.invite = conn.invite.clone();
        options.claim = conn.claim.clone();
        options.expect_server = conn.pin.clone();
        options.timeouts = self.timeouts;
        options.pins = self.pins.clone();
        options.devices = self.devices.as_ref().map(|d| d.devices.clone());
        let generation = conn.generation;
        // Without an identity there is nobody to go: the first one made
        // starts it (`ServerCmd::Identities`).
        let Some(identity) = self.identity(&who).cloned() else {
            if !self.identities.is_empty() {
                let why = "android.identity.notOpened";
                self.status(server, Status::Failed, Some(why), None).await;
            }
            return;
        };
        let tx = self.net_tx.clone();
        let key = server.to_owned();
        let renew = self.conns.get_mut(server).and_then(|c| {
            std::mem::take(&mut c.enc.renew).then_some(())?;
            let kept = self.devices.as_ref()?;
            Some((kept.devices.clone(), c.pin.clone()?))
        });
        let task = tokio::spawn(async move {
            if let Some((devices, pin)) = renew {
                // What goes wrong here the session meets too, and says it.
                let _ = devices.renew(&pin, identity.id()).await;
            }
            match Session::connect(&identity, &options).await {
                Err(e) => {
                    let _ = tx.send((key, generation, Net::Up(Box::new(Err(e))))).await;
                }
                up => {
                    let _ = tx.send((key, generation, Net::Up(Box::new(up)))).await;
                }
            }
        });
        if let Some(conn) = self.conns.get_mut(server) {
            conn.task = Some(task);
        }
        self.flush_soon();
        self.status(server, Status::Connecting, None, None).await;
    }

    async fn up(&mut self, server: String, mut session: Session, ready: Ready) {
        let Some(conn) = self.conns.get_mut(&server) else {
            return;
        };
        conn.pin = Some(session.server_id().to_owned());
        conn.invite = None;
        conn.claim = None;
        conn.up_at = Some(Instant::now());
        conn.eph.ready(&ready);
        conn.handle = Some(session.handle());
        self.uploads.line(&server, Some(session.handle()));
        let tx = self.net_tx.clone();
        let (key, generation) = (server.clone(), conn.generation);
        let turns = Arc::new(Semaphore::new(TURNS));
        conn.task = Some(tokio::spawn(async move {
            while let Some(event) = session.next().await {
                let last = matches!(event, Event::Closed(_));
                let Ok(turn) = turns.clone().acquire_owned().await else {
                    break;
                };
                let told = tx
                    .send((key.clone(), generation, Net::Event(event, turn)))
                    .await;
                if last || told.is_err() {
                    break;
                }
            }
        }));
        self.voice_elsewhere(&server, &ready).await;
        self.out.tell(online(&server, &ready)).await;
        let Some(conn) = self.conns.get_mut(&server) else {
            return;
        };
        let blocked = ready.blocked.clone();
        // The logs of a server that was only away are kept.
        match &mut conn.state {
            Some(state) if state.me.id == ready.me.id && state.server.id == ready.server.id => {
                conn.chat.hold(state);
                state.apply(&Frame::Ready(Box::new(ready)));
            }
            state => *state = Some(State::new(ready)),
        }
        if let Some(state) = &mut conn.state {
            // First what was read on this phone, then what counts as read
            // because nobody has said: the other way round, what was missed
            // while away would look read.
            conn.chat.settle(state);
            let told = conn.marks.login(state, &blocked);
            tell_server(conn.handle.clone(), &conn.telling, told);
        }
        conn.dirty.all = true;
        self.encrypted_up(&server);
        self.tell_changes(&server).await;
        self.status(&server, Status::Ready, None, None).await;
        self.media_up(&server);
        self.chat_up(&server).await;
        self.voice_up(&server).await;
    }

    async fn refused(&mut self, server: &str, e: Error) {
        let other = mismatch(&e);
        let lost = !other
            && matches!(
                e,
                Error::Network(_) | Error::Timeout(_) | Error::Closed | Error::Protocol(_)
            )
            || matches!(&e, Error::Refused { code, .. } if code == "rate_limited");
        if lost {
            self.lost(server, Some(e.to_string())).await;
            return;
        }
        let Some(conn) = self.conns.get_mut(server) else {
            return;
        };
        conn.claim = None;
        let invited = conn.invite.take().is_some();
        let (status, why) = match &e {
            Error::Refused { code, .. } if code == "invite_required" => (
                Status::NeedsInvite,
                if invited {
                    "core.conn.inviteInvalid"
                } else {
                    "core.conn.inviteOnly"
                },
            ),
            Error::ServerChanged { .. } => (Status::Failed, "core.conn.identityChanged"),
            Error::ServerProof => (Status::Failed, "core.conn.serverProof"),
            Error::Version(_) => (Status::Failed, "core.conn.protocolVersion"),
            Error::Address(_) => (Status::Failed, no_address(server)),
            _ if other => (Status::Failed, "core.conn.identityMismatch"),
            _ => (Status::Failed, "core.conn.rejectedLogin"),
        };
        // Only what is for a person: the server's own words, or its version.
        let detail = match e {
            Error::Refused { message, .. } => Some(message),
            Error::Version(v) => Some(v.to_string()),
            _ => None,
        };
        self.voice_server_gone(server).await;
        self.status(server, status, Some(why), detail).await;
    }

    /// Left for good, until the person asks: `why` says what the server
    /// did, `detail` is what it said.
    async fn given_up(&mut self, server: &str, why: &'static str, detail: Option<String>) {
        if let Some(conn) = self.conns.get_mut(server) {
            conn.close();
        }
        self.flush_soon();
        self.voice_server_gone(server).await;
        self.status(server, Status::Failed, Some(why), detail).await;
    }

    /// A connection ended or did not come up: tried again after the web
    /// client's waits. When it is not back by then the person is told, and
    /// it is tried every few minutes.
    async fn lost(&mut self, server: &str, detail: Option<String>) {
        self.flush_soon();
        self.voice_down(server).await;
        let Some(conn) = self.conns.get_mut(server) else {
            return;
        };
        if conn.up_at.is_some_and(|at| at.elapsed() >= HELD) {
            conn.failures = 0;
        }
        conn.close();
        self.uploads.line(server, None);
        conn.failures = (conn.failures + 1).min(retry::LIMIT);
        match retry::next(conn.failures, unit()) {
            Some(wait) => {
                conn.retry_at = Some(Instant::now() + wait);
                self.status(server, Status::Offline, None, detail).await;
            }
            None => {
                conn.retry_at = Some(Instant::now() + retry::slow(unit()));
                self.voice_server_gone(server).await;
                self.status(
                    server,
                    Status::Unreachable,
                    Some("core.conn.unreachable"),
                    detail,
                )
                .await;
            }
        }
    }

    async fn event(&mut self, server: String, event: Event) {
        let mut frame = match event {
            Event::Frame(frame) => frame,
            // It names another server than the one it proved to be, or logs
            // us in as someone else: not the one that was let in, and not
            // one to go back to by itself.
            Event::Forged {
                what: "server" | "ready",
                ..
            } => {
                self.given_up(&server, "core.conn.identityMismatch", None)
                    .await;
                return;
            }
            Event::Forged { what, user } => {
                self.out
                    .tell(Update::Server(ServerUpdate::Forged { server, what, user }))
                    .await;
                return;
            }
            Event::Unreadable(why) => {
                log::warn!("a frame that cannot be read: {why}");
                return;
            }
            Event::Closed(closed) => {
                let removed = self.conns.get_mut(&server).and_then(|c| c.removed.take());
                if let Some(said) = removed {
                    self.given_up(&server, "core.conn.rejectedLogin", Some(said))
                        .await;
                    return;
                }
                let detail = match closed {
                    Closed::Remote(why) => Some(why),
                    _ => None,
                };
                self.lost(&server, detail).await;
                return;
            }
        };
        self.encrypted_frame(&server, &mut frame);
        // What the call or an upload takes is its own, and what is ephemeral too.
        if self.voice.signal(&server, &frame)
            || self.uploads.answer(&server, &frame)
            || self.eph_frame(&server, &frame).await
        {
            return;
        }
        if let Frame::Ready(ready) = &frame {
            self.out.tell(online(&server, ready)).await;
        }
        let live = self.chat_before(&server, &frame);
        let Some(conn) = self.conns.get_mut(&server) else {
            return;
        };
        // Removed by a moderator: the server ends the connection next, and
        // coming back by itself would only be refused.
        if let Frame::Error { code, message, .. } = &frame
            && matches!(code.as_str(), "kicked" | "banned")
        {
            conn.removed = Some(message.clone());
        }
        let Some(state) = &mut conn.state else { return };
        if matches!(frame, Frame::Ready(_)) {
            conn.chat.hold(state);
        }
        let changed = state.apply(&frame);
        conn.dirty.all |= changed.all;
        conn.dirty.server |= changed.server;
        conn.dirty.members |= changed.members;
        conn.dirty.channels |= changed.channels;
        conn.dirty.voice |= changed.voice;
        // Which conversations are sealed is told with the channels, and one
        // can be so by a word of theirs alone, in a history for one.
        let pins = self.pins.changes();
        if conn.pins != pins {
            conn.pins = pins;
            conn.dirty.channels = true;
        }
        if let Frame::Ready(ready) = &frame {
            conn.chat.settle(state);
            let told = conn.marks.login(state, &ready.blocked);
            tell_server(conn.handle.clone(), &conn.telling, told);
        } else {
            let seen = if self.front {
                conn.chat.at_newest(state)
            } else {
                Vec::new()
            };
            let (marked, told) = conn
                .marks
                .frame(state, &frame, |c| seen.iter().any(|s| s == c));
            conn.dirty.channels |= marked;
            tell_server(
                conn.handle.clone(),
                &conn.telling,
                told.into_iter().collect(),
            );
        }
        if conn.dirty.any() || conn.enc.dirty {
            self.flush_soon();
        }
        self.chat_frame(&server, &frame, changed, live).await;
        let told = matches!(
            frame,
            Frame::Ready(_)
                | Frame::Message { .. }
                | Frame::History { .. }
                | Frame::Member { .. }
                | Frame::Channel { .. }
                | Frame::Server { .. }
                | Frame::VoiceState { .. }
                | Frame::Dm { .. }
                | Frame::Table { .. }
                | Frame::TableData { .. }
                | Frame::Unknown
        ) || encrypted::inside(&frame);
        if !told {
            bounds::frame(&mut frame);
            self.out
                .tell(Update::Server(ServerUpdate::Frame {
                    server,
                    frame: Box::new(frame),
                }))
                .await;
        }
    }

    /// Has what changed told soon, with whatever else changes until then.
    pub(crate) fn flush_soon(&mut self) {
        // One server that rests must not have another wait as long.
        let soon = Instant::now() + GATHER;
        self.flush_at = Some(self.flush_at.map_or(soon, |at| at.min(soon)));
    }

    async fn flush(&mut self) {
        self.flush_at = None;
        let servers: BTreeSet<String> = self
            .conns
            .iter()
            .filter(|(_, c)| c.dirty.any() || c.enc.dirty || c.chat.dirty() || c.eph.dirty())
            .map(|(k, _)| k.clone())
            .collect();
        for server in servers {
            let begun = Instant::now();
            if let Some(until) = self.conns.get(&server).and_then(|c| c.rests)
                && until > begun
            {
                let next = self.flush_at.map_or(until, |at| at.min(until));
                self.flush_at = Some(next);
                continue;
            }
            self.tell_changes(&server).await;
            self.chat_flush(&server).await;
            self.eph_flush(&server).await;
            if let Some(conn) = self.conns.get_mut(&server) {
                conn.rests = Some(Instant::now() + begun.elapsed() * REST);
            }
        }
    }

    async fn tell_changes(&mut self, server: &str) {
        let Some(conn) = self.conns.get_mut(server) else {
            return;
        };
        let dirty = std::mem::take(&mut conn.dirty);
        let encrypted = std::mem::take(&mut conn.enc.dirty) || dirty.all;
        let changed = dirty.any() || encrypted;
        let Some(state) = conn.state.as_ref().filter(|_| changed) else {
            return;
        };
        let mut view = bounds::view(state, dirty, &conn.marks.dms);
        view.encrypted = encrypted.then(|| conn.enc.view(state));
        let state = Box::new(view);
        self.out
            .tell(Update::Server(ServerUpdate::State {
                server: server.to_owned(),
                state,
            }))
            .await;
    }
}

/// Sends now or not at all. Requests wait in a queue of 256 for a server to
/// take them; one that takes none must not have the worker, and with it
/// every other server, wait beside it, nor have a task made for each that
/// waits.
pub(crate) fn at_once(sent: impl Future<Output = Result<(), Error>>) -> Result<(), Error> {
    let sent = std::pin::pin!(tokio::task::unconstrained(sent));
    match sent.poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(done) => done,
        Poll::Pending => Err(Error::Timeout("the server takes nothing")),
    }
}

/// Why an address is not one to go to, in the words the web client has.
fn no_address(address: &str) -> &'static str {
    if Address::plain_http_refused(address) {
        "core.conn.httpsOnlyApp"
    } else {
        "core.conn.badAddress"
    }
}

/// Whether the login ended because the server named another id than the one
/// it proved, or somebody else than who logged in: the native client's rule
/// (`native/src/net.rs`, `mismatch`).
fn mismatch(e: &Error) -> bool {
    matches!(e, Error::Protocol(why)
        if why == "the server changed its id" || why == "logged in as someone else")
}

/// What failed on this side, said the way the server says what it refuses.
pub(crate) fn refusal(server: &str, reference: Option<String>, e: &Error) -> Update {
    Update::Server(ServerUpdate::Frame {
        server: server.to_owned(),
        frame: Box::new(Frame::Error {
            code: "local".into(),
            message: encrypted::why(e),
            reference,
            call: None,
        }),
    })
}

/// Something this side has to say, by its key: as an error of the server's
/// that is about nothing it was asked under an id.
fn said(server: &str, key: &str) -> Update {
    Update::Server(ServerUpdate::Frame {
        server: server.to_owned(),
        frame: Box::new(Frame::Error {
            code: "local".into(),
            message: key.to_owned(),
            reference: None,
            call: None,
        }),
    })
}

fn online(server: &str, ready: &Ready) -> Update {
    let login = bounds::login(ready);
    Update::Server(ServerUpdate::Online {
        server: server.to_owned(),
        id: ready.server.id.clone(),
        who: ready.me.id.clone(),
        prefs: login.prefs,
        blocked: login.blocked,
        dm_open: ready.dm_open,
        soundboard: login.soundboard,
        storage: login.storage,
        cases: login.cases,
        cases_group: ready.cases_group.clone(),
    })
}

/// Sends requests nobody waits for, in their order. `telling` bounds how
/// often this is under way for one server: past that it takes none, and
/// what is not told now is found missing at the next login.
fn tell_server(handle: Option<Handle>, telling: &Arc<Semaphore>, requests: Vec<Request>) {
    let Some(handle) = handle.filter(|_| !requests.is_empty()) else {
        return;
    };
    let Ok(turn) = telling.clone().try_acquire_owned() else {
        return;
    };
    tokio::spawn(async move {
        let _turn = turn;
        for some in requests.chunks(TELLS_AT_ONCE) {
            for request in some {
                if handle.request(request.clone()).await.is_err() {
                    return;
                }
            }
            // The queue is also for what the person sends meanwhile.
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    });
}

fn identities(own: Vec<Own>) -> Vec<Identity> {
    own.iter()
        .take(MAX_IDENTITIES)
        .filter_map(|o| Identity::from_secret_hex(&o.secret, &o.name).ok())
        .collect()
}

pub(crate) async fn until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// A number between 0 and 1 out of the clock: enough to keep the clients a
/// server lost from coming back in the same moment.
fn unit() -> f64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    f64::from(nanos % 1_000_003) / 1_000_003.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server that stays away is told as that after eight attempts, and
    /// then tried every few minutes: a phone that stays connected would
    /// otherwise hear nothing after an update of the server until someone
    /// opened the app. `wake` (the app in front, the network back) tries
    /// it at once.
    #[tokio::test]
    async fn a_server_given_up_on_is_still_tried_now_and_then() {
        const SERVER: &str = "http://127.0.0.1:9";
        let cache = tempfile::tempdir().unwrap();
        let config = serde_json::from_value(serde_json::json!({ "cache": cache.path() })).unwrap();
        let (out, mut told) = Out::new();
        let mut w = Worker::new(config, out, voice::Sound::new());
        let kept = serde_json::from_value(serde_json::json!({ "address": SERVER })).unwrap();
        w.conns.insert(SERVER.into(), Conn::new(kept));
        for _ in 0..retry::LIMIT {
            w.lost(SERVER, None).await;
        }
        let mut last = String::new();
        while let Ok((text, _)) = told.try_recv() {
            last = text;
        }
        assert!(last.contains("\"unreachable\""), "{last}");
        for _ in 0..3 {
            let wait = w.conns[SERVER].retry_at.unwrap() - Instant::now();
            assert!(
                wait > Duration::from_secs(220) && wait <= Duration::from_secs(375),
                "{wait:?}"
            );
            w.lost(SERVER, None).await;
        }
        // Woken, it is tried at once, with the quick attempts before it.
        w.server_command(ServerCmd::Wake).await;
        assert_eq!(w.conns[SERVER].failures, 0);
        assert!(w.conns[SERVER].retry_at.is_none());
    }
}
