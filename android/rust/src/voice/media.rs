//! The sound and the pictures of one call, on a task of their own.

use std::collections::{BTreeSet, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::time::{Duration, Instant};

use schatter_core::voice::{Call, Link, Source, TrackId, TrackKind, VoiceEvent};
use schatter_core::wire::Frame;
use tokio::sync::mpsc;

use super::FRAME;
use super::sound::{Shared, Spoken};

/// How loud (RMS, of 1) someone is who speaks: the web client's
/// `SPEAK_THRESHOLD`.
const SPEAKS: f32 = 0.012;
/// How often who speaks is looked at.
const LEVELS: Duration = Duration::from_millis(200);
/// How often this task looks around while it is only passing things on, and
/// while it takes the microphone's place for a sound of the soundboard.
const LOOK: Duration = Duration::from_millis(100);
const FRAME_TIME: Duration = Duration::from_millis(20);
/// Without the player or the microphone this long, this task does what has
/// to be done in its place.
const AWAY: Duration = Duration::from_millis(200);
/// How often a whole picture of one screen is asked for.
const WHOLE_EVERY: Duration = Duration::from_secs(1);
/// Places in the queue to the worker kept for what has to arrive.
const KEPT: usize = 8;

/// What the worker tells the task. That there is no more of it ends it.
pub(super) enum Order {
    /// The volumes changed.
    Volumes,
}

/// What the task tells the worker.
pub(crate) enum Told {
    Connected,
    Speaking(Vec<String>),
    Link(Link),
    /// It is over, and why; nothing follows.
    Closed(String),
}

pub(super) struct Media {
    pub(super) call: Call,
    pub(super) shared: Arc<Shared>,
    /// Which call this is, for the worker and for the mixer.
    pub(super) number: u64,
    /// This person's own id.
    pub(super) me: String,
    pub(super) told: mpsc::Sender<(u64, Told)>,
    pub(super) orders: mpsc::UnboundedReceiver<Order>,
    pub(super) signals: mpsc::Receiver<Frame>,
    pub(super) mic: mpsc::Receiver<Spoken>,
}

struct Track {
    source: Source,
    kind: TrackKind,
    budget: AudioBudget,
    asked: Option<Instant>,
}

struct Running {
    tracks: HashMap<TrackId, Track>,
    connected: bool,
    speaking: Vec<String>,
    levels_at: Instant,
    drained_at: Instant,
    scratch: Vec<f32>,
}

impl Media {
    /// Runs until the call or the worker ends it, and gives the call back
    /// to be left.
    pub(super) async fn run(mut self) -> Call {
        let now = Instant::now();
        let mut run = Running {
            tracks: HashMap::new(),
            connected: false,
            speaking: Vec::new(),
            levels_at: now,
            drained_at: now,
            scratch: Vec::new(),
        };
        let mut look = tokio::time::Instant::now() + LOOK;
        let mut signalled = true;
        loop {
            tokio::select! {
                order = self.orders.recv() => match order {
                    Some(Order::Volumes) => {
                        for (track, known) in &run.tracks {
                            self.set_gain(*track, &known.source);
                        }
                    }
                    None => break,
                },
                event = self.call.next() => match event {
                    Some(event) => self.event(&mut run, event),
                    None => break,
                },
                frame = self.signals.recv(), if signalled => match frame {
                    Some(frame) => {
                        self.call.signal(&frame);
                    }
                    None => signalled = false,
                },
                Some((frame, at)) = self.mic.recv() => {
                    self.call.send_voice_at(&frame, FRAME as u32, at);
                }
                () = tokio::time::sleep_until(look) => {
                    let pace = self.look(&mut run);
                    look = (look + pace).max(tokio::time::Instant::now());
                }
            }
        }
        for track in run.tracks.keys() {
            self.shared.mixer.remove(self.key(*track));
        }
        self.call
    }

    /// What the mixer knows a track by: of this call only, so that nothing
    /// of the last one can be heard in the next.
    fn key(&self, track: TrackId) -> u64 {
        let mut hasher = DefaultHasher::new();
        (self.number, track).hash(&mut hasher);
        hasher.finish()
    }

    /// The gain is the person's, for every track of theirs.
    fn set_gain(&self, track: TrackId, source: &Source) {
        let gain = match source {
            Source::Voice(user) => self.shared.volume(user, false),
            Source::Screen(user) => self.shared.volume(user, true),
            // A camera has no sound: the microphone is apart.
            Source::Camera(_) => 0.0,
        };
        self.shared.mixer.set_gain(self.key(track), gain);
    }

    fn event(&self, run: &mut Running, event: VoiceEvent) {
        match event {
            VoiceEvent::Connected => {
                run.connected = true;
                self.tell(Told::Connected);
            }
            VoiceEvent::Track {
                track,
                kind,
                source,
            } => {
                if kind == TrackKind::Audio {
                    self.set_gain(track, &source);
                }
                let known = Track {
                    source,
                    kind,
                    budget: AudioBudget::new(Instant::now()),
                    asked: None,
                };
                run.tracks.insert(track, known);
            }
            VoiceEvent::TrackEnded { track } => {
                run.tracks.remove(&track);
                self.shared.mixer.remove(self.key(track));
            }
            VoiceEvent::Audio {
                track,
                data,
                contiguous,
                ..
            } => {
                let Some(known) = run.tracks.get_mut(&track) else {
                    return;
                };
                // A camera has no sound: what comes as one is not decoded.
                if matches!(known.source, Source::Camera(_)) {
                    return;
                }
                // A screen that is not watched is not heard either,
                // whatever is sent of it.
                if let Source::Screen(user) = &known.source
                    && !self.shared.stage.watched(user)
                {
                    return;
                }
                if known.budget.take(Instant::now(), &data) {
                    self.shared.mixer.push(self.key(track), &data, contiguous);
                }
            }
            VoiceEvent::Video {
                track,
                codec,
                data,
                contiguous,
            } => {
                if let Some(known) = run.tracks.get_mut(&track)
                    && let Some(what) = on_stage(&known.source)
                {
                    self.shared.stage.put(&what, codec, &data, contiguous);
                    self.ask_whole(track, known);
                }
            }
            VoiceEvent::Link(link) => {
                self.mention(Told::Link(link));
            }
            VoiceEvent::Closed(why) => self.tell(Told::Closed(why)),
            // Of a screen or a camera of one's own, neither of which this app
            // shares: the server is not answered.
            VoiceEvent::CameraReady { .. }
            | VoiceEvent::CameraEnded
            | VoiceEvent::CameraKeyframeWanted
            | VoiceEvent::ScreenReady { .. }
            | VoiceEvent::ScreenEnded
            | VoiceEvent::KeyframeWanted
            | VoiceEvent::SmallKeyframeWanted { .. }
            | VoiceEvent::Estimate(_) => {}
        }
    }

    /// Asks for a whole picture if the screen cannot go on without one,
    /// once a second at most.
    fn ask_whole(&self, track: TrackId, known: &mut Track) {
        let Some(what) = on_stage(&known.source) else {
            return;
        };
        if known.kind == TrackKind::Video
            && known.asked.is_none_or(|at| at.elapsed() >= WHOLE_EVERY)
            && self.shared.stage.wants_whole(&what)
        {
            known.asked = Some(Instant::now());
            self.call.request_keyframe(track);
        }
    }

    /// What is due from time to time; says when it is again.
    fn look(&self, run: &mut Running) -> Duration {
        let now = Instant::now();
        // Nobody plays (the player is not up yet, or gone for a while):
        // the sound goes on all the same, and is not heard late.
        if self.shared.player_away() > AWAY {
            let passed = now.duration_since(run.drained_at).min(AWAY);
            let frames = usize::try_from(passed.as_millis()).unwrap_or(0) * 48;
            run.scratch.resize(frames * 2, 0.0);
            self.shared.mixer.mix(&mut run.scratch);
        }
        run.drained_at = now;
        // No microphone (not allowed, or taken by a phone call): a sound of
        // the soundboard is sent all the same.
        let pumps = self.shared.mic_away() > AWAY && self.shared.board_plays();
        if pumps {
            self.shared.capture(None);
        }
        for (track, known) in &mut run.tracks {
            self.ask_whole(*track, known);
        }
        if now.duration_since(run.levels_at) >= LEVELS {
            run.levels_at = now;
            self.levels(run);
        }
        if pumps { FRAME_TIME } else { LOOK }
    }

    fn levels(&self, run: &mut Running) {
        let mut users: BTreeSet<&str> = run
            .tracks
            .iter()
            .filter_map(|(track, known)| match &known.source {
                Source::Voice(user) if self.shared.mixer.level(self.key(*track)) > SPEAKS => {
                    Some(user.as_str())
                }
                _ => None,
            })
            .collect();
        if run.connected && self.shared.speaking() {
            users.insert(&self.me);
        }
        let changed = !users.iter().copied().eq(run.speaking.iter());
        if changed {
            let users: Vec<String> = users.into_iter().map(str::to_owned).collect();
            if self.mention(Told::Speaking(users.clone())) {
                run.speaking = users;
            }
        }
    }

    /// Tells the worker what it has to know.
    fn tell(&self, told: Told) {
        if self.told.try_send((self.number, told)).is_err() {
            log::error!("the worker was not told how the call does");
        }
    }

    /// Tells the worker what can be left out while it is busy.
    fn mention(&self, told: Told) -> bool {
        self.told.capacity() > KEPT && self.told.try_send((self.number, told)).is_ok()
    }
}

/// What the pictures of a source are known by; none for a voice.
fn on_stage(source: &Source) -> Option<String> {
    match source {
        Source::Voice(_) => None,
        Source::Screen(user) => Some(user.clone()),
        Source::Camera(user) => Some(super::camera(user)),
    }
}

/// How much sound of one track may be decoded: its time once and a half,
/// with half a second ahead at most. What goes beyond is dropped before it
/// is decoded, so that a server that sends faster than anyone speaks costs
/// no more than one that does not. As in `native/src/net.rs`.
struct AudioBudget {
    /// Milliseconds of sound that may still be decoded.
    left: f32,
    at: Instant,
}

const AUDIO_AHEAD_MS: f32 = 500.0;
const AUDIO_PACE: f32 = 1.5;

impl AudioBudget {
    fn new(now: Instant) -> Self {
        Self {
            left: AUDIO_AHEAD_MS,
            at: now,
        }
    }

    /// Whether `packet` may be decoded now; it is counted if so.
    fn take(&mut self, now: Instant, packet: &[u8]) -> bool {
        let passed = now.saturating_duration_since(self.at).as_secs_f32() * 1000.0;
        self.at = now;
        self.left = (self.left + passed * AUDIO_PACE).min(AUDIO_AHEAD_MS);
        let length = opus_ms(packet);
        if length > self.left {
            return false;
        }
        self.left -= length;
        true
    }
}

/// How much sound an Opus packet holds, in milliseconds, from its first
/// bytes (RFC 6716, 3.1): 120 at most, and 120 for what does not say.
fn opus_ms(packet: &[u8]) -> f32 {
    let Some(&toc) = packet.first() else {
        return 120.0;
    };
    let config = toc >> 3;
    let frame = match config {
        0..=11 => [10.0, 20.0, 40.0, 60.0][usize::from(config % 4)],
        12..=15 => [10.0, 20.0][usize::from(config % 2)],
        _ => [2.5, 5.0, 10.0, 20.0][usize::from(config % 4)],
    };
    let frames = match toc & 3 {
        0 => 1.0,
        1 | 2 => 2.0,
        _ => match packet.get(1) {
            Some(count) => f32::from(count & 0x3f),
            None => return 120.0,
        },
    };
    (frame * frames).min(120.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flood_of_sound_is_decoded_at_its_own_pace() {
        let start = Instant::now();
        let mut budget = AudioBudget::new(start);
        // 20 ms each (config 31, one frame), a thousand of them at once.
        let packet = [31 << 3, 0];
        let taken = (0..1000).filter(|_| budget.take(start, &packet)).count();
        assert_eq!(taken, 25);
        let taken = (0..1000)
            .filter(|n| budget.take(start + Duration::from_millis(*n), &packet))
            .count();
        assert!((70..=80).contains(&taken), "{taken}");
        assert_eq!(opus_ms(&[]), 120.0);
        assert_eq!(opus_ms(&[3]), 120.0);
        assert_eq!(opus_ms(&[31 << 3 | 3, 0xff]), 120.0);
    }
}
