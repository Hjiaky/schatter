//! Everything that is not the window: the connection to the server, the
//! voice call, sound in and out, pictures in and out. It runs on a thread
//! of its own; the window sends it [`Cmd`]s and is sent [`Update`]s.
//!
//! The server is not trusted here either. The core checks what it says;
//! this side adds that nothing it sends starts more threads, queues or
//! decoders than a call can have tracks, and that whatever fails ends the
//! call or the connection, which are then made again, and nothing else.
//!
//! A game over the server is started here too, because the identity that
//! signs what the game sends is here: this side sits at the table, starts
//! the game thread with the seats the server named and the person's
//! identity (which only the host on that thread uses, never the module),
//! hands what arrives from the table straight to the game, and passes the
//! window a handle to draw from.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use schatter_audio::{Backend, Devices, Mixer, Status, VoiceEncoder};
use schatter_core::voice::{Call, Source, TrackId, TrackKind, VideoCodec, VoiceEvent};
use schatter_core::wire::{Frame, Ready, Request};
use schatter_core::{Closed, Error, Event, Identity, Options, Session};
use schatter_game::{GameHandle, Inlet, Link, Setup};
use schatter_gate::{Gate, Settings};
use schatter_video::capture::Capturer;
use schatter_video::{Decoder, Encoder};
use tokio::sync::mpsc;

use crate::stage::Stage;
use crate::store::{Saved, Store};

/// What the window asks for.
#[derive(Debug)]
pub enum Cmd {
    Connect {
        address: String,
        name: String,
        invite: Option<String>,
        claim: Option<String>,
    },
    /// Leave the server be and forget it; back to the form.
    Forget,
    Say {
        channel: String,
        text: String,
    },
    History {
        channel: String,
        before: Option<i64>,
    },
    Read {
        channel: String,
        seq: i64,
    },
    JoinVoice {
        channel: String,
    },
    LeaveVoice,
    SetMuted(bool),
    SetDeafened(bool),
    /// What of the microphone is sent; kept for the next start.
    SetGate(Settings),
    Share(bool),
    Watch {
        user: String,
        on: bool,
    },
    /// Make a table in this channel, sit down at it and post an invitation
    /// there.
    Invite {
        channel: String,
    },
    /// Sit down at a table someone invited to.
    JoinTable {
        table: String,
        channel: String,
    },
    /// Get up from the table, if this client sits at one.
    LeaveTable,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Status_ {
    /// No server yet: the form.
    Idle,
    Connecting,
    Online,
    /// The connection was lost; trying again.
    Reconnecting,
    /// It cannot be connected to, and why; the form again.
    Failed(String),
}
pub use Status_ as ConnStatus;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct VoiceStatus {
    /// The channel being joined or joined.
    pub channel: Option<String>,
    /// Whether sound flows.
    pub connected: bool,
    pub sharing: bool,
    /// Why the microphone or the speakers are not there, if they are not.
    pub no_input: Option<String>,
    pub no_output: Option<String>,
}

/// What the window is told.
#[derive(Debug)]
pub enum Update {
    Status(ConnStatus),
    /// Logged in: everything the server says is there.
    Online(Box<Ready>),
    /// A frame from the server, for the window's state.
    Frame(Box<Frame>),
    Voice(VoiceStatus),
    /// How loud each voice is right now (user, 0..1).
    Levels(Vec<(String, f32)>),
    /// Something the person should read.
    Notice(String),
    /// A game at a table started: the window draws it.
    Game(Box<Started>),
    /// The game at the table ended from outside, and why.
    GameOver {
        table: String,
        why: String,
    },
}

/// A game at a table, as the window gets it.
pub struct Started {
    pub handle: GameHandle,
    pub table: String,
    pub seat: Option<u32>,
    pub seats: Vec<String>,
}

impl std::fmt::Debug for Started {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Started({}, seat {:?})", self.table, self.seat)
    }
}

/// The table this client sits at: one at a time.
struct AtTable {
    id: String,
    /// Who the server last said sits there.
    users: Vec<String>,
    /// Where what arrives goes, once the game runs.
    inlet: Option<Inlet>,
}

/// What a game sends on its way to the table: handed from the game thread
/// to this one, never waited for. A full queue drops it, and the others'
/// games stop at the gap rather than go on without it.
struct TableLink {
    table: String,
    out: mpsc::Sender<(String, Vec<u8>)>,
}

impl Link for TableLink {
    fn send(&mut self, _from: &str, sealed: Vec<u8>) {
        let _ = self.out.try_send((self.table.clone(), sealed));
    }
}

/// Sealed messages waiting between the game thread and the connection.
const SEALED: usize = 64;

/// Why a game at a table ended when the server stopped listing tables.
pub const GAMES_OFF: &str = "Games were switched off on this server. The game ended.";

/// The widest and highest a shared screen is sent.
const SHARE_MAX: (u32, u32) = (1280, 720);
const SHARE_FPS: u32 = 10;
/// Video tracks decoded at once: one share is watched at a time, and a
/// server that sends more gets no more threads for it.
const MAX_DECODERS: usize = 4;
/// Updates the window has not taken yet.
const UPDATES: usize = 1024;
/// How often a voice connection that broke is made again before the
/// person is asked.
const VOICE_TRIES: u32 = 5;
/// A pause in capture longer than this (muted, or a device that stalled)
/// makes the voice gate forget what it held: it is from before.
const CAPTURE_GAP: Duration = Duration::from_millis(200);

