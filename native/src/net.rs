//! Everything that is not the window: the connection to the server, the
//! voice call, sound in and out, pictures in and out. It runs on a thread
//! of its own; the window sends it [`Cmd`]s and is sent [`Update`]s.
//!
//! The server is not trusted here either. The core checks what it says;
//! this side adds that nothing it sends starts more threads, queues or
//! decoders than a call can have tracks, and that whatever fails ends the
//! call or the connection, which are then made again, and nothing else.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use schatter_audio::{Backend, Devices, Mixer, Status, VoiceEncoder};
use schatter_core::voice::{Call, Source, TrackId, TrackKind, VideoCodec, VoiceEvent};
use schatter_core::wire::{Frame, Ready, Request};
use schatter_core::{Closed, Error, Event, Identity, Options, Session};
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
    Share(bool),
    Watch {
        user: String,
        on: bool,
    },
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
}

/// The widest and highest a shared screen is sent.
const SHARE_MAX: (u32, u32) = (1280, 720);
const SHARE_FPS: u32 = 10;
/// Video tracks decoded at once: one share is watched at a time, and a
/// server that sends more gets no more threads for it.
const MAX_DECODERS: usize = 4;

pub fn start(
    identity: Identity,
    store: Arc<Store>,
    stage: Stage,
    trace: bool,
) -> (mpsc::UnboundedSender<Cmd>, mpsc::UnboundedReceiver<Update>) {
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (update_tx, update_rx) = mpsc::unbounded_channel();
    let spawned = std::thread::Builder::new()
        .name("net".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(e) => {
                    let _ = update_tx.send(Update::Status(ConnStatus::Failed(e.to_string())));
                    return;
                }
            };
            runtime.block_on(Worker::new(identity, store, stage, trace, update_tx).run(cmd_rx));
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
    tracks: HashMap<TrackId, Track>,
    share: Option<Share>,
    /// The sound card, held only while in a call: no microphone is open
    /// when nobody could hear it.
    devices: Devices,
}

