//! Shared server state: configuration, database, connected sessions and who
//! is in which voice channel.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use anyhow::Result;
use schatter_proto::is_enc_channel;
use tokio::sync::{Notify, mpsc};

use crate::auth::ServerKey;
use crate::budget::Budgets;
use crate::config::Config;
use crate::db::{self, Db};
use crate::layers::{Layer, Layers};
use crate::limits::Limits;
use crate::proto::{
    self, CameraSlots, Channel, MAX_WATCHED, Member, Presence, Role, ScreenSlots, ServerInfo,
    ServerMsg, Video, VoiceLink, VoiceState,
};
use crate::tables::{self, Change, Tables};
use crate::voice::{self, SessionId, VoiceHandle};

/// What a connection's writer task is asked to do.
pub enum Out {
    /// A serialized [`ServerMsg`].
    Frame(Arc<str>),
    Close,
}

/// How much unsent data may pile up for one connection before it is cut
/// off. A client that does not read must not be able to exhaust memory.
pub const MAX_BACKLOG_BYTES: usize = 8 * 1024 * 1024;

/// A user's phone, laptop and a few tabs. They share one set of budgets
/// (`budget.rs`), so more connections are not more of anything.
pub const MAX_SESSIONS_PER_USER: usize = 8;

/// The sending half of a connection's outbound queue, with a memory budget.
#[derive(Clone)]
pub struct Outbox {
    tx: mpsc::UnboundedSender<Out>,
    backlog: Arc<AtomicUsize>,
    overflow: Arc<Notify>,
    closed: Arc<Notify>,
}

impl Outbox {
    pub fn new() -> (Self, mpsc::UnboundedReceiver<Out>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let outbox = Self {
            tx,
            backlog: Arc::new(AtomicUsize::new(0)),
            overflow: Arc::new(Notify::new()),
            closed: Arc::new(Notify::new()),
        };
        (outbox, rx)
    }

    fn push(&self, frame: Arc<str>) {
        let len = frame.len();
        if self.backlog.fetch_add(len, Ordering::Relaxed) + len > MAX_BACKLOG_BYTES {
            self.backlog.fetch_sub(len, Ordering::Relaxed);
            self.overflow.notify_one();
            return;
        }
        let _ = self.tx.send(Out::Frame(frame));
    }

    /// Bytes queued and not yet written.
    pub fn backlog(&self) -> usize {
        self.backlog.load(Ordering::Relaxed)
    }

    /// The writer reports what it has put on the wire.
    pub fn written(&self, bytes: usize) {
        self.backlog.fetch_sub(bytes, Ordering::Relaxed);
    }

    /// Resolves once the backlog budget has been exceeded.
    pub async fn overflowed(&self) {
        self.overflow.notified().await;
    }

    /// Ends the connection once everything queued so far has been written.
    fn close(&self) {
        let _ = self.tx.send(Out::Close);
        self.closed.notify_one();
    }

    /// Resolves once the server has decided to end this connection.
    pub async fn closed(&self) {
        self.closed.notified().await;
    }
}

/// What a member wants to do in a channel, see [`App::can`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Perm {
    /// See the channel, its history and who is in it.
    View,
    /// Write messages, edit one's own, reply.
    Send,
    React,
    /// Ping everyone in the channel.
    MentionEveryone,
    /// Delete other people's messages here.
    ManageMessages,
    /// Be heard in the voice channel; without it, listen only.
    Speak,
    /// Share a screen.
    Share,
    /// Put files into messages and into the file browser.
    Attach,
}

impl Perm {
    pub const ALL: [Perm; 8] = [
        Perm::View,
        Perm::Send,
        Perm::React,
        Perm::MentionEveryone,
        Perm::ManageMessages,
        Perm::Speak,
        Perm::Share,
        Perm::Attach,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Perm::View => "view",
            Perm::Send => "send",
            Perm::React => "react",
            Perm::MentionEveryone => "mention_everyone",
            Perm::ManageMessages => "manage_messages",
            Perm::Speak => "speak",
            Perm::Share => "share",
            Perm::Attach => "attach",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Perm::ALL.into_iter().find(|p| p.as_str() == s)
    }

    /// Who may, where neither the channel nor the server says otherwise.
    fn by_default(self, role: Role) -> bool {
        match self {
            Perm::MentionEveryone | Perm::ManageMessages => role >= Role::Mod,
            _ => true,
        }
    }

    /// What no guest may, whatever a list says: put files here, show a
    /// screen, ping everyone, delete what others wrote.
    fn never_a_guests(self) -> bool {
        match self {
            Perm::Attach | Perm::Share | Perm::MentionEveryone | Perm::ManageMessages => true,
            Perm::View | Perm::Send | Perm::React | Perm::Speak => false,
        }
    }
}

/// Whether an entry of an access list (`u:{user}`, `g:{group}`, `r:{role}`
/// and everyone above it) names this member.
fn names(subject: &str, member: &Member) -> bool {
    match subject.split_once(':') {
        Some(("u", id)) => id == member.id,
        Some(("g", group)) => member.groups.iter().any(|g| g == group),
        Some(("r", role)) => Role::parse(role).is_some_and(|role| member.role >= role),
        _ => false,
    }
}

/// What the access lists let `user` do in `channel`, which is not a
/// conversation: the one rule behind [`App::allowed`], for whoever asks
/// about many channels at once and has read the lists for it.
pub fn listed(lists: &db::Lists, user: &Member, perm: Perm, channel: &str) -> bool {
    // Nothing can be done in a channel one cannot see, whatever the list
    // for that other thing says.
    reads(lists, user, channel) && (perm == Perm::View || granted(lists, user, perm, channel))
}

/// Whether `user` may read `channel`. In an encrypted one that is its own
/// list of people and nothing else: no role, no default, and where the list
/// is empty nobody.
fn reads(lists: &db::Lists, user: &Member, channel: &str) -> bool {
    if !is_enc_channel(channel) {
        return granted(lists, user, Perm::View, channel);
    }
    let own = lists.own(channel, Perm::View.as_str());
    own.iter().any(|s| s.strip_prefix("u:") == Some(&user.id))
}

/// Whether `user` sees that `channel` is there, by its name and who is in
/// it: whoever reads it, and of an encrypted one also who runs the server.
pub fn sees(lists: &db::Lists, user: &Member, channel: &str) -> bool {
    reads(lists, user, channel) || (is_enc_channel(channel) && user.role >= Role::Admin)
}

/// All that `user` may do in `channel`, by the rule of [`listed`]; empty
/// if they may not read it.
pub fn all_listed(lists: &db::Lists, user: &Member, channel: &str) -> Vec<&'static str> {
    if !reads(lists, user, channel) {
        return Vec::new();
    }
    let may = Perm::ALL
        .into_iter()
        .filter(|perm| *perm == Perm::View || granted(lists, user, *perm, channel));
    may.map(Perm::as_str).collect()
}

/// Whether there are members who do not see `channel`. In guest mode,
/// guests are not counted: they see none that is not opened to them.
pub fn restricted(lists: &db::Lists, channel: &str) -> bool {
    if is_enc_channel(channel) {
        return true;
    }
    let list = lists.subjects(channel, Perm::View.as_str());
    !list.is_empty()
        && !list
            .iter()
            .any(|s| s == "r:member" || (lists.guests && s == "r:regular"))
}

/// Whether `channel` itself is open to everyone, guests included.
pub fn open_to_guests(lists: &db::Lists, channel: &str) -> bool {
    let own = lists.own(channel, Perm::View.as_str());
    own.iter().any(|s| s == "r:member")
}

/// What the list for `perm` alone says, seen or not.
fn granted(lists: &db::Lists, user: &Member, perm: Perm, channel: &str) -> bool {
    if user.role >= Role::Admin {
        return true;
    }
    if lists.guests && user.role == Role::Member {
        if perm.never_a_guests() {
            return false;
        }
        // A guest sees what was opened to them by this channel's own list.
        // The server's default list is about members, and so is no list.
        if perm == Perm::View {
            let own = lists.own(channel, perm.as_str());
            return own.iter().any(|s| names(s, user));
        }
    }
    match lists.subjects(channel, perm.as_str()) {
        [] => perm.by_default(user.role),
        list => list.iter().any(|s| names(s, user)),
    }
}

struct Session {
    user: String,
    out: Outbox,
    /// Kept in memory only, for as long as the connection lives.
    ip: Option<IpAddr>,
    /// Connected since, and when the person last did something (unix ms).
    since: i64,
    active_at: i64,
    /// The server is ending this connection because its person is no
    /// longer a member ([`App::close_user`]); it stays until what was
    /// queued for it is written. From then on it is nobody's being here:
    /// whoever comes back through an invite meanwhile comes online anew,
    /// and everyone is told.
    leaving: bool,
    /// Which of its person's devices this is (`mls_hello`), by its word.
    /// Without one it is told nothing of encrypted channels: its client
    /// does not know of them.
    device: Option<String>,
}

impl Session {
    /// Whether what belongs to `channel` may go to this connection, if it
    /// may go to its person.
    fn knows(&self, channel: &str) -> bool {
        self.device.is_some() || !is_enc_channel(channel)
    }

    /// Whether this is a connection of `user` that makes them be here.
    fn of(&self, user: &str) -> bool {
        !self.leaving && self.user == user
    }
}

/// How finely `presence.active_at` is told (fix-05, R07-8).
pub const ACTIVE_AT_STEP_MS: i64 = 60_000;

/// How long "also block their network address" lasts. Short and never
/// written to disk: addresses are shared, and they are personal data.
const ADDRESS_BLOCK: Duration = Duration::from_secs(24 * 3600);
const JOIN_WINDOW: Duration = Duration::from_secs(3600);
const JOINS_PER_ADDRESS: usize = 3;
/// How often files are looked for whose time is over (`meta.ttl`), and how
/// many go at once.
pub const EXPIRED_EVERY: Duration = Duration::from_secs(10);
const EXPIRED_AT_ONCE: usize = 200;

struct VoicePresence {
    /// In the channel since (unix ms).
    since: i64,
    session: SessionId,
    /// Names this stay to the voice engine, which says it back with all it
    /// reports: a report about an earlier stay of the same session is not
    /// about this one.
    tag: u64,
    /// What the client called this join (feature `call`).
    call: Option<String>,
    channel: String,
    muted: bool,
    deafened: bool,
    screen: bool,
    /// Muted by a moderator.
    gagged: bool,
    /// The channel lets them listen, not speak.
    listen_only: bool,
    /// Who chose to watch this screen, by user id.
    viewers: BTreeSet<String>,
    /// What the sharer says their screen shows. Only while `screen`, and
    /// only here: never written to the database or to the log.
    title: Option<String>,
    /// Their camera is on, and who chose to watch it.
    camera: bool,
    camera_viewers: BTreeSet<String>,
    /// The latest still of the camera, as the frame that carries it, for
    /// whoever joins. Only while `camera`, and only here.
    still: Option<Arc<str>>,
    /// The engine sent an offer that has not been answered: the one answer
    /// that is passed on (fix-03, R04-5).
    asked: bool,
}