pub fn start(
    identity: Identity,
    store: Arc<Store>,
    stage: Stage,
    gate: Settings,
    trace: bool,
) -> (mpsc::UnboundedSender<Cmd>, mpsc::Receiver<Update>) {
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    // What the window has not taken yet. When it is full, frames wait
    // here, the core stops reading, and a server that floods finds that
    // nobody is listening: the flood stays on its side.
    let (update_tx, update_rx) = mpsc::channel(UPDATES);
    let spawned = std::thread::Builder::new()
        .name("net".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(e) => {
                    let _ = update_tx.try_send(Update::Status(ConnStatus::Failed(e.to_string())));
                    return;
                }
            };
            runtime
                .block_on(Worker::new(identity, store, stage, gate, trace, update_tx).run(cmd_rx));
        });
    if let Err(e) = spawned {
        log::error!("no thread for the network: {e}");
    }
    (cmd_tx, update_rx)
}

struct Target {
    address: String,
    invite: Option<String>,
    claim: Option<String>,
    /// The server's key, once known.
    pin: Option<String>,
    /// Whether this server was ever reached: then a lost connection is
    /// tried again, where a first attempt that fails goes back to the form.
    reached: bool,
}

struct Track {
    source: Source,
    kind: TrackKind,
    /// Frames to a decoder of its own, for a screen's picture.
    decoder: Option<std::sync::mpsc::SyncSender<Arc<[u8]>>>,
    /// Cleared when the track's pictures are no longer wanted: its
    /// decoder may still be at work on frames that were on their way.
    live: Arc<AtomicBool>,
    asked_keyframe: Option<Instant>,
}

struct Share {
    stop: Arc<AtomicBool>,
    keyframe: Arc<AtomicBool>,
}

impl Drop for Share {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

struct InCall {
    call: Call,
    channel: String,
    connected: bool,
    connected_at: Option<Instant>,
    tracks: HashMap<TrackId, Track>,
    share: Option<Share>,
    /// The sound card, held only while in a call: no microphone is open
    /// when nobody could hear it. (`None` only while it is being closed.)
    devices: Option<Devices>,
}

/// What the threads beside this one have to say.
enum Side {
    /// An encoded frame of the microphone, and where in its time it lies
    /// (samples at 48 kHz).
    Voice(Vec<u8>, u64),
    /// An encoded picture of this screen.
    Picture(Vec<u8>),
    ShareFailed(String),
    /// A picture of this track did not decode.
    NeedKeyframe(TrackId),
}

struct Worker {
    identity: Identity,
    store: Arc<Store>,
    stage: Stage,
    trace: bool,
    updates: mpsc::Sender<Update>,
    /// What had to be told while the window was not taking anything.
    untold: std::cell::RefCell<std::collections::VecDeque<Update>>,
    target: Option<Target>,
    session: Option<Session>,
    retry_at: Option<tokio::time::Instant>,
    retry_wait: Duration,
    call: Option<InCall>,
    /// The voice channel to be in, across reconnects.
    want_voice: Option<String>,
    muted: bool,
    deafened: bool,
    want_share: bool,
    /// When to join voice again after it broke, and how often that was
    /// tried in a row.
    rejoin_at: Option<tokio::time::Instant>,
    voice_tries: u32,
    unread: u32,
    mixer: Mixer,
    side_tx: mpsc::Sender<Side>,
    side_rx: mpsc::Receiver<Side>,
    screen_mbit: u32,
    traced: Instant,
    pictures_sent: u64,
    /// The voice gate's settings, read by the thread that captures with
    /// every frame; and whether it hears this person speak, as it last
    /// said, and as the window was last told.
    gate: Arc<AtomicU32>,
    speaking: Arc<AtomicBool>,
    told_speaking: bool,
    table: Option<AtTable>,
    sealed_tx: mpsc::Sender<(String, Vec<u8>)>,
    sealed_rx: mpsc::Receiver<(String, Vec<u8>)>,
}

async fn next_event(session: &mut Option<Session>) -> Option<Event> {
    match session {
        Some(session) => session.next().await,
        None => std::future::pending().await,
    }
}

async fn next_voice(call: &mut Option<InCall>) -> Option<VoiceEvent> {
    match call {
        Some(call) => call.call.next().await,
        None => std::future::pending().await,
    }
}

async fn until(at: Option<tokio::time::Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

fn track_key(track: TrackId) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    track.hash(&mut hasher);
    hasher.finish()
}

impl Worker {
    fn new(
        identity: Identity,
        store: Arc<Store>,
        stage: Stage,
        gate: Settings,
        trace: bool,
        updates: mpsc::Sender<Update>,
    ) -> Self {
        // Media from the threads beside this one: a few frames may wait,
        // more are dropped where they are made.
        let (side_tx, side_rx) = mpsc::channel(16);
        let (sealed_tx, sealed_rx) = mpsc::channel(SEALED);
        Self {
            identity,
            store,
            stage,
            trace,
            updates,
            untold: Default::default(),
            target: None,
            session: None,
            retry_at: None,
            retry_wait: Duration::from_secs(1),
            call: None,
            want_voice: None,
            muted: false,
            deafened: false,
            want_share: false,
            rejoin_at: None,
            voice_tries: 0,
            unread: 0,
            mixer: Mixer::new(),
            side_tx,
            side_rx,
            screen_mbit: 1,
            traced: Instant::now(),
            pictures_sent: 0,
            gate: Arc::new(AtomicU32::new(gate.pack())),
            speaking: Arc::new(AtomicBool::new(false)),
            told_speaking: false,
            table: None,
            sealed_tx,
            sealed_rx,
        }
    }

