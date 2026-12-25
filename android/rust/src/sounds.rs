//! What sounds beside the voices: the soundboard, played into the call and
//! to oneself, and the tones that say what happens in it.
//!
//! A sound is anyone's file. One of the server's is fetched by the hash it
//! is named by and held to it, read within bounds (`sound/`, the native
//! client's reader), and kept decoded for the next press within
//! [`MAX_KEPT`]. One sound plays at a time: another takes its place, the
//! same one again stops it, as in the web client (`playSound` in
//! `voice.svelte.ts`).
//!
//! The call meets this in the [`Board`]: `voice.rs` has it add what plays to
//! what is sent and to what is heard. Whether a sound may be played at all
//! (in a call, and heard there) is asked where the button is, in Kotlin.

use std::collections::VecDeque;
use std::io::Read;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use schatter_core::http::{self, Limits};
use schatter_sound::{MAX_BYTES, decode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;

use crate::engine::{self, Out, Worker};

const RATE: usize = 48_000;
/// Samples kept decoded for the next press, all sounds together: nearly
/// three minutes, 32 MB.
const MAX_KEPT: usize = 8 << 20;
/// How long a server may take over a sound.
const WITHIN: Duration = Duration::from_secs(30);
/// Files read at once. A press that is overtaken ends the fetching at once,
/// but not a decoder that runs.
const DECODING: usize = 2;
/// Tones waiting at most, and how late one may still begin: what comes when
/// nobody fetches sound says nothing any more once somebody does.
const MAX_TONES: usize = 8;
const LATE: Duration = Duration::from_secs(1);
/// Given to a sound past its length before it ends: what is sent runs a
/// little behind the clock.
const TAIL: Duration = Duration::from_millis(200);

#[derive(Debug, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Cmd {
    /// Plays a sound, or stops it if it is the one that plays. `key` is the
    /// app's name for it; it is a server's (`server`, and `file`, the hash
    /// it is named by) or one's own (`path`).
    Play {
        key: String,
        #[serde(default)]
        server: Option<String>,
        #[serde(default)]
        file: Option<String>,
        #[serde(default)]
        path: Option<String>,
        volume: f32,
    },
    Stop,
    /// How loud the soundboard is, 0 to 1, for the others and oneself: what
    /// plays takes it at once.
    Volume {
        volume: f32,
    },
    /// The sound is gone: it stops, and is not kept.
    Forget {
        key: String,
    },
    /// A tone through the call, heard here only.
    Tone {
        tone: Tone,
        volume: f32,
    },
}

#[derive(Debug, Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Update {
    /// Which sound plays, or is on its way; none when it ended.
    Playing { key: Option<String> },
    /// It could not be fetched or is no sound.
    Failed { key: String },
}

/// The tones of the web client (`cue` in `voice.svelte.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    Join,
    Leave,
    /// Someone shares their screen.
    Stream,
    /// Someone asks for attention: it knocks twice.
    Poke,
    Mute,
    Unmute,
    Deafen,
    Undeafen,
}

impl Tone {
    /// The pitch it begins and ends at, in Hz, and its length in seconds.
    fn shape(self) -> (f32, f32, f32) {
        match self {
            Tone::Join => (520.0, 780.0, 0.16),
            Tone::Leave => (600.0, 400.0, 0.16),
            Tone::Stream => (440.0, 880.0, 0.26),
            Tone::Poke => (880.0, 1175.0, 0.12),
            Tone::Mute => (480.0, 320.0, 0.11),
            Tone::Unmute => (320.0, 480.0, 0.11),
            Tone::Deafen => (400.0, 220.0, 0.16),
            Tone::Undeafen => (220.0, 400.0, 0.16),
        }
    }

