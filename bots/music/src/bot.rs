//! The music bot on one connection: what people ask of it, its queue, its
//! panel, and the loop that sends 20 ms of sound when it is due.
//!
//! Everything people ask ends in an [`Action`] with who asked and where,
//! whether it came as words naming the bot, a press of a button of its
//! panel, or a command (once the server has them); [`Bot::act`] decides
//! whether that person may, and does it.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use schatter_bot_media::ahead::{Ahead, Pool, Taken};
use schatter_bot_media::clock::Clock;
use schatter_bot_media::files::{self, Fetch, File};
use schatter_bot_media::limits::EditGate;
use schatter_bot_media::opus::FRAME;
use schatter_bot_media::seat::{Mode, Seat, SeatEvent};
use schatter_bot_media::text;
use schatter_core::command::{Command as Declared, Kind, Run};
use schatter_core::panel::{Button, Progress, Status};
use schatter_core::press::Pressed;
use schatter_core::wire::{ChannelKind, Frame, Message, Request};
use schatter_core::{Event, Handle, Panel, Session, State};
use tokio::sync::{Semaphore, mpsc};

use crate::track::{self, Info};
use crate::words::{self, Command};

/// 20 ms, one Opus frame.
const STEP: Duration = Duration::from_millis(20);
/// Frames decoded ahead: one second.
const AHEAD: usize = 50;
/// Files being fetched and read at once.
const MAX_LOADING: usize = 4;
/// Lookups of a channel's files waiting for its list.
const MAX_LOOKUPS: usize = 8;
const LOOKUP_WITHIN: Duration = Duration::from_secs(10);

/// Whether this process has declared its commands.
static DECLARED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The commands the bot declares (feature `commands`): each ends in the
/// same [`Action`] as a press or words after its name.
pub fn commands() -> Vec<Declared> {
    vec![
        Declared::new(
            "play",
            "Play a file of this channel, or play on after a pause",
        )
        .arg("file", Kind::Text, false),
        Declared::new("pause", "Pause for everyone in the call"),
        Declared::new("skip", "Skip to what is next"),
        Declared::new("queue", "Say what plays and what waits"),
        Declared::new("stop", "Stop, empty the queue and leave the call"),
    ]
}

/// What the operator allows (see `README.md`).
#[derive(Debug, Clone)]
pub struct Config {
    pub server: String,
    /// The largest file taken.
    pub max_file: u64,
    /// Tracks waiting, at most.
    pub queue_len: usize,
    /// All tracks waiting together, at most this long and this large.
    pub queue_time: Duration,
    pub queue_bytes: u64,
    /// The longest track taken.
    pub max_track: Duration,
    pub kbit: u32,
    /// How long it stays in the channel with nothing to play.
    pub idle: Duration,
}

/// Whose wish, where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub who: String,
    /// Where it was asked (and where the bot answers).
    pub channel: String,
}

/// What a mention, a press or a command asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Files to add: attached, or named.
    Add(Vec<Want>),
    /// Play on after a pause.
    Play,
    Pause,
    Skip,
    Stop,
    Queue,
    Help,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Want {
    File(File),
    Named(String),
}

struct Track {
    file: File,
    data: Arc<[u8]>,
    info: Info,
    by: String,
}

struct Playing {
    track: Track,
    ahead: Ahead<Vec<u8>>,
    clock: Clock,
    /// Frames of this track sent.
    n: u32,
    /// Paused by someone (and not only because the call is down).
    held: Option<String>,
}

/// The one message whose panel shows what plays.
struct Face {
    channel: String,
    id: String,
    /// Seen back from the server: it may be edited from now on.
    seen: bool,
}

/// What a fetch and a read of a file came to.
struct Loaded {
    asked: Asked,
    result: Result<Track, String>,
    reserved: u64,
}

struct Lookup {
    asked: Asked,
    name: String,
    since: Instant,
}

