//! The voice call: what is asked of it, what it says, and the doors for
//! sound and pictures, which do not go through JSON.
//!
//! The recorder and the player are Android's, which has the phone's own
//! echo canceller and knows where sound goes. They hand over and fetch
//! 48 kHz samples ([`Sound`]); everything between is here: gate, Opus, the
//! call of the core, the jitter queues and the mixer. The pictures of a
//! watched screen go to Kotlin as encoded frames for the phone's decoder.
//!
//! Three parts:
//!
//! - [`Sound`] is shared with the phone's threads for sound and pictures.
//!   Nothing in it waits: a lock that is taken means the 20 ms are dropped.
//! - [`Media`] is a task of its own for each call. It moves sound and
//!   pictures and decides nothing, so that neither a slow Kotlin nor a
//!   server that stops reading is ever heard.
//! - [`Voice`], on the worker, holds what is wanted (which channel, muted,
//!   whose screens) and makes calls until that is so.
//!
//! The server is not trusted: what it sends has an end everywhere, and the
//! worst it can do is end the call.

mod media;
mod sound;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use schatter_core::layers::{Choice, Sizes, Why};
use schatter_core::lifeline::{self, Lifeline, OwnCalls};
use schatter_core::voice::{Call, Mark, VideoCodec};
use schatter_core::wire::{Frame, Ready, Request, Video};
use schatter_core::{Error, Handle};
use schatter_gate::{MAX_THRESHOLD_DB, MIN_THRESHOLD_DB, Mode, Settings};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::engine::{self, Out, Worker, until};
use media::{Media, Order, Told};
use sound::Shared;
pub use sound::{Picture, Sound};

/// Samples in 20 ms of one channel at 48 kHz: what is handed over at once.
pub const FRAME: usize = 960;

#[derive(Debug, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Cmd {
    Join {
        server: String,
        channel: String,
        #[serde(default)]
        muted: bool,
    },
    Leave,
    Mute {
        on: bool,
    },
    /// Hears nobody, and says nothing.
    Deafen {
        on: bool,
    },
    /// Watches someone's screen, or stops; or, if the name begins with
    /// `camera:` ([`camera`]), their camera.
    Watch {
        user: String,
        on: bool,
    },
    /// How loud someone is: 1 as they are, 2 at most; `screen` for the
    /// sound of what they share.
    Volume {
        user: String,
        #[serde(default)]
        screen: bool,
        gain: f32,
    },
    /// What of the microphone is sent (`native/crates/gate`).
    Gate {
        /// `open` or `voice`, or `push` for push to talk.
        mode: String,
        /// Noise is taken out.
        suppress: bool,
        /// How loud a voice has to be, in dBFS as in the web client's
        /// settings: -70 (anything) to -10.
        threshold: f32,
        /// How long it stays open after the voice, in milliseconds.
        #[serde(default)]
        hold: Option<u16>,
        /// A quiet voice is raised; it is unless this says no.
        #[serde(default)]
        level: Option<bool>,
    },
    /// Push to talk: held.
    Talk {
        on: bool,
    },
    /// A picture of a watched screen could not be decoded.
    Keyframe {
        user: String,
    },
    /// In which size what is watched is to come: `auto`, `large` or `small`.
    Size {
        user: String,
        choice: String,
    },
    /// How many of the phone's pixels high it is drawn.
    Placed {
        user: String,
        height: f32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Idle,
    Connecting,
    Connected,
    Reconnecting,
}

#[derive(Debug, Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Update {
    /// The call as it is now; told whenever any of it changes. The app
    /// records and plays while it is not `idle`.
    Call {
        status: Status,
        server: String,
        channel: String,
        muted: bool,
        deafened: bool,
        /// Whose screens are watched, and whose cameras ([`camera`]).
        watching: Vec<String>,
        /// Why it ended, a key of `client/src/locales`; `voice.closed.gaveUp`
        /// takes the server's name as `server`.
        #[serde(skip_serializing_if = "Option::is_none")]
        why: Option<&'static str>,
        /// What the server said when it refused, to be shown in place of
        /// `why`: its own words, cut short.
        #[serde(skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    /// A picture of someone whose camera is on, sent to everyone in the call
    /// every half minute: a JPEG in base64, of a size the core checked.
    Still { user: String, data: String },
    /// In which size something watched comes: whether there are several to
    /// choose from, what was chosen, and, where it is smaller than there is
    /// room for, whose doing that is: `line` (this phone's) or `sender`.
    Size {
        user: String,
        several: bool,
        choice: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        why: Option<&'static str>,
    },
    /// Who is speaking, one's own id included; five times a second at most
    /// and only when it changed.
    Speaking { users: Vec<String> },
    /// How the connection does, once a second: there and back in
    /// milliseconds, and what is lost of 1.
    Link {
        rtt: Option<f32>,
        loss_up: Option<f32>,
        loss_down: Option<f32>,
    },
}

/// How often a call that broke is made again by itself before it is given
/// up on, and how long one has to hold for the count to start over.
const TRIES: u32 = 5;
const HELD: Duration = Duration::from_secs(30);
/// What may wait to be sent to a server that does not read.
const WAITING: usize = 64;
/// How long one of these may take before the next has its turn.
const SEND_WITHIN: Duration = Duration::from_secs(10);
/// How long a join waits for the answer to one before it that is not
/// wanted any more, on a server without the feature `call`: there nothing
/// in a refusal says which join it is of.
const ANSWER_WITHIN: Duration = Duration::from_secs(1);
/// Signalling that may wait for the call, and that may come before the call
/// is there to take it.
const SIGNALS: usize = 64;
const EARLY: usize = 8;
/// How often it is looked at whether the call is still up (`Lifeline`).
const LIFE_EVERY: Duration = Duration::from_secs(5);
/// The longest description of a session passed on, as the core takes it.
const MAX_SDP: usize = 512 * 1024;
/// The most screens and cameras watched at once.
const MAX_WATCHED: usize = 16;
/// Stills that wait to be handed over: one for each person at most.
const STILLS: usize = 64;
/// How much is shown of what a server says, in characters.
const MAX_DETAIL: usize = 200;