    /// The tone at 48 kHz, as the web client's oscillator and the native
    /// client (`Tone::samples` in its `net.rs`) make it: a sine whose pitch
    /// glides exponentially to its end 50 ms before the tone does, its level
    /// up to the peak in 15 ms and down to nothing.
    pub fn samples(self, volume: f32) -> Vec<f32> {
        /// The gain at full volume, and what stands for silence, which an
        /// exponential does not reach.
        const PEAK: f32 = 0.5;
        const FLOOR: f32 = 0.0001;
        const RISE: f32 = 0.015;
        let volume = part(volume);
        let (from, to, secs) = self.shape();
        let glide = secs - 0.05;
        let peak = (PEAK * volume).max(2.0 * FLOOR);
        let mut phase = 0f64;
        let one: Vec<f32> = (0..(RATE as f32 * secs) as usize)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                let hz = from * (to / from).powf((t / glide).min(1.0));
                phase = (phase + std::f64::consts::TAU * f64::from(hz) / RATE as f64)
                    % std::f64::consts::TAU;
                let gain = if volume == 0.0 {
                    0.0
                } else if t < RISE {
                    FLOOR * (peak / FLOOR).powf(t / RISE)
                } else {
                    peak * (FLOOR / peak).powf((t - RISE) / (secs - RISE))
                };
                phase.sin() as f32 * gain
            })
            .collect();
        if self != Tone::Poke {
            return one;
        }
        // The second knock begins 0.18 seconds after the first.
        let mut twice = one.clone();
        twice.resize(RATE * 18 / 100, 0.0);
        twice.extend(one);
        twice
    }
}

/// The answer to `Native.ask("tone", …)`: a tone for when no call plays it,
/// as 48 kHz samples of 16 bits, little-endian, in base64url. `null` for one
/// there is not.
pub fn tone(name: &str, volume: &str) -> serde_json::Value {
    let Ok(tone) = serde_json::from_value::<Tone>(name.into()) else {
        return serde_json::Value::Null;
    };
    let pcm: Vec<u8> = tone
        .samples(volume.parse().unwrap_or(0.0))
        .iter()
        .flat_map(|s| ((s * 32767.0) as i16).to_le_bytes())
        .collect();
    serde_json::json!({ "pcm": schatter_proto::base64url(&pcm) })
}

/// A volume as it may be used: 0 to 1, whatever came.
fn part(volume: f32) -> f32 {
    if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

// ------------------------------------------------------------ in the call

/// What plays now, between the call and whoever starts and stops it. Cheap
/// to clone, and never waits for more than a copy of 20 ms.
#[derive(Clone, Default)]
pub struct Board(Arc<Mutex<Now>>);

#[derive(Default)]
struct Now {
    sound: Option<Clip>,
    volume: f32,
    tones: VecDeque<(Instant, Vec<f32>, usize)>,
}

struct Clip {
    samples: Arc<Vec<f32>>,
    /// How far it was sent, and heard here: the microphone and the
    /// loudspeaker ask for their own 20 ms each.
    sent: usize,
    heard: usize,
}

/// The samples from `at` on, as many as `n`; `at` moves past them.
fn next<'a>(samples: &'a [f32], at: &mut usize, n: usize) -> &'a [f32] {
    let from = (*at).min(samples.len());
    let to = from.saturating_add(n).min(samples.len());
    *at = to;
    &samples[from..to]
}

impl Board {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Adds the soundboard to `frame`, 20 ms of one channel about to be
    /// sent, and says whether it did: then the frame is to be sent even
    /// where the gate is shut or one is muted (and is silence before).
    pub fn send(&self, frame: &mut [f32]) -> bool {
        let mut now = self.now();
        let volume = now.volume;
        let Some(clip) = &mut now.sound else {
            return false;
        };
        let samples = next(&clip.samples, &mut clip.sent, frame.len());
        for (to, s) in frame.iter_mut().zip(samples) {
            *to = (*to + s * volume).clamp(-1.0, 1.0);
        }
        !samples.is_empty()
    }

    /// Whether the soundboard has something to send: one's own voice counts
    /// as speaking then.
    pub fn sending(&self) -> bool {
        self.now()
            .sound
            .as_ref()
            .is_some_and(|c| c.sent < c.samples.len())
    }