pub struct Bot {
    handle: Handle,
    me: String,
    state: State,
    cfg: Config,
    voice: Option<String>,
    seat: Option<Seat>,
    queue: VecDeque<Track>,
    playing: Option<Playing>,
    /// Bytes of the queue, and of what is being fetched for it.
    bytes: u64,
    loading: usize,
    face: Option<Face>,
    faces: EditGate,
    replies: EditGate,
    last: Option<String>,
    idle_since: Option<Instant>,
    pool: Pool,
    reading: Arc<Semaphore>,
    loaded_tx: mpsc::Sender<Loaded>,
    loaded_rx: mpsc::Receiver<Loaded>,
    lookups: Vec<Lookup>,
    told_mute: bool,
    /// Whether it was marked a bot (and so has declared its commands).
    marked: bool,
}

/// A wait that never ends, for a `select!` branch with nothing to wait on.
async fn until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at.into()).await,
        None => std::future::pending().await,
    }
}

impl Bot {
    pub fn new(handle: Handle, state: State, cfg: Config) -> Self {
        let (loaded_tx, loaded_rx) = mpsc::channel(MAX_LOADING);
        Self {
            me: state.me.id.clone(),
            handle,
            state,
            cfg,
            voice: None,
            seat: None,
            queue: VecDeque::new(),
            playing: None,
            bytes: 0,
            loading: 0,
            face: None,
            faces: EditGate::new(Duration::from_secs(2), 3000),
            replies: EditGate::new(Duration::from_millis(500), 2000),
            last: None,
            idle_since: None,
            pool: Pool::new(3),
            reading: Arc::new(Semaphore::new(1)),
            loaded_tx,
            loaded_rx,
            lookups: Vec::new(),
            told_mute: false,
            marked: false,
        }
    }

    /// Declares the commands: once a process (the server keeps the list
    /// with the mark, and a member may set it only four times, then once a
    /// minute), and again when the mark is given anew while connected.
    async fn declare(&mut self, first: bool) {
        let marked = self.state.is_bot(&self.me);
        let fresh = marked && !self.marked;
        let wanted = if first {
            !DECLARED.load(Ordering::Acquire)
        } else {
            true
        };
        if fresh && wanted && self.state.server.has("commands") {
            match self.handle.set_commands(&commands()).await {
                Ok(_) => DECLARED.store(true, Ordering::Release),
                Err(why) => eprintln!("could not declare the commands: {why}"),
            }
        }
        self.marked = marked;
    }

    /// Serves until the session ends.
    pub async fn run(mut self, mut session: Session) {
        self.declare(true).await;
        loop {
            let now = Instant::now();
            let frame_due = self.frame_due();
            let face_due = self
                .face
                .as_ref()
                .filter(|f| f.seen)
                .and(self.faces.due(now));
            let idle_due = self
                .idle_since
                .filter(|_| self.playing.is_none() && self.seat.is_some())
                .map(|t| t + self.cfg.idle);
            let lookup_due = self.lookups.first().map(|l| l.since + LOOKUP_WITHIN);
            tokio::select! {
                event = session.next() => match event {
                    Some(Event::Frame(frame)) => self.on_frame(frame).await,
                    Some(Event::Closed(_)) | None => break,
                    Some(_) => {}
                },
                event = async {
                    match &mut self.seat {
                        Some(seat) => seat.next().await,
                        None => std::future::pending().await,
                    }
                } => self.on_seat(event).await,
                Some(loaded) = self.loaded_rx.recv() => self.on_loaded(loaded).await,
                _ = until(frame_due) => self.send_frame(),
                _ = until(face_due) => self.show().await,
                _ = until(idle_due) => self.leave("Nothing left to play.").await,
                _ = until(lookup_due) => self.expire_lookups().await,
            }
        }
        if let Some(seat) = self.seat.take() {
            seat.leave().await;
        }
    }

    // ------------------------------------------------------------ input