/// What someone's camera is known by among what is watched, beside their
/// screen, which goes by their id alone.
pub(crate) fn camera(user: &str) -> String {
    format!("{CAMERA}{user}")
}

const CAMERA: &str = "camera:";

/// The call's side of the worker: what is wanted, and what there is of it.
pub(crate) struct Voice {
    out: Out,
    shared: Arc<Shared>,
    sound: Sound,
    /// The server and channel the person wants to be in.
    wanted: Option<(String, String)>,
    /// The call for that was up before: it is being made again.
    again: bool,
    tries: u32,
    /// How long ago the call was last known to be up, when to look next,
    /// and what servers were told of the calls joined here.
    life: Lifeline,
    life_at: tokio::time::Instant,
    calls: OwnCalls,
    call: Option<InCall>,
    /// Counts the calls, to tell their news apart.
    number: u64,
    /// When what is wanted is joined, if not at once.
    join_at: Option<tokio::time::Instant>,
    /// What goes to each server about voice, in the order it was asked for.
    lines: BTreeMap<String, Line>,
    /// Signalling that came before the join's own task said it was done.
    early: Vec<Frame>,

    muted: bool,
    /// As it was before being deafened, which mutes as well.
    muted_before: bool,
    deafened: bool,
    /// Nothing this person sends is passed on: a moderator muted them, or
    /// the channel lets them only listen.
    silenced: bool,
    push: bool,
    talk: bool,
    watching: BTreeSet<String>,
    /// In which size each of them comes.
    sizes: Sizes,
    /// The server said something of a size.
    resized: bool,
    /// Screens to watch again once a call that broke is back.
    rewatch: BTreeSet<String>,
    /// Somebody is told to be speaking.
    spoke: bool,

    /// The state of the voice channels changed: to be looked at.
    look: bool,
    /// The server refused the join, in these words.
    refused: Option<String>,
    /// The server ended the call that is about to be made anew, because
    /// somebody decided it: why, as it says it.
    ended: Option<String>,
    /// The newest stills of the call's server that were not looked at yet.
    stills: BTreeMap<String, String>,

    told_tx: mpsc::Sender<(u64, Told)>,
    told_rx: mpsc::Receiver<(u64, Told)>,
    joined_tx: mpsc::UnboundedSender<Joined>,
    joined_rx: mpsc::UnboundedReceiver<Joined>,
}

/// A call whose join was sent.
struct InCall {
    number: u64,
    mark: Mark,
    server: String,
    /// Dropped, it ends the task.
    orders: mpsc::UnboundedSender<Order>,
    signals: mpsc::Sender<Frame>,
    media: JoinHandle<Call>,
    /// The server answered the join.
    answered: bool,
    connected: Option<Instant>,
}

/// What goes to one server about voice, one after the other: a leaving that
/// takes its time still comes before the join asked after it.
struct Line {
    ops: mpsc::Sender<Op>,
    /// Which connection to the server this is.
    epoch: u64,
    /// A join is on its way and its call not here yet.
    joining: bool,
    /// The server has not answered the last join.
    unanswered: bool,
}

enum Op {
    Join {
        handle: Handle,
        server: String,
        channel: String,
        epoch: u64,
    },
    Ask(Handle, Request),
    /// Leaves a call whose task was told to end.
    Leave(JoinHandle<Call>),
    /// Leaves a call nobody wants any more.
    Drop(Call),
}

/// What became of a join.
pub(crate) struct Joined {
    server: String,
    channel: String,
    epoch: u64,
    call: Result<Call, Error>,
}

/// What the call tells the worker.
pub(crate) enum Event {
    Told(u64, Told),
    Joined(Box<Joined>),
    /// It is time to join what is wanted.
    Join,
    /// It is time to look whether the call is still up.
    Life,
    Look,
    Refused(String),
    /// Somebody ended the call that was to be made anew.
    Ended(String),
    /// A still of someone.
    Still(String, String),
    /// The server said something of a size.
    Sizes,
}

/// Sends what is asked of one server.
async fn send_in_turn(mut ops: mpsc::Receiver<Op>, joined: mpsc::UnboundedSender<Joined>) {
    // What this phone can show: every one decodes both, H.264 with its own
    // hardware.
    const SHOWS: [VideoCodec; 2] = [VideoCodec::H264, VideoCodec::Vp8];
    while let Some(op) = ops.recv().await {
        match op {
            Op::Join {
                handle,
                server,
                channel,
                epoch,
            } => {
                let join = Call::join_with_video(&handle, &channel, &SHOWS);
                let call = tokio::time::timeout(SEND_WITHIN, join)
                    .await
                    .unwrap_or(Err(Error::Timeout("voice")));
                let _ = joined.send(Joined {
                    server,
                    channel,
                    epoch,
                    call,
                });
            }
            Op::Ask(handle, request) => {
                let _ = tokio::time::timeout(SEND_WITHIN, handle.request(request)).await;
            }
            Op::Leave(media) => {
                if let Ok(call) = media.await {
                    call.leave().await;
                }
            }
            Op::Drop(call) => call.leave().await,
        }
    }
}

