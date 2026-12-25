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
use std::sync::Mutex;
use std::sync::mpsc as std_mpsc;
use std::time::Duration;

use schatter_core::state::Changed;
use schatter_core::wire::{
    Action, CaseState, Channel, Dm, Frame, Group, Member, Ready, Request, ServerInfo, Soundboard,
    Storage, VoiceState,
};
use schatter_core::{Closed, Error, Event, Handle, Identity, Options, Session, State};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::pure::canonical;
use crate::{chat, ephemeral, marks, media, retry, sounds, upload, voice};

/// The most servers there can be, as in the native client.
pub const MAX_SERVERS: usize = 64;
/// The most identities.
const MAX_IDENTITIES: usize = 32;
/// Updates that may wait for Kotlin. Past them the connections wait.
const UPDATES: usize = 256;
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Connecting,
    Ready,
    /// Lost, and tried again by itself.
    Offline,
    /// Given up on until the person asks.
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
}

/// Where updates go: a queue Kotlin takes from.
#[derive(Clone)]
pub struct Out(mpsc::Sender<Update>);

impl Out {
    /// Tells, and waits while Kotlin has as much as it can hold: this is
    /// where a server that floods is made to wait.
    pub async fn tell(&self, update: Update) {
        let _ = self.0.send(update).await;
    }
}

