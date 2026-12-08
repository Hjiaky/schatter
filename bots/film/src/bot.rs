//! The film bot on one connection: what people ask of it, the film it
//! fetches and shows, its panel, and the loop that sends each picture and
//! each 20 ms of sound when it is due.
//!
//! Words naming the bot, a press of its panel and (later) a command all end
//! in an [`Action`]; [`Bot::act`] decides whether that person may.

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use schatter_bot_media::ahead::{Pool, Taken};
use schatter_bot_media::clock::Clock;
use schatter_bot_media::files::{self, Fetch, File};
use schatter_bot_media::limits::{EditGate, video_kbit};
use schatter_bot_media::opus::FRAME;
use schatter_bot_media::seat::{Mode, Seat, SeatEvent};
use schatter_bot_media::text;
use schatter_core::command::{Command as Declared, Kind, Run};
use schatter_core::panel::{Button, Progress, Status};
use schatter_core::press::Pressed;
use schatter_core::voice::VideoCodec;
use schatter_core::wire::{ChannelKind, Frame, Message, Request};
use schatter_core::{Event, Handle, Panel, Session, State};
use tokio::sync::{mpsc, watch};

use crate::decode::{self, Film, Shape};
use crate::words::{self, Command};

const STEP: Duration = Duration::from_millis(20);
/// How far "Back 30 s" and "On 30 s" go.
const JUMP: Duration = Duration::from_secs(30);
/// Pieces a film is fetched in.
const PIECE: usize = 4 << 20;
/// The moment decoders get to run ahead before a film (or a jump) starts.
const PREROLL: Duration = Duration::from_millis(400);
const LOOKUP_WITHIN: Duration = Duration::from_secs(10);

/// Whether this process has declared its commands.
static DECLARED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The commands the bot declares (feature `commands`): each ends in the
/// same [`Action`] as a press or words after its name. A command carries
/// no place in the film either: back and on are thirty seconds.
pub fn commands() -> Vec<Declared> {
    vec![
        Declared::new(
            "play",
            "Show a film of this channel, or play on after a pause",
        )
        .arg("file", Kind::Text, false),
        Declared::new("pause", "Pause for everyone in the call"),
        Declared::new("back", "Thirty seconds back"),
        Declared::new("on", "Thirty seconds on"),
        Declared::new("stop", "Stop and leave the call"),
    ]
}

/// What the operator allows (see `README.md`).
#[derive(Debug, Clone)]
pub struct Config {
    pub server: String,
    pub max_file: u64,
    pub cache: PathBuf,
    pub ffmpeg: PathBuf,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub kbit: u32,
    pub idle: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub who: String,
    pub channel: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Show(Want),
    Play,
    Pause,
    Back,
    On,
    Stop,
    Help,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Want {
    File(File),
    Named(String),
}

/// A film on disk, checked.
struct Reel {
    path: PathBuf,
    title: String,
    length: Option<Duration>,
    by: String,
}

impl Drop for Reel {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

struct Showing {
    reel: Reel,
    film: Option<Film>,
    clock: Clock,
    /// Where in the film the decoders were started.
    from: Duration,
    /// Pictures and frames of sound taken since then.
    pictures: u64,
    frames: u64,
    /// Not before this, after a picture that was not ready.
    picture_retry: Option<Instant>,
    video_done: bool,
    audio_done: bool,
    held: Option<String>,
    finished: bool,
}

struct Face {
    channel: String,
    id: String,
    seen: bool,
}

struct Fetching {
    title: String,
    asked: Asked,
    done: watch::Receiver<u64>,
    size: u64,
}

struct Loaded {
    asked: Asked,
    result: Result<Reel, String>,
}

pub struct Bot {
    handle: Handle,
    me: String,
    state: State,
    cfg: Config,
    shape: Shape,
    voice: Option<String>,
    seat: Option<Seat>,
    showing: Option<Showing>,
    fetching: Option<Fetching>,
    face: Option<Face>,
    faces: EditGate,
    replies: EditGate,
    last: Option<String>,
    idle_since: Option<Instant>,
    pool: Pool,
    loaded_tx: mpsc::Sender<Loaded>,
    loaded_rx: mpsc::Receiver<Loaded>,
    lookup: Option<(Asked, String, Instant)>,
    told_mute: bool,
    films: u64,
    /// Whether it was marked a bot (and so has declared its commands).
    marked: bool,
}

async fn until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at.into()).await,
        None => std::future::pending().await,
    }
}