impl Voice {
    pub(crate) fn new(out: Out, sound: Sound) -> Self {
        let (told_tx, told_rx) = mpsc::channel(32);
        let (joined_tx, joined_rx) = mpsc::unbounded_channel();
        Self {
            out,
            shared: sound.shared.clone(),
            sound,
            wanted: None,
            again: false,
            tries: 0,
            life: Lifeline::new(lifeline::now()),
            life_at: tokio::time::Instant::now(),
            calls: OwnCalls::default(),
            call: None,
            number: 0,
            join_at: None,
            lines: BTreeMap::new(),
            early: Vec::new(),
            muted: false,
            muted_before: false,
            deafened: false,
            silenced: false,
            push: false,
            talk: false,
            watching: BTreeSet::new(),
            sizes: Sizes::default(),
            resized: false,
            rewatch: BTreeSet::new(),
            spoke: false,
            look: false,
            refused: None,
            ended: None,
            stills: BTreeMap::new(),
            told_tx,
            told_rx,
            joined_tx,
            joined_rx,
        }
    }

    /// Whether a frame was the call's.
    pub(crate) fn signal(&mut self, server: &str, frame: &Frame) -> bool {
        let here = self.wanted.as_ref().is_some_and(|(s, _)| s == server);
        if here
            && let Frame::VoiceClosed { reason, call } = frame
            && self.ended_before(server, reason, call.as_deref())
        {
            self.ended = Some(reason.clone());
            return true;
        }
        match frame {
            Frame::VoiceAnswer { .. } | Frame::VoiceOffer { .. } | Frame::VoiceClosed { .. } => {
                let Some(line) = self.lines.get_mut(server) else {
                    return true;
                };
                if !matches!(frame, Frame::VoiceOffer { .. }) {
                    line.unanswered = false;
                }
                if line.joining {
                    if self.early.len() < EARLY && short(frame) {
                        self.early.push(frame.clone());
                    }
                } else if self.call.as_ref().is_some_and(|c| c.server == server) {
                    self.pass_on(frame);
                } else if here && self.join_at.is_some() {
                    // The answer to a join that was given up: the next one
                    // waited for it.
                    self.join_at = Some(tokio::time::Instant::now());
                }
                true
            }
            Frame::Error {
                message,
                reference,
                call: named,
                ..
            } if reference.as_deref() == Some("voice_join") => {
                let Some(line) = self.lines.get_mut(server) else {
                    return true;
                };
                line.unanswered = false;
                let waits = match &self.call {
                    Some(call) => !call.answered && call.mark.means(frame),
                    // One with a name is told apart once the call is here.
                    None if named.is_some() => {
                        if line.joining && self.early.len() < EARLY {
                            self.early.push(frame.clone());
                        }
                        false
                    }
                    None => line.joining,
                };
                if here && waits {
                    self.refused = Some(message.chars().take(MAX_DETAIL).collect());
                } else if here && self.join_at.is_some() {
                    self.join_at = Some(tokio::time::Instant::now());
                }
                true
            }
            Frame::CameraSnap { user, data } => {
                let room = self.stills.len() < STILLS || self.stills.contains_key(user);
                if here && room {
                    self.stills.insert(user.clone(), data.clone());
                }
                true
            }
            Frame::LayerShown {
                user,
                kind,
                layer,
                layers,
            } => {
                if here {
                    let key = match kind {
                        Video::Screen => user.clone(),
                        Video::Camera => camera(user),
                    };
                    self.sizes.shown(&key, *layer, layers);
                    self.resized = true;
                }
                true
            }
            // Of what this phone sends, which is its voice; and what it
            // measures itself.
            Frame::LayersWanted { .. } | Frame::Line { .. } => true,
            Frame::Error {
                code,
                reference: Some(user),
                ..
            } if here && code == "rate_limited" => {
                self.sizes.refused(user, Instant::now());
                false
            }
            Frame::VoiceState { .. } | Frame::Ready(_) => {
                self.look |= here;
                false
            }
            _ => false,
        }
    }

    /// Whether the server says that someone ended (thrown out, joined on
    /// another device) the call that is being made anew here just now: by the
    /// name it had, or, without names, while there is no other. A call from
    /// before the person joined another is none of it.
    fn ended_before(&self, server: &str, reason: &str, call: Option<&str>) -> bool {
        if !matches!(ending(reason), Ending::Meant(_)) {
            return false;
        }
        match call {
            Some(name) => {
                let now = self.call.as_ref().map(|c| c.mark.id());
                now != Some(name) && self.calls.of_this_stay(name)
            }
            None => {
                let joining = self.lines.get(server).is_some_and(|line| line.joining);
                self.call.is_none() && self.again && self.join_at.is_some() && !joining
            }
        }
    }

    /// Hands signalling to the running call. What it cannot take ends it:
    /// it has then missed something it needed.
    fn pass_on(&mut self, frame: &Frame) {
        let Some(call) = &mut self.call else { return };
        // Of a call before this one, on its way when that was left.
        if !call.mark.means(frame) {
            return;
        }
        match frame {
            Frame::Error { message, .. } => {
                self.refused = Some(message.chars().take(MAX_DETAIL).collect());
                return;
            }
            Frame::VoiceAnswer { .. } => call.answered = true,
            // The same, from a server that does not say which call it means.
            Frame::VoiceOffer { .. } if !call.answered => return,
            _ => {}
        }
        if !short(frame) || call.signals.try_send(frame.clone()).is_err() {
            let over = Told::Closed("protocol_error".into());
            let _ = self.told_tx.try_send((call.number, over));
        }
    }