    /// Adds to `out`, 20 ms of two channels in turn, what is heard here: the
    /// soundboard, which goes on unheard for one who is deafened, and the
    /// tones, which say so to them too.
    pub fn hear(&self, out: &mut [f32], deafened: bool) {
        let mut now = self.now();
        let volume = now.volume;
        let mut add = |samples: &[f32], gain: f32| {
            for (to, s) in out.as_chunks_mut::<2>().0.iter_mut().zip(samples) {
                for channel in to {
                    *channel = (*channel + s * gain).clamp(-1.0, 1.0);
                }
            }
        };
        let frames = crate::voice::FRAME;
        if let Some(clip) = &mut now.sound {
            let samples = next(&clip.samples, &mut clip.heard, frames);
            if !deafened {
                add(samples, volume);
            }
        }
        now.tones
            .retain(|(asked, _, at)| *at > 0 || asked.elapsed() < LATE);
        for (_, samples, at) in &mut now.tones {
            add(next(samples, at, frames), 1.0);
        }
        now.tones.retain(|(_, samples, at)| *at < samples.len());
    }

    fn play(&self, samples: Arc<Vec<f32>>) {
        self.now().sound = Some(Clip {
            samples,
            sent: 0,
            heard: 0,
        });
    }

    fn stop(&self) {
        self.now().sound = None;
    }

    fn volume(&self, volume: f32) {
        self.now().volume = part(volume);
    }

    fn tone(&self, tone: Tone, volume: f32) {
        let samples = tone.samples(volume);
        let mut now = self.now();
        if now.tones.len() < MAX_TONES {
            now.tones.push_back((Instant::now(), samples, 0));
        }
    }
}

// ----------------------------------------------------- starting, stopping

/// The soundboard's side of the worker.
pub(crate) struct Sounds(Arc<Shared>);

struct Shared {
    out: Out,
    board: Board,
    /// Held while what plays changes and is told, so that Kotlin hears it in
    /// the order it happened.
    control: tokio::sync::Mutex<Control>,
    decoding: Arc<Semaphore>,
}

#[derive(Default)]
struct Control {
    /// The sound that plays or is on its way.
    playing: Option<String>,
    /// What brings it, or waits for its end. Ended by whatever comes after.
    task: Option<JoinHandle<()>>,
    /// Decoded already, the one played last at the end.
    kept: VecDeque<(String, Arc<Vec<f32>>)>,
}

/// Where a sound is.
enum From {
    Server { server: String, file: String },
    Own(String),
}

impl Sounds {
    pub(crate) fn new(out: Out, board: Board) -> Self {
        Self(Arc::new(Shared {
            out,
            board,
            control: Default::default(),
            decoding: Arc::new(Semaphore::new(DECODING)),
        }))
    }
}

impl Drop for Sounds {
    fn drop(&mut self) {
        self.0.board.stop();
    }
}

impl Shared {
    async fn tell(&self, update: Update) {
        self.out.tell(engine::Update::Sounds(update)).await;
    }

    async fn play(self: &Arc<Self>, key: String, from: Option<From>, volume: f32) {
        let mut control = self.control.lock().await;
        let same = control.playing.as_ref() == Some(&key);
        self.halt(&mut control);
        if same {
            return self.tell(Update::Playing { key: None }).await;
        }
        self.board.volume(volume);
        control.playing = Some(key.clone());
        self.tell(Update::Playing {
            key: Some(key.clone()),
        })
        .await;
        if let Some(at) = control.kept.iter().position(|(k, _)| *k == key) {
            if let Some((key, samples)) = control.kept.remove(at) {
                self.start(&mut control, key, samples);
            }
            return;
        }
        let this = self.clone();
        control.task = Some(tokio::spawn(async move {
            let read = match from {
                Some(from) => this.read(from).await,
                None => None,
            };
            // Whoever overtakes this one ends it while holding the lock: once
            // it is had here, this is still the sound that is wanted.
            let mut control = this.control.lock().await;
            match read {
                Some(samples) => this.start(&mut control, key, samples),
                None => {
                    control.playing = None;
                    this.tell(Update::Playing { key: None }).await;
                    this.tell(Update::Failed { key }).await;
                }
            }
        }));
    }

    /// Ends what plays or is on its way, without a word.
    fn halt(&self, control: &mut Control) {
        if let Some(task) = control.task.take() {
            task.abort();
        }
        self.board.stop();
        control.playing = None;
    }