    /// Tells the window something of this side's own making. If the
    /// window takes nothing right now it is kept for later, except how
    /// loud the voices are, which is old news by then.
    fn tell(&self, update: Update) {
        use mpsc::error::TrySendError;
        let mut untold = self.untold.borrow_mut();
        if !untold.is_empty() {
            untold.push_back(update);
        } else if let Err(TrySendError::Full(update)) = self.updates.try_send(update) {
            untold.push_back(update);
        }
        untold.retain(|u| !matches!(u, Update::Levels(_)));
        // These are statuses and notices, a handful per thing that
        // happens; should they pile up all the same, the oldest go.
        let over = untold.len().saturating_sub(256);
        untold.drain(..over);
    }

    /// Passes on a frame of the server, waiting for the window to have
    /// room: this is where a flood is made to wait.
    async fn pass(&mut self, frame: Frame) {
        let untold: Vec<Update> = self.untold.borrow_mut().drain(..).collect();
        for update in untold {
            let _ = self.updates.send(update).await;
        }
        let _ = self.updates.send(Update::Frame(Box::new(frame))).await;
    }

    fn trace(&self, line: impl FnOnce() -> String) {
        if self.trace {
            println!("TRACE {}", line());
        }
    }

    async fn run(mut self, mut cmds: mpsc::UnboundedReceiver<Cmd>) {
        let mut levels = tokio::time::interval(Duration::from_millis(200));
        levels.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                cmd = cmds.recv() => match cmd {
                    Some(cmd) => self.command(cmd).await,
                    // The window is gone.
                    None => break,
                },
                event = next_event(&mut self.session) => self.event(event).await,
                event = next_voice(&mut self.call) => self.voice_event(event).await,
                Some(side) = self.side_rx.recv() => self.side(side),
                Some((table, sealed)) = self.sealed_rx.recv() => self.sealed(table, sealed).await,
                _ = until(self.retry_at) => self.connect().await,
                _ = until(self.rejoin_at) => {
                    self.rejoin_at = None;
                    self.join().await;
                }
                _ = levels.tick() => self.levels(),
            }
        }
        self.end_call().await;
    }

    async fn command(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Connect {
                address,
                name,
                invite,
                claim,
            } => {
                let name = name.trim();
                if !name.is_empty() && name != self.identity.name {
                    self.identity.name = name.to_owned();
                    if let Err(e) = self.store.save_identity(&self.identity) {
                        self.tell(Update::Notice(e));
                    }
                }
                self.forget_voice();
                self.end_call().await;
                self.session = None;
                self.retry_at = None;
                // The key this server had before, under one spelling of
                // its address. If what is kept cannot be read, no server
                // is taken on trust instead.
                let known = crate::store::canonical(&address)
                    .and_then(|address| Ok((self.store.pin(&address)?, address)));
                let (pin, address) = match known {
                    Ok(known) => known,
                    Err(why) => {
                        self.target = None;
                        self.tell(Update::Status(ConnStatus::Failed(why)));
                        return;
                    }
                };
                self.target = Some(Target {
                    address,
                    invite: invite.filter(|s| !s.trim().is_empty()),
                    claim: claim.filter(|s| !s.trim().is_empty()),
                    pin,
                    reached: false,
                });
                self.retry_wait = Duration::from_secs(1);
                self.connect().await;
            }
            Cmd::Forget => {
                self.forget_voice();
                self.end_call().await;
                self.session = None;
                self.target = None;
                self.retry_at = None;
                if let Err(e) = self.store.forget_last() {
                    self.tell(Update::Notice(e));
                }
                self.tell(Update::Status(ConnStatus::Idle));
            }
            Cmd::Say { channel, text } => {
                if let Some(session) = &self.session
                    && let Err(e) = session.say(&channel, &text, None).await
                {
                    self.tell(Update::Notice(format!("Not sent: {e}")));
                }
            }
            Cmd::History { channel, before } => {
                self.request(Request::History {
                    channel,
                    before,
                    after: None,
                    around: None,
                    limit: None,
                })
                .await;
            }
            Cmd::Read { channel, seq } => self.request(Request::Read { channel, seq }).await,
            Cmd::JoinVoice { channel } => {
                self.forget_voice();
                self.end_call().await;
                self.want_voice = Some(channel);
                self.join().await;
            }
            Cmd::LeaveVoice => {
                self.forget_voice();
                self.end_call().await;
                self.voice_status();
            }
            Cmd::SetMuted(muted) => {
                self.muted = muted;
                self.voice_state().await;
            }
            Cmd::SetDeafened(deafened) => {
                self.deafened = deafened;
                self.voice_state().await;
            }
            Cmd::SetGate(settings) => {
                let before = Settings::unpack(self.gate.swap(settings.pack(), Ordering::Relaxed));
                if before != settings {
                    self.trace(|| format!("gate {settings:?}"));
                    if let Err(e) = self.store.save_gate(settings) {
                        self.tell(Update::Notice(e));
                    }
                }
            }
            Cmd::Share(on) => {
                self.want_share = on;
                // Before the call is up there is nothing to ask of it yet;
                // it is asked when it is (see `Connected`).
                if let Some(call) = &mut self.call
                    && call.connected
                {
                    let asked = if on {
                        // Sound of the screen is not captured yet.
                        call.call.start_screen(false).await
                    } else {
                        call.share = None;
                        call.call.stop_screen().await
                    };
                    if asked.is_err() {
                        self.tell(Update::Notice("The connection is gone.".into()));
                    }
                    self.voice_status();
                }
            }
            Cmd::Invite { channel } => self.invite(channel).await,
            Cmd::JoinTable { table, channel } => {
                self.leave_table().await;
                let Some(session) = &self.session else { return };
                if let Err(e) = session.table_join(&table, &channel).await {
                    self.tell(Update::Notice(format!("Not joined: {e}")));
                    return;
                }
                self.trace(|| format!("table join {table}"));
                self.table = Some(AtTable {
                    id: table,
                    users: Vec::new(),
                    inlet: None,
                });
            }
            Cmd::LeaveTable => self.leave_table().await,
            Cmd::Watch { user, on } => {
                if let Some(call) = &self.call {
                    let _ = call.call.watch(&user, on).await;
                    if !on {
                        // Frames still on their way must not put the
                        // picture back.
                        for track in call.tracks.values() {
                            if track.source == Source::Screen(user.clone()) {
                                track.live.store(false, Ordering::Relaxed);
                            }
                        }
                    }
                }
                if !on {
                    self.stage.remove(&user);
                }
            }
        }
    }

    async fn request(&mut self, request: Request) {
        if let Some(session) = &self.session {
            let _ = session.request(request).await;
        }
    }

    /// Connects to the target, now.
    async fn connect(&mut self) {
        self.retry_at = None;
        let Some(target) = &self.target else { return };
        self.tell(Update::Status(if target.reached {
            ConnStatus::Reconnecting
        } else {
            ConnStatus::Connecting
        }));
        let mut options = Options::new(&target.address);
        options.invite = target.invite.clone();
        options.claim = target.claim.clone();
        options.expect_server = target.pin.clone();
        match Session::connect(&self.identity, &options).await {
            Ok((session, ready)) => {
                let saved = Saved {
                    address: target.address.clone(),
                    server_id: session.server_id().to_owned(),
                    name: ready.server.name.clone(),
                };
                if let Err(e) = self.store.save_server(&saved) {
                    self.tell(Update::Notice(e));
                }
                if let Some(target) = &mut self.target {
                    // From here on it is this server or none, and the
                    // invite has done its work.
                    target.pin = Some(saved.server_id);
                    target.invite = None;
                    target.claim = None;
                    target.reached = true;
                }
                self.screen_mbit = ready.server.limits.screen_mbit.max(1);
                self.retry_wait = Duration::from_secs(1);
                self.session = Some(session);
                self.trace(|| format!("online {}", ready.server.name));
                self.tell(Update::Online(Box::new(ready)));
                self.tell(Update::Status(ConnStatus::Online));
                if self.want_voice.is_some() {
                    self.join().await;
                }
                self.voice_status();
            }
            Err(e) => {
                let lost = matches!(e, Error::Network(_) | Error::Timeout(_) | Error::Closed);
                if lost && target.reached {
                    // The server was there before: it will be again.
                    self.retry_at = Some(tokio::time::Instant::now() + self.retry_wait);
                    self.retry_wait = (self.retry_wait * 2).min(Duration::from_secs(30));
                    self.tell(Update::Status(ConnStatus::Reconnecting));
                } else {
                    self.trace(|| format!("failed {e}"));
                    self.target = None;
                    self.forget_voice();
                    self.tell(Update::Status(ConnStatus::Failed(e.to_string())));
                }
            }
        }
    }

    async fn event(&mut self, event: Option<Event>) {
        match event {
            Some(Event::Frame(frame)) => {
                if let Some(call) = &self.call
                    && call.call.signal(&frame)
                {
                    return;
                }
                match &frame {
                    Frame::Ready(ready) => {
                        self.screen_mbit = ready.server.limits.screen_mbit.max(1);
                        if !ready.server.has("table") {
                            self.table_gone(GAMES_OFF);
                        }
                    }
                    Frame::Server { server } if !server.has("table") => {
                        self.table_gone(GAMES_OFF);
                    }
                    // What arrives at the table goes to the game, not
                    // through the window.
                    Frame::TableData {
                        id, from, bytes, ..
                    } => {
                        if let Some(table) = &self.table
                            && table.id == *id
                            && let Some(inlet) = &table.inlet
                        {
                            inlet.deliver(from, bytes.clone());
                        }
                        return;
                    }
                    Frame::Table { id, users, .. } => {
                        if self.table.as_ref().is_some_and(|t| t.id == *id) {
                            if users.is_empty() {
                                self.table_gone("The table is closed.");
                            } else {
                                if let Some(table) = &mut self.table {
                                    table.users.clone_from(users);
                                }
                                self.start_game();
                            }
                        }
                    }
                    Frame::Error {
                        reference, message, ..
                    } if reference.is_some()
                        && self.table.as_ref().map(|t| &t.id) == reference.as_ref() =>
                    {
                        let why = message.clone();
                        self.table_gone(&why);
                    }
                    // A join the server refuses is said like this, not
                    // with `voice_closed`: nothing is coming, and asking
                    // again would be refused again.
                    Frame::Error { reference, .. }
                        if reference.as_deref() == Some("voice_join") =>
                    {
                        self.forget_voice();
                        self.end_call().await;
                        self.voice_status();
                    }
                    Frame::Error { reference, .. }
                        if reference.as_deref() == Some("screen_start") =>
                    {
                        self.want_share = false;
                        self.voice_status();
                    }
                    _ => {}
                }
                self.pass(frame).await;
            }
            Some(Event::Forged { what, user }) => {
                if self.grumble() {
                    log::warn!("the server passed on a {what} that {user} did not sign");
                }
            }
            Some(Event::Unreadable(why)) => {
                if self.grumble() {
                    log::warn!("a frame was not read: {why}");
                }
            }
            Some(Event::Closed(why)) => self.lost(why).await,
            None => self.lost(Closed::Local).await,
        }
    }

    /// The connection ended. What was running on it ends with it; the
    /// voice channel is remembered and joined again.
    async fn lost(&mut self, why: Closed) {
        self.trace(|| format!("closed {why:?}"));
        self.session = None;
        // A table is forgotten with the connection: messages missed while
        // away cannot be caught up yet, and the game would stop at the gap.
        self.table_gone("The connection was lost, and the game with it.");
        // What was asked for stays asked for: voice, and the share in it.
        self.rejoin_at = None;
        self.end_call().await;
        self.voice_status();
        if self.target.is_some() {
            self.retry_at = Some(tokio::time::Instant::now() + self.retry_wait);
            self.retry_wait = (self.retry_wait * 2).min(Duration::from_secs(30));
            self.tell(Update::Status(ConnStatus::Reconnecting));
        }
    }

    // ----------------------------------------------------------- tables

    /// Makes a table in `channel`, sits down and invites the channel.
    async fn invite(&mut self, channel: String) {
        self.leave_table().await;
        let Some(session) = &self.session else { return };
        let Some(id) = crate::play::new_table_id() else {
            self.tell(Update::Notice("This system has no random numbers.".into()));
            return;
        };
        let invitation = crate::play::Invitation::pool(&id, &channel);
        // Seated before the invitation goes out: the one who invites
        // breaks.
        let joined = session.table_join(&id, &channel).await;
        let said = match joined {
            Ok(()) => {
                session
                    .say(
                        &channel,
                        &invitation.text(&self.identity.name),
                        Some(&invitation.meta()),
                    )
                    .await
            }
            Err(e) => Err(e),
        };
        if let Err(e) = said {
            self.tell(Update::Notice(format!("No game: {e}")));
            return;
        }
        self.trace(|| format!("table invite {id}"));
        self.table = Some(AtTable {
            id,
            users: Vec::new(),
            inlet: None,
        });
    }

    async fn leave_table(&mut self) {
        if let Some(table) = self.table.take()
            && let Some(session) = &self.session
        {
            let _ = session.table_leave(&table.id).await;
            self.trace(|| format!("table left {}", table.id));
        }
    }

    /// The table is over for this client, from outside.
    fn table_gone(&mut self, why: &str) {
        if let Some(table) = self.table.take() {
            self.trace(|| format!("table gone {}", table.id));
            self.tell(Update::GameOver {
                table: table.id,
                why: why.to_owned(),
            });
        }
    }

    /// Starts the game once two sit at the table: the first two the server
    /// named, in the order they sat down, are the seats; anyone after them
    /// watches.
    fn start_game(&mut self) {
        let (Some(table), Some(session)) = (&mut self.table, &self.session) else {
            return;
        };
        let seats = crate::play::POOL_SEATS as usize;
        if table.inlet.is_some() || table.users.len() < seats {
            return;
        }
        let players: Vec<String> = table.users.iter().take(seats).cloned().collect();
        let seat = players
            .iter()
            .position(|p| p == self.identity.id())
            .map(|s| s as u32);
        let setup = Setup {
            wasm: Arc::from(schatter_game::POOL),
            server: session.server_id().to_owned(),
            table: table.id.clone(),
            seats: players.clone(),
            locals: seat
                .map(|s| vec![(s, self.identity.clone())])
                .unwrap_or_default(),
        };
        let link = TableLink {
            table: table.id.clone(),
            out: self.sealed_tx.clone(),
        };
        let handle = GameHandle::spawn(setup, move |_| Box::new(link));
        table.inlet = Some(handle.inlet());
        let started = Started {
            handle,
            table: table.id.clone(),
            seat,
            seats: players,
        };
        self.trace(|| format!("table game {} seat={seat:?}", started.table));
        self.tell(Update::Game(Box::new(started)));
    }

    /// What the game sent, to the table it was sent at, if this client
    /// still sits there.
    async fn sealed(&mut self, table: String, sealed: Vec<u8>) {
        if let (Some(at), Some(session)) = (&self.table, &self.session)
            && at.id == table
            && session.table_send(&table, &sealed).await.is_err()
        {
            self.tell(Update::Notice("The connection is gone.".into()));
        }
    }

    // ------------------------------------------------------------ voice

    async fn join(&mut self) {
        let (Some(session), Some(channel)) = (&self.session, self.want_voice.clone()) else {
            return;
        };
        // Only what this client can show: the server tells whoever shares
        // in another codec to send this one.
        let joined = Call::join_with_video(&session.handle(), &channel, &[VideoCodec::H264]).await;
        let call = match joined {
            Ok(call) => call,
            Err(e) => {
                self.forget_voice();
                self.tell(Update::Notice(format!("Voice: {e}")));
                self.voice_status();
                return;
            }
        };
        // The microphone: through the voice gate and encoded where it is
        // captured, handed over here. What the gate does not let through
        // is not sent at all: the others hear silence, and the server
        // forwards nothing.
        let side = self.side_tx.clone();
        let mut encoder = VoiceEncoder::new();
        let settings = self.gate.clone();
        let speaking = self.speaking.clone();
        let mut gate = Gate::new(Settings::unpack(settings.load(Ordering::Relaxed)));
        let mut last: Option<Instant> = None;
        // Where in the microphone's time each frame lies, in samples: the
        // frames it delivered, and the time it was silent (muted, a device
        // that stalled). The other side plays a pause as a pause, however
        // long nothing was sent.
        let mut at: u64 = 0;
        let mut began: Option<Instant> = None;
        // Nothing of the microphone is taken before this side has said
        // whether it is muted.
        let armed = Arc::new(AtomicBool::new(false));
        let is_armed = armed.clone();
        // A sound system that does not answer can take seconds to say so;
        // the connection must not stand still for it.
        let mixer = self.mixer.clone();
        let opened = tokio::task::spawn_blocking(move || {
            Devices::open(
                mixer,
                Box::new(move |pcm: &[f32]| {
                    if !is_armed.load(Ordering::Relaxed) {
                        return;
                    }
                    let now = Instant::now();
                    if last.is_some_and(|last| now.duration_since(last) > CAPTURE_GAP) {
                        gate.reset();
                        // Nothing came for a while: the clock went on.
                        // Whole frames, from when capture began, so that
                        // jitter in when frames arrive does not show.
                        let since = began.map_or(0, |b| now.duration_since(b).as_micros() as u64);
                        let frames = since / 20_000;
                        at = at.max(frames.saturating_mul(schatter_audio::FRAME as u64));
                    }
                    began.get_or_insert(now);
                    last = Some(now);
                    let this = at;
                    at = at.saturating_add(schatter_audio::FRAME as u64);
                    let wanted = Settings::unpack(settings.load(Ordering::Relaxed));
                    if wanted != gate.settings() {
                        gate.set(wanted);
                    }
                    let sent = gate.process(pcm).is_some();
                    speaking.store(gate.speaking(), Ordering::Relaxed);
                    if sent
                        && let Some(sound) = gate.sent()
                        && let Ok(encoder) = &mut encoder
                        && let Ok(frame) = encoder.encode(sound)
                    {
                        // Late sound is worth nothing: full means dropped.
                        let _ = side.try_send(Side::Voice(frame, this));
                    }
                }),
                Backend::from_env(),
            )
        })
        .await;
        let Ok(devices) = opened else {
            self.forget_voice();
            call.leave().await;
            self.tell(Update::Notice("Voice: the sound system failed.".into()));
            self.voice_status();
            return;
        };
        devices.set_capture(!self.muted && !self.deafened);
        armed.store(true, Ordering::Relaxed);
        self.mixer.set_silent(self.deafened);
        self.call = Some(InCall {
            call,
            channel,
            connected: false,
            connected_at: None,
            tracks: HashMap::new(),
            share: None,
            devices: Some(devices),
        });
        self.voice_state().await;
        self.voice_status();
    }

    async fn voice_state(&mut self) {
        self.mixer.set_silent(self.deafened);
        if let Some(call) = &self.call {
            if let Some(devices) = &call.devices {
                devices.set_capture(!self.muted && !self.deafened);
            }
            let _ = call.call.set_state(self.muted, self.deafened).await;
        }
    }

    fn voice_status(&self) {
        let status = match &self.call {
            Some(call) => {
                let missing = |status: Status| match status {
                    Status::Ok(_) => None,
                    Status::Missing(why) => Some(why),
                };
                VoiceStatus {
                    channel: Some(call.channel.clone()),
                    connected: call.connected,
                    sharing: call.share.is_some(),
                    no_input: call.devices.as_ref().and_then(|d| missing(d.input())),
                    no_output: call.devices.as_ref().and_then(|d| missing(d.output())),
                }
            }
            // Not in a call but meaning to be (the connection is being
            // made again): the window shows that, and offers to leave.
            None => VoiceStatus {
                channel: self.want_voice.clone(),
                ..Default::default()
            },
        };
        self.tell(Update::Voice(status));
    }

    /// Voice is no longer wanted: not now, and not again by itself.
    fn forget_voice(&mut self) {
        self.want_voice = None;
        self.want_share = false;
        self.rejoin_at = None;
        self.voice_tries = 0;
    }

    /// Whether to write this complaint about the server to the log: the
    /// first few, then one in a hundred. A server can make as many as it
    /// likes; the log is not the place they pile up.
    fn grumble(&mut self) -> bool {
        self.unread = self.unread.saturating_add(1);
        self.unread <= 5 || self.unread.is_multiple_of(100)
    }

    /// Ends the call, if there is one, and tells the server. What is
    /// wanted (`want_voice`) is the caller's to decide.
    async fn end_call(&mut self) {
        if let Some(mut call) = self.call.take() {
            for track in call.tracks.values() {
                track.live.store(false, Ordering::Relaxed);
                if let Source::Screen(user) = &track.source {
                    self.stage.remove(user);
                }
            }
            self.mixer.clear();
            self.speaking.store(false, Ordering::Relaxed);
            call.share = None;
            // Closing a sound card can take its time, and a driver that
            // hangs must not hang the connection with it.
            if let Some(devices) = call.devices.take() {
                tokio::task::spawn_blocking(move || drop(devices));
            }
            call.call.leave().await;
            self.trace(|| "voice left".into());
        }
    }

    async fn voice_event(&mut self, event: Option<VoiceEvent>) {
        let Some(call) = &mut self.call else { return };
        match event {
            Some(VoiceEvent::Connected) => {
                call.connected = true;
                call.connected_at = Some(Instant::now());
                if self.want_share {
                    let _ = call.call.start_screen(false).await;
                }
                self.trace(|| "voice connected".into());
                self.voice_status();
            }
            Some(VoiceEvent::Track {
                track,
                kind,
                source,
            }) => {
                let live = Arc::new(AtomicBool::new(true));
                let mut decoder = None;
                if kind == TrackKind::Video
                    && let Source::Screen(user) = &source
                    && call.tracks.values().filter(|t| t.decoder.is_some()).count() < MAX_DECODERS
                {
                    decoder = decode_on_a_thread(
                        track,
                        user.clone(),
                        self.stage.clone(),
                        self.side_tx.clone(),
                        live.clone(),
                        self.trace,
                    );
                }
                call.tracks.insert(
                    track,
                    Track {
                        source,
                        kind,
                        decoder,
                        live,
                        asked_keyframe: None,
                    },
                );
            }
            Some(VoiceEvent::TrackEnded { track }) => {
                if let Some(ended) = call.tracks.remove(&track) {
                    ended.live.store(false, Ordering::Relaxed);
                    self.mixer.remove(track_key(track));
                    if ended.kind == TrackKind::Video
                        && let Source::Screen(user) = &ended.source
                    {
                        self.stage.remove(user);
                    }
                }
            }
            Some(VoiceEvent::Audio {
                track,
                data,
                contiguous,
                ..
            }) => {
                if call.tracks.contains_key(&track) {
                    self.mixer.push(track_key(track), &data, contiguous);
                }
            }
            Some(VoiceEvent::Video {
                track,
                data,
                contiguous,
                ..
            }) => {
                // A decoder that cannot keep up loses pictures here. What
                // follows a lost picture builds on something that is not
                // there, so a whole one is asked for.
                let lost = match call.tracks.get(&track) {
                    Some(Track {
                        decoder: Some(decoder),
                        ..
                    }) => decoder.try_send(data).is_err() || !contiguous,
                    _ => false,
                };
                if lost {
                    ask_keyframe(call, track);
                }
            }
            Some(VoiceEvent::ScreenReady { .. }) if !self.want_share => {
                // Slots for this screen that nobody here asked for: the
                // screen is the person's to show, not the server's to
                // take. Nothing is captured, and the server is told to
                // take the slots back.
                let _ = call.call.stop_screen().await;
            }
            Some(VoiceEvent::ScreenReady { .. }) => {
                let bitrate = (self.screen_mbit.saturating_mul(800_000)).min(1_500_000);
                call.share = Some(share_on_a_thread(self.side_tx.clone(), bitrate));
                self.pictures_sent = 0;
                self.trace(|| "sharing on".into());
                self.voice_status();
            }
            Some(VoiceEvent::ScreenEnded) => {
                call.share = None;
                self.trace(|| "sharing off".into());
                self.voice_status();
            }
            Some(VoiceEvent::KeyframeWanted) => {
                if let Some(share) = &call.share {
                    share.keyframe.store(true, Ordering::Relaxed);
                }
            }
            Some(VoiceEvent::Closed(why)) => {
                let was_up = call.connected;
                let held = call
                    .connected_at
                    .is_some_and(|at| at.elapsed() > Duration::from_secs(30));
                self.end_call().await;
                if why == "left" {
                    self.voice_status();
                    return;
                }
                self.trace(|| format!("voice closed {why}"));
                // Made again by itself only when it was a connection that
                // worked and then broke, or that the server starts over
                // now and then. Everything else is someone's decision
                // (thrown out, joined from another device, the channel
                // gone) or would only fail the same way again.
                let broke = matches!(
                    why.as_str(),
                    "renegotiate"
                        | "connection_lost"
                        | "protocol_error"
                        | "negotiation_failed"
                        | "server_error"
                ) || why.starts_with("the connection")
                    || why.starts_with("the server's");
                if held {
                    self.voice_tries = 0;
                }
                if was_up && broke && self.want_voice.is_some() && self.voice_tries < VOICE_TRIES {
                    // Not at once every time: a server that ends every
                    // call it is asked for is not asked in a loop.
                    let wait = Duration::from_millis(250) * 2u32.saturating_pow(self.voice_tries);
                    self.voice_tries += 1;
                    self.rejoin_at = Some(tokio::time::Instant::now() + wait);
                } else {
                    self.forget_voice();
                    self.tell(Update::Notice(match why.as_str() {
                        "moved" => "You joined voice from another device.".into(),
                        "timeout" => "Voice could not be connected.".into(),
                        _ => format!("Voice ended: {why}"),
                    }));
                }
                self.voice_status();
            }
            None => {
                self.end_call().await;
                self.voice_status();
            }
        }
    }

    fn side(&mut self, side: Side) {
        let Some(call) = &mut self.call else { return };
        match side {
            Side::Voice(frame, at) => {
                call.call
                    .send_voice_at(&frame, schatter_audio::FRAME as u32, at)
            }
            Side::Picture(frame) => {
                if call.share.is_some() {
                    call.call.send_screen_video(VideoCodec::H264, &frame);
                    self.pictures_sent += 1;
                }
            }
            Side::ShareFailed(why) => {
                call.share = None;
                self.want_share = false;
                self.tell(Update::Notice(format!(
                    "The screen cannot be shared: {why}"
                )));
                self.voice_status();
            }
            Side::NeedKeyframe(track) => ask_keyframe(call, track),
        }
    }

    /// Who is how loud, for the window; and once a second for the trace.
    fn levels(&mut self) {
        let Some(call) = &self.call else { return };
        let mut levels: Vec<(String, f32)> = call
            .tracks
            .iter()
            .filter_map(|(id, track)| match &track.source {
                Source::Voice(user) => Some((user.clone(), self.mixer.level(track_key(*id)))),
                Source::Screen(_) => None,
            })
            .collect();
        // This person: whether the gate hears them, as the others would
        // if it is open.
        let speaking = self.speaking.load(Ordering::Relaxed)
            && !self.muted
            && !self.deafened
            && call.connected;
        if speaking != self.told_speaking {
            self.told_speaking = speaking;
            self.trace(|| format!("speaking {speaking}"));
        }
        if self.trace && self.traced.elapsed() >= Duration::from_secs(1) {
            self.traced = Instant::now();
            for (user, level) in &levels {
                println!("TRACE heard {} {level:.3}", &user[..user.len().min(8)]);
            }
            if let Some(devices) = &call.devices {
                println!("TRACE playback {:.3}", devices.output_level());
            }
            if call.share.is_some() {
                println!("TRACE shared {}", self.pictures_sent);
            }
        }
        levels.push((
            self.identity.id().to_owned(),
            if speaking { 1.0 } else { 0.0 },
        ));
        self.tell(Update::Levels(levels));
    }
}