    async fn on_frame(&mut self, frame: Frame) {
        self.state.apply(&frame);
        self.declare(false).await;
        if let Some(seat) = &self.seat
            && seat.signal(&frame)
        {
            return;
        }
        match &frame {
            // A command of ours, typed and fitting what was declared.
            Frame::Message { m } if Run::of(m, &self.me, &commands()).is_some() => {
                if let Some(run) = Run::of(m, &self.me, &commands()) {
                    let asked = Asked {
                        who: m.author.clone(),
                        channel: m.channel.clone(),
                    };
                    let action = self.command(&run);
                    self.act(asked, action).await;
                }
            }
            Frame::Message { m } if m.author == self.me => {
                if let Some(face) = &mut self.face
                    && face.id == m.id
                {
                    face.seen = true;
                }
            }
            Frame::Message { m } if self.named(m) => {
                let asked = Asked {
                    who: m.author.clone(),
                    channel: m.channel.clone(),
                };
                let action = self.understand(m);
                self.act(asked, action).await;
            }
            // The session checked the presser's signature; the state says
            // whether it is a button of our own panel. A press ends in the
            // same action as words would, and is answered by an edit.
            Frame::Press {
                channel,
                msg,
                button,
                from,
                ..
            } => {
                let ours = self
                    .face
                    .as_ref()
                    .is_some_and(|f| f.id == *msg && f.channel == *channel);
                let Some(Pressed::Button(b)) = self.state.press(channel, msg, button) else {
                    return;
                };
                if !ours {
                    return;
                }
                let action = match b.id.as_str() {
                    "pause" => Action::Pause,
                    "play" => Action::Play,
                    "skip" => Action::Skip,
                    "stop" => Action::Stop,
                    _ => return,
                };
                let asked = Asked {
                    who: from.clone(),
                    channel: channel.clone(),
                };
                self.act(asked, action).await;
                self.faces.want();
            }
            Frame::Files { channel, entries } => {
                let mut found = Vec::new();
                self.lookups.retain(|l| {
                    if l.asked.channel != *channel {
                        return true;
                    }
                    found.push((l.asked.clone(), l.name.clone()));
                    false
                });
                for (asked, name) in found {
                    let files: Vec<File> = entries.iter().filter_map(files::listed).collect();
                    match pick(&files, &name) {
                        Ok(file) => self.load(asked, file).await,
                        Err(why) => self.reply(&asked.channel, &why).await,
                    }
                }
            }
            Frame::VoiceState { state }
                if state.user == self.me
                    && state.channel.is_some()
                    && state.channel == self.voice
                    && (state.listen_only || state.gagged) =>
            {
                if !self.told_mute
                    && let Some(face) = &self.face
                {
                    self.told_mute = true;
                    let where_ = self.channel_name(state.channel.as_deref().unwrap_or(""));
                    let channel = face.channel.clone();
                    self.reply(
                        &channel,
                        &format!("I may not speak in {where_}: an admin has to let me (`speak`)."),
                    )
                    .await;
                }
            }
            Frame::Error {
                reference: Some(id),
                message,
                ..
            } if self.face.as_ref().is_some_and(|f| f.id == *id) => {
                eprintln!("the server refused the panel: {message}");
                self.face = None;
            }
            _ => {}
        }
    }

    /// Whether `m` names the bot: signed, by someone else, listing it.
    fn named(&self, m: &Message) -> bool {
        if !m.verified || m.author == self.me {
            return false;
        }
        let Some(meta) = m.meta.as_deref() else {
            return false;
        };
        serde_json::from_str::<serde_json::Value>(meta)
            .ok()
            .and_then(|v| v.get("at").and_then(|a| a.as_array()).cloned())
            .is_some_and(|at| at.iter().any(|u| u.as_str() == Some(self.me.as_str())))
    }

    /// The action a message naming the bot asks for.
    fn understand(&self, m: &Message) -> Action {
        let attached = files::attached(m.meta.as_deref());
        if !attached.is_empty() {
            return Action::Add(attached.into_iter().map(Want::File).collect());
        }
        match words::read(&m.content, &self.state.me.name) {
            Command::Play(Some(name)) => Action::Add(vec![Want::Named(name)]),
            Command::Play(None) if self.playing.as_ref().is_some_and(|p| p.held.is_some()) => {
                Action::Play
            }
            Command::Play(None) => Action::Help,
            Command::Pause => Action::Pause,
            Command::Skip => Action::Skip,
            Command::Stop => Action::Stop,
            Command::Queue => Action::Queue,
            Command::Help => Action::Help,
        }
    }

