//! Shared server state: configuration, database, connected sessions and who
//! is in which voice channel.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::Result;
use tokio::sync::{Notify, mpsc};

use crate::auth::ServerKey;
use crate::config::Config;
use crate::db::Db;
use crate::limits::Limits;
use crate::proto::{self, Channel, Member, ScreenSlots, ServerInfo, ServerMsg, VoiceState};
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

/// A user's phone, laptop and a few tabs; not a way to multiply rate limits.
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
    /// See the channel and read it.
    View,
    /// Write messages.
    Send,
    /// Join the voice channel.
    Speak,
}

struct Session {
    user: String,
    out: Outbox,
}

struct VoicePresence {
    session: SessionId,
    channel: String,
    muted: bool,
    deafened: bool,
    screen: bool,
}

impl VoicePresence {
    fn state(&self, user: &str) -> VoiceState {
        VoiceState {
            user: user.to_owned(),
            channel: Some(self.channel.clone()),
            muted: self.muted,
            deafened: self.deafened,
            screen: self.screen,
        }
    }
}

struct Hub {
    name: String,
    sessions: HashMap<SessionId, Session>,
    /// Keyed by user id: a user is in at most one voice channel.
    voice: HashMap<String, VoicePresence>,
}

pub struct App {
    pub cfg: Config,
    pub db: Db,
    pub key: ServerKey,
    pub voice: VoiceHandle,
    /// Connections per client address as a trusted proxy reports it.
    pub ws_limits: Option<Arc<Limits>>,
    hub: Mutex<Hub>,
    next_session: AtomicU64,
}

fn frame(msg: &ServerMsg) -> Arc<str> {
    serde_json::to_string(msg)
        .expect("server messages always serialize")
        .into()
}

impl App {
    pub fn new(cfg: Config, db: Db, key: ServerKey, name: String, voice: VoiceHandle) -> Self {
        let ws_limits = cfg
            .per_forwarded_ip_limit()
            .map(|per_ip| Limits::new(cfg.max_connections, Some(per_ip)));
        Self {
            ws_limits,
            cfg,
            db,
            key,
            voice,
            hub: Mutex::new(Hub {
                name,
                sessions: HashMap::new(),
                voice: HashMap::new(),
            }),
            next_session: AtomicU64::new(1),
        }
    }

    fn hub(&self) -> MutexGuard<'_, Hub> {
        self.hub.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn server_info(&self) -> ServerInfo {
        ServerInfo {
            id: self.key.id().to_owned(),
            name: self.hub().name.clone(),
            open: self.cfg.open,
            version: env!("CARGO_PKG_VERSION"),
            features: proto::FEATURES,
            limits: proto::LIMITS,
        }
    }

    /// The name was changed in the database; tell everyone.
    pub fn renamed(&self, name: &str) {
        self.hub().name = name.to_owned();
        self.broadcast(&ServerMsg::Server {
            server: self.server_info(),
        });
    }

    // ---- sessions ----

    /// Registers a connection. Returns its id and whether the user just came
    /// online (had no other session), or `None` if the user already has too
    /// many connections.
    pub fn register(&self, user: &str, out: Outbox) -> Option<(SessionId, bool)> {
        let mut hub = self.hub();
        let existing = hub.sessions.values().filter(|s| s.user == user).count();
        if existing >= MAX_SESSIONS_PER_USER {
            return None;
        }
        let id = self.next_session.fetch_add(1, Ordering::Relaxed);
        hub.sessions.insert(
            id,
            Session {
                user: user.to_owned(),
                out,
            },
        );
        Some((id, existing == 0))
    }

    /// Removes a connection. Returns whether the user went offline.
    pub fn unregister(&self, session: SessionId) -> bool {
        self.voice_leave(session);
        let mut hub = self.hub();
        let Some(removed) = hub.sessions.remove(&session) else {
            return false;
        };
        !hub.sessions.values().any(|s| s.user == removed.user)
    }

    pub fn is_online(&self, user: &str) -> bool {
        self.hub().sessions.values().any(|s| s.user == user)
    }

    /// All members with their live online flag.
    pub fn members(&self) -> Result<Vec<Member>> {
        let mut members = self.db.users()?;
        let hub = self.hub();
        for m in &mut members {
            m.online = hub.sessions.values().any(|s| s.user == m.id);
        }
        Ok(members)
    }

    /// For facts about the server as a whole: members, its name, channels.
    pub fn broadcast(&self, msg: &ServerMsg) {
        let frame = frame(msg);
        for s in self.hub().sessions.values() {
            s.out.push(frame.clone());
        }
    }

    /// For everything that belongs to one channel: goes to the sessions
    /// whose user may view it. Until channels can be private, that is
    /// everyone.
    pub fn broadcast_channel(&self, _channel: &str, msg: &ServerMsg) {
        self.broadcast(msg);
    }

    /// The one place that decides what a member may do in a channel. Until
    /// channels have access lists, members may do everything.
    pub fn can(&self, _user: &Member, _perm: Perm, _channel: &Channel) -> bool {
        true
    }

    /// Ends every connection of someone who is no longer a member, after
    /// what is already queued for them.
    pub fn close_user(&self, user: &str) {
        for s in self.hub().sessions.values().filter(|s| s.user == user) {
            s.out.close();
        }
    }