/// Asks the sender of a screen for a whole picture, once a second at
/// most: the server rations them too.
fn ask_keyframe(call: &mut InCall, track: TrackId) {
    if let Some(known) = call.tracks.get_mut(&track) {
        let due = known
            .asked_keyframe
            .is_none_or(|at| at.elapsed() > Duration::from_secs(1));
        if due {
            known.asked_keyframe = Some(Instant::now());
            call.call.request_keyframe(track);
        }
    }
}

/// A thread that turns the frames of one screen into pictures on the stage.
fn decode_on_a_thread(
    track: TrackId,
    user: String,
    stage: Stage,
    side: mpsc::Sender<Side>,
    live: Arc<AtomicBool>,
    trace: bool,
) -> Option<std::sync::mpsc::SyncSender<Arc<[u8]>>> {
    let (tx, rx) = std::sync::mpsc::sync_channel::<Arc<[u8]>>(8);
    std::thread::Builder::new()
        .name("decode".into())
        .spawn(move || {
            let Ok(mut decoder) = Decoder::new() else { return };
            let mut shown = 0u64;
            let mut traced = Instant::now();
            // Ends when the track does: its sender is dropped.
            while let Ok(frame) = rx.recv() {
                match decoder.decode(&frame) {
                    Ok(Some(picture)) => {
                        let (w, h) = (picture.width, picture.height);
                        if stage.show(&user, picture, &live) {
                            shown += 1;
                        }
                        if trace && traced.elapsed() >= Duration::from_secs(1) {
                            traced = Instant::now();
                            let (b, g, r) = stage.centre(&user).unwrap_or_default();
                            println!(
                                "TRACE screen {} {w}x{h} pictures={shown} centre=#{r:02x}{g:02x}{b:02x}",
                                &user[..user.len().min(8)]
                            );
                        }
                    }
                    // Nothing to show yet: the stream was joined in the
                    // middle, or its first whole picture was lost.
                    Ok(None) if shown == 0 => {
                        let _ = side.try_send(Side::NeedKeyframe(track));
                    }
                    Ok(None) => {}
                    Err(_) => {
                        let _ = side.try_send(Side::NeedKeyframe(track));
                    }
                }
            }
        })
        .ok()?;
    Some(tx)
}