    /// The action a command asks for.
    fn command(&self, run: &Run) -> Action {
        match run.name.as_str() {
            "play" => match run.text("file") {
                Some(name) => Action::Add(vec![Want::Named(name.chars().take(255).collect())]),
                None if self.playing.as_ref().is_some_and(|p| p.held.is_some()) => Action::Play,
                None => Action::Help,
            },
            "pause" => Action::Pause,
            "skip" => Action::Skip,
            "queue" => Action::Queue,
            "stop" => Action::Stop,
            _ => Action::Help,
        }
    }

    /// The voice channel a wish asked in `channel` is about: that channel
    /// if it is one, else the one the asker is in.
    fn voice_for(&self, asked: &Asked) -> Option<String> {
        if let Some(voice) = &self.voice {
            return Some(voice.clone());
        }
        if self
            .state
            .channel(&asked.channel)
            .is_some_and(|c| c.kind == ChannelKind::Voice)
        {
            return Some(asked.channel.clone());
        }
        self.state
            .voice
            .get(&asked.who)
            .and_then(|v| v.channel.clone())
    }

    /// Whether `who` may change what everyone in `voice` hears: in the
    /// call, and able to speak there (§11, open decision 7).
    fn may(&self, who: &str, voice: &str) -> bool {
        self.state
            .voices_in(voice)
            .any(|v| v.user == who && !v.listen_only && !v.gagged)
    }

    /// Does what was asked, if the asker may.
    pub async fn act(&mut self, asked: Asked, action: Action) {
        if action == Action::Help {
            let name = self.state.me.name.clone();
            let text = format!(
                "Attach a music file and name me (@{name}) to play it in the voice channel you \
                 are in, or name one of this channel's files: \"@{name} play song.ogg\". Then \
                 \"@{name} pause\", \"play\", \"skip\", \"queue\", \"stop\"."
            );
            self.reply(&asked.channel, &text).await;
            return;
        }
        if action == Action::Queue {
            let text = self.queue_text();
            self.reply(&asked.channel, &text).await;
            return;
        }
        let Some(voice) = self.voice_for(&asked) else {
            self.reply(
                &asked.channel,
                "Join a voice channel first, then name me there.",
            )
            .await;
            return;
        };
        if !self.may(&asked.who, &voice) {
            let where_ = self.channel_name(&voice);
            self.reply(
                &asked.channel,
                &format!("Only someone in {where_} who may speak there can do that."),
            )
            .await;
            return;
        }
        let who = self.state.name_of(&asked.who);
        match action {
            Action::Add(wants) => {
                if !self
                    .state
                    .channel(&voice)
                    .is_some_and(|c| c.can.iter().any(|p| p == "speak"))
                {
                    let where_ = self.channel_name(&voice);
                    self.reply(
                        &asked.channel,
                        &format!("I may not speak in {where_}: an admin has to let me (`speak`)."),
                    )
                    .await;
                    return;
                }
                for want in wants {
                    match want {
                        Want::File(file) => self.load(asked.clone(), file).await,
                        Want::Named(name) => self.look_up(asked.clone(), name).await,
                    }
                }
            }
            Action::Play => {
                if let Some(p) = &mut self.playing
                    && p.held.is_some()
                {
                    p.held = None;
                    p.clock.resume(Instant::now());
                    self.last = Some(format!("{who} played on"));
                    self.faces.want();
                }
            }
            Action::Pause => {
                if let Some(p) = &mut self.playing
                    && p.held.is_none()
                {
                    p.held = Some(who.clone());
                    p.clock.pause(Instant::now());
                    self.last = Some(format!("{who} paused"));
                    self.faces.want();
                }
            }
            Action::Skip => {
                if self.playing.is_some() {
                    self.last = Some(format!("{who} skipped"));
                    self.next_track();
                }
            }
            Action::Stop => {
                if self.playing.is_some() || !self.queue.is_empty() || self.seat.is_some() {
                    self.last = Some(format!("{who} stopped"));
                    self.leave("Stopped.").await;
                }
            }
            Action::Queue | Action::Help => {}
        }
    }