impl VoicePresence {
    /// Whether what they send is dropped.
    fn silenced(&self) -> bool {
        self.gagged || self.listen_only
    }

    /// Whether they show `video`.
    fn shows(&self, video: Video) -> bool {
        match video {
            Video::Screen => self.screen,
            Video::Camera => self.camera,
        }
    }

    fn viewers(&mut self, video: Video) -> &mut BTreeSet<String> {
        match video {
            Video::Screen => &mut self.viewers,
            Video::Camera => &mut self.camera_viewers,
        }
    }

    /// Ends one of their videos, with what belongs to it. Returns whether
    /// it was there.
    fn end_video(&mut self, video: Video) -> bool {
        self.viewers(video).clear();
        match video {
            Video::Screen => {
                self.title = None;
                std::mem::take(&mut self.screen)
            }
            Video::Camera => {
                self.still = None;
                std::mem::take(&mut self.camera)
            }
        }
    }

    /// Ends their screen share and their camera. Returns what was running.
    fn end_videos(&mut self) -> Vec<Video> {
        let mut ended = vec![Video::Screen, Video::Camera];
        ended.retain(|video| self.end_video(*video));
        ended
    }

    fn state(&self, user: &str) -> VoiceState {
        VoiceState {
            user: user.to_owned(),
            channel: Some(self.channel.clone()),
            muted: self.muted,
            deafened: self.deafened,
            screen: self.screen,
            gagged: self.gagged,
            listen_only: self.listen_only,
            viewers: self.viewers.iter().cloned().collect(),
            title: self.title.clone(),
            camera: self.camera,
            camera_viewers: self.camera_viewers.iter().cloned().collect(),
        }
    }
}

/// What became of a wish to watch or to show something.
#[derive(Debug, PartialEq, Eq)]
pub enum Asked {
    Done,
    /// They are in no voice channel, or not in the same one.
    Nowhere,
    /// As many as there may be are there already.
    Full,
}

impl Hub {
    /// An answer of `session` to an offer of the engine: whether one was
    /// asked for. An answer nobody asked for is not passed on, so each
    /// answer that reaches the engine was paid for by an offer it made.
    fn answer(&mut self, session: SessionId) -> bool {
        self.voice
            .values_mut()
            .find(|p| p.session == session)
            .is_some_and(|p| std::mem::take(&mut p.asked))
    }

    /// Whether `user` has a connection that makes them be here.
    fn here(&self, user: &str) -> bool {
        self.sessions.values().any(|s| s.of(user))
    }

    /// Ends every connection of `user`, after what is queued for them and
    /// `reason`. They stay until that is written and count as nobody's
    /// being here from now on.
    fn end(&mut self, user: &str, reason: Option<&Arc<str>>) {
        for s in self.sessions.values_mut().filter(|s| s.of(user)) {
            if let Some(reason) = reason {
                s.out.push(reason.clone());
            }
            s.out.close();
            s.leaving = true;
        }
    }
}

impl Hub {
    /// `session` starts or stops watching `video` of `user`. An error unless
    /// both are in the same voice channel, or when they watch as much as
    /// one can; otherwise the session of `user`, and their state if who
    /// watches changed.
    fn watch(
        &mut self,
        session: SessionId,
        user: &str,
        video: Video,
        watch: bool,
    ) -> Result<(SessionId, Option<VoiceState>), Asked> {
        let (me, channel) = self
            .voice
            .iter()
            .find(|(_, p)| p.session == session)
            .map(|(u, p)| (u.clone(), p.channel.clone()))
            .ok_or(Asked::Nowhere)?;
        let watched = self
            .voice
            .values()
            .map(|p| {
                usize::from(p.viewers.contains(&me)) + usize::from(p.camera_viewers.contains(&me))
            })
            .sum::<usize>();
        let them = self
            .voice
            .get_mut(user)
            .filter(|t| t.channel == channel && t.session != session)
            .ok_or(Asked::Nowhere)?;
        let shown = them.shows(video);
        let viewers = them.viewers(video);
        let changed = if !watch {
            viewers.remove(&me)
        } else if !shown || viewers.contains(&me) {
            false
        } else if watched >= MAX_WATCHED {
            return Err(Asked::Full);
        } else {
            viewers.insert(me)
        };
        Ok((them.session, changed.then(|| them.state(user))))
    }

    /// `user` watches nothing any more. Returns the states of those who lost
    /// a viewer.
    fn unwatch_all(&mut self, user: &str) -> Vec<VoiceState> {
        self.voice
            .iter_mut()
            .filter_map(|(u, p)| {
                let lost = p.viewers.remove(user) | p.camera_viewers.remove(user);
                lost.then(|| p.state(u))
            })
            .collect()
    }
}

struct Hub {
    name: String,
    sessions: HashMap<SessionId, Session>,
    /// Keyed by user id: a user is in at most one voice channel.
    voice: HashMap<String, VoicePresence>,
    member_invites: bool,
    /// Hash of the server's picture.
    icon: Option<String>,
    /// Download keys (`file_key`), by key.
    keys: HashMap<String, FileKey>,
}

/// A connection of `user` opens. Keys that had already lapsed are dropped
/// first, so a member back after an hour gets a new key, not the old one.
fn keys_online(keys: &mut HashMap<String, FileKey>, user: &str, now: Instant) {
    keys.retain(|_, k| !k.lapsed(now));
    for k in keys.values_mut().filter(|k| k.user == user) {
        k.closed = None;
    }
}

/// The last connection of `user` closed.
fn keys_offline(keys: &mut HashMap<String, FileKey>, user: &str, now: Instant) {
    keys.retain(|_, k| !k.lapsed(now));
    for k in keys.values_mut().filter(|k| k.user == user) {
        k.closed = Some(now);
    }
}

/// How long a member's download key outlives their last connection.
const FILE_KEY_GRACE: Duration = Duration::from_secs(10 * 60);

struct FileKey {
    user: String,
    /// When the last connection closed; `None` while one is open.
    closed: Option<Instant>,
}

impl FileKey {
    fn lapsed(&self, now: Instant) -> bool {
        self.closed
            .is_some_and(|at| now.duration_since(at) >= FILE_KEY_GRACE)
    }
}

/// What a `cases` frame is about, apart from the counts every one carries.
pub enum CaseChange {
    /// What is worn, and nothing else.
    Worn,
    /// So many cases are new, by `time` or as a `gift`.
    Gained(u32, &'static str),
    /// An item came out of a case.
    Add(crate::proto::Item),
    /// The item of this id is gone: thrown away, or fused with others.
    Drop(String),
    /// The last of the items that were fused is gone, and this is new.
    Fused(String, crate::proto::Item),
}

pub struct App {
    pub cfg: Config,
    pub db: Db,
    pub files: crate::files::Store,
    pub desktop: Option<crate::desktop::Desktop>,
    /// The native client's packages, listed the same way.
    pub native: Option<crate::desktop::Desktop>,
    pub tickets: crate::files::Tickets,
    /// Files of ephemeral messages on their way through.
    pub relays: crate::ephemeral::Relays,
    /// Whose turn it is in encrypted channels.
    pub rooms: crate::rooms::Rooms,
    pub key: ServerKey,
    pub voice: VoiceHandle,
    /// Connections per client address as a trusted proxy reports it.
    pub ws_limits: Option<Arc<Limits>>,
    /// Addresses refused until the given time.
    blocked: Mutex<HashMap<(IpAddr, String), Instant>>,
    /// Requests over HTTP, counted by address.
    pub http: crate::limits::Requests,
    /// When and from where new people were admitted to an open server.
    joins: Mutex<VecDeque<(Instant, Option<IpAddr>)>>,
    hub: Mutex<Hub>,
    /// Held while one request is checked and carried out, see
    /// [`App::turn`].
    serial: tokio::sync::Mutex<()>,
    /// What each member may still ask for, by user id. Outlives their
    /// connections; see [`App::forget_idle_budgets`].
    budgets: Mutex<HashMap<String, Arc<Budgets>>>,
    /// Whether tables are on: the setting in the database, unless the
    /// operator keeps them off (`--no-tables`).
    tables_on: AtomicBool,
    tables: Mutex<Tables>,
    /// Whether cases are on: the owner's setting in the database.
    cases_on: AtomicBool,
    /// Whether guest mode is on: the owner's setting in the database.
    guests_on: AtomicBool,
    /// Whose time in voice was counting at the last look (`cases.rs`).
    case_counter: Mutex<crate::cases::Counter>,
    next_session: AtomicU64,
    next_voice: AtomicU64,
}

/// The key in `meta` of whether tables are on: `on`, or anything else
/// (and nothing, on a new server) for off.
pub const TABLES_SETTING: &str = "tables";
/// The key in `meta` of whether guest mode is on: `on`, or anything else
/// (and nothing, on a server from before it) for off.
pub const GUESTS_SETTING: &str = "guests";

fn frame(msg: &ServerMsg) -> Arc<str> {
    // Every message is made of strings, numbers and lists of them, which
    // always serialize. Should one not, it is not sent as something else:
    // an empty frame is no frame to any client.
    serde_json::to_string(msg).unwrap_or_default().into()
}

impl App {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        cfg: Config,
        db: Db,
        files: crate::files::Store,
        key: ServerKey,
        name: String,
        member_invites: bool,
        guests_on: bool,
        voice: VoiceHandle,
    ) -> Self {
        let ws_limits = cfg.trust_proxy.then(|| {
            Limits::new(
                cfg.connection_cap(),
                cfg.per_forwarded_ip_limit(),
                cfg.per_forwarded_ip_rate(),
            )
        });
        let icon = db.meta("icon").ok().flatten();
        let tables_on =
            !cfg.no_tables && db.meta(TABLES_SETTING).ok().flatten().as_deref() == Some("on");
        let cases_on = db.meta(crate::cases::SETTING).ok().flatten().as_deref() == Some("on");
        let desktop = crate::desktop::scan(&cfg.data_dir.join("desktop"));
        let native =
            crate::desktop::scan_kind(&cfg.data_dir.join("desktop"), crate::desktop::Kind::Native);
        Self {
            ws_limits,
            blocked: Mutex::new(HashMap::new()),
            http: crate::limits::Requests::new(crate::limits::HTTP_PER_MINUTE),
            joins: Mutex::new(VecDeque::new()),
            cfg,
            db,
            files,
            desktop,
            native,
            tickets: crate::files::Tickets::default(),
            relays: crate::ephemeral::Relays::default(),
            rooms: crate::rooms::Rooms::default(),
            key,
            voice,
            hub: Mutex::new(Hub {
                icon,
                name,
                sessions: HashMap::new(),
                voice: HashMap::new(),
                keys: HashMap::new(),
                member_invites,
            }),
            serial: tokio::sync::Mutex::new(()),
            budgets: Mutex::new(HashMap::new()),
            tables_on: AtomicBool::new(tables_on),
            tables: Mutex::new(Tables::default()),
            cases_on: AtomicBool::new(cases_on),
            guests_on: AtomicBool::new(guests_on),
            case_counter: Mutex::new(crate::cases::Counter::default()),
            next_session: AtomicU64::new(1),
            next_voice: AtomicU64::new(1),
        }
    }