    pub fn send_to(&self, session: SessionId, msg: &ServerMsg) {
        if let Some(s) = self.hub().sessions.get(&session) {
            s.out.push(frame(msg));
        }
    }

    // ---- voice ----

    pub fn voice_states(&self) -> Vec<VoiceState> {
        self.hub()
            .voice
            .iter()
            .map(|(user, p)| p.state(user))
            .collect()
    }

    pub fn voice_join(&self, session: SessionId, user: &str, channel: &str, offer: String) {
        let previous = self.hub().voice.insert(
            user.to_owned(),
            VoicePresence {
                session,
                channel: channel.to_owned(),
                muted: false,
                deafened: false,
                screen: false,
            },
        );
        if let Some(prev) = previous {
            self.voice.send(voice::Cmd::Leave {
                session: prev.session,
            });
            if prev.session != session {
                // Voice follows the user to the device they joined from last.
                self.send_to(
                    prev.session,
                    &ServerMsg::VoiceClosed {
                        reason: "moved".into(),
                    },
                );
            }
        }
        self.voice.send(voice::Cmd::Join {
            session,
            user: user.to_owned(),
            channel: channel.to_owned(),
            offer,
        });
        self.broadcast_channel(
            channel,
            &ServerMsg::VoiceState {
                state: VoiceState {
                    user: user.to_owned(),
                    channel: Some(channel.to_owned()),
                    muted: false,
                    deafened: false,
                    screen: false,
                },
            },
        );
    }

    /// Ends the voice connection held by `session`, if any. Returns whether
    /// there was one.
    pub fn voice_leave(&self, session: SessionId) -> bool {
        let (user, channel) = {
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
            (user, presence.channel)
        };
        self.voice.send(voice::Cmd::Leave { session });
        self.broadcast_channel(
            &channel,
            &ServerMsg::VoiceState {
                state: VoiceState {
                    user,
                    channel: None,
                    muted: false,
                    deafened: false,
                    screen: false,
                },
            },
        );
        true
    }

    pub fn voice_set_state(&self, session: SessionId, muted: bool, deafened: bool) {
        let state = {
            let mut hub = self.hub();
            let Some((user, p)) = hub.voice.iter_mut().find(|(_, p)| p.session == session) else {
                return;
            };
            p.muted = muted;
            p.deafened = deafened;
            p.state(user)
        };
        self.voice
            .send(voice::Cmd::SetDeafened { session, deafened });
        if let Some(channel) = &state.channel {
            self.broadcast_channel(
                channel,
                &ServerMsg::VoiceState {
                    state: state.clone(),
                },
            );
        }
    }

    /// Starts or stops this session's screen share. Returns whether the
    /// session is in a voice channel at all.
    pub fn screen_share(&self, session: SessionId, share: bool, audio: bool) -> bool {
        let state = {
            let mut hub = self.hub();
            let Some((user, p)) = hub.voice.iter_mut().find(|(_, p)| p.session == session) else {
                return false;
            };
            p.screen = share;
            p.state(user)
        };
        self.voice.send(if share {
            voice::Cmd::ScreenStart { session, audio }
        } else {
            voice::Cmd::ScreenStop { session }
        });
        if let Some(channel) = &state.channel {
            self.broadcast_channel(
                channel,
                &ServerMsg::VoiceState {
                    state: state.clone(),
                },
            );
        }
        true
    }

    /// Subscribes this session to `user`'s screen (or unsubscribes it).
    /// Returns whether both are in the same voice channel.
    pub fn screen_watch(&self, session: SessionId, user: &str, watch: bool) -> bool {
        let origin = {
            let hub = self.hub();
            let Some(me) = hub.voice.values().find(|p| p.session == session) else {
                return false;
            };
            match hub.voice.get(user) {
                Some(them) if them.channel == me.channel && them.session != session => them.session,
                _ => return false,
            }
        };
        self.voice.send(voice::Cmd::Watch {
            session,
            origin,
            watch,
        });
        true
    }

    pub fn voice_answer(&self, session: SessionId, sdp: String) {
        let in_voice = self.hub().voice.values().any(|p| p.session == session);
        if in_voice {
            self.voice.send(voice::Cmd::Answer { session, sdp });
        }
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
            if self.voice_leave(session) {
                self.send_to(
                    session,
                    &ServerMsg::VoiceClosed {
                        reason: "channel_deleted".into(),
                    },
                );
            }
        }
    }

    /// Relays what the voice engine has to say to the affected client.
    pub fn on_voice_event(&self, event: voice::Event) {
        match event {
            voice::Event::Answer { session, sdp } => {
                self.send_to(session, &ServerMsg::VoiceAnswer { sdp });
            }
            voice::Event::Offer {
                session,
                sdp,
                screen,
            } => {
                let screen = screen.map(|(video, audio)| ScreenSlots { video, audio });
                self.send_to(session, &ServerMsg::VoiceOffer { sdp, screen });
            }
            voice::Event::Closed { session, reason } => {
                if self.voice_leave(session) {
                    self.send_to(session, &ServerMsg::VoiceClosed { reason });
                }
            }
        }
    }

    pub fn shutdown(&self) {
        for s in self.hub().sessions.values() {
            let _ = s.out.tx.send(Out::Close);
        }
    }
}