    // ------------------------------------------------------------ files

    async fn look_up(&mut self, asked: Asked, name: String) {
        if self.lookups.len() >= MAX_LOOKUPS {
            self.reply(&asked.channel, "Too much at once; try again in a moment.")
                .await;
            return;
        }
        let channel = asked.channel.clone();
        self.lookups.push(Lookup {
            asked,
            name,
            since: Instant::now(),
        });
        let _ = self.handle.request(Request::FilesList { channel }).await;
    }

    async fn expire_lookups(&mut self) {
        let now = Instant::now();
        let mut gone = Vec::new();
        self.lookups.retain(|l| {
            let keep = now.duration_since(l.since) < LOOKUP_WITHIN;
            if !keep {
                gone.push(l.asked.channel.clone());
            }
            keep
        });
        for channel in gone {
            self.reply(&channel, "The server did not list this channel's files.")
                .await;
        }
    }

    /// Fetches and reads `file` for the queue, if it fits.
    async fn load(&mut self, asked: Asked, file: File) {
        let name = text::title_of_name(&file.name, 60);
        if self.queue.len() + self.loading + usize::from(self.playing.is_some())
            > self.cfg.queue_len
        {
            self.reply(
                &asked.channel,
                &format!("The queue is full; {name} was not added."),
            )
            .await;
            return;
        }
        if file.size > self.cfg.max_file {
            let refused = files::Refused::TooLarge {
                size: file.size,
                most: self.cfg.max_file,
            };
            self.reply(&asked.channel, &format!("{name}: {refused}."))
                .await;
            return;
        }
        if self.bytes.saturating_add(file.size) > self.cfg.queue_bytes {
            self.reply(
                &asked.channel,
                &format!("The queue holds as much as it may; {name} was not added."),
            )
            .await;
            return;
        }
        if self.loading >= MAX_LOADING {
            self.reply(&asked.channel, "Too much at once; try again in a moment.")
                .await;
            return;
        }
        self.loading += 1;
        self.bytes += file.size;
        let fetch = Fetch {
            server: self.cfg.server.clone(),
            file_key: self.state.file_key.clone(),
            most: self.cfg.max_file,
            within: Duration::from_secs(120),
            types: files::SOUND,
            extra_roots: Vec::new(),
        };
        let tx = self.loaded_tx.clone();
        let reading = self.reading.clone();
        let most = self.cfg.max_track;
        tokio::spawn(async move {
            let reserved = file.size;
            let result = async {
                let data: Arc<[u8]> = fetch.get(&file).await.map_err(|e| e.to_string())?.into();
                // One file read at a time, off the loop.
                let _permit = reading.acquire().await.map_err(|_| "closed".to_owned())?;
                let (d, n) = (data.clone(), file.name.clone());
                let info = tokio::task::spawn_blocking(move || track::inspect(d, &n, most))
                    .await
                    .map_err(|_| "it could not be read".to_owned())??;
                Ok(Track {
                    file,
                    data,
                    info,
                    by: asked.who.clone(),
                })
            }
            .await;
            let _ = tx
                .send(Loaded {
                    asked,
                    result,
                    reserved,
                })
                .await;
        });
    }

    async fn on_loaded(&mut self, loaded: Loaded) {
        self.loading = self.loading.saturating_sub(1);
        let track = match loaded.result {
            Ok(track) => track,
            Err(why) => {
                self.bytes = self.bytes.saturating_sub(loaded.reserved);
                self.reply(
                    &loaded.asked.channel,
                    &format!("I cannot play that: {why}."),
                )
                .await;
                return;
            }
        };
        let waiting: Duration = self.queue.iter().map(|t| t.info.length).sum();
        if waiting + track.info.length > self.cfg.queue_time {
            self.bytes = self.bytes.saturating_sub(loaded.reserved);
            let text = format!(
                "The queue would be longer than {} minutes; {} was not added.",
                self.cfg.queue_time.as_secs() / 60,
                track.info.title
            );
            self.reply(&loaded.asked.channel, &text).await;
            return;
        }
        // Where to play: decided now, as when it was asked.
        if self.voice.is_none() {
            let Some(voice) = self.voice_for(&loaded.asked) else {
                self.bytes = self.bytes.saturating_sub(loaded.reserved);
                self.reply(
                    &loaded.asked.channel,
                    "Join a voice channel first, then name me there.",
                )
                .await;
                return;
            };
            self.voice = Some(voice.clone());
            self.told_mute = false;
            self.seat = Some(Seat::join(&self.handle, &voice, Mode::Speak));
        }
        if self.face.is_none() {
            self.say_face(&loaded.asked.channel).await;
        }
        self.queue.push_back(track);
        self.idle_since = None;
        if self.playing.is_none() {
            self.next_track();
        }
        self.faces.want();
    }