/// The running engine. Dropping it ends every connection.
pub struct Engine {
    cmds: mpsc::UnboundedSender<Cmd>,
    updates: Mutex<std_mpsc::Receiver<String>>,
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
        let (out, mut out_rx) = mpsc::channel(UPDATES);
        // Written out on a thread of its own, and handed over one at a
        // time: a slow taker holds up this queue, then `out`, then the
        // servers.
        let (text_tx, updates) = std_mpsc::sync_channel::<String>(16);
        std::thread::Builder::new()
            .name("schatter-updates".into())
            .spawn(move || {
                while let Some(update) = out_rx.blocking_recv() {
                    match serde_json::to_string(&update) {
                        Ok(text) => {
                            if text_tx.send(text).is_err() {
                                break;
                            }
                        }
                        Err(e) => log::error!("an update cannot be written: {e}"),
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        let sound = voice::Sound::new();
        let worker = Worker::new(config, Out(out), sound.clone());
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
        updates.recv_timeout(within).ok()
    }
}

/// What a connection's task sends the worker.
#[allow(clippy::large_enum_variant)]
pub(crate) enum Net {
    Up(Box<Result<(Session, Ready), Error>>),
    Event(Event),
}

/// One server.
pub(crate) struct Conn {
    /// Whose id goes there; empty for the first identity.
    who: String,
    pin: Option<String>,
    invite: Option<String>,
    claim: Option<String>,
    pub(crate) handle: Option<Handle>,
    pub(crate) state: Option<State>,
    task: Option<JoinHandle<()>>,
    /// Tells the events of this connection from those of one before it.
    generation: u64,
    retry_at: Option<Instant>,
    up_at: Option<Instant>,
    failures: u32,
    /// What changed since it was last told.
    pub(crate) dirty: Changed,
    pub(crate) chat: chat::Conn,
    marks: marks::Marks,
    pub(crate) eph: ephemeral::Conn,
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
            dirty: Changed::default(),
            chat: chat::Conn::default(),
            marks: marks::Marks::default(),
            eph: ephemeral::Conn::default(),
        }
    }

    fn close(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
        self.handle = None;
        self.retry_at = None;
        self.up_at = None;
        self.eph.broke_off();
        self.generation += 1;
        self.chat.down();
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        self.close();
    }
}

pub(crate) struct Worker {
    identities: Vec<Identity>,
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
    fn new(config: Config, out: Out, sound: voice::Sound) -> Self {
        let (net_tx, net_rx) = mpsc::channel(64);
        Self {
            identities: identities(config.identities),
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
                    Some("core.conn.badAddress"),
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
                            Net::Event(event) => self.event(server, event).await,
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
                    self.status(&address, Status::Failed, Some("core.conn.badAddress"), None)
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
                if self.conns.remove(&server).is_some() {
                    self.uploads.forget(&server);
                    self.voice_server_gone(&server).await;
                    self.media_gone(&server);
                    self.out
                        .tell(Update::Server(ServerUpdate::Removed { server }))
                        .await;
                }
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
            ServerCmd::Ask { server, request } => {
                if let Some(handle) = self.handle(&server) {
                    tokio::spawn(async move { handle.request(request).await });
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
                let out = self.out.clone();
                tokio::spawn(async move {
                    let reference = id.clone();
                    let done = match (signed, id) {
                        (false, _) => handle.act_unsigned(&action).await,
                        (true, Some(id)) => handle.act_as(&id, &action).await,
                        (true, None) => handle.act(&action).await.map(drop),
                    };
                    if let Err(e) = done {
                        out.tell(refusal(&server, reference, &e)).await;
                    }
                });
            }
            ServerCmd::Poke {
                server,
                id,
                user,
                text,
            } => {
                if let Some(handle) = self.handle(&server) {
                    let out = self.out.clone();
                    tokio::spawn(async move {
                        let done = match &id {
                            Some(id) => handle.poke_as(id, &user, &text).await,
                            None => handle.poke(&user, &text).await.map(drop),
                        };
                        if let Err(e) = done {
                            out.tell(refusal(&server, id, &e)).await;
                        }
                    });
                }
            }
        }
    }

    pub(crate) fn handle(&self, server: &str) -> Option<Handle> {
        self.conns.get(server)?.handle.clone()
    }

    /// The identity that goes to a server.
    fn identity(&self, who: &str) -> Option<&Identity> {
        self.identities
            .iter()
            .find(|i| i.id() == who)
            .or_else(|| self.identities.first())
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

    async fn connect(&mut self, server: &str) {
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
        let generation = conn.generation;
        // Without an identity there is nobody to go: the first one made
        // starts it (`ServerCmd::Identities`).
        let Some(identity) = self.identity(&who).cloned() else {
            return;
        };
        let tx = self.net_tx.clone();
        let key = server.to_owned();
        let task = tokio::spawn(async move {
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
        conn.task = Some(tokio::spawn(async move {
            while let Some(event) = session.next().await {
                let last = matches!(event, Event::Closed(_));
                let told = tx.send((key.clone(), generation, Net::Event(event))).await;
                if last || told.is_err() {
                    break;
                }
            }
        }));
        self.out.tell(online(&server, &ready)).await;
        let Some(conn) = self.conns.get_mut(&server) else {
            return;
        };
        let blocked = ready.blocked.clone();
        // The logs of a server that was only away are kept.
        match &mut conn.state {
            Some(state) if state.me.id == ready.me.id && state.server.id == ready.server.id => {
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
            tell_server(conn.handle.clone(), told);
        }
        conn.dirty.all = true;
        self.tell_changes(&server).await;
        self.status(&server, Status::Ready, None, None).await;
        self.media_up(&server);
        self.chat_up(&server).await;
        self.voice_up(&server).await;
    }

    async fn refused(&mut self, server: &str, e: Error) {
        let lost = matches!(
            e,
            Error::Network(_) | Error::Timeout(_) | Error::Closed | Error::Protocol(_)
        ) || matches!(&e, Error::Refused { code, .. } if code == "rate_limited");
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
            Error::Address(_) => (Status::Failed, "core.conn.badAddress"),
            _ => (Status::Failed, "core.conn.rejectedLogin"),
        };
        let detail = match e {
            Error::Refused { message, .. } => message,
            Error::Version(v) => v.to_string(),
            e => e.to_string(),
        };
        self.voice_server_gone(server).await;
        self.status(server, status, Some(why), Some(detail)).await;
    }

    /// A connection ended or did not come up: tried again after the web
    /// client's waits, then given up on until the person asks.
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
        let frame = match event {
            Event::Frame(frame) => frame,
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
                let detail = match closed {
                    Closed::Remote(why) => Some(why),
                    _ => None,
                };
                self.lost(&server, detail).await;
                return;
            }
        };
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
        let Some(state) = &mut conn.state else { return };
        let changed = state.apply(&frame);
        conn.dirty.all |= changed.all;
        conn.dirty.server |= changed.server;
        conn.dirty.members |= changed.members;
        conn.dirty.channels |= changed.channels;
        conn.dirty.voice |= changed.voice;
        if let Frame::Ready(ready) = &frame {
            conn.chat.settle(state);
            let told = conn.marks.login(state, &ready.blocked);
            tell_server(conn.handle.clone(), told);
        } else {
            let seen = if self.front {
                conn.chat.at_newest(state)
            } else {
                Vec::new()
            };
            let (marked, told) = conn
                .marks
                .frame(state, &frame, |c| seen.iter().any(|s| s == c));
            tell_server(conn.handle.clone(), told.into_iter().collect());
            if marked {
                conn.dirty.channels = true;
                self.flush_at.get_or_insert(Instant::now() + GATHER);
            }
        }
        if changed.any() && self.flush_at.is_none() {
            self.flush_at = Some(Instant::now() + GATHER);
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
        );
        if !told {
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
        if self.flush_at.is_none() {
            self.flush_at = Some(Instant::now() + GATHER);
        }
    }

    async fn flush(&mut self) {
        self.flush_at = None;
        let servers: BTreeSet<String> = self
            .conns
            .iter()
            .filter(|(_, c)| c.dirty.any() || c.chat.dirty() || c.eph.dirty())
            .map(|(k, _)| k.clone())
            .collect();
        for server in servers {
            self.tell_changes(&server).await;
            self.chat_flush(&server).await;
            self.eph_flush(&server).await;
        }
    }

    async fn tell_changes(&mut self, server: &str) {
        let Some(conn) = self.conns.get_mut(server) else {
            return;
        };
        let dirty = std::mem::take(&mut conn.dirty);
        let Some(state) = conn.state.as_ref().filter(|_| dirty.any()) else {
            return;
        };
        let all = dirty.all;
        let view = View {
            me: (all || dirty.members).then(|| state.me.clone()),
            info: (all || dirty.server).then(|| state.server.clone()),
            channels: (all || dirty.channels).then(|| state.channels.clone()),
            dms: (all || dirty.channels).then(|| state.dms.clone()),
            dm_mentions: (all || dirty.channels).then(|| conn.marks.dms.clone()),
            groups: all.then(|| state.groups.clone()),
            members: (all || dirty.members).then(|| state.members.values().cloned().collect()),
            former: (all || dirty.members).then(|| {
                state
                    .former_names()
                    .map(|(id, name)| (id.to_owned(), name.to_owned()))
                    .collect()
            }),
            voice: (all || dirty.voice).then(|| state.voice.values().cloned().collect()),
        };
        self.out
            .tell(Update::Server(ServerUpdate::State {
                server: server.to_owned(),
                state: Box::new(view),
            }))
            .await;
    }
}

/// What failed on this side, said the way the server says what it refuses.
pub(crate) fn refusal(server: &str, reference: Option<String>, e: &Error) -> Update {
    Update::Server(ServerUpdate::Frame {
        server: server.to_owned(),
        frame: Box::new(Frame::Error {
            code: "local".into(),
            message: e.to_string(),
            reference,
        }),
    })
}

fn online(server: &str, ready: &Ready) -> Update {
    Update::Server(ServerUpdate::Online {
        server: server.to_owned(),
        id: ready.server.id.clone(),
        who: ready.me.id.clone(),
        prefs: ready.prefs.clone(),
        blocked: ready.blocked.clone(),
        dm_open: ready.dm_open,
        soundboard: ready.soundboard.clone(),
        storage: ready.storage,
        cases: ready.cases.clone(),
        cases_group: ready.cases_group.clone(),
    })
}

/// Sends requests nobody waits for.
fn tell_server(handle: Option<Handle>, requests: Vec<Request>) {
    if let Some(handle) = handle.filter(|_| !requests.is_empty()) {
        tokio::spawn(async move {
            for request in requests {
                if handle.request(request).await.is_err() {
                    break;
                }
            }
        });
    }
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