    async fn stop(&self) {
        let mut control = self.control.lock().await;
        if control.playing.is_some() {
            self.halt(&mut control);
            self.tell(Update::Playing { key: None }).await;
        }
    }

    async fn forget(&self, key: &str) {
        let mut control = self.control.lock().await;
        control.kept.retain(|(k, _)| k != key);
        if control.playing.as_deref() == Some(key) {
            self.halt(&mut control);
            self.tell(Update::Playing { key: None }).await;
        }
    }

    /// Plays `samples`, keeps them, and has them end when they are over: by
    /// the clock, because nobody may be fetching them.
    fn start(self: &Arc<Self>, control: &mut Control, key: String, samples: Arc<Vec<f32>>) {
        let length = Duration::from_secs_f64(samples.len() as f64 / RATE as f64);
        self.board.play(samples.clone());
        control.kept.push_back((key, samples));
        while control.kept.len() > 1
            && control.kept.iter().map(|(_, s)| s.len()).sum::<usize>() > MAX_KEPT
        {
            control.kept.pop_front();
        }
        let this = self.clone();
        control.task = Some(tokio::spawn(async move {
            tokio::time::sleep(length + TAIL).await;
            let mut control = this.control.lock().await;
            this.board.stop();
            control.playing = None;
            this.tell(Update::Playing { key: None }).await;
        }));
    }

    /// The sound itself, or `None` for whatever is wrong with it.
    async fn read(&self, from: From) -> Option<Arc<Vec<f32>>> {
        let fetched = match &from {
            From::Server { server, file } => {
                if !schatter_proto::is_hex(file, 64) {
                    return None;
                }
                let limits = Limits::new(MAX_BYTES, WITHIN);
                let answer = http::get(server, &format!("/api/file/{file}"), &limits).await;
                answer.ok().filter(|r| r.ok())?.body
            }
            From::Own(_) => Vec::new(),
        };
        let permit = self.decoding.clone().acquire_owned().await.ok()?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let data = match from {
                From::Server { file, .. } => {
                    let hash: String = Sha256::digest(&fetched)
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect();
                    (hash == file).then_some(fetched)?
                }
                From::Own(path) => {
                    let mut data = Vec::new();
                    let file = std::fs::File::open(path).ok()?;
                    // One byte more than is taken, so that a longer one is refused.
                    file.take(MAX_BYTES as u64 + 1)
                        .read_to_end(&mut data)
                        .ok()?;
                    data
                }
            };
            decode(&data).ok().filter(|s| !s.is_empty()).map(Arc::new)
        })
        .await
        .ok()?
    }
}

impl Worker {
    pub(crate) async fn sounds_command(&mut self, cmd: Cmd) {
        let sounds = &self.sounds.0;
        match cmd {
            Cmd::Play {
                key,
                server,
                file,
                path,
                volume,
            } => {
                let from = match (server, file, path) {
                    // Only of a server in the list.
                    (Some(server), Some(file), None) if self.conns.contains_key(&server) => {
                        Some(From::Server { server, file })
                    }
                    (None, None, Some(path)) => Some(From::Own(path)),
                    _ => None,
                };
                sounds.play(key, from, volume).await;
            }
            Cmd::Stop => sounds.stop().await,
            Cmd::Volume { volume } => sounds.board.volume(volume),
            Cmd::Forget { key } => sounds.forget(&key).await,
            Cmd::Tone { tone, volume } => sounds.board.tone(tone, volume),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::FRAME;

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |m, s| m.max(s.abs()))
    }

    /// How often it goes up through zero within `samples`, a second.
    fn pitch(samples: &[f32]) -> f32 {
        let ups = samples
            .windows(2)
            .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
            .count();
        ups as f32 * RATE as f32 / samples.len() as f32
    }