    // ------------------------------------------------------------ playing

    async fn on_seat(&mut self, event: SeatEvent) {
        let now = Instant::now();
        match event {
            SeatEvent::Up => {
                if let Some(p) = &mut self.playing
                    && p.held.is_none()
                {
                    p.clock.catch_up(STEP * p.n, now);
                    p.clock.resume(now);
                }
            }
            SeatEvent::Down { why } => {
                eprintln!("the call went ({why}); joining again");
                if let Some(p) = &mut self.playing {
                    p.clock.pause(now);
                }
            }
            SeatEvent::Gone { why } => {
                eprintln!("out of the call for good: {why}");
                self.last = Some(format!("out of the call ({})", brief(&why)));
                self.seat = None;
                self.leave("Stopped.").await;
            }
            SeatEvent::Keyframe => {}
        }
    }

    /// When the next frame is due, if one is.
    fn frame_due(&self) -> Option<Instant> {
        let p = self.playing.as_ref()?;
        if !self.seat.as_ref().is_some_and(Seat::ready) {
            return None;
        }
        p.clock.due(STEP * p.n)
    }

    fn send_frame(&mut self) {
        let now = Instant::now();
        let Some(p) = &mut self.playing else { return };
        let t = STEP * p.n;
        if p.clock.too_late(t, now) {
            p.clock.catch_up(t, now);
        }
        let Some(due) = p.clock.due(t) else { return };
        match p.ahead.take() {
            Taken::Item(frame) => {
                if let Some(seat) = &self.seat {
                    seat.send_voice(&frame, FRAME as u32, due);
                }
                p.n = p.n.saturating_add(1);
            }
            // The decoder is behind: try again shortly; the stamps will
            // show the gap as a pause, not as sound that is late.
            Taken::NotYet => p.clock.catch_up(t, now + Duration::from_millis(5)),
            Taken::Done => self.next_track(),
        }
    }

    /// Ends what plays and starts what is next.
    fn next_track(&mut self) {
        if let Some(p) = self.playing.take() {
            self.bytes = self.bytes.saturating_sub(p.track.file.size);
        }
        let Some(track) = self.queue.pop_front() else {
            self.idle_since = Some(Instant::now());
            self.faces.want();
            return;
        };
        let (data, name, kbit, most) = (
            track.data.clone(),
            track.file.name.clone(),
            self.cfg.kbit,
            self.cfg.max_track,
        );
        let ahead = match Ahead::start(&self.pool, "decode", AHEAD, move |feed| {
            track::play(data, &name, kbit, most, feed)
        }) {
            Ok(ahead) => ahead,
            Err(busy) => {
                eprintln!("could not start decoding: {busy}");
                self.bytes = self.bytes.saturating_sub(track.file.size);
                self.faces.want();
                return;
            }
        };
        let now = Instant::now();
        // A moment for the decoder to get ahead.
        let mut clock = Clock::new(now + Duration::from_millis(200));
        if !self.seat.as_ref().is_some_and(Seat::ready) {
            clock.pause(now);
        }
        self.playing = Some(Playing {
            track,
            ahead,
            clock,
            n: 0,
            held: None,
        });
        self.faces.want();
    }