    pub(crate) async fn next(&mut self) -> Event {
        if let Some(why) = self.ended.take() {
            return Event::Ended(why);
        }
        if let Some(why) = self.refused.take() {
            return Event::Refused(why);
        }
        if std::mem::take(&mut self.look) {
            return Event::Look;
        }
        if let Some((user, data)) = self.stills.pop_first() {
            return Event::Still(user, data);
        }
        if std::mem::take(&mut self.resized) {
            return Event::Sizes;
        }
        tokio::select! {
            Some((number, told)) = self.told_rx.recv() => Event::Told(number, told),
            Some(joined) = self.joined_rx.recv() => Event::Joined(Box::new(joined)),
            () = until(self.join_at) => {
                self.join_at = None;
                Event::Join
            }
            () = until(Some(self.life_at)), if self.wanted.is_some() => {
                self.life_at = tokio::time::Instant::now() + LIFE_EVERY;
                Event::Life
            }
        }
    }

    fn line(&mut self, server: &str) -> &mut Line {
        self.lines.entry(server.to_owned()).or_insert_with(|| {
            let (ops, rx) = mpsc::channel(WAITING);
            tokio::spawn(send_in_turn(rx, self.joined_tx.clone()));
            Line {
                ops,
                epoch: 0,
                joining: false,
                unanswered: false,
            }
        })
    }

    /// Asks something of the server of the call.
    fn ask(&mut self, handle: Option<Handle>, request: Request) {
        if let Some(server) = self.call.as_ref().map(|c| c.server.clone())
            && let Some(handle) = handle
        {
            // Full: the server does not read, and will not miss it.
            let _ = self.line(&server).ops.try_send(Op::Ask(handle, request));
        }
    }

    /// Whether the microphone is sent, and whether anybody hears what is.
    fn set_open(&self) {
        let up = self.call.as_ref().is_some_and(|c| c.connected.is_some());
        self.shared.set_open(
            self.call.is_some()
                && !self.muted
                && !self.deafened
                && !self.silenced
                && (!self.push || self.talk),
        );
        self.shared.set_up(up && !self.silenced);
        self.shared.mixer.set_silent(self.deafened);
    }

    /// Ends the call there is, if any. What is wanted is not touched.
    fn hang_up(&mut self) {
        self.join_at = None;
        self.early.clear();
        self.refused = None;
        self.ended = None;
        self.stills.clear();
        self.shared.set_line(None);
        self.shared.stage.clear();
        self.watching.clear();
        self.sizes.clear();
        self.resized = false;
        self.silenced = false;
        if let Some(call) = self.call.take() {
            self.sound.stop();
            drop(call.orders);
            // Full: the task ends by itself, and the call with it, which
            // leaves it too.
            let _ = self.line(&call.server).ops.try_send(Op::Leave(call.media));
        }
        self.set_open();
    }

    fn status(&self) -> Status {
        match (&self.wanted, &self.call) {
            (None, _) => Status::Idle,
            (_, Some(call)) if call.connected.is_some() => Status::Connected,
            _ if self.again => Status::Reconnecting,
            _ => Status::Connecting,
        }
    }

    async fn tell(&mut self, why: Option<&'static str>, detail: Option<String>) {
        if self.spoke && self.call.is_none() {
            self.spoke = false;
            let nobody = Update::Speaking { users: Vec::new() };
            self.out.tell(engine::Update::Voice(nobody)).await;
        }
        let (server, channel) = self.wanted.clone().unwrap_or_default();
        self.out
            .tell(engine::Update::Voice(Update::Call {
                status: self.status(),
                server,
                channel,
                muted: self.muted,
                deafened: self.deafened,
                watching: self.watching.iter().cloned().collect(),
                why,
                detail,
            }))
            .await;
    }

    /// Voice is no longer wanted: not now, and not again by itself.
    async fn end(&mut self, why: Option<&'static str>, detail: Option<String>) {
        if self.wanted.is_none() && why.is_none() {
            return;
        }
        self.hang_up();
        self.wanted = None;
        self.again = false;
        self.tries = 0;
        self.rewatch.clear();
        self.tell(why, detail).await;
    }
}

/// Whether signalling is of a length the core reads.
fn short(frame: &Frame) -> bool {
    match frame {
        Frame::VoiceAnswer { sdp, .. } | Frame::VoiceOffer { sdp, .. } => sdp.len() <= MAX_SDP,
        _ => true,
    }
}