impl Bot {
    pub fn new(handle: Handle, state: State, cfg: Config) -> Self {
        let (loaded_tx, loaded_rx) = mpsc::channel(2);
        let shape = Shape {
            width: cfg.width,
            height: cfg.height,
            fps: cfg.fps,
            kbit: video_kbit(cfg.kbit, state.server.limits.screen_mbit),
        };
        if shape.kbit < cfg.kbit {
            eprintln!(
                "the server passes on {} Mbit/s of a share: sending the picture at {} kbit/s",
                state.server.limits.screen_mbit, shape.kbit
            );
        }
        Self {
            me: state.me.id.clone(),
            handle,
            state,
            cfg,
            shape,
            voice: None,
            seat: None,
            showing: None,
            fetching: None,
            face: None,
            faces: EditGate::new(Duration::from_secs(2), 3000),
            replies: EditGate::new(Duration::from_millis(500), 2000),
            last: None,
            idle_since: None,
            // Two threads a film, and the two of one that winds down.
            pool: Pool::new(4),
            loaded_tx,
            loaded_rx,
            lookup: None,
            told_mute: false,
            films: 0,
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

    /// The action a command asks for.
    fn command(&self, run: &Run) -> Action {
        match run.name.as_str() {
            "play" => match run.text("file") {
                Some(name) => Action::Show(Want::Named(name.chars().take(255).collect())),
                None if self.showing.as_ref().is_some_and(|s| s.held.is_some()) => Action::Play,
                None => Action::Help,
            },
            "pause" => Action::Pause,
            "back" => Action::Back,
            "on" => Action::On,
            "stop" => Action::Stop,
            _ => Action::Help,
        }
    }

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
                .filter(|_| self.seat.is_some() && self.fetching.is_none())
                .map(|t| t + self.cfg.idle);
            let lookup_due = self.lookup.as_ref().map(|l| l.2 + LOOKUP_WITHIN);
            let fetched = async {
                match &mut self.fetching {
                    Some(f) => f.done.changed().await.is_ok(),
                    None => std::future::pending().await,
                }
            };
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
                more = fetched => if more { self.faces.want() },
                _ = until(frame_due) => self.send_due(),
                _ = until(face_due) => self.show().await,
                _ = until(idle_due) => self.leave("Finished.").await,
                _ = until(lookup_due) => {
                    if let Some((asked, _, _)) = self.lookup.take() {
                        self.reply(&asked.channel, "The server did not list this channel's files.").await;
                    }
                }
            }
        }
        self.showing = None;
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
                    "back" => Action::Back,
                    "on" => Action::On,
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
                if let Some((asked, name, _)) = self
                    .lookup
                    .take_if(|(asked, _, _)| asked.channel == *channel)
                {
                    let files: Vec<File> = entries.iter().filter_map(files::listed).collect();
                    match pick(&files, &name) {
                        Ok(file) => self.fetch(asked, file).await,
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
                    let channel = face.channel.clone();
                    let where_ = self.channel_name(state.channel.as_deref().unwrap_or(""));
                    self.reply(
                        &channel,
                        &format!(
                            "I may not show anything in {where_}: an admin has to let me \
                             (`speak` and `share`)."
                        ),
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

    fn understand(&self, m: &Message) -> Action {
        if let Some(file) = files::attached(m.meta.as_deref()).into_iter().next() {
            return Action::Show(Want::File(file));
        }
        match words::read(&m.content, &self.state.me.name) {
            Command::Play(Some(name)) => Action::Show(Want::Named(name)),
            Command::Play(None) if self.showing.as_ref().is_some_and(|s| s.held.is_some()) => {
                Action::Play
            }
            Command::Play(None) => Action::Help,
            Command::Pause => Action::Pause,
            Command::Back => Action::Back,
            Command::On => Action::On,
            Command::Stop => Action::Stop,
            Command::Help => Action::Help,
        }
    }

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

    /// In the call and able to speak there (§11, open decision 7).
    fn may(&self, who: &str, voice: &str) -> bool {
        self.state
            .voices_in(voice)
            .any(|v| v.user == who && !v.listen_only && !v.gagged)
    }

    pub async fn act(&mut self, asked: Asked, action: Action) {
        if action == Action::Help {
            let name = self.state.me.name.clone();
            let text = format!(
                "Attach a film (MP4 or WebM) and name me (@{name}) to show it in the voice \
                 channel you are in, or name one of this channel's files: \"@{name} play \
                 film.mp4\". Then \"@{name} pause\", \"play\", \"back\", \"on\" (30 s) and \
                 \"stop\", or the buttons of my panel."
            );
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
        let who = self.name(&asked.who);
        let now = Instant::now();
        match action {
            Action::Show(want) => {
                let may_show = self.state.channel(&voice).is_some_and(|c| {
                    c.can.iter().any(|p| p == "speak") && c.can.iter().any(|p| p == "share")
                });
                if !may_show {
                    let where_ = self.channel_name(&voice);
                    self.reply(
                        &asked.channel,
                        &format!(
                            "I may not show anything in {where_}: an admin has to let me \
                             (`speak` and `share`)."
                        ),
                    )
                    .await;
                    return;
                }
                match want {
                    Want::File(file) => self.fetch(asked, file).await,
                    Want::Named(name) => {
                        if self.lookup.is_some() {
                            self.reply(&asked.channel, "Too much at once; try again in a moment.")
                                .await;
                            return;
                        }
                        let channel = asked.channel.clone();
                        self.lookup = Some((asked, name, now));
                        let _ = self.handle.request(Request::FilesList { channel }).await;
                    }
                }
            }
            Action::Play => {
                if let Some(s) = &mut self.showing
                    && s.held.is_some()
                {
                    s.held = None;
                    s.clock.resume(now);
                    self.last = Some(format!("{who} played on"));
                    self.faces.want();
                }
            }
            Action::Pause => {
                if let Some(s) = &mut self.showing
                    && s.held.is_none()
                    && !s.finished
                {
                    s.held = Some(who.clone());
                    s.clock.pause(now);
                    self.last = Some(format!("{who} paused"));
                    self.faces.want();
                }
            }
            Action::Back | Action::On => {
                let Some(s) = &self.showing else { return };
                let at = s.clock.position(now);
                let to = if action == Action::Back {
                    at.saturating_sub(JUMP)
                } else {
                    at + JUMP
                };
                let to = match s.reel.length {
                    Some(length) => to.min(length.saturating_sub(Duration::from_secs(1))),
                    None => to,
                };
                let word = if action == Action::Back {
                    "went back"
                } else {
                    "went on"
                };
                self.last = Some(format!("{who} {word} 30 s"));
                self.seek(to).await;
            }
            Action::Stop => {
                self.last = Some(format!("{who} stopped"));
                self.leave("Stopped.").await;
            }
            Action::Help => {}
        }
    }

    // ------------------------------------------------------------ files

    async fn fetch(&mut self, asked: Asked, file: File) {
        let title = text::title_of_name(&file.name, 100);
        if let Some(f) = &self.fetching {
            let text = format!("I am fetching {} still; try again when it plays.", f.title);
            self.reply(&asked.channel, &text).await;
            return;
        }
        if file.size > self.cfg.max_file {
            let refused = files::Refused::TooLarge {
                size: file.size,
                most: self.cfg.max_file,
            };
            self.reply(&asked.channel, &format!("{title}: {refused}."))
                .await;
            return;
        }
        self.films += 1;
        let path = self
            .cfg
            .cache
            .join(format!("film-{}-{}.part", std::process::id(), self.films));
        let fetch = Fetch {
            server: self.cfg.server.clone(),
            file_key: self.state.file_key.clone(),
            most: self.cfg.max_file,
            // A megabyte a second at the least, and a minute besides.
            within: Duration::from_secs(60 + file.size / (1 << 20)),
            types: files::FILM,
            extra_roots: Vec::new(),
        };
        let (done_tx, done) = watch::channel(0u64);
        self.fetching = Some(Fetching {
            title: title.clone(),
            asked: asked.clone(),
            done,
            size: file.size,
        });
        if self.face.is_none() {
            self.say_face(&asked.channel).await;
        }
        self.faces.want();
        let tx = self.loaded_tx.clone();
        let ffprobe = decode::ffprobe_beside(&self.cfg.ffmpeg);
        tokio::spawn(async move {
            let saved = fetch
                .save(&file, &path, PIECE, |n| {
                    let _ = done_tx.send(n);
                })
                .await;
            let result = match saved {
                Ok(()) => {
                    let length = decode::length(&ffprobe, &path).await;
                    Ok(Reel {
                        path,
                        title,
                        length,
                        by: asked.who.clone(),
                    })
                }
                Err(why) => Err(why.to_string()),
            };
            let _ = tx.send(Loaded { asked, result }).await;
        });
    }

    async fn on_loaded(&mut self, loaded: Loaded) {
        self.fetching = None;
        let reel = match loaded.result {
            Ok(reel) => reel,
            Err(why) => {
                self.faces.want();
                self.reply(
                    &loaded.asked.channel,
                    &format!("I cannot show that: {why}."),
                )
                .await;
                return;
            }
        };
        if self.voice.is_none() {
            let Some(voice) = self.voice_for(&loaded.asked) else {
                self.reply(
                    &loaded.asked.channel,
                    "Join a voice channel first, then name me there.",
                )
                .await;
                return;
            };
            self.voice = Some(voice.clone());
            self.told_mute = false;
            self.seat = Some(Seat::join(
                &self.handle,
                &voice,
                Mode::Share {
                    audio: true,
                    codecs: vec![VideoCodec::H264],
                },
            ));
        }
        let now = Instant::now();
        let mut clock = Clock::new(now + PREROLL);
        if !self.seat.as_ref().is_some_and(Seat::ready) {
            clock.pause(now);
        }
        // The film before goes with its file.
        self.showing = Some(Showing {
            reel,
            film: None,
            clock,
            from: Duration::ZERO,
            pictures: 0,
            frames: 0,
            picture_retry: None,
            video_done: false,
            audio_done: false,
            held: None,
            finished: false,
        });
        self.idle_since = None;
        self.start_decoding(Duration::ZERO).await;
        self.faces.want();
    }

    /// (Re)starts the decoders at `from`.
    async fn start_decoding(&mut self, from: Duration) {
        let Some(s) = &mut self.showing else { return };
        // The old processes go first, so that a jump costs no more threads.
        s.film = None;
        match decode::start(&self.pool, &self.cfg.ffmpeg, &s.reel.path, from, self.shape) {
            Ok(film) => {
                film.keyframe.store(true, Ordering::Release);
                s.film = Some(film);
                s.from = from;
                s.pictures = 0;
                s.frames = 0;
                s.picture_retry = None;
                s.video_done = false;
                s.audio_done = false;
                s.finished = false;
            }
            Err(why) => {
                eprintln!("could not decode: {why}");
                let channel = self.face.as_ref().map(|f| f.channel.clone());
                if let Some(channel) = channel {
                    self.reply(&channel, &format!("I cannot show that: {why}."))
                        .await;
                }
                self.showing = None;
                self.idle_since = Some(Instant::now());
            }
        }
    }

    async fn seek(&mut self, to: Duration) {
        let now = Instant::now();
        if let Some(s) = &mut self.showing {
            s.clock.seek(to, now + PREROLL);
        }
        self.start_decoding(to).await;
        self.faces.want();
    }

    // ------------------------------------------------------------ showing

    async fn on_seat(&mut self, event: SeatEvent) {
        let now = Instant::now();
        match event {
            SeatEvent::Up => {
                if let Some(s) = &mut self.showing {
                    if let Some(film) = &s.film {
                        film.keyframe.store(true, Ordering::Release);
                    }
                    if s.held.is_none() {
                        let at = s.clock.position(now);
                        s.clock.catch_up(at, now);
                        s.clock.resume(now);
                    }
                }
                self.faces.want();
            }
            SeatEvent::Down { why } => {
                eprintln!("the call went ({why}); joining again");
                if let Some(s) = &mut self.showing {
                    s.clock.pause(now);
                }
                self.faces.want();
            }
            SeatEvent::Gone { why } => {
                eprintln!("out of the call for good: {why}");
                self.last = Some(format!(
                    "out of the call ({})",
                    why.chars().take(60).collect::<String>()
                ));
                self.seat = None;
                self.leave("Stopped.").await;
            }
            SeatEvent::Keyframe => {
                if let Some(film) = self.showing.as_ref().and_then(|s| s.film.as_ref()) {
                    film.keyframe.store(true, Ordering::Release);
                }
            }
        }
    }

    fn picture_time(&self, s: &Showing) -> Duration {
        s.from + Duration::from_secs_f64(s.pictures as f64 / f64::from(self.shape.fps.max(1)))
    }

    fn frame_due(&self) -> Option<Instant> {
        let s = self.showing.as_ref()?;
        if s.finished || s.film.is_none() || !self.seat.as_ref().is_some_and(Seat::ready) {
            return None;
        }
        let picture = (!s.video_done)
            .then(|| s.clock.due(self.picture_time(s)))
            .flatten()
            .map(|due| s.picture_retry.map_or(due, |r| r.max(due)));
        let sound = (!s.audio_done)
            .then(|| {
                s.clock
                    .due(s.from + STEP * u32::try_from(s.frames).unwrap_or(u32::MAX))
            })
            .flatten();
        match (picture, sound) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Sends whatever is due now: the sound leads, the pictures follow it.
    fn send_due(&mut self) {
        let now = Instant::now();
        let fps = self.shape.fps.max(1);
        let Some(seat) = &self.seat else { return };
        let Some(s) = &mut self.showing else { return };
        let Some(film) = &s.film else { return };
        // Sound.
        let sound_at = s.from + STEP * u32::try_from(s.frames).unwrap_or(u32::MAX);
        if !s.audio_done && s.clock.due(sound_at).is_some_and(|d| d <= now) {
            if s.clock.too_late(sound_at, now) {
                s.clock.catch_up(sound_at, now);
            }
            match film.audio.take() {
                Taken::Item(frame) => {
                    if let Some(due) = s.clock.due(sound_at) {
                        seat.send_screen_audio(&frame, FRAME as u32, due);
                    }
                    s.frames += 1;
                }
                // Behind: wait a moment, and let the stamps show the gap.
                Taken::NotYet => s.clock.catch_up(sound_at, now + Duration::from_millis(5)),
                Taken::Done => s.audio_done = true,
            }
        }
        // Pictures, as many as are due (late ones go out late, never
        // dropped: a picture left out breaks the ones after it).
        loop {
            let at = s.from + Duration::from_secs_f64(s.pictures as f64 / f64::from(fps));
            if s.video_done || !s.clock.due(at).is_some_and(|d| d <= now) {
                break;
            }
            if s.picture_retry.is_some_and(|r| r > now) {
                break;
            }
            match film.video.take() {
                Taken::Item(picture) => {
                    seat.send_screen_video(VideoCodec::H264, &picture.data);
                    s.pictures = picture.index + 1;
                    s.picture_retry = None;
                }
                Taken::NotYet => {
                    s.picture_retry = Some(now + Duration::from_millis(5));
                    break;
                }
                Taken::Done => s.video_done = true,
            }
        }
        if s.video_done && s.audio_done && !s.finished {
            s.finished = true;
            s.film = None;
            self.idle_since = Some(now);
            self.last = None;
            self.faces.want();
        }
    }

    async fn leave(&mut self, status: &str) {
        self.showing = None;
        self.voice = None;
        self.idle_since = None;
        if let Some(seat) = self.seat.take() {
            tokio::spawn(seat.leave());
        }
        if let Some(face) = self.face.take()
            && face.seen
        {
            let panel = self.panel(Some(status));
            self.faces.note(Instant::now());
            let content = format!("{status} Name me to show another film.");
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
            .say_panel(channel, &self.content(), &panel)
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
            .edit_panel(&channel, &id, &self.content(), &panel)
            .await
        {
            eprintln!("could not change the panel: {why}");
        }
    }

    fn content(&self) -> String {
        match (&self.showing, &self.fetching) {
            (_, Some(f)) => format!("Fetching {}", f.title),
            (Some(s), None) if s.finished => format!("{} is over.", s.reel.title),
            (Some(s), None) if s.held.is_some() => format!("Paused: {}", s.reel.title),
            (Some(s), None) => format!("Showing {}", s.reel.title),
            (None, None) => "Nothing to show.".to_owned(),
        }
    }

    fn panel(&self, ended: Option<&str>) -> Panel {
        let mut rows: Vec<(String, String)> = Vec::new();
        if let (None, Some(s)) = (ended, &self.showing) {
            rows.push(("Showing".into(), s.reel.title.clone()));
            rows.push(("Added by".into(), self.name(&s.reel.by)));
        }
        if let (None, Some(f)) = (ended, &self.fetching) {
            rows.push(("Next".into(), f.title.clone()));
            rows.push(("Added by".into(), self.name(&f.asked.who)));
        }
        if let Some(last) = self.last.as_deref().and_then(|l| text::plain(l, 120)) {
            rows.push(("Last".into(), last));
        }
        let ready = self.seat.as_ref().is_some_and(Seat::ready);
        let (state, status) = match (ended, &self.fetching, &self.showing) {
            (Some(text), _, _) => (Status::Done, text.to_owned()),
            (None, Some(f), None) => {
                let done = *f.done.borrow();
                let percent = done.saturating_mul(100) / f.size.max(1);
                (Status::Busy, format!("Fetching, {percent} %"))
            }
            (None, _, Some(s)) if s.finished => (Status::Done, "Finished".to_owned()),
            (None, _, Some(s)) if s.held.is_some() => (Status::Idle, "Paused".to_owned()),
            (None, _, Some(_)) if !ready => (Status::Busy, "Joining the voice channel".to_owned()),
            (None, _, Some(_)) => {
                let where_ = self
                    .voice
                    .as_deref()
                    .map(|v| self.channel_name(v))
                    .unwrap_or_default();
                (Status::Busy, format!("Showing in {where_}"))
            }
            (None, None, None) => (Status::Idle, "Nothing to show".to_owned()),
        };
        let status = text::plain(&status, 120).unwrap_or_else(|| "Showing".into());
        let mut panel = Panel::new();
        if !rows.is_empty() {
            panel = panel.fields(rows);
        }
        panel = panel.status(state, status);
        if let (None, Some(s), true) = (ended, &self.showing, self.state.server.has("progress"))
            && let Some(length) = s.reel.length
        {
            let of = u32::try_from(length.as_secs())
                .unwrap_or(u32::MAX)
                .clamp(1, 86_400);
            let at = u32::try_from(s.clock.position(Instant::now()).as_secs())
                .unwrap_or(u32::MAX)
                .min(of);
            let running = s.held.is_none() && !s.clock.paused() && !s.finished && ready;
            panel = panel.progress(if running {
                Progress::running(at, of, now_ms())
            } else {
                Progress::new(if s.finished { of } else { at }, of)
            });
        }
        if ended.is_none() && self.showing.as_ref().is_some_and(|s| !s.finished) {
            let toggle = match &self.showing {
                Some(s) if s.held.is_some() => Button::new("play", "Play"),
                _ => Button::new("pause", "Pause"),
            };
            panel = panel.buttons([
                toggle,
                Button::new("back", "Back 30 s"),
                Button::new("on", "On 30 s"),
                Button::danger("stop", "Stop"),
            ]);
        } else if ended.is_none() && (self.showing.is_some() || self.fetching.is_some()) {
            panel = panel.buttons([Button::danger("stop", "Stop")]);
        }
        panel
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

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}