    /// Stops, empties the queue and leaves the channel.
    async fn leave(&mut self, status: &str) {
        self.playing = None;
        self.queue.clear();
        self.bytes = 0;
        self.voice = None;
        self.idle_since = None;
        if let Some(seat) = self.seat.take() {
            tokio::spawn(seat.leave());
        }
        // The last word of this panel, edited now whatever the gate says.
        if let Some(face) = self.face.take()
            && face.seen
        {
            let panel = self.panel(Some(status));
            let content = format!("{status} Name me to play again.");
            self.faces.note(Instant::now());
            if let Err(why) = self
                .handle
                .edit_panel(&face.channel, &face.id, &content, &panel)
                .await
            {
                eprintln!("could not change the panel: {why}");
            }
        }
        self.last = None;
    }

    // ------------------------------------------------------------ the face

    async fn say_face(&mut self, channel: &str) {
        let panel = self.panel(None);
        match self
            .handle
            .say_panel(channel, &self.content(None), &panel)
            .await
        {
            Ok(id) => {
                self.face = Some(Face {
                    channel: channel.to_owned(),
                    id,
                    seen: false,
                });
                self.faces.note(Instant::now());
            }
            Err(why) => eprintln!("could not show the panel: {why}"),
        }
    }

    async fn show(&mut self) {
        if !self.faces.take(Instant::now()) {
            return;
        }
        let Some(face) = &self.face else { return };
        let (channel, id) = (face.channel.clone(), face.id.clone());
        let panel = self.panel(None);
        if let Err(why) = self
            .handle
            .edit_panel(&channel, &id, &self.content(None), &panel)
            .await
        {
            eprintln!("could not change the panel: {why}");
        }
    }

    fn content(&self, ended: Option<&str>) -> String {
        if let Some(ended) = ended {
            return ended.to_owned();
        }
        match &self.playing {
            Some(p) if p.held.is_some() => format!("Paused: {}", p.track.info.title),
            Some(p) => format!("Playing {}", p.track.info.title),
            None if self.loading > 0 => "Fetching…".to_owned(),
            None => "Nothing to play.".to_owned(),
        }
    }

    /// The panel as things stand: what plays, who added it, what is next,
    /// a status and the buttons (pressable once the server has presses).
    fn panel(&self, ended: Option<&str>) -> Panel {
        let mut rows: Vec<(String, String)> = Vec::new();
        if let (None, Some(p)) = (ended, &self.playing) {
            rows.push(("Playing".into(), p.track.info.title.clone()));
            rows.push(("Added by".into(), self.name(&p.track.by)));
        }
        if ended.is_none() {
            let next = self
                .queue
                .front()
                .map_or_else(|| "Nothing".to_owned(), |t| t.info.title.clone());
            rows.push(("Next".into(), next));
            if self.queue.len() > 1 {
                let time: Duration = self.queue.iter().map(|t| t.info.length).sum();
                rows.push((
                    "Queue".into(),
                    format!("{} tracks, {}", self.queue.len(), clock_text(time)),
                ));
            }
        }
        if let Some(last) = self.last.as_deref().and_then(|l| text::plain(l, 120)) {
            rows.push(("Last".into(), last));
        }
        let (state, status) = match (ended, &self.playing) {
            (Some(text), _) => (Status::Done, text.to_owned()),
            (None, Some(p)) if p.held.is_some() => (Status::Idle, "Paused".to_owned()),
            (None, Some(_)) if !self.seat.as_ref().is_some_and(Seat::ready) => {
                (Status::Busy, "Joining the voice channel".to_owned())
            }
            (None, Some(_)) => {
                let where_ = self
                    .voice
                    .as_deref()
                    .map(|v| self.channel_name(v))
                    .unwrap_or_default();
                (Status::Busy, format!("Playing in {where_}"))
            }
            (None, None) if self.loading > 0 => (Status::Busy, "Fetching".to_owned()),
            (None, None) => (Status::Idle, "Nothing to play".to_owned()),
        };
        let status = text::plain(&status, 120).unwrap_or_else(|| "Playing".into());
        let mut panel = Panel::new();
        if !rows.is_empty() {
            panel = panel.fields(rows);
        }
        panel = panel.status(state, status);
        // How far along: counted on by each client's clock while it plays,
        // so the panel is edited when something changes, never to move it.
        if let (None, Some(p), true) = (ended, &self.playing, self.state.server.has("progress")) {
            let of = u32::try_from(p.track.info.length.as_secs())
                .unwrap_or(u32::MAX)
                .clamp(1, 86_400);
            let at = u32::try_from(p.clock.position(Instant::now()).as_secs())
                .unwrap_or(u32::MAX)
                .min(of);
            let running = p.held.is_none() && !p.clock.paused();
            panel = panel.progress(if running {
                Progress::running(at, of, now_ms())
            } else {
                Progress::new(at, of)
            });
        }
        if ended.is_none() {
            let toggle = match &self.playing {
                Some(p) if p.held.is_some() => Button::new("play", "Play"),
                _ => Button::new("pause", "Pause"),
            };
            panel = panel.buttons([
                toggle,
                Button::new("skip", "Skip"),
                Button::danger("stop", "Stop"),
            ]);
        }
        panel
    }