impl Worker {
    pub(crate) async fn voice_command(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Join {
                server,
                channel,
                muted,
            } => {
                let wanted = Some((server, channel));
                if self.voice.wanted == wanted {
                    return;
                }
                if muted && self.voice.wanted.is_none() {
                    self.voice.muted = true;
                }
                self.voice.hang_up();
                self.voice.wanted = wanted;
                self.voice.again = false;
                self.voice.tries = 0;
                self.voice.life = Lifeline::new(lifeline::now());
                self.voice.calls.by_hand();
                self.voice.rewatch.clear();
                self.voice_join().await;
            }
            Cmd::Leave => self.voice.end(None, None).await,
            Cmd::Mute { on } => {
                // To be heard again is to hear again.
                if !on {
                    self.voice.deafened = false;
                }
                self.voice.muted = on;
                self.voice_state().await;
            }
            Cmd::Deafen { on } => {
                let voice = &mut self.voice;
                if on == voice.deafened {
                    return;
                }
                if on {
                    voice.muted_before = voice.muted;
                }
                voice.muted = on || voice.muted_before;
                voice.deafened = on;
                self.voice_state().await;
            }
            Cmd::Watch { user, on } => {
                if self.voice_watch(&user, on) {
                    self.voice.tell(None, None).await;
                }
            }
            Cmd::Volume { user, screen, gain } => {
                self.voice.shared.set_volume(user, screen, gain);
                if let Some(call) = &self.voice.call {
                    let _ = call.orders.send(Order::Volumes);
                }
            }
            Cmd::Gate {
                mode,
                suppress,
                threshold,
                hold,
                level,
            } => {
                let before = Settings::default();
                self.voice.push = mode == "push";
                self.voice.shared.set_gate(Settings {
                    // A mode this side does not know sends less, not more.
                    mode: if mode == "open" || mode == "push" {
                        Mode::Always
                    } else {
                        Mode::Voice
                    },
                    threshold_db: threshold
                        .clamp(f32::from(MIN_THRESHOLD_DB), f32::from(MAX_THRESHOLD_DB))
                        .round() as i8,
                    clean: suppress,
                    level: level.unwrap_or(before.level),
                    hold_ms: hold.unwrap_or(before.hold_ms),
                });
                self.voice.set_open();
            }
            Cmd::Talk { on } => {
                self.voice.talk = on;
                self.voice.set_open();
            }
            Cmd::Keyframe { user } => self.voice.shared.stage.broken(&user),
            Cmd::Size { user, choice } => {
                let choice = match choice.as_str() {
                    "large" => Choice::Large,
                    "small" => Choice::Small,
                    _ => Choice::Auto,
                };
                self.voice.sizes.choose(&user, choice);
                self.voice_sizes().await;
            }
            Cmd::Placed { user, height } => {
                self.voice.sizes.place(&user, height);
                self.voice_sizes().await;
            }
        }
    }

    pub(crate) async fn voice_event(&mut self, event: Event) {
        match event {
            Event::Told(number, told) => {
                if self.voice.call.as_ref().is_some_and(|c| c.number == number) {
                    self.voice_told(told).await;
                }
            }
            Event::Joined(joined) => self.voice_joined(*joined).await,
            Event::Life => self.voice_life(lifeline::now()).await,
            Event::Join => {
                self.voice_life(lifeline::now()).await;
                if self.voice.call.is_none() {
                    self.voice_join().await;
                }
            }
            Event::Look => self.voice_look().await,
            Event::Sizes => self.voice_sizes().await,
            Event::Still(user, data) => {
                // Of someone else in the call whose camera is on, and a
                // picture: anything else is not looked at.
                if self.voice_shares(&camera(&user))
                    && schatter_core::wire::read_still(&data).is_some()
                {
                    let still = Update::Still { user, data };
                    self.voice.out.tell(engine::Update::Voice(still)).await;
                }
            }
            Event::Ended(why) => {
                if let Ending::Meant(why) = ending(&why) {
                    self.voice.end(why, None).await;
                }
            }
            // In the server's words, said in place of ours.
            Event::Refused(words) => {
                let words = Some(words).filter(|w| !w.is_empty());
                self.voice.end(Some("voice.err.setup"), words).await;
            }
        }
    }

    /// Looks at the clock: a call that has been away for too long is given
    /// up on.
    async fn voice_life(&mut self, now: u64) {
        let voice = &mut self.voice;
        let Some((server, _)) = &voice.wanted else {
            return;
        };
        let joining = voice.lines.get(server).is_some_and(|line| line.joining);
        // (With the connection to its server the call goes: `voice_down`.)
        let up = voice.call.as_ref().is_some_and(|c| c.connected.is_some());
        voice.life.tick(now, up);
        if voice.call.is_none() && !joining && voice.life.gone(now) {
            voice.end(Some("voice.closed.away"), None).await;
        }
    }

    /// What `ready` of the server `server` says of a call this person is in
    /// on another device: this phone does not throw them out of it by
    /// coming back. Said before [`Worker::voice_up`].
    pub(crate) async fn voice_elsewhere(&mut self, server: &str, ready: &Ready) {
        let voice = &mut self.voice;
        let there = voice
            .wanted
            .as_ref()
            .is_some_and(|(s, _)| s == server && voice.calls.elsewhere(ready));
        if there && voice.call.is_none() {
            voice.end(Some("voice.closed.elsewhere"), None).await;
        }
    }

    /// A server is connected (again): a call that was on it goes on.
    pub(crate) async fn voice_up(&mut self, server: &str) {
        self.voice_life(lifeline::now()).await;
        let Some((_, channel)) = self.voice.wanted.as_ref().filter(|(s, _)| s == server) else {
            return;
        };
        let there = self
            .conns
            .get(server)
            .and_then(|c| c.state.as_ref())
            .is_some_and(|s| s.channel(channel).is_some());
        if !there {
            self.voice.end(Some("voice.closed.noAccess"), None).await;
        } else if self.voice.call.is_none() {
            self.voice_join().await;
        }
    }

    /// The connection to a server is gone. A call on it is over, and made
    /// again once the server is back.
    pub(crate) async fn voice_down(&mut self, server: &str) {
        if let Some(line) = self.voice.lines.get_mut(server) {
            line.epoch += 1;
            line.unanswered = false;
        }
        if self.voice.wanted.as_ref().is_some_and(|(s, _)| s == server) {
            let before = self.voice.status();
            self.voice.rewatch.append(&mut self.voice.watching);
            self.voice.hang_up();
            if self.voice.status() != before {
                self.voice.tell(None, None).await;
            }
        }
    }

    /// A server will not come back by itself: a call on it ends.
    pub(crate) async fn voice_server_gone(&mut self, server: &str) {
        let removed = !self.conns.contains_key(server);
        if self.voice.wanted.as_ref().is_some_and(|(s, _)| s == server) {
            // Taken out of the list, the person knows why.
            let why = (!removed).then_some("voice.closed.gaveUp");
            self.voice.end(why, None).await;
        }
        if removed {
            self.voice.lines.remove(server);
        }
    }

    /// Joins what is wanted, or sees to it that it is joined later.
    async fn voice_join(&mut self) {
        let Some((server, channel)) = self.voice.wanted.clone() else {
            return;
        };
        let Some(handle) = self.handle(&server) else {
            // On its way back: joined when it is (`voice_up`).
            if self.voice.again {
                self.voice.tell(None, None).await;
            } else {
                self.voice.end(Some("voice.err.notConnected"), None).await;
            }
            return;
        };
        let named = self
            .conns
            .get(&server)
            .and_then(|c| c.state.as_ref())
            .is_some_and(|state| state.server.has("call"));
        let line = self.voice.line(&server);
        // One join at a time: what is wanted now is joined once the one
        // under way is done (`voice_joined`), and, where what is said of it
        // does not say so, once it was answered.
        if line.unanswered && !line.joining && !named {
            line.unanswered = false;
            self.voice.join_at = Some(tokio::time::Instant::now() + ANSWER_WITHIN);
        } else if !line.joining {
            let join = Op::Join {
                handle,
                server: server.clone(),
                channel,
                epoch: line.epoch,
            };
            if line.ops.try_send(join).is_err() {
                self.voice.end(Some("voice.err.connectFailed"), None).await;
                return;
            }
            line.joining = true;
            line.unanswered = true;
        }
        self.voice.tell(None, None).await;
    }

    /// A join was sent, or could not be. Its call is taken if it is still
    /// the one wanted; otherwise it is left, and what is wanted joined.
    async fn voice_joined(&mut self, joined: Joined) {
        let Joined {
            server,
            channel,
            epoch,
            call,
        } = joined;
        let handle = self.handle(&server);
        let voice = &mut self.voice;
        let early = std::mem::take(&mut voice.early);
        let current = voice.lines.get_mut(&server).is_some_and(|line| {
            line.joining = false;
            line.epoch == epoch
        });
        let wanted = current
            && voice.call.is_none()
            && voice.wanted.as_ref() == Some(&(server.clone(), channel.clone()));
        match call {
            Ok(call) if wanted => {
                let me = self
                    .conns
                    .get(&server)
                    .and_then(|c| c.state.as_ref())
                    .map(|s| s.me.id.clone())
                    .unwrap_or_default();
                self.voice.calls.sent(call.mark().id(), &channel);
                self.voice.begin(server, me, call);
                for frame in &early {
                    self.voice.pass_on(frame);
                }
                let voice = &mut self.voice;
                if voice.muted || voice.deafened {
                    let (muted, deafened) = (voice.muted, voice.deafened);
                    voice.ask(handle, Request::VoiceState { muted, deafened });
                }
                self.voice_look().await;
            }
            // The connection went away under it: joined when it is back.
            Err(Error::Closed) if wanted => {}
            Err(e) if wanted => {
                let why = match e {
                    Error::Network(_) | Error::Timeout(_) => "voice.err.connectFailed",
                    Error::Unsealed => "android.encrypted.noCalls",
                    _ => "voice.err.setup",
                };
                log::warn!("voice could not be joined: {e}");
                voice.end(Some(why), None).await;
            }
            outdated => {
                if let Ok(call) = outdated {
                    match voice.lines.get(&server) {
                        Some(line) => {
                            let _ = line.ops.try_send(Op::Drop(call));
                        }
                        None => drop(call),
                    }
                }
                let back = voice.wanted.as_ref().is_some_and(|(s, _)| *s == server);
                if back && voice.call.is_none() && handle.is_some() {
                    self.voice_join().await;
                }
            }
        }
    }

    async fn voice_told(&mut self, told: Told) {
        let voice = &mut self.voice;
        match told {
            Told::Connected => {
                if let Some(call) = &mut voice.call {
                    call.connected = Some(Instant::now());
                }
                voice.calls.taken();
                voice.again = true;
                voice.set_open();
                for user in std::mem::take(&mut voice.rewatch) {
                    self.voice_watch(&user, true);
                }
                self.voice.tell(None, None).await;
            }
            Told::Speaking(users) => {
                voice.spoke = !users.is_empty();
                let update = Update::Speaking { users };
                voice.out.tell(engine::Update::Voice(update)).await;
            }
            Told::Link(link) => {
                let of_one = |lost: Option<u16>| lost.map(|l| f32::from(l) / 1000.0);
                let update = Update::Link {
                    rtt: link.rtt_ms.map(|ms| ms as f32),
                    loss_up: of_one(link.lost_out),
                    loss_down: of_one(link.lost_in),
                };
                voice.out.tell(engine::Update::Voice(update)).await;
                voice
                    .sizes
                    .measured(Instant::now(), link.lost_in, link.rtt_ms);
                self.voice_sizes().await;
            }
            Told::Closed(why) => self.voice_closed(&why).await,
        }
    }

    /// The call ended without the person's doing. One that worked and then
    /// broke is made again; everything else is someone's decision, or would
    /// only fail the same way once more.
    async fn voice_closed(&mut self, why: &str) {
        log::info!("the call ended: {why}");
        let voice = &mut self.voice;
        let held = voice
            .call
            .as_ref()
            .and_then(|c| c.connected)
            .is_some_and(|at| at.elapsed() >= HELD);
        if held {
            voice.tries = 0;
        }
        match ending(why) {
            Ending::Broke(_) if voice.again && voice.tries < TRIES => {
                // Not at once every time: a server that ends every call is
                // not asked in a loop.
                let wait = Duration::from_millis(250) * 2u32.saturating_pow(voice.tries);
                voice.tries += 1;
                voice.rewatch.append(&mut voice.watching);
                voice.hang_up();
                voice.join_at = Some(tokio::time::Instant::now() + wait);
                voice.tell(None, None).await;
            }
            Ending::Broke(why) => voice.end(Some(why), None).await,
            Ending::Meant(why) => voice.end(why, None).await,
        }
    }

    /// Muting or deafening changed.
    async fn voice_state(&mut self) {
        self.voice.set_open();
        let handle = self
            .voice
            .call
            .as_ref()
            .and_then(|c| self.handle(&c.server));
        let (muted, deafened) = (self.voice.muted, self.voice.deafened);
        self.voice
            .ask(handle, Request::VoiceState { muted, deafened });
        self.voice.tell(None, None).await;
    }

    /// Whether `what`, someone's screen or camera, is on in the channel of
    /// the call.
    fn voice_shares(&self, what: &str) -> bool {
        let filmed = what.strip_prefix(CAMERA);
        let user = filmed.unwrap_or(what);
        let Some((server, channel)) = &self.voice.wanted else {
            return false;
        };
        self.conns
            .get(server)
            .and_then(|c| c.state.as_ref())
            .filter(|state| state.me.id != user)
            .and_then(|state| state.voice.get(user))
            .is_some_and(|v| {
                let on = if filmed.is_some() { v.camera } else { v.screen };
                on && v.channel.as_ref() == Some(channel)
            })
    }

    /// Watches a screen or a camera, or stops; says whether that changed
    /// anything.
    fn voice_watch(&mut self, user: &str, on: bool) -> bool {
        let shares = self.voice_shares(user);
        let Some(call) = self.voice.call.as_ref().filter(|c| c.connected.is_some()) else {
            // On its way back: what is wanted then.
            if !on {
                self.voice.rewatch.remove(user);
            }
            return false;
        };
        let handle = self.handle(&call.server);
        let several = self
            .conns
            .get(&call.server)
            .and_then(|c| c.state.as_ref())
            .is_some_and(|state| state.server.has("simulcast"));
        let voice = &mut self.voice;
        let changed = if on {
            shares && voice.watching.len() < MAX_WATCHED && voice.watching.insert(user.to_owned())
        } else {
            voice.watching.remove(user)
        };
        if !changed {
            return false;
        }
        if on {
            voice.shared.stage.watch(user);
        } else {
            voice.shared.stage.unwatch(user);
        }
        let (whose, kind) = match user.strip_prefix(CAMERA) {
            Some(whose) => (whose, Video::Camera),
            None => (user, Video::Screen),
        };
        if !on {
            voice.sizes.end(user);
        }
        let layer = (on && several).then(|| voice.sizes.begin(user, kind, whose, Instant::now()));
        let request = match kind {
            Video::Screen if layer.is_none() => Request::ScreenWatch {
                user: whose.to_owned(),
                watch: on,
            },
            _ => Request::Watch {
                user: whose.to_owned(),
                kind,
                on,
                layer,
            },
        };
        voice.ask(handle, request);
        true
    }

    /// Asks for what is watched in the size there is use for now, and tells
    /// the app what changed.
    async fn voice_sizes(&mut self) {
        let call = self.voice.call.as_ref();
        let handle = call.and_then(|c| self.handle(&c.server));
        let now = Instant::now();
        for key in self.voice.sizes.keys() {
            if let Some((user, kind, layer)) = self.voice.sizes.asks(&key, now) {
                let watch = Request::Watch {
                    user,
                    kind,
                    on: true,
                    layer: Some(layer),
                };
                self.voice.ask(handle.clone(), watch);
            }
            if let Some(seen) = self.voice.sizes.news(&key, now) {
                let size = Update::Size {
                    user: key,
                    several: seen.several,
                    choice: match seen.choice {
                        Choice::Auto => "auto",
                        Choice::Large => "large",
                        Choice::Small => "small",
                    },
                    why: seen.why.map(|why| match why {
                        Why::Line => "line",
                        Why::Sender => "sender",
                        Why::Large => "large",
                    }),
                };
                self.voice.out.tell(engine::Update::Voice(size)).await;
            }
        }
    }

    /// What the voice channels say changed: a watched screen that ended, or
    /// whose owner left, is not watched any more; and whether this person is
    /// passed on at all.
    async fn voice_look(&mut self) {
        let over: Vec<String> = self
            .voice
            .watching
            .iter()
            .filter(|user| !self.voice_shares(user))
            .cloned()
            .collect();
        for user in &over {
            self.voice.watching.remove(user);
            self.voice.sizes.end(user);
            self.voice.shared.stage.unwatch(user);
        }
        let Some((server, channel)) = &self.voice.wanted else {
            return;
        };
        let silenced = self
            .conns
            .get(server)
            .and_then(|c| c.state.as_ref())
            .and_then(|state| state.voice.get(&state.me.id))
            .is_some_and(|v| v.channel.as_ref() == Some(channel) && (v.gagged || v.listen_only));
        if silenced && !self.voice.silenced {
            self.voice.sound.stop();
        }
        self.voice.silenced = silenced;
        self.voice.set_open();
        if !over.is_empty() {
            self.voice.tell(None, None).await;
        }
    }
}