    /// One request at a time, from the first check to the last write.
    ///
    /// A request is checked against the database (is this a member, what is
    /// their rank, does the channel exist, may they) and then changes it.
    /// With two requests at once, the second can change between those two
    /// steps what the first just checked: a message goes into a channel
    /// that was deleted meanwhile, someone banned this instant is admitted,
    /// the server is handed to someone who just left. Whoever handles a
    /// request holds this for all of it, so what was checked still holds
    /// when it is acted on. The work is short and already takes turns at
    /// the database; this only makes the turn as long as the request.
    ///
    /// Waiting for a turn is waiting, not standing in the way: whoever
    /// waits gives its thread to others meanwhile. With a lock that blocks,
    /// one slow request and as many waiters as there are threads would
    /// stop everything else the server does, file transfers included.
    pub async fn turn(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.serial.lock().await
    }

    /// The budgets of `user`: the same ones on every connection of theirs,
    /// and still the same after they reconnect.
    pub fn budgets(&self, user: &str) -> Arc<Budgets> {
        let mut budgets = self.budgets.lock().unwrap_or_else(|e| e.into_inner());
        budgets.entry(user.to_owned()).or_default().clone()
    }

    /// The budgets of `user` if the server holds any, without making them:
    /// for what has to be counted before it is known whether `user` is
    /// anyone (a login).
    pub fn known_budgets(&self, user: &str) -> Option<Arc<Budgets>> {
        let budgets = self.budgets.lock().unwrap_or_else(|e| e.into_inner());
        budgets.get(user).cloned()
    }

    /// Drops the budgets nobody holds and nothing is used of: making them
    /// anew gives the same. Keeps the map from growing with everyone who
    /// was ever connected.
    pub fn forget_idle_budgets(&self) {
        let mut budgets = self.budgets.lock().unwrap_or_else(|e| e.into_inner());
        budgets.retain(|_, b| Arc::strong_count(b) > 1 || !b.is_full());
    }

    fn hub(&self) -> MutexGuard<'_, Hub> {
        self.hub.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn server_info(&self) -> ServerInfo {
        let tables_on = self.tables_on();
        let cases_on = self.cases_on();
        let hub = self.hub();
        ServerInfo {
            id: self.key.id().to_owned(),
            name: hub.name.clone(),
            member_invites: hub.member_invites,
            guests: self.cfg.lists("guests").then(|| self.guests_on()),
            open: self.cfg.open,
            version: env!("CARGO_PKG_VERSION"),
            build: crate::web::client_build(),
            features: proto::FEATURES
                .iter()
                .copied()
                .chain(self.desktop.is_some().then_some("desktop"))
                .chain(self.native.is_some().then_some("native"))
                .filter(|f| match *f {
                    "table" => tables_on,
                    "table_switch" => !self.cfg.no_tables,
                    "cases" => cases_on,
                    "mls" => self.cfg.trial_encrypted_channels,
                    _ => true,
                })
                .filter(|f| self.cfg.lists(f))
                .collect(),
            limits: proto::limits(&self.cfg),
            icon: hub.icon.clone(),
            desktop: self.desktop.as_ref().map(|d| d.info()),
            native: self.native.as_ref().map(|d| d.info()),
        }
    }

    /// The server's picture was changed in the database; tell everyone.
    pub fn icon_changed(&self, icon: Option<String>) {
        self.hub().icon = icon;
        self.broadcast(&ServerMsg::Server {
            server: self.server_info(),
        });
    }

    /// The person at this connection did something just now.
    pub fn touch(&self, session: SessionId) {
        if let Some(s) = self.hub().sessions.get_mut(&session) {
            s.active_at = db::now_ms();
        }
    }

    /// How `user`, a member since `joined_at`, is connected right now.
    pub fn presence(&self, user: &str, joined_at: i64) -> Presence {
        let hub = self.hub();
        let sessions = || hub.sessions.values().filter(|s| s.of(user));
        let voice = hub.voice.get(user).map(|p| {
            let link = self.voice.link(p.session).unwrap_or_default();
            VoiceLink {
                since: p.since,
                rtt: link.rtt.map(|rtt| rtt.as_secs_f32() * 1000.0),
                loss_up: link.loss_up,
                loss_down: link.loss_down,
                bytes_up: link.bytes_up,
                bytes_down: link.bytes_down,
                rate_up: link.rate_up,
                rate_down: link.rate_down,
            }
        });
        Presence {
            user: user.to_owned(),
            joined_at,
            online_since: sessions().map(|s| s.since).min(),
            // To the minute (fix-05, R07-8): it moves with writing in
            // conversations and channels the asker may not see, so the
            // exact time would let two people's activity be matched.
            active_at: sessions()
                .map(|s| s.active_at)
                .max()
                .map(|at| at - at.rem_euclid(ACTIVE_AT_STEP_MS)),
            devices: sessions().count(),
            voice,
        }
    }

    /// Name or settings were changed in the database; tell everyone.
    pub fn updated(&self, name: Option<&str>, member_invites: Option<bool>) {
        {
            let mut hub = self.hub();
            if let Some(name) = name {
                hub.name = name.to_owned();
            }
            if let Some(member_invites) = member_invites {
                hub.member_invites = member_invites;
            }
        }
        self.broadcast(&ServerMsg::Server {
            server: self.server_info(),
        });
    }

    pub fn is_blocked(&self, ip: IpAddr) -> bool {
        let mut blocked = self.blocked.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        blocked.retain(|_, until| *until > now);
        blocked.keys().any(|(blocked, _)| *blocked == ip)
    }

    /// Refuses newcomers from the addresses `user` is connected from for a
    /// day, or until `user`'s ban is lifted.
    pub fn block_addresses_of(&self, user: &str) {
        let until = Instant::now() + ADDRESS_BLOCK;
        let ips: Vec<IpAddr> = self
            .hub()
            .sessions
            .values()
            .filter(|s| s.user == user)
            .filter_map(|s| s.ip)
            .collect();
        let mut blocked = self.blocked.lock().unwrap_or_else(|e| e.into_inner());
        for ip in ips {
            blocked.insert((ip, user.to_owned()), until);
        }
    }

    pub fn unblock_addresses_of(&self, user: &str) {
        let mut blocked = self.blocked.lock().unwrap_or_else(|e| e.into_inner());
        blocked.retain(|(_, of), _| of != user);
    }

    /// An open server has no invite as its gate, so new identities are
    /// throttled instead. Returns whether one more may join now, and counts
    /// it if so.
    pub fn admit_new_identity(&self, ip: Option<IpAddr>) -> bool {
        let mut joins = self.joins.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        while joins.front().is_some_and(|(at, _)| now - *at > JOIN_WINDOW) {
            joins.pop_front();
        }
        let from_here = joins
            .iter()
            .filter(|(_, from)| ip.is_some() && *from == ip)
            .count();
        if joins.len() >= self.cfg.max_joins_per_hour as usize || from_here >= JOINS_PER_ADDRESS {
            return false;
        }
        joins.push_back((now, ip));
        true
    }

    /// Registers a connection. Returns its id and whether the user just came
    /// online (had no other session), or `None` if the user already has too
    /// many connections.
    pub fn register(
        &self,
        user: &str,
        out: Outbox,
        ip: Option<IpAddr>,
    ) -> Option<(SessionId, bool)> {
        let mut hub = self.hub();
        // Connections that are being ended still take a place, and are
        // nobody's being here.
        let existing = hub.sessions.values().filter(|s| s.user == user).count();
        if existing >= MAX_SESSIONS_PER_USER {
            return None;
        }
        let came_online = !hub.here(user);
        let id = self.next_session.fetch_add(1, Ordering::Relaxed);
        keys_online(&mut hub.keys, user, Instant::now());
        hub.sessions.insert(
            id,
            Session {
                user: user.to_owned(),
                out,
                ip,
                since: db::now_ms(),
                active_at: db::now_ms(),
                leaving: false,
                device: None,
            },
        );
        Some((id, came_online))
    }

    /// Removes a connection. Returns whether the user went offline.
    pub fn unregister(&self, session: SessionId) -> bool {
        // What it was sending stops, and nothing more is sent to it.
        for (id, t) in self.relays.sent_by(session) {
            self.eph_end(&id, &t, "gone");
        }
        for (id, t) in self.relays.forget_recipient(session) {
            self.send_to(
                t.session,
                &ServerMsg::EphEnd {
                    id,
                    reason: "nobody",
                },
            );
        }
        // Said to the engine whatever is known here: a connection that is
        // gone has no voice, and the engine ignores what it does not know.
        if !self.voice_leave(session) {
            self.voice.send(voice::Cmd::Leave { session });
        }
        self.tables_take_off(|_, _, seat| seat.session == session);
        let mut hub = self.hub();
        let Some(removed) = hub.sessions.remove(&session) else {
            return false;
        };
        // A connection the server ended went offline when it was ended.
        let offline = !removed.leaving && !hub.here(&removed.user);
        if offline {
            keys_offline(&mut hub.keys, &removed.user, Instant::now());
            drop(hub);
            // Nobody is left to finish them, and their place counts against the member.
            self.tickets.close_user(&self.files, &removed.user);
        }
        offline
    }

    /// The member's download key; made on first use, the same afterwards.
    // ponytail: found by scanning all keys; index by user if servers get huge.
    pub fn file_key(&self, user: &str) -> String {
        let mut hub = self.hub();
        // No `closed = None` here: `ready` is also built for members who are
        // offline (a role change), which must not keep an expiring key alive.
        hub.keys.retain(|_, k| !k.lapsed(Instant::now()));
        if let Some((key, _)) = hub.keys.iter().find(|(_, k)| k.user == user) {
            return key.clone();
        }
        let key = crate::auth::random_hex::<16>();
        let closed = (!hub.here(user)).then(Instant::now);
        hub.keys.insert(
            key.clone(),
            FileKey {
                user: user.to_owned(),
                closed,
            },
        );
        key
    }

    /// Whose key this is, if it still works and they are still a member.
    pub fn key_owner(&self, key: &str) -> Option<Member> {
        let user = {
            let mut hub = self.hub();
            let k = hub.keys.get(key)?;
            if k.lapsed(Instant::now()) {
                hub.keys.remove(key);
                return None;
            }
            k.user.clone()
        };
        let member = self.db.user(&user).ok().flatten();
        if member.is_none() {
            self.hub().keys.remove(key);
        }
        member
    }