    fn queue_text(&self) -> String {
        let mut out = match &self.playing {
            Some(p) => format!("Playing: {}", p.track.info.title),
            None => "Nothing plays.".to_owned(),
        };
        for (i, t) in self.queue.iter().take(10).enumerate() {
            out.push_str(&format!(
                "\n{}. {} ({}, {})",
                i + 1,
                t.info.title,
                clock_text(t.info.length),
                self.name(&t.by)
            ));
        }
        if self.queue.len() > 10 {
            out.push_str(&format!("\n… and {} more", self.queue.len() - 10));
        }
        out
    }

    fn name(&self, user: &str) -> String {
        text::plain(&self.state.name_of(user), 40).unwrap_or_else(|| "someone".into())
    }

    fn channel_name(&self, id: &str) -> String {
        self.state
            .channel(id)
            .and_then(|c| text::plain(&c.name, 48))
            .map_or_else(|| "that channel".to_owned(), |n| format!("#{n}"))
    }

    /// A plain answer, if not too many went lately.
    async fn reply(&mut self, channel: &str, text: &str) {
        self.replies.want();
        if !self.replies.take(Instant::now()) {
            return;
        }
        if let Err(why) = self.handle.say(channel, text, None).await {
            eprintln!("could not answer: {why}");
        }
    }
}

/// The file in `files` that `name` means: the one so named (case aside),
/// else the only one whose name holds it.
fn pick(files: &[File], name: &str) -> Result<File, String> {
    let want = name.to_lowercase();
    if let Some(f) = files.iter().find(|f| f.name.to_lowercase() == want) {
        return Ok(f.clone());
    }
    let near: Vec<&File> = files
        .iter()
        .filter(|f| f.name.to_lowercase().contains(&want))
        .collect();
    let shown = text::plain(name, 60).unwrap_or_default();
    match near.as_slice() {
        [one] => Ok((*one).clone()),
        [] => Err(format!("This channel has no file called \"{shown}\".")),
        _ => Err(format!(
            "More than one file here is called something like \"{shown}\"; say which."
        )),
    }
}

/// Now, in unix milliseconds, as a panel's `since` is written.
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// `m:ss`, or `h:mm:ss`.
fn clock_text(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn brief(why: &str) -> String {
    why.chars().take(60).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(name: &str) -> File {
        File {
            hash: "a".repeat(64),
            name: name.into(),
            size: 1,
            mime: "audio/ogg".into(),
        }
    }

    #[test]
    fn a_name_picks_one_file_or_says_why_not() {
        let files = [f("Holiday mix.ogg"), f("holiday.flac"), f("Rain.mp3")];
        assert_eq!(pick(&files, "rain").unwrap().name, "Rain.mp3");
        assert_eq!(pick(&files, "HOLIDAY.FLAC").unwrap().name, "holiday.flac");
        assert!(pick(&files, "holiday").is_err());
        assert!(pick(&files, "snow").is_err());
    }

    #[test]
    fn times_read_as_clocks() {
        assert_eq!(clock_text(Duration::from_secs(65)), "1:05");
        assert_eq!(clock_text(Duration::from_secs(3725)), "1:02:05");
    }
}