    #[test]
    fn the_tones_are_those_of_the_web_client() {
        for (tone, secs, rises) in [
            (Tone::Join, 0.16, true),
            (Tone::Leave, 0.16, false),
            (Tone::Stream, 0.26, true),
            (Tone::Mute, 0.11, false),
            (Tone::Unmute, 0.11, true),
            (Tone::Deafen, 0.16, false),
            (Tone::Undeafen, 0.16, true),
            // Twice, the second 0.18 s after the first.
            (Tone::Poke, 0.12 + 0.18, true),
        ] {
            let s = tone.samples(1.0);
            let length = s.len() as f32 / RATE as f32;
            assert!((length - secs).abs() < 0.001, "{tone:?} {length}");
            let peak = peak(&s);
            assert!((0.45..=0.5).contains(&peak), "{tone:?} {peak}");
            let one = &s[..(tone.shape().2 * RATE as f32) as usize];
            let (first, last) = (&one[..one.len() / 3], &one[one.len() * 2 / 3..]);
            assert_eq!(pitch(last) > pitch(first), rises, "{tone:?}");
            assert!(s[s.len() - 1].abs() < 0.001, "{tone:?} ends in a click");
        }
        assert!((0.27..=0.3).contains(&peak(&Tone::Join.samples(0.6))));
        assert_eq!(peak(&Tone::Join.samples(0.0)), 0.0);
        assert_eq!(peak(&Tone::Join.samples(f32::NAN)), 0.0);
        assert!(peak(&Tone::Join.samples(9.0)) <= 0.5);
    }

    #[test]
    fn a_sound_goes_to_the_others_and_to_oneself() {
        let board = Board::default();
        let mut mic = [0.25f32; FRAME];
        assert!(!board.send(&mut mic));
        assert_eq!(mic, [0.25; FRAME]);

        board.volume(0.5);
        board.play(Arc::new(vec![0.5; FRAME + 10]));
        assert!(board.sending());
        // With the voice, and without one.
        assert!(board.send(&mut mic));
        assert_eq!(mic, [0.5; FRAME]);
        let mut rest = [0f32; FRAME];
        assert!(board.send(&mut rest));
        assert_eq!((rest[9], rest[10]), (0.25, 0.0));
        assert!(!board.sending());
        assert!(!board.send(&mut rest));

        // Heard at its own pace, in both ears, louder at once.
        let mut out = [0.1f32; FRAME * 2];
        board.hear(&mut out, false);
        assert_eq!(out, [0.35; FRAME * 2]);
        board.volume(7.0);
        let mut out = [0.1f32; FRAME * 2];
        board.hear(&mut out, false);
        assert_eq!((out[19], out[20]), (0.6, 0.1));

        // Never beyond what a sample can be.
        board.play(Arc::new(vec![1.0; FRAME]));
        let mut mic = [0.9f32; FRAME];
        board.send(&mut mic);
        assert_eq!(peak(&mic), 1.0);

        board.play(Arc::new(vec![1.0; FRAME]));
        board.stop();
        assert!(!board.send(&mut [0.0; FRAME]));
    }

    #[test]
    fn one_who_is_deafened_hears_the_tones_and_no_sound() {
        let board = Board::default();
        board.volume(1.0);
        board.play(Arc::new(vec![1.0; FRAME * 2]));
        let mut out = [0f32; FRAME * 2];
        board.hear(&mut out, true);
        assert_eq!(peak(&out), 0.0);
        board.tone(Tone::Deafen, 1.0);
        board.hear(&mut out, true);
        assert!(peak(&out) > 0.1);
        // It went on meanwhile: there is nothing left to hear of it.
        let mut out = [0f32; FRAME * 2];
        board.now().tones.clear();
        board.hear(&mut out, false);
        assert_eq!(peak(&out), 0.0);
    }

    #[test]
    fn tones_have_an_end_and_are_not_heard_late() {
        let board = Board::default();
        for _ in 0..100 {
            board.tone(Tone::Join, 1.0);
        }
        assert_eq!(board.now().tones.len(), MAX_TONES);
        for tone in &mut board.now().tones {
            tone.0 -= LATE;
        }
        let mut out = [0f32; FRAME * 2];
        board.hear(&mut out, false);
        assert_eq!(peak(&out), 0.0);
        assert!(board.now().tones.is_empty());

        board.tone(Tone::Join, 1.0);
        for _ in 0..8 {
            board.hear(&mut out, false);
        }
        assert!(board.now().tones.is_empty());
    }
}