    /// Everyone with a connection right now.
    pub fn online_users(&self) -> HashSet<String> {
        let hub = self.hub();
        hub.sessions
            .values()
            .filter(|s| !s.leaving)
            .map(|s| s.user.clone())
            .collect()
    }

    pub fn is_online(&self, user: &str) -> bool {
        self.hub().here(user)
    }

    /// All members with their live online flag.
    pub fn members(&self) -> Result<Vec<Member>> {
        let mut members = self.db.users()?;
        let online = self.online_users();
        for m in &mut members {
            m.online = online.contains(&m.id);
        }
        Ok(members)
    }

    /// For facts about the server as a whole: members, its name, channels.
    pub fn broadcast(&self, msg: &ServerMsg) {
        let frame = frame(msg);
        for s in self.hub().sessions.values().filter(|s| !s.leaving) {
            s.out.push(frame.clone());
        }
    }

    /// For everything that belongs to one channel: goes to the sessions
    /// whose user may view it.
    pub fn broadcast_channel(&self, channel: &str, msg: &ServerMsg) {
        self.broadcast_to(channel, &self.viewers(channel), msg);
    }

    /// For what is said about the message `seq` of `channel` after it was
    /// written: also not to guests who came after it, for whom it does not
    /// exist (an edit carries its new text).
    pub fn broadcast_about(&self, channel: &str, seq: i64, msg: &ServerMsg) {
        let of_dm = || self.db.dm_members(channel).is_ok_and(|two| !two.is_empty());
        let encrypted = is_enc_channel(channel);
        if !encrypted && (!self.guests_on() || of_dm()) {
            return self.broadcast_channel(channel, msg);
        }
        let late = || {
            let mut late = match self.guests_on() {
                true => self.db.guests_after(seq)?,
                false => HashSet::new(),
            };
            // An encrypted channel begins for each when they came into it.
            if encrypted {
                late.extend(self.db.mls_after(channel, seq)?);
            }
            Ok::<_, anyhow::Error>(late)
        };
        let late = match late() {
            Ok(late) => late,
            // Not known whom it is not for: nobody is told, and each finds
            // it at the next look.
            Err(e) => return tracing::error!("reading who came after {seq}: {e:#}"),
        };
        let mut viewers = self.viewers(channel).unwrap_or_else(|| self.online_users());
        viewers.retain(|user| !late.contains(user));
        self.broadcast_to(channel, &Some(viewers), msg);
    }

    /// Tells whoever may read the message `msg` what files it has now.
    pub fn file_changed(&self, channel: &str, msg: &str) -> anyhow::Result<()> {
        let files = self.db.live_files(&[msg])?.remove(msg).unwrap_or_default();
        let seq = self.db.message_ref(msg)?.map_or(0, |m| m.seq);
        self.broadcast_about(
            channel,
            seq,
            &ServerMsg::FileChanged {
                channel: channel.to_owned(),
                msg: msg.to_owned(),
                files,
            },
        );
        Ok(())
    }

    /// Deletes the files whose time is over at `now` (`meta.ttl`), and
    /// tells whoever sees their messages. At most `EXPIRED_AT_ONCE` at a
    /// time: many may end in the same minute, and each message is a frame
    /// to a whole channel. The rest goes with the next sweep, and is not
    /// handed out meanwhile (`Db::attachments_of_blob`).
    pub fn drop_expired_files(&self, now: i64) -> anyhow::Result<()> {
        let (messages, gone) = self.db.drop_expired_files(now, EXPIRED_AT_ONCE)?;
        self.files.remove(&self.db, &gone);
        for (channel, msg) in &messages {
            self.file_changed(channel, msg)?;
        }
        Ok(())
    }

    /// Who would be sent what belongs to `channel` now; for what has to be
    /// said about it once it is gone.
    pub fn audience(&self, channel: &str) -> Option<HashSet<String>> {
        self.viewers(channel)
    }

    /// Who sees that `channel` is there ([`sees`]), which of an encrypted
    /// one is more than who reads it. `None`: everyone.
    pub fn seers(&self, channel: &str) -> Option<HashSet<String>> {
        let mut seers = self.viewers(channel)?;
        if is_enc_channel(channel) {
            let roles = [Role::Admin, Role::Owner].map(Role::as_str);
            match self.db.members_among(&roles, &[], &[], true) {
                Ok(admins) => seers.extend(admins),
                Err(e) => tracing::error!("reading who runs the server: {e:#}"),
            }
        }
        Some(seers)
    }

    /// What is about `channel`, to the sessions of these people; `None`: of
    /// everyone. Of an encrypted one, only to those that know of them.
    pub fn broadcast_to(&self, channel: &str, viewers: &Option<HashSet<String>>, msg: &ServerMsg) {
        let frame = frame(msg);
        let hub = self.hub();
        let here = hub.sessions.values().filter(|s| !s.leaving);
        for s in here.filter(|s| s.knows(channel)) {
            if viewers.as_ref().is_none_or(|v| v.contains(&s.user)) {
                s.out.push(frame.clone());
            }
        }
    }

    /// Who may view a channel; `None` if everyone may.
    ///
    /// This is the rule of [`App::allowed`] for viewing, written a second
    /// time: `allowed` asked of each member in turn would read every member
    /// and the channel's list at every frame. Here the database is asked
    /// whom the list names. Whoever changes one changes the other; the test
    /// `what_is_said_in_a_channel_goes_to_exactly_those_who_may_view_it`
    /// in `tests/protocol.rs` fails if they come apart.
    fn viewers(&self, channel: &str) -> Option<HashSet<String>> {
        match self.db.dm_members(channel) {
            Ok(two) if !two.is_empty() => return Some(two.into_iter().collect()),
            Ok(_) => {}
            Err(e) => {
                tracing::error!("reading the members of {channel}: {e:#}");
                return Some(HashSet::new());
            }
        }
        // A channel that is not there has no access list, which must not
        // read as "everyone may": what is said about it goes to nobody.
        if !self.db.channel_exists(channel).unwrap_or(false) {
            return Some(HashSet::new());
        }
        if is_enc_channel(channel) {
            return Some(match self.db.mls_list(channel) {
                Ok(list) => list.into_iter().collect(),
                Err(e) => {
                    tracing::error!("reading the access list of {channel}: {e:#}");
                    HashSet::new()
                }
            });
        }
        // In guest mode a guest is meant only by the channel's own list;
        // the default, and that there is none, are about members.
        let view = Perm::View.as_str();
        let members_only = match self.guests_on().then(|| self.db.acl_own(channel, view)) {
            None => false,
            Some(Ok(own)) => own.is_empty(),
            Some(Err(e)) => {
                tracing::error!("reading the access list of {channel}: {e:#}");
                return Some(HashSet::new());
            }
        };
        match self.db.acl_subjects(channel, view) {
            Ok(list) if list.is_empty() && !members_only => None,
            Ok(mut list) => {
                if list.is_empty() {
                    list.push(format!("r:{}", Role::Regular.as_str()));
                }
                // The subjects as `names` reads them.
                let of = |kind: &str| -> Vec<&str> {
                    let subjects = list.iter().filter_map(|s| s.split_once(':'));
                    subjects
                        .filter(|(k, _)| *k == kind)
                        .map(|(_, s)| s)
                        .collect()
                };
                let least = of("r").into_iter().filter_map(Role::parse).min();
                let least = least.unwrap_or(Role::Admin).min(Role::Admin);
                let roles: Vec<&str> = Role::ALL
                    .into_iter()
                    .filter(|role| *role >= least)
                    .map(Role::as_str)
                    .collect();
                let viewers = self
                    .db
                    .members_among(&roles, &of("g"), &of("u"), !members_only);
                Some(viewers.unwrap_or_else(|e| {
                    tracing::error!("reading who may view {channel}: {e:#}");
                    HashSet::new()
                }))
            }
            Err(e) => {
                tracing::error!("reading the access list of {channel}: {e:#}");
                Some(HashSet::new())
            }
        }
    }

    /// The one place that decides what a member may do in a channel: its
    /// own list for that permission, else the server's default list, else
    /// the built-in default. Lists only ever allow. Owner and admins may
    /// always: they could put themselves on any list anyway.
    ///
    /// A direct-message conversation belongs to its two members and nobody
    /// else, whatever their role, and there is nothing to moderate in it.
    ///
    /// An encrypted channel belongs to whom its list names, whatever their
    /// role: here `Perm::View` is reading it. Who sees no more than that it
    /// is there is [`App::sees`].
    pub fn allowed(&self, user: &Member, perm: Perm, channel: &str) -> bool {
        match self.db.dm_members(channel) {
            Ok(two) if !two.is_empty() => {
                return two.contains(&user.id)
                    && matches!(perm, Perm::View | Perm::Send | Perm::React)
                    && self.begun(user, channel);
            }
            Ok(_) => {}
            Err(e) => {
                tracing::error!("reading the members of {channel}: {e:#}");
                return false;
            }
        }
        if user.role >= Role::Admin && !is_enc_channel(channel) {
            return true;
        }
        match self.db.lists(Some(channel)) {
            Ok(lists) => listed(&lists, user, perm, channel),
            Err(e) => {
                tracing::error!("reading the access lists of {channel}: {e:#}");
                false
            }
        }
    }

    /// Whether `user` sees that `channel` is there, read it or not.
    pub fn sees(&self, user: &Member, channel: &str) -> bool {
        self.allowed(user, Perm::View, channel)
            || (is_enc_channel(channel) && user.role >= Role::Admin)
    }

    /// Whether the conversation `channel` is there for `user`. To a guest
    /// one that somebody opened and wrote nothing in is not: they answer,
    /// they do not begin, and that it was opened is told to nobody.
    fn begun(&self, user: &Member, channel: &str) -> bool {
        !self.is_guest(user)
            || self.db.written_in(channel).unwrap_or_else(|e| {
                tracing::error!("reading whether {channel} was written in: {e:#}");
                false
            })
    }

    /// The conversation `channel` as it is there for `user`.
    pub fn dm(&self, user: &Member, channel: &str) -> Result<Option<crate::proto::Dm>> {
        let dm = self.db.dm(channel, &user.id)?;
        Ok(dm.filter(|_| self.begun(user, channel)))
    }

    pub fn can(&self, user: &Member, perm: Perm, channel: &Channel) -> bool {
        self.allowed(user, perm, &channel.id)
    }

    /// Ends every connection of someone who is no longer a member, after
    /// what is already queued for them and `reason`.
    pub fn close_user(&self, user: &str, reason: Option<&ServerMsg>) {
        // Off every table at once: the others are told now, not once the
        // connections have finished closing.
        self.tables_take_off(|_, _, seat| seat.user == user);
        let reason = reason.map(frame);
        self.tickets.close_user(&self.files, user);
        let mut hub = self.hub();
        hub.keys.retain(|_, k| k.user != user);
        hub.end(user, reason.as_ref());
    }