/// A thread that looks at the screen ten times a second and hands over
/// each look as an encoded picture, until its [`Share`] is dropped.
fn share_on_a_thread(side: mpsc::Sender<Side>, bitrate: u32) -> Share {
    let stop = Arc::new(AtomicBool::new(false));
    // The first picture has to be a whole one.
    let keyframe = Arc::new(AtomicBool::new(true));
    let share = Share {
        stop: stop.clone(),
        keyframe: keyframe.clone(),
    };
    let spawned = std::thread::Builder::new().name("share".into()).spawn({
        let side = side.clone();
        move || {
            let fail = |why: String| {
                let _ = side.blocking_send(Side::ShareFailed(why));
            };
            let mut capturer = match Capturer::new() {
                Ok(capturer) => capturer,
                Err(why) => return fail(why),
            };
            let mut encoder: Option<Encoder> = None;
            let began = Instant::now();
            let mut n = 0u32;
            while !stop.load(Ordering::Relaxed) {
                let picture = match capturer.grab() {
                    Ok(picture) => schatter_video::fit(&picture, SHARE_MAX.0, SHARE_MAX.1),
                    Err(why) => return fail(why),
                };
                let size = (picture.width, picture.height);
                if encoder.as_ref().map(Encoder::size) != Some(size) {
                    // The screen changed its size: a new encoder, which
                    // starts with a whole picture.
                    encoder = match Encoder::new(size.0, size.1, SHARE_FPS as f32, bitrate) {
                        Ok(encoder) => Some(encoder),
                        Err(why) => return fail(why),
                    };
                    keyframe.store(true, Ordering::Relaxed);
                }
                if let Some(encoder) = &mut encoder {
                    match encoder.encode(&picture, keyframe.swap(false, Ordering::Relaxed)) {
                        Ok(frame) if !frame.is_empty() => {
                            // A connection that cannot take them loses
                            // pictures here, not sound.
                            let _ = side.try_send(Side::Picture(frame));
                        }
                        Ok(_) => {}
                        Err(why) => return fail(why),
                    }
                }
                n += 1;
                let due =
                    began + Duration::from_micros(u64::from(n) * 1_000_000 / u64::from(SHARE_FPS));
                std::thread::sleep(due.saturating_duration_since(Instant::now()));
            }
        }
    });
    if let Err(e) = spawned {
        let _ = side.try_send(Side::ShareFailed(e.to_string()));
    }
    share
}