impl Voice {
    /// Runs a call that was joined.
    fn begin(&mut self, server: String, me: String, call: Call) {
        self.number += 1;
        let mark = call.mark().clone();
        let (orders, orders_rx) = mpsc::unbounded_channel();
        let (signals, signals_rx) = mpsc::channel(SIGNALS);
        let (mic, mic_rx) = mpsc::channel(sound::MIC_WAITS);
        let media = Media {
            call,
            shared: self.shared.clone(),
            number: self.number,
            me,
            told: self.told_tx.clone(),
            orders: orders_rx,
            signals: signals_rx,
            mic: mic_rx,
        };
        self.shared.set_line(Some(mic));
        self.call = Some(InCall {
            number: self.number,
            mark,
            server,
            orders,
            signals,
            media: tokio::spawn(media.run()),
            answered: false,
            connected: None,
        });
        self.set_open();
    }
}

/// What the end of a call means, in the web client's words
/// (`CLOSED_ON_PURPOSE`, `CLOSED_BY_FAULT`).
enum Ending {
    /// Someone decided it; without words where the person knows, or the
    /// connection says it.
    Meant(Option<&'static str>),
    Broke(&'static str),
}

fn ending(why: &str) -> Ending {
    match why {
        "left" | "banned" => Ending::Meant(None),
        "moved" => Ending::Meant(Some("voice.closed.moved")),
        "channel_deleted" => Ending::Meant(Some("voice.closed.channelDeleted")),
        "kicked" => Ending::Meant(Some("voice.closed.kicked")),
        "timed_out" => Ending::Meant(Some("voice.closed.timedOut")),
        "no_access" => Ending::Meant(Some("voice.closed.noAccess")),
        "timeout" => Ending::Broke("voice.err.connectFailed"),
        "connection_lost" => Ending::Broke("voice.err.lost"),
        "negotiation_failed" | "protocol_error" => Ending::Broke("voice.err.setup"),
        "renegotiate" => Ending::Broke("voice.err.afresh"),
        "server_error" => Ending::Broke("voice.err.server"),
        _ => Ending::Broke("voice.err.ended"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A phone that slept in a call, or had no network for long: by the
    /// clock on the wall, the call is not joined again.
    #[tokio::test]
    async fn a_call_away_for_long_is_not_joined_again() {
        let cache = tempfile::tempdir().unwrap();
        let config = serde_json::from_value(serde_json::json!({ "cache": cache.path() })).unwrap();
        let (out, mut told) = Out::new();
        let mut w = Worker::new(config, out, Sound::new());
        let now = lifeline::now();
        w.voice.wanted = Some(("http://127.0.0.1:9".into(), "lounge".into()));
        w.voice.again = true;
        w.voice.life = Lifeline::new(now);
        for (after, over) in [(60_000, false), (119_000, false), (121_000, true)] {
            w.voice_life(now + after).await;
            assert_eq!(w.voice.wanted.is_none(), over, "{after}");
        }
        let mut last = String::new();
        while let Ok((text, _)) = told.try_recv() {
            last = text;
        }
        assert!(last.contains("\"voice.closed.away\""), "{last}");

        // It broke as the phone woke, and is about to be made again.
        w.voice.wanted = Some(("http://127.0.0.1:9".into(), "lounge".into()));
        w.voice.again = true;
        w.voice.life = Lifeline::new(now - 86_400_000);
        w.voice.join_at = Some(tokio::time::Instant::now());
        w.voice_event(Event::Join).await;
        assert!(w.voice.wanted.is_none());
    }

    /// Thrown out, or gone on with on another device, while the call that broke
    /// is about to be made again: it is not. What is said of a call from before
    /// the person joined this one, or of a fault, changes nothing. A join by
    /// hand does not forget what the calls before it were called: the server
    /// may still hold one.
    #[tokio::test]
    async fn a_call_someone_ended_is_not_made_anew() {
        const SERVER: &str = "http://127.0.0.1:9";
        let cache = tempfile::tempdir().unwrap();
        let config = serde_json::from_value(serde_json::json!({ "cache": cache.path() })).unwrap();
        let (out, mut told) = Out::new();
        let mut w = Worker::new(config, out, Sound::new());
        for (reason, call, over) in [
            ("kicked", Some("this"), true),
            ("moved", Some("this"), true),
            ("kicked", None, true),
            ("kicked", Some("before"), false),
            ("kicked", Some("nobody's"), false),
            ("renegotiate", Some("this"), false),
        ] {
            w.voice.wanted = Some((SERVER.into(), "lounge".into()));
            w.voice.again = true;
            w.voice.join_at = Some(tokio::time::Instant::now() + HELD);
            w.voice.calls.by_hand();
            w.voice.calls.sent("before", "lounge");
            w.voice.calls.by_hand();
            w.voice.calls.sent("this", "lounge");
            let closed = Frame::VoiceClosed {
                reason: reason.into(),
                call: call.map(str::to_owned),
            };
            assert!(w.voice.signal(SERVER, &closed));
            assert_eq!(w.voice.ended.is_some(), over, "{reason} {call:?}");
            if over {
                let ended = w.voice.next().await;
                w.voice_event(ended).await;
                assert!(w.voice.wanted.is_none() && w.voice.join_at.is_none());
                let mut last = String::new();
                while let Ok((text, _)) = told.try_recv() {
                    last = text;
                }
                assert!(last.contains("\"voice.closed."), "{last}");
            }
            w.voice.hang_up();
        }

        let mut ready: Ready = serde_json::from_value(serde_json::json!({
            "me": { "id": "ab".repeat(32), "name": "x", "role": "member", "online": true },
            "server": { "id": "s", "name": "s", "open": true, "version": "0",
                        "features": ["call"], "member_invites": false },
        }))
        .unwrap();
        ready.call = Some("before".into());
        w.voice.wanted = None;
        let (server, channel, muted) = (SERVER.to_owned(), "den".to_owned(), false);
        w.voice_command(Cmd::Join {
            server,
            channel,
            muted,
        })
        .await;
        w.voice.calls.sent("newest", "den");
        assert!(!w.voice.calls.elsewhere(&ready), "its own, from before");
        ready.call = Some("the phone's".into());
        assert!(w.voice.calls.elsewhere(&ready));
    }
}