    /// For what concerns one person, on all their devices.
    pub fn send_to_user(&self, user: &str, msg: &ServerMsg) {
        let frame = frame(msg);
        for s in self.hub().sessions.values().filter(|s| s.of(user)) {
            s.out.push(frame.clone());
        }
    }

    /// The same, to their connections that said which device they are, or to
    /// the others.
    pub fn send_to_devices(&self, user: &str, devices: bool, msg: &ServerMsg) {
        let frame = frame(msg);
        let hub = self.hub();
        let of = hub.sessions.values().filter(|s| s.of(user));
        for s in of.filter(|s| s.device.is_some() == devices) {
            s.out.push(frame.clone());
        }
    }

    /// Whether `user` has a connection that said which device it is, or
    /// one that did not.
    pub fn has_sessions(&self, user: &str, devices: bool) -> bool {
        let hub = self.hub();
        let mut of = hub.sessions.values().filter(|s| s.of(user));
        of.any(|s| s.device.is_some() == devices)
    }

    /// Which device a connection is: said once and not again. Returns
    /// whether this was that once.
    pub fn set_device(&self, session: SessionId, key: &str) -> bool {
        let mut hub = self.hub();
        let s = hub.sessions.get_mut(&session);
        let Some(s) = s.filter(|s| s.device.is_none()) else {
            return false;
        };
        s.device = Some(key.to_owned());
        true
    }

    pub fn device_of(&self, session: SessionId) -> Option<String> {
        self.hub().sessions.get(&session)?.device.clone()
    }

    /// The connections that said which device they are, with whose and
    /// which that is.
    pub fn devices_here(&self) -> Vec<(SessionId, String, String)> {
        let hub = self.hub();
        let here = hub.sessions.iter().filter(|(_, s)| !s.leaving);
        here.filter_map(|(id, s)| Some((*id, s.user.clone(), s.device.clone()?)))
            .collect()
    }

    /// The connections of these people (`None`: of everyone) that are told
    /// of `channel`, with whose they are.
    pub fn sessions_of(
        &self,
        channel: &str,
        viewers: &Option<HashSet<String>>,
    ) -> HashMap<SessionId, String> {
        self.hub()
            .sessions
            .iter()
            .filter(|(_, s)| {
                !s.leaving
                    && s.knows(channel)
                    && viewers.as_ref().is_none_or(|v| v.contains(&s.user))
            })
            .map(|(id, s)| (*id, s.user.clone()))
            .collect()
    }