/// What the threads beside this one have to say.
enum Side {
    /// An encoded frame of the microphone.
    Voice(Vec<u8>),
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
    updates: mpsc::UnboundedSender<Update>,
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
    mixer: Mixer,
    side_tx: mpsc::Sender<Side>,
    side_rx: mpsc::Receiver<Side>,
    screen_mbit: u32,
    traced: Instant,
    pictures_sent: u64,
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
        trace: bool,
        updates: mpsc::UnboundedSender<Update>,
    ) -> Self {
        // Media from the threads beside this one: a few frames may wait,
        // more are dropped where they are made.
        let (side_tx, side_rx) = mpsc::channel(16);
        Self {
            identity,
            store,
            stage,
            trace,
            updates,
            target: None,
            session: None,
            retry_at: None,
            retry_wait: Duration::from_secs(1),
            call: None,
            want_voice: None,
            muted: false,
            deafened: false,
            want_share: false,
            mixer: Mixer::new(),
            side_tx,
            side_rx,
            screen_mbit: 1,
            traced: Instant::now(),
            pictures_sent: 0,
        }
    }

    fn tell(&self, update: Update) {
        let _ = self.updates.send(update);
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
                _ = until(self.retry_at) => self.connect().await,
                _ = levels.tick() => self.levels(),
            }
        }
        self.end_call(None).await;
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
                self.end_call(None).await;
                self.session = None;
                let pin = self
                    .store
                    .server()
                    .filter(|s| s.address == address)
                    .map(|s| s.server_id);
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
                self.end_call(None).await;
                self.session = None;
                self.target = None;
                self.retry_at = None;
                self.want_voice = None;
                self.store.forget_server();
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
                self.end_call(None).await;
                self.want_voice = Some(channel);
                self.join().await;
            }
            Cmd::LeaveVoice => {
                self.want_voice = None;
                self.want_share = false;
                self.end_call(None).await;
            }
            Cmd::SetMuted(muted) => {
                self.muted = muted;
                self.voice_state().await;
            }
            Cmd::SetDeafened(deafened) => {
                self.deafened = deafened;
                self.voice_state().await;
            }
            Cmd::Share(on) => {
                self.want_share = on;
                if let Some(call) = &mut self.call {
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
            Cmd::Watch { user, on } => {
                if let Some(call) = &self.call {
                    let _ = call.call.watch(&user, on).await;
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
                if let Frame::Ready(ready) = &frame {
                    self.screen_mbit = ready.server.limits.screen_mbit.max(1);
                }
                self.tell(Update::Frame(Box::new(frame)));
            }
            Some(Event::Forged { what, user }) => {
                log::warn!("the server passed on a {what} that {user} did not sign");
            }
            Some(Event::Unreadable(why)) => log::warn!("a frame was not read: {why}"),
            Some(Event::Closed(why)) => self.lost(why).await,
            None => self.lost(Closed::Local).await,
        }
    }

    /// The connection ended. What was running on it ends with it; the
    /// voice channel is remembered and joined again.
    async fn lost(&mut self, why: Closed) {
        self.trace(|| format!("closed {why:?}"));
        self.session = None;
        let rejoin = self.want_voice.clone();
        self.end_call(None).await;
        self.want_voice = rejoin;
        if self.target.is_some() {
            self.retry_at = Some(tokio::time::Instant::now() + self.retry_wait);
            self.retry_wait = (self.retry_wait * 2).min(Duration::from_secs(30));
            self.tell(Update::Status(ConnStatus::Reconnecting));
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
                self.want_voice = None;
                self.tell(Update::Notice(format!("Voice: {e}")));
                self.voice_status();
                return;
            }
        };
        // The microphone: encoded where it is captured, handed over here.
        let side = self.side_tx.clone();
        let mut encoder = VoiceEncoder::new();
        // A sound system that does not answer can take seconds to say so;
        // the connection must not stand still for it.
        let mixer = self.mixer.clone();
        let opened = tokio::task::spawn_blocking(move || {
            Devices::open(
                mixer,
                Box::new(move |pcm: &[f32]| {
                    if let Ok(encoder) = &mut encoder
                        && let Ok(frame) = encoder.encode(pcm)
                    {
                        // Late sound is worth nothing: full means dropped.
                        let _ = side.try_send(Side::Voice(frame));
                    }
                }),
                Backend::from_env(),
            )
        })
        .await;
        let Ok(devices) = opened else {
            self.want_voice = None;
            call.leave().await;
            self.tell(Update::Notice("Voice: the sound system failed.".into()));
            return;
        };
        devices.set_capture(!self.muted);
        self.mixer.set_silent(self.deafened);
        self.call = Some(InCall {
            call,
            channel,
            connected: false,
            tracks: HashMap::new(),
            share: None,
            devices,
        });
        self.voice_state().await;
        self.voice_status();
    }

    async fn voice_state(&mut self) {
        self.mixer.set_silent(self.deafened);
        if let Some(call) = &self.call {
            call.devices.set_capture(!self.muted && !self.deafened);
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
                    no_input: missing(call.devices.input()),
                    no_output: missing(call.devices.output()),
                }
            }
            None => VoiceStatus::default(),
        };
        self.tell(Update::Voice(status));
    }

    /// Ends the call, if there is one. `why`: what the server said, if it
    /// was the server that ended it.
    async fn end_call(&mut self, why: Option<String>) {
        if let Some(call) = self.call.take() {
            for track in call.tracks.values() {
                if let Source::Screen(user) = &track.source {
                    self.stage.remove(user);
                }
            }
            self.mixer.clear();
            call.call.leave().await;
            self.trace(|| format!("voice left {}", why.as_deref().unwrap_or("")));
            if let Some(why) = why {
                // Thrown out, or the channel is gone: not to be joined
                // again by itself. A connection that broke is.
                if matches!(
                    why.as_str(),
                    "kicked" | "channel_deleted" | "forbidden" | "full"
                ) {
                    self.want_voice = None;
                }
            }
            self.voice_status();
        }
    }

    async fn voice_event(&mut self, event: Option<VoiceEvent>) {
        let Some(call) = &mut self.call else { return };
        match event {
            Some(VoiceEvent::Connected) => {
                call.connected = true;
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
                        self.trace,
                    );
                }
                call.tracks.insert(
                    track,
                    Track {
                        source,
                        kind,
                        decoder,
                        asked_keyframe: None,
                    },
                );
            }
            Some(VoiceEvent::TrackEnded { track }) => {
                if let Some(ended) = call.tracks.remove(&track) {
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
            }) => {
                if call.tracks.contains_key(&track) {
                    self.mixer.push(track_key(track), &data, contiguous);
                }
            }
            Some(VoiceEvent::Video { track, data, .. }) => {
                if let Some(Track {
                    decoder: Some(decoder),
                    ..
                }) = call.tracks.get(&track)
                {
                    // A decoder that cannot keep up loses pictures here
                    // and asks for a whole one when it notices.
                    let _ = decoder.try_send(data);
                }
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
                let by_us = why == "left";
                self.end_call((!by_us).then_some(why.clone())).await;
                if !by_us && self.want_voice.is_some() && self.session.is_some() {
                    // The server starts a connection over now and then
                    // (`renegotiate`), and connections break: join again.
                    self.join().await;
                } else if !by_us {
                    self.tell(Update::Notice(format!("Voice ended: {why}")));
                }
            }
            None => self.end_call(None).await,
        }
    }

    fn side(&mut self, side: Side) {
        let Some(call) = &mut self.call else { return };
        match side {
            Side::Voice(frame) => call.call.send_voice(&frame, schatter_audio::FRAME as u32),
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
            Side::NeedKeyframe(track) => {
                if let Some(known) = call.tracks.get_mut(&track) {
                    // Once a second at most: the server rations them too.
                    let due = known
                        .asked_keyframe
                        .is_none_or(|at| at.elapsed() > Duration::from_secs(1));
                    if due {
                        known.asked_keyframe = Some(Instant::now());
                        call.call.request_keyframe(track);
                    }
                }
            }
        }
    }

    /// Who is how loud, for the window; and once a second for the trace.
    fn levels(&mut self) {
        let Some(call) = &self.call else { return };
        let levels: Vec<(String, f32)> = call
            .tracks
            .iter()
            .filter_map(|(id, track)| match &track.source {
                Source::Voice(user) => Some((user.clone(), self.mixer.level(track_key(*id)))),
                Source::Screen(_) => None,
            })
            .collect();
        if self.trace && self.traced.elapsed() >= Duration::from_secs(1) {
            self.traced = Instant::now();
            for (user, level) in &levels {
                println!("TRACE heard {} {level:.3}", &user[..user.len().min(8)]);
            }
            println!("TRACE playback {:.3}", call.devices.output_level());
            if call.share.is_some() {
                println!("TRACE shared {}", self.pictures_sent);
            }
        }
        self.tell(Update::Levels(levels));
    }
}

/// A thread that turns the frames of one screen into pictures on the stage.
fn decode_on_a_thread(
    track: TrackId,
    user: String,
    stage: Stage,
    side: mpsc::Sender<Side>,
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
                        if stage.show(&user, picture) {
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