    /// To these connections, those of them that are still there.
    pub fn send_to_sessions<'a>(
        &self,
        sessions: impl IntoIterator<Item = &'a SessionId>,
        msg: &ServerMsg,
    ) {
        let frame = frame(msg);
        let hub = self.hub();
        for id in sessions {
            if let Some(s) = hub.sessions.get(id) {
                s.out.push(frame.clone());
            }
        }
    }

    /// Ends the transfer `id` (already taken out of [`App::relays`]): its
    /// recipients and its sender are told why.
    pub fn eph_end(&self, id: &str, t: &crate::ephemeral::Transfer, reason: &'static str) {
        let msg = ServerMsg::EphEnd {
            id: id.to_owned(),
            reason,
        };
        self.send_to_sessions(t.to.keys().chain([&t.session]), &msg);
    }

    /// Ends transfers that stopped moving.
    pub fn eph_sweep(&self) {
        for (id, t) in self.relays.stale() {
            self.eph_end(&id, &t, "stalled");
        }
    }

    /// Whether everyone the transfer `id` (numbered `serial`) goes to has
    /// taken most of what they were sent; `None` once it is over.
    pub fn eph_caught_up(&self, id: &str, serial: u64) -> Option<bool> {
        let to: Vec<SessionId> = self
            .relays
            .with_serial(id, serial, |t| t.to.keys().copied().collect())?;
        Some(
            to.iter()
                .all(|s| self.backlog_of(*s) <= crate::ephemeral::BEHIND),
        )
    }

    /// The sender of `id` may go on: those who are still too far behind
    /// are left out of the rest of it. Ends the transfer if that leaves
    /// nobody. Does nothing if `id` is no longer the transfer numbered
    /// `serial`.
    pub fn eph_go_on(&self, id: &str, serial: u64) {
        let Some(to) = self.relays.with_serial(id, serial, |t| t.to.clone()) else {
            return;
        };
        let behind: Vec<SessionId> = to
            .keys()
            .copied()
            .filter(|s| self.backlog_of(*s) > crate::ephemeral::BEHIND)
            .collect();
        if !behind.is_empty() {
            let msg = ServerMsg::EphEnd {
                id: id.to_owned(),
                reason: "behind",
            };
            self.send_to_sessions(&behind, &msg);
        }
        let left = self.relays.with_serial(id, serial, |t| {
            t.to.retain(|s, _| !behind.contains(s));
            t.go_on();
            (t.session, t.to.is_empty())
        });
        match left {
            Some((sender, false)) => self.send_to(sender, &ServerMsg::EphAck { id: id.to_owned() }),
            Some((_, true)) => {
                if let Some(t) = self.relays.remove_serial(id, serial) {
                    self.eph_end(id, &t, "nobody");
                }
            }
            None => {}
        }
    }

    /// How much is queued for a connection that it has not taken yet.
    pub fn backlog_of(&self, session: SessionId) -> usize {
        self.hub()
            .sessions
            .get(&session)
            .map_or(0, |s| s.out.backlog())
    }

    pub fn send_to(&self, session: SessionId, msg: &ServerMsg) {
        if let Some(s) = self.hub().sessions.get(&session) {
            s.out.push(frame(msg));
        }
    }

    /// Who is in which voice channel, as far as `reader` may see them.
    /// Nobody is in voice in a conversation, so the lists decide.
    pub fn voice_states(&self, reader: &Member, lists: &db::Lists) -> Vec<VoiceState> {
        self.hub()
            .voice
            .iter()
            .filter(|(_, p)| listed(lists, reader, Perm::View, &p.channel))
            .map(|(user, p)| p.state(user))
            .collect()
    }

    /// Whether nothing `user` sends in voice is passed on: muted by a
    /// moderator, or in a channel that lets them only listen.
    pub fn voice_silenced(&self, user: &str) -> bool {
        self.hub()
            .voice
            .get(user)
            .is_some_and(VoicePresence::silenced)
    }

    /// How many people other than `user` are in a voice channel.
    pub fn voice_others(&self, channel: &str, user: &str) -> usize {
        self.hub()
            .voice
            .iter()
            .filter(|(who, p)| p.channel == channel && who.as_str() != user)
            .count()
    }

    /// The voice channel `user` is in.
    pub fn voice_channel_of(&self, user: &str) -> Option<String> {
        self.hub().voice.get(user).map(|p| p.channel.clone())
    }

    /// After access lists, groups or roles changed: whoever sits in a voice
    /// channel they may no longer see is taken out, and who may speak and
    /// share is brought up to date. Whoever loses either stops sharing.
    pub fn voice_reconcile(&self) {
        let present: Vec<(String, SessionId, String, bool)> = self
            .hub()
            .voice
            .iter()
            .map(|(user, p)| (user.clone(), p.session, p.channel.clone(), p.listen_only))
            .collect();
        for (user, session, channel, was_listen_only) in present {
            let member = self.db.user(&user).ok().flatten();
            let Some(member) = member.filter(|m| self.allowed(m, Perm::View, &channel)) else {
                self.voice_kick(&user, "no_access");
                continue;
            };
            if !self.allowed(&member, Perm::Share, &channel) {
                for video in [Video::Screen, Video::Camera] {
                    self.show(session, video, false, false, None, None);
                }
            }
            let listen_only = !self.allowed(&member, Perm::Speak, &channel);
            if listen_only == was_listen_only {
                continue;
            }
            let state = {
                let mut hub = self.hub();
                hub.voice.get_mut(&user).map(|p| {
                    p.listen_only = listen_only;
                    // Nothing of theirs is passed on from here, their screen
                    // and camera included: those end for all to see.
                    let ended = if listen_only {
                        p.end_videos()
                    } else {
                        Vec::new()
                    };
                    (p.silenced(), ended, p.state(&user))
                })
            };
            if let Some((gagged, ended, state)) = state {
                for video in ended {
                    self.voice.send(voice::Cmd::VideoStop { session, video });
                }
                self.voice.send(voice::Cmd::SetGagged { session, gagged });
                self.broadcast_channel(&channel, &ServerMsg::VoiceState { state });
            }
        }
    }

    /// `listen_only`: the channel does not let this member speak.
    /// `by_moderator`: a moderator muted them (as the database says).
    pub fn voice_join(
        &self,
        session: SessionId,
        user: &str,
        channel: &str,
        // The offer, and what the client called this join.
        (offer, call): (String, Option<String>),
        listen_only: bool,
        by_moderator: bool,
    ) {
        let (previous, lost) = {
            let mut hub = self.hub();
            let gagged = by_moderator || listen_only;
            let tag = self.next_voice.fetch_add(1, Ordering::Relaxed);
            let previous = hub.voice.insert(
                user.to_owned(),
                VoicePresence {
                    since: db::now_ms(),
                    session,
                    tag,
                    call,
                    channel: channel.to_owned(),
                    muted: false,
                    deafened: false,
                    screen: false,
                    gagged: by_moderator,
                    listen_only,
                    viewers: BTreeSet::new(),
                    title: None,
                    camera: false,
                    camera_viewers: BTreeSet::new(),
                    still: None,
                    asked: false,
                },
            );
            // Told to the engine while the lock is held, so that it hears
            // of joins and leaves in the order they happened here. Out of
            // order it could keep a connection nobody here knows of.
            if let Some(prev) = &previous {
                self.voice.send(voice::Cmd::Leave {
                    session: prev.session,
                });
            }
            self.voice.send(voice::Cmd::Join {
                session,
                tag,
                user: user.to_owned(),
                channel: channel.to_owned(),
                offer,
            });
            if gagged {
                self.voice.send(voice::Cmd::SetGagged {
                    session,
                    gagged: true,
                });
            }
            // The stills of the cameras that are on, for the newcomer.
            if let Some(s) = hub.sessions.get(&session) {
                let others = hub.voice.iter().filter(|(u, _)| u.as_str() != user);
                for (_, p) in others.filter(|(_, p)| p.channel == channel) {
                    if let Some(still) = &p.still {
                        s.out.push(still.clone());
                    }
                }
            }
            (previous, hub.unwatch_all(user))
        };
        self.broadcast_states(lost);
        // What the others are told changes only if the stay does.
        let mut same = false;
        if let Some(prev) = previous {
            if prev.session != session {
                // Voice follows the user to the device they joined from last.
                self.send_to(
                    prev.session,
                    &ServerMsg::VoiceClosed {
                        reason: "moved".into(),
                        call: prev.call,
                    },
                );
            }
            if prev.channel != channel {
                // Who saw them in the old channel and does not see the new
                // one is told they left (R07-2); who sees both learns of the
                // move from the join below.
                self.tell_moved_out(user, &prev.channel, channel);
            } else {
                // The same channel again: a fresh stay is not muted, not
                // deafened and shares nothing. If the last was the same,
                // nobody is told anything new (R24-3).
                same = !prev.muted
                    && !prev.deafened
                    && !prev.screen
                    && !prev.camera
                    && prev.gagged == by_moderator
                    && prev.listen_only == listen_only
                    && prev.viewers.is_empty();
            }
        }
        if same {
            return;
        }
        self.broadcast_channel(
            channel,
            &ServerMsg::VoiceState {
                state: VoiceState {
                    user: user.to_owned(),
                    channel: Some(channel.to_owned()),
                    muted: false,
                    deafened: false,
                    screen: false,
                    gagged: by_moderator,
                    listen_only,
                    viewers: Vec::new(),
                    title: None,
                    camera: false,
                    camera_viewers: Vec::new(),
                },
            },
        );
    }

    /// `user` moved from voice channel `old` to `new`: whoever may view
    /// `old` and not `new` is told that they left.
    fn tell_moved_out(&self, user: &str, old: &str, new: &str) {
        let Some(new) = self.audience(new) else {
            // Everyone sees the new channel.
            return;
        };
        let left = old;
        let old = self.audience(old).unwrap_or_else(|| self.online_users());
        let told: HashSet<String> = old.difference(&new).cloned().collect();
        if told.is_empty() {
            return;
        }
        self.broadcast_to(
            left,
            &Some(told),
            &ServerMsg::VoiceState {
                state: VoiceState {
                    user: user.to_owned(),
                    channel: None,
                    muted: false,
                    deafened: false,
                    screen: false,
                    gagged: false,
                    listen_only: false,
                    viewers: Vec::new(),
                    title: None,
                    camera: false,
                    camera_viewers: Vec::new(),
                },
            },
        );
    }

    /// A moderator muted someone in voice, or lifted it; the database
    /// keeps it. This brings a stay in voice in line.
    pub fn voice_gag(&self, user: &str, on: bool) {
        let state = {
            let mut hub = self.hub();
            hub.voice.get_mut(user).map(|p| {
                p.gagged = on;
                // Nothing of theirs is passed on from here, their screen
                // and camera included: those end for all to see.
                let ended = if on { p.end_videos() } else { Vec::new() };
                (p.session, p.silenced(), ended, p.state(user))
            })
        };
        if let Some((session, gagged, ended, state)) = state {
            for video in ended {
                self.voice.send(voice::Cmd::VideoStop { session, video });
            }
            self.voice.send(voice::Cmd::SetGagged { session, gagged });
            if let Some(channel) = state.channel.clone() {
                self.broadcast_channel(&channel, &ServerMsg::VoiceState { state });
            }
        }
    }

    /// Removes `user` from voice and tells them why.
    pub fn voice_kick(&self, user: &str, reason: &str) {
        let session = self.hub().voice.get(user).map(|p| p.session);
        if let Some(session) = session {
            self.voice_end(session, reason);
        }
    }

    /// Ends the voice connection held by `session`, if any, and says why.
    fn voice_end(&self, session: SessionId, reason: &str) {
        let call = self.voice_call_of(session);
        if self.voice_leave(session) {
            let reason = reason.into();
            self.send_to(session, &ServerMsg::VoiceClosed { reason, call });
        }
    }

    /// What `session` called the call it is in.
    fn voice_call_of(&self, session: SessionId) -> Option<String> {
        let hub = self.hub();
        let of = hub.voice.values().find(|p| p.session == session)?;
        of.call.clone()
    }

    /// What the call was called that `user` is in, on any connection.
    pub fn voice_call(&self, user: &str) -> Option<String> {
        self.hub().voice.get(user)?.call.clone()
    }

    /// Ends the voice connection held by `session`, if any. Returns whether
    /// there was one.
    pub fn voice_leave(&self, session: SessionId) -> bool {
        let (user, channel, lost) = {
            let mut hub = self.hub();
            let Some(user) = hub
                .voice
                .iter()
                .find(|(_, p)| p.session == session)
                .map(|(u, _)| u.clone())
            else {
                return false;
            };
            let Some(presence) = hub.voice.remove(&user) else {
                return false;
            };
            self.voice.send(voice::Cmd::Leave { session });
            let lost = hub.unwatch_all(&user);
            (user, presence.channel, lost)
        };
        self.broadcast_channel(
            &channel,
            &ServerMsg::VoiceState {
                state: VoiceState {
                    user,
                    channel: None,
                    muted: false,
                    deafened: false,
                    screen: false,
                    gagged: false,
                    listen_only: false,
                    viewers: Vec::new(),
                    title: None,
                    camera: false,
                    camera_viewers: Vec::new(),
                },
            },
        );
        self.broadcast_states(lost);
        true
    }

    fn broadcast_states(&self, states: Vec<VoiceState>) {
        for state in states {
            if let Some(channel) = state.channel.clone() {
                self.broadcast_channel(&channel, &ServerMsg::VoiceState { state });
            }
        }
    }

    pub fn voice_set_state(&self, session: SessionId, muted: bool, deafened: bool) {
        let state = {
            let mut hub = self.hub();
            let Some((user, p)) = hub.voice.iter_mut().find(|(_, p)| p.session == session) else {
                return;
            };
            // Saying again what everyone knows is not passed on.
            if (p.muted, p.deafened) == (muted, deafened) {
                return;
            }
            p.muted = muted;
            p.deafened = deafened;
            p.state(user)
        };
        self.voice.send(voice::Cmd::SetDeafened {
            session,
            deafened,
            muted,
        });
        if let Some(channel) = &state.channel {
            self.broadcast_channel(
                channel,
                &ServerMsg::VoiceState {
                    state: state.clone(),
                },
            );
        }
    }

    /// Starts or stops this session's screen share or camera. `title` is
    /// what a share that starts is called, already held to its form by
    /// whoever calls.
    pub fn show(
        &self,
        session: SessionId,
        video: Video,
        on: bool,
        audio: bool,
        title: Option<String>,
        layers: Option<Layers>,
    ) -> Asked {
        let state = {
            let mut hub = self.hub();
            let Some(channel) = hub
                .voice
                .values()
                .find(|p| p.session == session)
                .map(|p| p.channel.clone())
            else {
                return Asked::Nowhere;
            };
            let running = hub
                .voice
                .values()
                .filter(|p| p.channel == channel)
                .map(|p| usize::from(p.screen) + usize::from(p.camera))
                .sum::<usize>();
            let Some((user, p)) = hub.voice.iter_mut().find(|(_, p)| p.session == session) else {
                return Asked::Nowhere;
            };
            let was = p.shows(video);
            // Stopping what is not running changes nothing and tells nobody.
            if !on && !was {
                return Asked::Done;
            }
            if on && !was && running >= self.cfg.max_video_publishers.max(1) as usize {
                return Asked::Full;
            }
            // One that starts again (another codec) keeps who watches and
            // what it is called, and looks the same to everyone: they are
            // not told again.
            if !on {
                p.end_video(video);
            } else if !was {
                match video {
                    Video::Screen => (p.screen, p.title) = (true, title),
                    Video::Camera => p.camera = true,
                }
            }
            (was != on).then(|| p.state(user))
        };
        self.voice.send(if on {
            voice::Cmd::VideoStart {
                session,
                video,
                audio,
                layers,
            }
        } else {
            voice::Cmd::VideoStop { session, video }
        });
        self.broadcast_states(state.into_iter().collect());
        Asked::Done
    }

    /// A still of this session's camera, for everyone else in the call and
    /// for who joins it, until the next one or the end of the camera.
    /// Returns whether the camera is on.
    pub fn camera_still(&self, session: SessionId, data: String) -> bool {
        let mut hub = self.hub();
        let hub = &mut *hub;
        let Some((user, p)) = hub
            .voice
            .iter_mut()
            .find(|(_, p)| p.session == session && p.camera)
        else {
            return false;
        };
        let still = frame(&ServerMsg::CameraSnap {
            user: user.clone(),
            data,
        });
        // The same picture again is told to nobody.
        if p.still.replace(still.clone()).as_ref() == Some(&still) {
            return true;
        }
        let channel = p.channel.clone();
        for p in hub.voice.values() {
            if p.channel == channel
                && p.session != session
                && let Some(s) = hub.sessions.get(&p.session)
            {
                s.out.push(still.clone());
            }
        }
        true
    }

    /// Says what this session's running share shows, or with `None` takes
    /// the title away. Returns whether the session shares a screen. A title
    /// that stands already is told to nobody.
    pub fn screen_title(&self, session: SessionId, title: Option<String>) -> bool {
        let state = {
            let mut hub = self.hub();
            let Some((user, p)) = hub
                .voice
                .iter_mut()
                .find(|(_, p)| p.session == session && p.screen)
            else {
                return false;
            };
            if p.title == title {
                return true;
            }
            p.title = title;
            p.state(user)
        };
        if let Some(channel) = state.channel.clone() {
            self.broadcast_channel(&channel, &ServerMsg::VoiceState { state });
        }
        true
    }

    /// Subscribes this session to `video` of `user` (or unsubscribes it),
    /// in the size it has use for.
    pub fn watch(
        &self,
        session: SessionId,
        user: &str,
        video: Video,
        watch: bool,
        layer: Layer,
    ) -> Asked {
        let (origin, state) = match self.hub().watch(session, user, video, watch) {
            Ok(done) => done,
            Err(refused) => return refused,
        };
        self.voice.send(voice::Cmd::Watch {
            session,
            origin,
            video,
            watch,
            layer,
        });
        self.broadcast_states(state.into_iter().collect());
        Asked::Done
    }

    /// The client's answer to the engine's latest offer. Passed on only if
    /// an offer waits for one (R04-5), and while the engine is not too far
    /// behind with what it was handed.
    pub fn voice_answer(&self, session: SessionId, sdp: String) {
        if self.hub().answer(session) && self.voice.has_room(sdp.len()) {
            self.voice.send(voice::Cmd::Answer { session, sdp });
        }
    }

    /// Whether the voice engine takes an offer of `bytes` now.
    pub fn voice_room(&self, bytes: usize) -> bool {
        self.voice.has_room(bytes)
    }

    /// Kicks everyone out of a voice channel that is being deleted.
    pub fn voice_close_channel(&self, channel: &str) {
        let sessions: Vec<SessionId> = self
            .hub()
            .voice
            .values()
            .filter(|p| p.channel == channel)
            .map(|p| p.session)
            .collect();
        for session in sessions {
            self.voice_end(session, "channel_deleted");
        }
    }

    /// Relays what the voice engine has to say to the affected client.
    ///
    /// Called in turn with the requests ([`App::turn`]): between a report
    /// and what is done about it, nobody leaves or joins.
    pub fn on_voice_event(&self, event: voice::Event) {
        let (session, tag) = match &event {
            voice::Event::Answer { session, tag, .. }
            | voice::Event::Offer { session, tag, .. }
            | voice::Event::Codecs { session, tag, .. }
            | voice::Event::Wanted { session, tag, .. }
            | voice::Event::Shown { session, tag, .. }
            | voice::Event::Line { session, tag, .. }
            | voice::Event::Closed { session, tag, .. } => (*session, *tag),
        };
        // About a stay in voice that is over: the session has left, or has
        // left and joined again, and this must not reach the new stay (as
        // someone else's offer, or as its end).
        let current = self
            .hub()
            .voice
            .values()
            .any(|p| p.session == session && p.tag == tag);
        if !current {
            return;
        }
        match event {
            voice::Event::Answer { session, sdp, .. } => {
                let call = self.voice_call_of(session);
                self.send_to(session, &ServerMsg::VoiceAnswer { sdp, call });
            }
            voice::Event::Offer {
                session,
                sdp,
                screen,
                camera,
                ..
            } => {
                let mut call = None;
                if let Some(p) = self.hub().voice.values_mut().find(|p| p.session == session) {
                    p.asked = true;
                    call = p.call.clone();
                }
                let screen = screen.map(|(video, audio)| ScreenSlots { video, audio });
                let camera = camera.map(|video| CameraSlots { video });
                let offer = ServerMsg::VoiceOffer {
                    sdp,
                    screen,
                    camera,
                    call,
                };
                self.send_to(session, &offer);
            }
            voice::Event::Codecs {
                session,
                video,
                accepts,
                ..
            } => {
                let codecs = match video {
                    Video::Screen => ServerMsg::ScreenCodecs { accepts },
                    Video::Camera => ServerMsg::CameraCodecs { accepts },
                };
                self.send_to(session, &codecs);
            }
            voice::Event::Wanted {
                session,
                video,
                layers,
                ..
            } => {
                let wanted = ServerMsg::LayersWanted {
                    kind: video,
                    layers: layers.list(),
                };
                self.send_to(session, &wanted);
            }
            voice::Event::Shown {
                session,
                of,
                video,
                layer,
                layers,
                ..
            } => {
                let shown = ServerMsg::LayerShown {
                    user: of,
                    kind: video,
                    layer,
                    layers: layers.list(),
                };
                self.send_to(session, &shown);
            }
            voice::Event::Line { session, lost, .. } => {
                self.send_to(session, &ServerMsg::Line { lost });
            }
            voice::Event::Closed {
                session, reason, ..
            } => {
                self.voice_end(session, &reason);
            }
        }
    }

    // ---------------------------------------------------------- tables

    pub fn tables_on(&self) -> bool {
        self.tables_on.load(Ordering::Relaxed)
    }

    fn tables(&self) -> MutexGuard<'_, Tables> {
        self.tables.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Tells everyone at the tables in `changes` who sits there now, and
    /// those taken off that the table is over for them.
    fn tell_tables(&self, changes: Vec<Change>) {
        for change in changes {
            let now = frame(&ServerMsg::Table {
                id: change.id.clone(),
                channel: change.channel.clone(),
                users: change.users(),
            });
            let over = frame(&ServerMsg::Table {
                id: change.id.clone(),
                channel: change.channel.clone(),
                users: Vec::new(),
            });
            let hub = self.hub();
            for session in &change.off {
                if let Some(s) = hub.sessions.get(session) {
                    s.out.push(over.clone());
                }
            }
            for session in &change.told {
                if let Some(s) = hub.sessions.get(session) {
                    s.out.push(now.clone());
                }
            }
        }
    }

    /// `user` sits down at `id` from `session`. Whether they may see
    /// `channel` is the caller's to have checked.
    pub fn table_join(
        &self,
        id: &str,
        channel: &str,
        user: &str,
        session: SessionId,
    ) -> std::result::Result<(), tables::Refused> {
        let change = self.tables().join(id, channel, user, session)?;
        self.tell_tables(change.into_iter().collect());
        Ok(())
    }

    /// Whether `user` sat at `id` and got up.
    pub fn table_leave(&self, id: &str, user: &str) -> bool {
        let change = self.tables().leave(id, user);
        let left = change.is_some();
        self.tell_tables(change.into_iter().collect());
        left
    }

    /// The channel `id` is bound to, if `user` sits there.
    pub fn table_of(&self, id: &str, user: &str) -> Option<String> {
        self.tables().seated(id, user).map(|(channel, _)| channel)
    }

    /// Passes `data` from `user` to everyone at `id`, the sender included,
    /// so that all of them have the same order. Not to a connection with
    /// more than `max_unread` waiting for it: it would rather miss a frame
    /// than be cut off. False if `user` does not sit there.
    pub fn table_send(&self, id: &str, user: &str, data: String, max_unread: usize) -> bool {
        let Some((_, sessions)) = self.tables().seated(id, user) else {
            return false;
        };
        let out = frame(&ServerMsg::TableData {
            id: id.to_owned(),
            from: user.to_owned(),
            data,
        });
        let hub = self.hub();
        for session in sessions {
            if let Some(s) = hub.sessions.get(&session)
                && s.out.backlog() <= max_unread
            {
                s.out.push(out.clone());
            }
        }
        true
    }

    /// Takes off every seat for which `off(table, channel, seat)` holds,
    /// and tells.
    pub fn tables_take_off(&self, off: impl Fn(&str, &str, &tables::Seat) -> bool) {
        let changes = self.tables().take_off(off);
        self.tell_tables(changes);
    }

    /// After access lists, groups, roles or channels changed: whoever sits
    /// at a table of a channel they may no longer see, or that is gone, is
    /// taken off it. So is whoever is timed out (fix-05, R19-2), or a guest.
    pub fn tables_reconcile(&self) {
        let seats = self.tables().all_seats();
        let mut gone: HashSet<(String, String)> = HashSet::new();
        let mut members: HashMap<String, Option<Member>> = HashMap::new();
        for (id, channel, user) in seats {
            let member = members
                .entry(user.clone())
                .or_insert_with(|| self.db.user(&user).ok().flatten());
            let may = self.db.channel_exists(&channel).unwrap_or(false)
                && member.as_ref().is_some_and(|m| {
                    m.muted_until.is_none()
                        && !self.is_guest(m)
                        && self.allowed(m, Perm::View, &channel)
                });
            if !may {
                gone.insert((id, user));
            }
        }
        if !gone.is_empty() {
            self.tables_take_off(|id, _, seat| gone.contains(&(id.to_owned(), seat.user.clone())));
        }
    }

    /// Tables were switched on or off (the setting is already written).
    /// Off ends every table at once, and everyone at one is told; on
    /// starts from none. Everyone is told what the server can do now.
    pub fn tables_switched(&self, on: bool) {
        let on = on && !self.cfg.no_tables;
        self.tables_on.store(on, Ordering::Relaxed);
        if !on {
            let changes = self.tables().clear();
            self.tell_tables(changes);
        }
        self.broadcast(&ServerMsg::Server {
            server: self.server_info(),
        });
    }

    // ---------------------------------------------------------- guests

    pub fn guests_on(&self) -> bool {
        self.guests_on.load(Ordering::Relaxed)
    }

    /// Whether `member` is a guest: has the lowest role, on a server in
    /// guest mode.
    pub fn is_guest(&self, member: &Member) -> bool {
        member.role == Role::Member && self.guests_on()
    }

    /// Up to where the messages of channels do not exist for `member`: for
    /// a guest, the newest there was when they joined. Not for
    /// conversations, which are theirs.
    pub fn floor(&self, member: &Member) -> i64 {
        match self.is_guest(member) {
            true => member.join_seq,
            false => 0,
        }
    }

    /// Guest mode was switched (the setting is already written). Everyone
    /// is told what the server is now; what each sees is the caller's to
    /// tell.
    pub fn guests_switched(&self, on: bool) {
        self.guests_on.store(on, Ordering::Relaxed);
        self.broadcast(&ServerMsg::Server {
            server: self.server_info(),
        });
    }

    /// After roles or guest mode changed: what a guest was uploading ends.
    pub fn guests_reconcile(&self) {
        if !self.guests_on() {
            return;
        }
        for user in self.online_users() {
            // Who is not known for a guest keeps what they upload.
            let member = self.db.user(&user).ok().flatten();
            if member.is_some_and(|m| self.is_guest(&m)) {
                self.tickets.close_user(&self.files, &user);
            }
        }
    }

    // ----------------------------------------------------------- cases

    pub fn cases_on(&self) -> bool {
        self.cases_on.load(Ordering::Relaxed)
    }

    /// Cases were switched on or off (the setting is already written).
    /// Everyone is told what the server can do now. What people hold and
    /// wear stays as it is.
    pub fn cases_switched(&self, on: bool) {
        self.cases_on.store(on, Ordering::Relaxed);
        self.broadcast(&ServerMsg::Server {
            server: self.server_info(),
        });
    }

    /// The group whose members earn cases, if the owner named one and it
    /// is still there.
    pub fn cases_group(&self) -> Result<Option<String>> {
        let Some(group) = self.db.meta(crate::cases::GROUP_SETTING)? else {
            return Ok(None);
        };
        let there = self.db.groups()?.iter().any(|g| g.id == group);
        Ok(there.then_some(group))
    }

    /// Whose time in voice counts towards a case right now: cases are on,
    /// the member is in the group that earns them, and in a voice channel
    /// in the company [`crate::cases::counting`] asks for. All of it as
    /// the database and the server's own list of who is in voice say it
    /// now; a client says nothing about it.
    fn cases_counting(&self) -> HashSet<String> {
        if !self.cases_on() {
            return HashSet::new();
        }
        // One entry per member: a member is in one voice channel at most,
        // from however many connections they are here.
        let voice: Vec<(String, String)> = self
            .hub()
            .voice
            .iter()
            .map(|(user, p)| (user.clone(), p.channel.clone()))
            .collect();
        let mut counting =
            crate::cases::counting(voice.iter().map(|(u, c)| (u.as_str(), c.as_str())));
        counting.retain(|user| {
            self.db
                .user(user)
                .ok()
                .flatten()
                .is_some_and(|m| m.role >= Role::Regular)
        });
        counting
    }

    /// One look at who is in voice: `elapsed` since the last look is
    /// counted for whoever was counting then and still is, on the UTC day
    /// of `now_ms`. Whoever that gives a case is told, and nobody else.
    ///
    /// Called in turn with the requests ([`App::turn`]), every
    /// [`crate::cases::TICK`] by the server itself. Time is an argument so
    /// that a test can let half an hour pass; nothing a client or an
    /// operator can reach calls this.
    pub fn cases_tick(&self, elapsed: Duration, now_ms: i64) {
        let now = self.cases_counting();
        let counted = self
            .case_counter
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .step(now);
        let add = i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX);
        if add == 0 {
            return;
        }
        let day = now_ms.div_euclid(86_400_000);
        for user in counted {
            match self.db.count_case_time(&user, day, add) {
                Ok(0) => {}
                Ok(gained) => self.tell_cases(&user, day, CaseChange::Gained(gained, "time")),
                Err(e) => tracing::error!("counting time in voice: {e:#}"),
            }
        }
    }

    /// Tells `user`, on all their devices and nobody else, what changed
    /// in what they have of cases. The frame is small whatever they hold:
    /// the items themselves travel in `ready` only.
    pub fn tell_cases(&self, user: &str, day: i64, change: CaseChange) {
        let cases = match self.db.case_counts(user, day) {
            Ok(cases) => cases,
            Err(e) => {
                tracing::error!("reading the cases of a member: {e:#}");
                return;
            }
        };
        let (mut add, mut drop, mut gained, mut by) = (None, None, None, None);
        match change {
            CaseChange::Worn => {}
            CaseChange::Gained(n, from) => (gained, by) = (Some(n), Some(from)),
            CaseChange::Add(item) => add = Some(item),
            CaseChange::Drop(id) => drop = Some(id),
            CaseChange::Fused(id, item) => (drop, add) = (Some(id), Some(item)),
        }
        self.send_to_user(
            user,
            &ServerMsg::Cases {
                cases,
                add,
                drop,
                gained,
                by,
            },
        );
    }

    /// Everyone in voice, whoever asks.
    #[cfg(test)]
    pub fn voice_of_all(&self) -> Vec<VoiceState> {
        let hub = self.hub();
        hub.voice.iter().map(|(user, p)| p.state(user)).collect()
    }

    /// Puts someone in a voice channel without the engine.
    #[cfg(test)]
    pub fn seat_in_voice(&self, session: SessionId, user: &str, channel: &str) {
        let presence = VoicePresence {
            since: 0,
            session,
            tag: 0,
            call: None,
            channel: channel.to_owned(),
            muted: false,
            deafened: false,
            screen: false,
            gagged: false,
            listen_only: false,
            viewers: BTreeSet::new(),
            camera: false,
            camera_viewers: BTreeSet::new(),
            still: None,
            asked: false,
            title: None,
        };
        self.hub().voice.insert(user.to_owned(), presence);
    }

    pub fn shutdown(&self) {
        for s in self.hub().sessions.values() {
            let _ = s.out.tx.send(Out::Close);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // fix-03: voice. R04-5: only an answer to an offer the engine made goes
    // on to it; one nobody asked for, or a second one, does not.
    #[test]
    fn only_an_answer_that_was_asked_for_goes_on() {
        let mut hub = Hub {
            name: String::new(),
            sessions: HashMap::new(),
            voice: HashMap::from([(
                "a".to_owned(),
                VoicePresence {
                    since: 0,
                    tag: 0,
                    call: None,
                    session: 1,
                    channel: "x".into(),
                    muted: false,
                    deafened: false,
                    screen: false,
                    gagged: false,
                    listen_only: false,
                    viewers: BTreeSet::new(),
                    title: None,
                    camera: false,
                    camera_viewers: BTreeSet::new(),
                    still: None,
                    asked: false,
                },
            )]),
            member_invites: false,
            icon: None,
            keys: HashMap::new(),
        };
        assert!(!hub.answer(1));
        hub.voice.get_mut("a").unwrap().asked = true;
        // Not someone else's, and once.
        assert!(!hub.answer(2));
        assert!(hub.answer(1));
        assert!(!hub.answer(1));
    }

    #[test]
    fn viewers_of_a_screen_are_those_who_asked_and_are_still_there() {
        let presence = |session, channel: &str, screen| VoicePresence {
            since: 0,
            tag: 0,
            call: None,
            session,
            channel: channel.into(),
            muted: false,
            deafened: false,
            screen,
            gagged: false,
            listen_only: false,
            viewers: BTreeSet::new(),
            title: None,
            camera: false,
            camera_viewers: BTreeSet::new(),
            still: None,
            asked: false,
        };
        let mut hub = Hub {
            name: String::new(),
            sessions: HashMap::new(),
            voice: HashMap::from([
                ("a".to_owned(), presence(1, "x", true)),
                ("b".to_owned(), presence(2, "x", false)),
                ("c".to_owned(), presence(3, "y", false)),
            ]),
            member_invites: false,
            icon: None,
            keys: HashMap::new(),
        };
        let screen = Video::Screen;
        let (origin, state) = hub.watch(2, "a", screen, true).unwrap();
        assert_eq!(origin, 1);
        assert_eq!(state.unwrap().viewers, ["b"]);
        // Asking twice changes nothing; a screen nobody shares has no viewers.
        assert!(hub.watch(2, "a", screen, true).unwrap().1.is_none());
        assert!(hub.watch(1, "b", screen, true).unwrap().1.is_none());
        // Nor has a camera that is off, whoever watches the screen.
        assert!(hub.watch(2, "a", Video::Camera, true).unwrap().1.is_none());
        // Another channel, oneself, or someone outside voice: no.
        let nowhere = Err(Asked::Nowhere);
        assert_eq!(hub.watch(3, "a", screen, true).map(|w| w.0), nowhere);
        assert_eq!(hub.watch(1, "a", screen, true).map(|w| w.0), nowhere);
        assert_eq!(hub.watch(9, "a", screen, true).map(|w| w.0), nowhere);
        // Leaving takes the viewer away, of the screen and of the camera,
        // and says so once.
        hub.voice.get_mut("a").unwrap().camera = true;
        let (_, state) = hub.watch(2, "a", Video::Camera, true).unwrap();
        assert_eq!(state.unwrap().camera_viewers, ["b"]);
        let lost = hub.unwatch_all("b");
        assert_eq!(lost.len(), 1);
        assert!(lost[0].viewers.is_empty() && lost[0].camera_viewers.is_empty());
        assert!(hub.unwatch_all("b").is_empty());
    }

    #[test]
    fn one_person_watches_so_much_and_no_more() {
        let presence = |session| VoicePresence {
            since: 0,
            tag: 0,
            call: None,
            session,
            channel: "x".into(),
            muted: false,
            deafened: false,
            screen: true,
            gagged: false,
            listen_only: false,
            viewers: BTreeSet::new(),
            title: None,
            camera: true,
            camera_viewers: BTreeSet::new(),
            still: None,
            asked: false,
        };
        let mut hub = Hub {
            name: String::new(),
            sessions: HashMap::new(),
            voice: (0..10).map(|n| (format!("u{n}"), presence(n))).collect(),
            member_invites: false,
            icon: None,
            keys: HashMap::new(),
        };
        let all: Vec<(String, Video)> = (1..10)
            .flat_map(|n| [Video::Screen, Video::Camera].map(|v| (format!("u{n}"), v)))
            .collect();
        for (n, (user, video)) in all.iter().enumerate() {
            let asked = hub.watch(0, user, *video, true);
            if n < MAX_WATCHED {
                assert!(asked.unwrap().1.is_some());
            } else {
                assert_eq!(asked.map(|w| w.0), Err(Asked::Full));
            }
        }
        // What is watched already stays, and another's is their own affair.
        assert!(hub.watch(0, "u1", Video::Screen, true).is_ok());
        assert!(hub.watch(1, "u9", Video::Camera, true).is_ok());
        // One closed makes room for one.
        assert!(
            hub.watch(0, "u1", Video::Screen, false)
                .unwrap()
                .1
                .is_some()
        );
        assert!(hub.watch(0, "u9", Video::Camera, true).unwrap().1.is_some());
        assert!(hub.watch(0, "u9", Video::Screen, true).is_err());
    }

    /// Someone who left or was removed keeps their connections for as long
    /// as it takes to write what was queued for them. If those counted as
    /// their being here, whoever came back through an invite in that time
    /// would be a member again without anyone being told.
    #[test]
    fn a_connection_that_is_being_ended_is_nobodys_being_here() {
        let session = |user: &str| Session {
            user: user.into(),
            out: Outbox::new().0,
            ip: None,
            since: 0,
            active_at: 0,
            device: None,
            leaving: false,
        };
        let mut hub = Hub {
            name: String::new(),
            sessions: HashMap::from([(1, session("u")), (2, session("u")), (3, session("v"))]),
            voice: HashMap::new(),
            member_invites: false,
            icon: None,
            keys: HashMap::new(),
        };
        assert!(hub.here("u") && hub.here("v"));
        hub.end("u", None);
        assert!(!hub.here("u"), "still here after being removed");
        assert!(hub.here("v"));
        // Still in their places until written out, so they count against
        // how many connections one person may have.
        assert_eq!(hub.sessions.values().filter(|s| s.user == "u").count(), 2);
        // Coming back is being here anew, and ending them again leaves the
        // new connection's fate to itself.
        hub.sessions.insert(4, session("u"));
        assert!(hub.here("u"));
        hub.end("u", None);
        assert!(!hub.here("u"));
    }

    #[test]
    fn a_file_key_lapses_ten_minutes_after_the_last_connection() {
        let now = Instant::now();
        let key = |closed| FileKey {
            user: String::new(),
            closed,
        };
        assert!(!key(None).lapsed(now));
        assert!(!key(Some(now)).lapsed(now + FILE_KEY_GRACE - Duration::from_secs(1)));
        assert!(key(Some(now)).lapsed(now + FILE_KEY_GRACE));
    }

    #[test]
    fn keys_expire_once_and_are_not_revived() {
        let now = Instant::now();
        let later = now + FILE_KEY_GRACE + Duration::from_secs(1);
        let mut keys = HashMap::new();
        keys.insert(
            "k".to_owned(),
            FileKey {
                user: "u".into(),
                closed: None,
            },
        );
        keys_offline(&mut keys, "u", now);
        assert_eq!(keys["k"].closed, Some(now));
        // Building a `ready` for the offline member (file_key) does not touch
        // `closed`; it is only `keys_online` that clears it, and only in time.
        let mut back = keys
            .iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    FileKey {
                        user: v.user.clone(),
                        closed: v.closed,
                    },
                )
            })
            .collect();
        keys_online(&mut back, "u", now + Duration::from_secs(5));
        assert_eq!(back["k"].closed, None);
        // Back after the grace time: the old key is gone, not revived.
        keys_online(&mut keys, "u", later);
        assert!(keys.is_empty());
    }
}
