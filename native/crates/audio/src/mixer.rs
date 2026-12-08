//! Everyone else's sound: a jitter queue per source and their mix.

use crate::codec::{MAX_PACKET_SAMPLES, packet_samples};
use crate::{RATE, lock};
use opus::{Channels, Decoder};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The most sources kept. A frame of a source beyond these is ignored,
/// unless one of the kept ones has gone stale and can make room.
const MAX_SOURCES: usize = 64;
/// The most gains kept: one for each track of a call, which forgets its
/// gain when it ends. The core holds a connection to 512 tracks.
const MAX_GAINS: usize = 1024;
/// A source that got nothing for this long may be dropped for a new one.
const STALE: Duration = Duration::from_secs(5);
/// The most a queue holds, in samples per channel: 200 ms.
const QUEUE_MAX: usize = RATE as usize / 5;
/// What a queue is cut down to when it runs over: 100 ms. Cutting to less
/// than the limit means one gap instead of one at every frame when a
/// sender's clock runs a little fast.
const QUEUE_CUT: usize = RATE as usize / 10;
/// A queue starts to play once it holds this much: 60 ms.
const QUEUE_START: usize = RATE as usize * 60 / 1000;
/// A queue that holds something but has not reached [`QUEUE_START`] after
/// this much playing time (120 ms) plays anyway, so that the last syllable
/// of a sentence is heard and not kept for the start of the next.
const START_WAIT: usize = RATE as usize * 120 / 1000;
/// How long a level stands after the last frame of a source.
const LEVEL_HOLD: Duration = Duration::from_millis(300);
/// Above this the mix is bent towards 1 instead of cut off.
const KNEE: f32 = 0.8;

/// Everyone else's sound. Frames go in with [`push`](Self::push), sound
/// comes out with [`mix`](Self::mix). Cloning is cheap and gives another
/// handle to the same mixer; it may be used from any thread.
#[derive(Clone)]
pub struct Mixer {
    inner: Arc<Inner>,
}

struct Inner {
    sources: Mutex<HashMap<u64, Arc<Source>>>,
    silent: AtomicBool,
    /// How loud each source is played, 0 to 2, where it is not 1.
    gains: Mutex<HashMap<u64, f32>>,
    /// Sound of this side's own (tones, the soundboard), interleaved
    /// stereo: at most [`LOCAL_MAX`].
    local: Mutex<VecDeque<f32>>,
    /// What was played, mono, for the echo canceller: kept only while it
    /// is wanted, at most [`REFERENCE_MAX`].
    reference_on: AtomicBool,
    reference: Mutex<VecDeque<f32>>,
    /// Short sounds of this side's own that may overlap (a game's), unlike
    /// `local`, which plays one after another.
    clips: Mutex<Vec<Clip>>,
    /// The files of the chat that play (sounds, films' sounds), each
    /// with a track of its own.
    tracks: [Mutex<Track>; FILES],
}

/// Files of the chat that play at once, each on a track of its own.
pub const FILES: usize = 3;

/// The most of the file that plays held, in samples: two seconds of
/// stereo. Whoever plays it keeps it filled.
const TRACK_MAX: usize = RATE as usize * 2 * 2;

/// The file of the chat that plays: interleaved stereo, how loud, whether
/// it is held, and how much of it was played since it was last cleared,
/// which is the clock a film's pictures follow.
#[derive(Default)]
struct Track {
    pcm: VecDeque<f32>,
    gain: f32,
    paused: bool,
    played: u64,
}

/// The most of what was played kept for the echo canceller: 300 ms. More
/// is a delay it would not find again.
const REFERENCE_MAX: usize = RATE as usize * 3 / 10;

/// The most sound of this side's own held, in samples: ten seconds of
/// stereo.
const LOCAL_MAX: usize = RATE as usize * 2 * 10;

/// The most clips played at once (a game's sounds). A new one beyond these
/// takes the place of the one with the least left to play.
const MAX_CLIPS: usize = 16;
/// The longest clip taken: 2 s.
const MAX_CLIP: usize = RATE as usize * 2;
/// A clip not begun this long after it was given is not played: late, it
/// would belong to something long past (the sound card was still being
/// opened, or nothing drains the mixer).
const CLIP_LATE: Duration = Duration::from_millis(150);
/// How long a tone may wait for the sound card to open before it is let
/// go: a tone that comes late says something that is not so any more.
const CUE_LATE: Duration = Duration::from_secs(2);

/// A clip being played: mono samples, how far it is, how loud.
struct Clip {
    pcm: Arc<[f32]>,
    at: usize,
    gain: f32,
    given: Instant,
    /// Heard also while deafened: a tone that says one is, and a game's
    /// sounds, which the web client plays deafened too.
    always: bool,
    /// Dropped when it has not begun this long after it was given.
    late: Duration,
}

/// One source. Decoder and queue have a lock each, so that decoding never
/// holds up the sound card's thread.
struct Source {
    decoder: Mutex<Decoding>,
    queue: Mutex<Queue>,
}

struct Decoding {
    decoder: Decoder,
    /// Room for the longest packet, stereo.
    pcm: Vec<f32>,
}

struct Queue {
    /// Interleaved stereo.
    pcm: VecDeque<f32>,
    playing: bool,
    /// Samples per channel that were mixed while this queue was filling.
    waited: usize,
    level: f32,
    last_push: Instant,
}

impl Mixer {
    /// A mixer without sources.
    pub fn new() -> Self {
        Mixer {
            inner: Arc::new(Inner {
                sources: Mutex::new(HashMap::new()),
                silent: AtomicBool::new(false),
                gains: Mutex::new(HashMap::new()),
                local: Mutex::new(VecDeque::new()),
                reference_on: AtomicBool::new(false),
                clips: Mutex::new(Vec::with_capacity(MAX_CLIPS)),
                reference: Mutex::new(VecDeque::new()),
                tracks: std::array::from_fn(|_| {
                    Mutex::new(Track {
                        gain: 1.0,
                        ..Track::default()
                    })
                }),
            }),
        }
    }

    /// One received Opus frame (mono or stereo, 2.5 to 120 ms) of `source`,
    /// an id the caller picks per track. It is decoded into that source's
    /// jitter queue. `contiguous == false` means packets before it were
    /// lost: one frame's worth of them is recovered from the forward error
    /// correction in this packet, or guessed.
    ///
    /// The bytes are not trusted. A frame that is empty, too large or does
    /// not decode is dropped, and so is the frame of a new source when
    /// there are 64 already. A queue never holds more than 200 ms: when it
    /// runs over, the oldest sound goes.
    pub fn push(&self, source: u64, opus: &[u8], contiguous: bool) {
        let Some(samples) = packet_samples(opus) else {
            return;
        };
        let Some(source) = self.source(source) else {
            return;
        };
        let mut decoding = lock(&source.decoder);
        let Decoding { decoder, pcm } = &mut *decoding;
        if !contiguous
            && let Some(room) = pcm.get_mut(..samples * 2)
            && let Ok(got) = decoder.decode_float(opus, room, true)
            && let Some(lost) = room.get(..got * 2)
        {
            source.enqueue(lost);
        }
        if let Ok(got) = decoder.decode_float(opus, pcm, false)
            && let Some(decoded) = pcm.get(..got * 2)
        {
            source.enqueue(decoded);
        }
    }

    /// Forgets `source`, what is queued for it and how loud it is played:
    /// an id used again later is someone else's.
    pub fn remove(&self, source: u64) {
        let removed = lock(&self.inner.sources).remove(&source);
        drop(removed);
        lock(&self.inner.gains).remove(&source);
    }

    /// Forgets all sources, and their gains.
    pub fn clear(&self) {
        let removed = std::mem::take(&mut *lock(&self.inner.sources));
        drop(removed);
        lock(&self.inner.gains).clear();
    }

    /// Fills `out` (interleaved stereo, 48 kHz) with the mix of all
    /// sources, overwriting it. Made for the sound card's thread: it
    /// allocates nothing and holds locks only for as long as copying
    /// takes. The result stays within [-1, 1]: loud mixes are bent, not cut.
    ///
    /// A source plays once 60 ms of it are queued. When its queue runs dry
    /// it is silent and fills up again first.
    pub fn mix(&self, out: &mut [f32]) {
        out.fill(0.0);
        let frames = out.len() / 2;
        let silent = self.inner.silent.load(Ordering::Relaxed);
        {
            let sources = lock(&self.inner.sources);
            let gains = lock(&self.inner.gains);
            for (id, source) in sources.iter() {
                let gain = gains.get(id).copied().unwrap_or(1.0);
                let mut queue = lock(&source.queue);
                let have = queue.pcm.len() / 2;
                if !queue.playing {
                    if have >= QUEUE_START || (have > 0 && queue.waited >= START_WAIT) {
                        queue.playing = true;
                        queue.waited = 0;
                    } else {
                        if have > 0 {
                            queue.waited = queue.waited.saturating_add(frames);
                        }
                        continue;
                    }
                }
                let take = have.min(frames);
                let taken = queue.pcm.drain(..take * 2);
                if silent {
                    drop(taken);
                } else {
                    for (to, from) in out.iter_mut().zip(taken) {
                        *to += from * gain;
                    }
                }
                if take < frames {
                    queue.playing = false;
                }
            }
        }
        {
            let mut local = lock(&self.inner.local);
            let take = local.len().min(out.len());
            let taken = local.drain(..take);
            if silent {
                drop(taken);
            } else {
                for (to, from) in out.iter_mut().zip(taken) {
                    *to += from;
                }
            }
        }
        for track in &self.inner.tracks {
            let mut track = lock(track);
            if !track.paused {
                let take = track.pcm.len().min(out.len()) & !1;
                let gain = track.gain;
                let taken = track.pcm.drain(..take);
                if silent {
                    drop(taken);
                } else {
                    for (to, from) in out.iter_mut().zip(taken) {
                        *to += from * gain;
                    }
                }
                track.played = track.played.saturating_add(take as u64 / 2);
            }
        }
        lock(&self.inner.clips).retain_mut(|clip| {
            if clip.at == 0 && clip.given.elapsed() > clip.late {
                return false;
            }
            let left = clip.pcm.get(clip.at..).unwrap_or_default();
            let take = left.len().min(frames);
            if !silent || clip.always {
                for (frame, sample) in out.as_chunks_mut::<2>().0.iter_mut().zip(&left[..take]) {
                    let sample = sample * clip.gain;
                    frame[0] += sample;
                    frame[1] += sample;
                }
            }
            clip.at += take;
            clip.at < clip.pcm.len()
        });
        // (Silence stays silence under it.)
        for sample in out.iter_mut() {
            *sample = soften(*sample);
        }
        if self.inner.reference_on.load(Ordering::Relaxed) {
            let mut reference = lock(&self.inner.reference);
            for pair in out.as_chunks::<2>().0 {
                reference.push_back((pair[0] + pair[1]) * 0.5);
            }
            let over = reference.len().saturating_sub(REFERENCE_MAX);
            reference.drain(..over);
        }
    }

    /// Keeps what is played for the echo canceller, or stops and forgets it.
    pub fn keep_reference(&self, on: bool) {
        self.inner.reference_on.store(on, Ordering::Relaxed);
        if !on {
            lock(&self.inner.reference).clear();
        }
    }

    /// The oldest `into.len()` samples of what was played (mono), taken
    /// out; silence where less was played.
    pub fn reference(&self, into: &mut [f32]) {
        let mut reference = lock(&self.inner.reference);
        let take = reference.len().min(into.len());
        for (to, from) in into.iter_mut().zip(reference.drain(..take)) {
            *to = from;
        }
        into[take..].fill(0.0);
    }

    /// How loud `source` is played: 0 to 2, 1 as it came.
    pub fn set_gain(&self, source: u64, gain: f32) {
        let gain = if gain.is_finite() {
            gain.clamp(0.0, 2.0)
        } else {
            1.0
        };
        // In the order `mix` takes them.
        let sources = lock(&self.inner.sources);
        let mut gains = lock(&self.inner.gains);
        if (gain - 1.0).abs() < f32::EPSILON {
            gains.remove(&source);
            return;
        }
        if gains.len() >= MAX_GAINS && !gains.contains_key(&source) {
            // Full: what is not playing gives way. A gain asked for is never
            // dropped while one of a source that is gone is kept.
            gains.retain(|id, _| sources.contains_key(id));
            if gains.len() >= MAX_GAINS {
                // All of them playing, which 64 sources cannot be: the
                // oldest asked for are not known, so any one goes.
                if let Some(&any) = gains.keys().next() {
                    gains.remove(&any);
                }
            }
        }
        gains.insert(source, gain);
    }

    /// Plays sound of this side's own (mono, 48 kHz) after what is queued
    /// of it; beyond ten seconds the rest is left off.
    pub fn play_local(&self, mono: &[f32]) {
        let mut local = lock(&self.inner.local);
        for &sample in mono {
            if local.len() + 2 > LOCAL_MAX {
                break;
            }
            let sample = if sample.is_finite() {
                sample.clamp(-1.0, 1.0)
            } else {
                0.0
            };
            local.push_back(sample);
            local.push_back(sample);
        }
    }

    /// Stops sound of this side's own.
    pub fn stop_local(&self) {
        lock(&self.inner.local).clear();
    }

    /// How much sound of this side's own waits to be played, in samples of
    /// the mono sound it was given as.
    pub fn local_queued(&self) -> usize {
        lock(&self.inner.local).len() / 2
    }

    /// Whether sound of this side's own is still to be played.
    pub fn local_left(&self) -> bool {
        !lock(&self.inner.local).is_empty()
            || !lock(&self.inner.clips).is_empty()
            || self.inner.tracks.iter().any(|t| !lock(t).pcm.is_empty())
    }

    /// The track of the file that plays in `slot` (of [`FILES`]); one past
    /// them is none.
    fn track(&self, slot: usize) -> Option<std::sync::MutexGuard<'_, Track>> {
        self.inner.tracks.get(slot).map(|t| lock(t))
    }

    /// Adds stereo frames (interleaved, 48 kHz) to the file that plays in
    /// `slot`, as many as there is room for (two seconds in all); says how
    /// many samples were taken. What is not a number is silence.
    pub fn track_push(&self, slot: usize, stereo: &[f32]) -> usize {
        let Some(mut track) = self.track(slot) else {
            return 0;
        };
        let room = TRACK_MAX.saturating_sub(track.pcm.len()) & !1;
        let take = room.min(stereo.len() & !1);
        track.pcm.extend(stereo[..take].iter().map(|&s| {
            if s.is_finite() {
                s.clamp(-1.0, 1.0)
            } else {
                0.0
            }
        }));
        take
    }

    /// Drops what is held of the file that plays in `slot`, and starts its
    /// clock again from nothing.
    pub fn track_clear(&self, slot: usize) {
        if let Some(mut track) = self.track(slot) {
            track.pcm.clear();
            track.played = 0;
        }
    }

    /// Holds the file that plays in `slot` where it is, or lets it go on.
    pub fn track_pause(&self, slot: usize, paused: bool) {
        if let Some(mut track) = self.track(slot) {
            track.paused = paused;
        }
    }

    /// How loud the file that plays in `slot` is: 0 to 1.
    pub fn track_gain(&self, slot: usize, gain: f32) {
        if let Some(mut track) = self.track(slot) {
            track.gain = if gain.is_finite() {
                gain.clamp(0.0, 1.0)
            } else {
                1.0
            };
        }
    }

    /// Frames of the file that plays in `slot` held, and frames played
    /// since it was last cleared.
    pub fn track_state(&self, slot: usize) -> (usize, u64) {
        self.track(slot)
            .map_or((0, 0), |track| (track.pcm.len() / 2, track.played))
    }

    /// Plays `pcm` (mono, 48 kHz, at most 2 s) once, at `gain` (0 to 1),
    /// on both channels, from the next mix on, over whatever else plays:
    /// a game's sounds, which come close together. Made for sounds of this
    /// machine's own: a clip with a sample that is not a number is not
    /// played. At most 16 play at once; one that has not begun 150 ms
    /// after it was given is dropped.
    pub fn play(&self, pcm: Arc<[f32]>, gain: f32) {
        self.push_clip(pcm, gain, false, CLIP_LATE);
    }

    /// The same, heard also while deafened: a game's sounds, which the web
    /// client plays on a sound of their own that deafening does not touch.
    pub fn play_deafened_too(&self, pcm: Arc<[f32]>, gain: f32) {
        self.push_clip(pcm, gain, true, CLIP_LATE);
    }

    /// A tone of this side's own (`Tone` in the program), heard like a
    /// clip but also while deafened: the tone that says one is deafened
    /// would otherwise never be heard. Tones overlap as in the web client.
    pub fn play_cue(&self, pcm: Arc<[f32]>) {
        self.push_clip(pcm, 1.0, true, CUE_LATE);
    }

    fn push_clip(&self, pcm: Arc<[f32]>, gain: f32, always: bool, late: Duration) {
        let gain = if gain.is_finite() {
            gain.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if gain == 0.0
            || pcm.is_empty()
            || pcm.len() > MAX_CLIP
            || pcm.iter().any(|s| !s.is_finite())
        {
            return;
        }
        let clip = Clip {
            pcm,
            at: 0,
            gain,
            given: Instant::now(),
            always,
            late,
        };
        let mut clips = lock(&self.inner.clips);
        if clips.len() >= MAX_CLIPS {
            let nearest_end = clips
                .iter()
                .enumerate()
                .min_by_key(|(_, c)| c.pcm.len().saturating_sub(c.at))
                .map(|(at, _)| at);
            if let Some(at) = nearest_end {
                // Only a reference is let go of here: the samples are held
                // by whoever made the clip.
                clips.swap_remove(at);
            }
        }
        clips.push(clip);
    }

    /// Clips playing or waiting to.
    pub fn clips(&self) -> usize {
        lock(&self.inner.clips).len()
    }

    /// Recent loudness (RMS, 0 to 1) of one source as it arrived, for a
    /// "speaking" indicator. 0 for a source that is not known, and 0 again
    /// 300 ms after its last frame.
    pub fn level(&self, source: u64) -> f32 {
        let Some(source) = lock(&self.inner.sources).get(&source).cloned() else {
            return 0.0;
        };
        let queue = lock(&source.queue);
        if queue.last_push.elapsed() > LEVEL_HOLD {
            0.0
        } else {
            queue.level
        }
    }

    /// Deafen: while silent, [`mix`](Self::mix) gives silence. The queues
    /// keep draining, so nothing old is heard afterwards.
    pub fn set_silent(&self, silent: bool) {
        self.inner.silent.store(silent, Ordering::Relaxed);
    }

    /// How many sources are kept.
    pub fn sources(&self) -> usize {
        lock(&self.inner.sources).len()
    }

    /// How much sound is queued for `source`, in milliseconds: the delay
    /// the jitter queue adds right now. 0 for a source that is not known.
    pub fn queued_ms(&self, source: u64) -> u32 {
        let Some(source) = lock(&self.inner.sources).get(&source).cloned() else {
            return 0;
        };
        let frames = lock(&source.queue).pcm.len() / 2;
        (frames * 1000 / RATE as usize) as u32
    }

    /// The source of this id, made if there is room for it.
    fn source(&self, id: u64) -> Option<Arc<Source>> {
        if let Some(source) = lock(&self.inner.sources).get(&id) {
            return Some(source.clone());
        }
        // Made outside the lock: this allocates, and `mix` waits for the lock.
        let fresh = Arc::new(Source::new()?);
        let mut stale = Vec::new();
        let mut sources = lock(&self.inner.sources);
        if sources.len() >= MAX_SOURCES && !sources.contains_key(&id) {
            sources.retain(|_, source| {
                let keep = lock(&source.queue).last_push.elapsed() < STALE;
                if !keep {
                    stale.push(source.clone());
                }
                keep
            });
            if sources.len() >= MAX_SOURCES {
                return None;
            }
        }
        let source = sources.entry(id).or_insert(fresh).clone();
        drop(sources);
        // Freed here, not under the lock.
        drop(stale);
        Some(source)
    }
}

impl Default for Mixer {
    fn default() -> Self {
        Self::new()
    }
}

impl Source {
    fn new() -> Option<Source> {
        let decoder = Decoder::new(RATE, Channels::Stereo)
            .map_err(|e| log::warn!("no opus decoder: {e}"))
            .ok()?;
        Some(Source {
            decoder: Mutex::new(Decoding {
                decoder,
                pcm: vec![0.0; MAX_PACKET_SAMPLES * 2],
            }),
            queue: Mutex::new(Queue {
                // Room for a full queue and the longest packet on top, so
                // that it never grows.
                pcm: VecDeque::with_capacity((QUEUE_MAX + MAX_PACKET_SAMPLES) * 2),
                playing: false,
                waited: 0,
                level: 0.0,
                last_push: Instant::now(),
            }),
        })
    }

    /// Decoded sound (interleaved stereo) into the queue.
    fn enqueue(&self, pcm: &[f32]) {
        if pcm.is_empty() {
            return;
        }
        let mut queue = lock(&self.queue);
        let mut power = 0f32;
        for sample in pcm {
            let sample = if sample.is_finite() {
                sample.clamp(-1.0, 1.0)
            } else {
                0.0
            };
            power += sample * sample;
            queue.pcm.push_back(sample);
        }
        if queue.pcm.len() > QUEUE_MAX * 2 {
            let over = queue.pcm.len() - QUEUE_CUT * 2;
            queue.pcm.drain(..over);
        }
        let rms = (power / pcm.len() as f32).sqrt().min(1.0);
        queue.level = if queue.last_push.elapsed() > LEVEL_HOLD {
            rms
        } else {
            rms.max(queue.level * 0.5)
        };
        queue.last_push = Instant::now();
    }
}

/// Straight up to [`KNEE`], then bent so that it never passes 1.
fn soften(sample: f32) -> f32 {
    if !sample.is_finite() {
        return 0.0;
    }
    let size = sample.abs();
    if size <= KNEE {
        return sample;
    }
    let room = 1.0 - KNEE;
    (KNEE + room * ((size - KNEE) / room).tanh()).copysign(sample)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Tone, Voice, noise, rms};
    use crate::{FRAME, purity};

    /// 20 ms of the mix.
    fn listen(mixer: &Mixer) -> Vec<f32> {
        let mut out = vec![9.0; FRAME * 2];
        mixer.mix(&mut out);
        out
    }

    #[test]
    fn files_that_play_at_once_each_have_their_own_track() {
        let mixer = Mixer::new();
        assert_eq!(mixer.track_push(0, &[0.25; 960 * 2]), 960 * 2);
        assert_eq!(mixer.track_push(1, &[0.25; 960 * 2]), 960 * 2);
        mixer.track_pause(2, true);
        // Both are heard together, and each keeps its own clock.
        let out = listen(&mixer);
        assert!(out.iter().all(|&s| (s - soften(0.5)).abs() < 1e-6));
        assert_eq!(mixer.track_state(0), (0, FRAME as u64));
        assert_eq!(mixer.track_state(1), (0, FRAME as u64));
        assert_eq!(mixer.track_state(2), (0, 0));
        mixer.track_clear(1);
        assert_eq!(mixer.track_state(1), (0, 0));
        assert_eq!(mixer.track_state(0), (0, FRAME as u64));
        // One past them is no track.
        assert_eq!(mixer.track_push(FILES, &[0.5; 4]), 0);
        mixer.track_gain(FILES, 0.5);
        mixer.track_pause(FILES, true);
        mixer.track_clear(FILES);
        assert_eq!(mixer.track_state(FILES), (0, 0));
    }

    #[test]
    fn the_file_that_plays_has_its_gain_its_pause_and_its_clock() {
        let mixer = Mixer::new();
        // Two and a half seconds offered: two are taken.
        let offered = vec![0.5f32; RATE as usize * 5];
        assert_eq!(mixer.track_push(0, &offered), RATE as usize * 4);
        assert_eq!(mixer.track_push(0, &[0.5; 7]), 0);
        mixer.track_gain(0, 0.5);
        let out = listen(&mixer);
        assert!(out.iter().all(|&s| (s - soften(0.25)).abs() < 1e-6));
        assert_eq!(mixer.track_state(0).1, FRAME as u64);
        // Held: nothing is played and the clock stands.
        mixer.track_pause(0, true);
        assert!(listen(&mixer).iter().all(|&s| s == 0.0));
        assert_eq!(mixer.track_state(0).1, FRAME as u64);
        mixer.track_pause(0, false);
        mixer.set_silent(true);
        assert!(listen(&mixer).iter().all(|&s| s == 0.0));
        assert_eq!(mixer.track_state(0).1, 2 * FRAME as u64);
        mixer.track_gain(0, f32::NAN);
        mixer.track_clear(0);
        assert_eq!(mixer.track_state(0), (0, 0));
        // An odd sample and what is not a number are not played as noise.
        assert_eq!(mixer.track_push(0, &[f32::INFINITY, f32::NAN, 0.1]), 2);
        mixer.set_silent(false);
        let out = listen(&mixer);
        assert_eq!(&out[..2], &[0.0, 0.0]);
    }

    fn left(stereo: &[f32]) -> Vec<f32> {
        stereo.iter().step_by(2).copied().collect()
    }

    fn right(stereo: &[f32]) -> Vec<f32> {
        stereo.iter().skip(1).step_by(2).copied().collect()
    }

    /// Pushes a frame of every voice and listens for 20 ms, `rounds` times.
    fn talk(mixer: &Mixer, voices: &mut [(u64, &mut Voice)], rounds: usize) -> Vec<f32> {
        let mut heard = Vec::new();
        for _ in 0..rounds {
            for (id, voice) in voices.iter_mut() {
                mixer.push(*id, &voice.frame(), true);
            }
            heard.extend(listen(mixer));
        }
        heard
    }

    /// The last half second of what was heard.
    fn settled(heard: &[f32]) -> &[f32] {
        &heard[heard.len() - 48_000..]
    }

    #[test]
    fn it_is_shared_between_threads() {
        fn shared<T: Send + Sync + Clone>() {}
        shared::<Mixer>();
    }

    #[test]
    fn a_tone_comes_out_as_it_went_in() {
        let mixer = Mixer::new();
        let mut voice = Voice::new(440.0);
        let heard = talk(&mixer, &mut [(1, &mut voice)], 60);
        // Nothing plays before 60 ms are queued.
        assert!(heard[..FRAME * 2 * 2].iter().all(|s| *s == 0.0));
        for side in [left(settled(&heard)), right(settled(&heard))] {
            assert!(purity(&side, 440.0) > 0.9, "{}", purity(&side, 440.0));
            assert!(purity(&side, 1000.0) < 0.01);
            assert!((0.15..0.28).contains(&rms(&side)), "{}", rms(&side));
        }
        // The queue adds its 60 ms and no more.
        assert!(
            (40..=80).contains(&mixer.queued_ms(1)),
            "{}",
            mixer.queued_ms(1)
        );
    }

    #[test]
    fn two_sources_mix_and_one_can_be_removed() {
        let mixer = Mixer::new();
        let (mut low, mut high) = (Voice::new(440.0), Voice::new(1000.0));
        let heard = talk(&mixer, &mut [(1, &mut low), (2, &mut high)], 60);
        let both = left(settled(&heard));
        let (p_low, p_high) = (purity(&both, 440.0), purity(&both, 1000.0));
        assert!(p_low > 0.3 && p_high > 0.3, "{p_low} {p_high}");
        assert!(p_low + p_high > 0.9, "{p_low} {p_high}");
        assert!(rms(&both) > 0.25, "two are louder than one: {}", rms(&both));
        assert_eq!(mixer.sources(), 2);

        mixer.remove(1);
        assert_eq!(mixer.sources(), 1);
        let heard = talk(&mixer, &mut [(2, &mut high)], 60);
        let one = left(settled(&heard));
        assert!(purity(&one, 440.0) < 0.01);
        assert!(purity(&one, 1000.0) > 0.9);

        mixer.remove(2);
        mixer.remove(2);
        mixer.remove(99);
        assert!(listen(&mixer).iter().all(|s| *s == 0.0));
        assert_eq!(mixer.sources(), 0);
    }

    #[test]
    fn clear_forgets_everyone() {
        let mixer = Mixer::new();
        let (mut a, mut b) = (Voice::new(440.0), Voice::new(1000.0));
        talk(&mixer, &mut [(1, &mut a), (2, &mut b)], 10);
        mixer.clear();
        assert_eq!(mixer.sources(), 0);
        assert_eq!(mixer.queued_ms(1), 0);
        assert_eq!(mixer.level(1), 0.0);
        assert!(listen(&mixer).iter().all(|s| *s == 0.0));
    }

    #[test]
    fn silent_gives_silence_and_keeps_draining() {
        let mixer = Mixer::new();
        let mut voice = Voice::new(440.0);
        mixer.set_silent(true);
        let heard = talk(&mixer, &mut [(1, &mut voice)], 100);
        assert!(heard.iter().all(|s| *s == 0.0));
        assert!(mixer.queued_ms(1) <= 80, "{}", mixer.queued_ms(1));
        // The level is of what arrives, deaf or not.
        assert!(mixer.level(1) > 0.1);

        mixer.set_silent(false);
        let heard = talk(&mixer, &mut [(1, &mut voice)], 60);
        assert!(purity(&left(settled(&heard)), 440.0) > 0.9);
    }

    #[test]
    fn stereo_and_short_frames_play_too() {
        let mixer = Mixer::new();
        let mut encoder =
            opus::Encoder::new(RATE, Channels::Stereo, opus::Application::Audio).unwrap();
        let (mut l, mut r) = (Tone::new(440.0), Tone::new(1000.0));
        let mut heard = Vec::new();
        for _ in 0..60 {
            let pcm: Vec<f32> = l
                .frame()
                .into_iter()
                .zip(r.frame())
                .flat_map(|(l, r)| [l, r])
                .collect();
            mixer.push(1, &encoder.encode_vec_float(&pcm, 1500).unwrap(), true);
            heard.extend(listen(&mixer));
        }
        let (l, r) = (left(settled(&heard)), right(settled(&heard)));
        assert!(purity(&l, 440.0) > 0.8, "{}", purity(&l, 440.0));
        assert!(purity(&r, 1000.0) > 0.8, "{}", purity(&r, 1000.0));

        // Frames of 10 ms and of 60 ms, mono.
        for (id, size) in [(2u64, 480usize), (3, 2880)] {
            let mut encoder =
                opus::Encoder::new(RATE, Channels::Mono, opus::Application::Voip).unwrap();
            let mut tone = Tone::new(440.0);
            let mut pcm = Vec::new();
            let mixer = Mixer::new();
            let mut heard = Vec::new();
            while heard.len() < 2 * 96_000 {
                while pcm.len() < size {
                    pcm.extend(tone.frame());
                }
                let frame: Vec<f32> = pcm.drain(..size).collect();
                mixer.push(id, &encoder.encode_vec_float(&frame, 1500).unwrap(), true);
                let mut out = vec![0.0; size * 2];
                mixer.mix(&mut out);
                heard.extend(out);
            }
            let l = left(settled(&heard));
            assert!(purity(&l, 440.0) > 0.9, "{size}: {}", purity(&l, 440.0));
        }
    }

    #[test]
    fn what_is_not_a_frame_is_dropped() {
        let mixer = Mixer::new();
        mixer.push(1, &[], true);
        mixer.push(1, &[], false);
        mixer.push(1, &noise(1_000_000, 3), true);
        mixer.push(1, &noise(MAX_PACKET_SAMPLES * 4, 4), false);
        // None of these made a source.
        assert_eq!(mixer.sources(), 0);

        let mut voice = Voice::new(440.0);
        for seed in 0..2000u64 {
            let len = 1 + (seed as usize * 13) % 600;
            mixer.push(seed % 5, &noise(len, seed), seed % 3 != 0);
            // A real frame, cut short or with bytes turned over.
            let mut frame = voice.frame();
            let at = seed as usize % frame.len();
            if seed % 2 == 0 {
                frame.truncate(at);
            } else {
                frame[at] ^= 0xff;
            }
            mixer.push(7, &frame, seed % 4 != 0);
            let out = listen(&mixer);
            assert!(out.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
            for id in 0..8 {
                assert!(mixer.queued_ms(id) <= 200);
                assert!((0.0..=1.0).contains(&mixer.level(id)));
            }
        }
        assert!(mixer.sources() <= 6);

        // An honest voice is still heard afterwards.
        mixer.clear();
        let mut voice = Voice::new(440.0);
        let heard = talk(&mixer, &mut [(1, &mut voice)], 60);
        assert!(purity(&left(settled(&heard)), 440.0) > 0.9);
    }

    #[test]
    fn a_queue_does_not_grow_past_its_end() {
        let mixer = Mixer::new();
        let mut voice = Voice::new(440.0);
        // Ten seconds arrive at once and nobody listens.
        for _ in 0..500 {
            mixer.push(1, &voice.frame(), true);
            assert!(mixer.queued_ms(1) <= 200, "{}", mixer.queued_ms(1));
        }
        // Five frames arrive for every one that is played.
        for _ in 0..200 {
            for _ in 0..5 {
                mixer.push(1, &voice.frame(), true);
            }
            listen(&mixer);
            assert!(mixer.queued_ms(1) <= 200, "{}", mixer.queued_ms(1));
        }
        // What is left is at most 200 ms of sound, then silence.
        let mut sounding = 0;
        for _ in 0..50 {
            if rms(&listen(&mixer)) > 0.0 {
                sounding += 1;
            }
        }
        assert!((1..=10).contains(&sounding), "{sounding}");
        assert_eq!(mixer.queued_ms(1), 0);
    }

    #[test]
    fn an_empty_queue_is_silent_and_fills_up_again() {
        let mixer = Mixer::new();
        let mut voice = Voice::new(440.0);
        let heard = talk(&mixer, &mut [(1, &mut voice)], 30);
        assert!(rms(settled_ms(&heard, 100)) > 0.1);

        // Nothing arrives: the 60 ms that were queued play, then nothing.
        let mut heard = Vec::new();
        for _ in 0..20 {
            heard.extend(listen(&mixer));
        }
        assert!(settled_ms(&heard, 300).iter().all(|s| *s == 0.0));
        assert_eq!(mixer.queued_ms(1), 0);

        // 40 ms are not enough to start again; 80 are.
        mixer.push(1, &voice.frame(), true);
        mixer.push(1, &voice.frame(), true);
        assert!(listen(&mixer).iter().all(|s| *s == 0.0));
        mixer.push(1, &voice.frame(), true);
        mixer.push(1, &voice.frame(), true);
        assert!(rms(&listen(&mixer)) > 0.05);
        let heard = talk(&mixer, &mut [(1, &mut voice)], 60);
        assert!(purity(&left(settled(&heard)), 440.0) > 0.9);
    }

    fn settled_ms(heard: &[f32], ms: usize) -> &[f32] {
        &heard[heard.len() - ms * 96..]
    }

    #[test]
    fn the_end_of_a_sentence_is_not_kept_back() {
        let mixer = Mixer::new();
        let mut voice = Voice::new(440.0);
        // Warm the codec up elsewhere so that these two frames are loud.
        for _ in 0..10 {
            voice.frame();
        }
        mixer.push(1, &voice.frame(), true);
        mixer.push(1, &voice.frame(), true);
        let mut heard = Vec::new();
        for _ in 0..15 {
            heard.extend(listen(&mixer));
        }
        assert!(rms(&heard) > 0.01, "40 ms were played after a wait");
        assert_eq!(mixer.queued_ms(1), 0);
    }

    #[test]
    fn a_lost_frame_is_made_up_for() {
        let mixer = Mixer::new();
        let mut voice = Voice::new(440.0);
        mixer.push(1, &voice.frame(), true);
        assert_eq!(mixer.queued_ms(1), 20);
        let _lost = voice.frame();
        mixer.push(1, &voice.frame(), false);
        assert_eq!(mixer.queued_ms(1), 60);
        // And with it the tone goes on.
        let mut heard = Vec::new();
        for round in 0..100 {
            let frame = voice.frame();
            if round % 10 == 9 {
                continue;
            }
            mixer.push(1, &frame, round % 10 != 0);
            heard.extend(listen(&mixer));
        }
        let l = left(settled(&heard));
        assert!(purity(&l, 440.0) > 0.7, "{}", purity(&l, 440.0));
    }

    #[test]
    fn sources_have_an_end() {
        let mixer = Mixer::new();
        let mut voice = Voice::new(440.0);
        let frame = voice.frame();
        for id in 0..1000u64 {
            mixer.push(id, &frame, true);
        }
        assert_eq!(mixer.sources(), MAX_SOURCES);
        assert_eq!(mixer.queued_ms(0), 20);
        assert_eq!(mixer.queued_ms(MAX_SOURCES as u64), 0);
        // Those that are in go on.
        mixer.push(0, &frame, true);
        assert_eq!(mixer.queued_ms(0), 40);
        // 64 at full loudness stay within bounds.
        for _ in 0..10 {
            for id in 0..64 {
                mixer.push(id, &voice.frame(), true);
            }
            let out = listen(&mixer);
            assert!(out.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
        }
        // Room is made by removing.
        mixer.remove(0);
        mixer.push(5000, &frame, true);
        assert_eq!(mixer.queued_ms(5000), 20);
        assert_eq!(mixer.sources(), MAX_SOURCES);
    }

    #[test]
    fn a_stale_source_makes_room() {
        let mixer = Mixer::new();
        let frame = Voice::new(440.0).frame();
        for id in 0..MAX_SOURCES as u64 {
            mixer.push(id, &frame, true);
        }
        // Source 3 heard nothing for a long time.
        let long_ago = Instant::now().checked_sub(STALE * 2);
        let Some(long_ago) = long_ago else {
            return; // A machine that has been up for less than ten seconds.
        };
        let old = lock(&mixer.inner.sources).get(&3).cloned().unwrap();
        lock(&old.queue).last_push = long_ago;
        mixer.push(777, &frame, true);
        assert_eq!(mixer.queued_ms(777), 20);
        assert_eq!(mixer.queued_ms(3), 0);
        assert_eq!(mixer.sources(), MAX_SOURCES);
    }

    #[test]
    fn the_level_follows_the_voice() {
        let mixer = Mixer::new();
        assert_eq!(mixer.level(1), 0.0);
        let mut voice = Voice::new(440.0);
        // Read right after a push; tried again should the machine stall
        // for 300 ms in between.
        let mut level = 0.0;
        for _ in 0..20 {
            for _ in 0..10 {
                mixer.push(1, &voice.frame(), true);
            }
            level = mixer.level(1);
            if level > 0.0 {
                break;
            }
        }
        assert!((0.15..0.28).contains(&level), "{level}");
        assert_eq!(mixer.level(2), 0.0);
        std::thread::sleep(LEVEL_HOLD + Duration::from_millis(50));
        assert_eq!(mixer.level(1), 0.0);
    }

    #[test]
    fn loud_is_bent_not_broken() {
        assert_eq!(soften(0.5), 0.5);
        assert_eq!(soften(-0.8), -0.8);
        assert!(soften(1.0) < 1.0 && soften(1.0) > 0.9);
        assert!(soften(100.0) <= 1.0);
        assert!(soften(-100.0) >= -1.0);
        assert!(soften(f32::MAX) <= 1.0);
        assert_eq!(soften(f32::NAN), 0.0);
        assert_eq!(soften(f32::INFINITY), 0.0);
        let mut last = -1.0;
        for step in 0..400 {
            let now = soften(step as f32 / 100.0);
            assert!(now >= last);
            last = now;
        }
    }

    #[test]
    fn odd_and_empty_buffers_are_filled() {
        let mixer = Mixer::new();
        let mut voice = Voice::new(440.0);
        for _ in 0..5 {
            mixer.push(1, &voice.frame(), true);
        }
        mixer.mix(&mut []);
        let mut one = [9.0];
        mixer.mix(&mut one);
        assert_eq!(one, [0.0]);
        let mut odd = [9.0; 101];
        mixer.mix(&mut odd);
        assert_eq!(odd[100], 0.0);
        assert!(odd.iter().all(|s| s.abs() <= 1.0));
    }

    #[test]
    fn a_clip_plays_once_on_both_sides_at_its_gain() {
        let mixer = Mixer::new();
        let clip: Arc<[f32]> = (0..FRAME + 100)
            .map(|i| if i % 2 == 0 { 0.5 } else { -0.5 })
            .collect();
        mixer.play(clip.clone(), 0.5);
        assert_eq!(mixer.clips(), 1);
        let first = listen(&mixer);
        assert_eq!(
            (first[0], first[1], first[2], first[3]),
            (0.25, 0.25, -0.25, -0.25)
        );
        // What is left plays in the next mix, then the clip is gone.
        let second = listen(&mixer);
        assert!(second[..200].iter().all(|s| s.abs() == 0.25));
        assert!(second[200..].iter().all(|s| *s == 0.0));
        assert_eq!(mixer.clips(), 0);
        assert!(listen(&mixer).iter().all(|s| *s == 0.0));
        // Deafened: not heard, and gone all the same.
        mixer.set_silent(true);
        mixer.play(clip.clone(), 1.0);
        assert!(listen(&mixer).iter().all(|s| *s == 0.0));
        listen(&mixer);
        assert_eq!(mixer.clips(), 0);
        mixer.set_silent(false);
        // With a voice, both are heard, and the sum stays within bounds.
        let mut voice = Voice::new(440.0);
        for _ in 0..5 {
            mixer.push(1, &voice.frame(), true);
            mixer.play(clip.clone(), 1.0);
            let out = listen(&mixer);
            assert!(out.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
        }
    }

    #[test]
    fn a_tone_is_heard_deafened_and_overlaps_the_one_before() {
        let mixer = Mixer::new();
        let tone: Arc<[f32]> = (0..FRAME * 2)
            .map(|i| if i % 2 == 0 { 0.4 } else { -0.4 })
            .collect();
        // Deafened, a clip is not heard; a tone that says so is, and so
        // is a game's sound, as in the web client.
        mixer.set_silent(true);
        mixer.play(tone.clone(), 1.0);
        assert!(listen(&mixer).iter().all(|s| *s == 0.0));
        mixer.play_cue(tone.clone());
        assert!(listen(&mixer).iter().any(|s| s.abs() > 0.3));
        mixer.play_deafened_too(tone.clone(), 1.0);
        assert!(listen(&mixer).iter().any(|s| s.abs() > 0.3));
        // Two tones close together are both heard, one over the other.
        mixer.set_silent(false);
        mixer.play_cue(tone.clone());
        mixer.play_cue(tone.clone());
        let both = listen(&mixer);
        assert!(both.iter().any(|s| s.abs() > 0.7), "overlapping");
        assert!(both.iter().all(|s| s.abs() <= 1.0));
        // One that is not made of numbers is not played at all.
        let before = mixer.clips();
        mixer.play_cue(vec![f32::NAN; 10].into());
        assert_eq!(mixer.clips(), before);
    }

    #[test]
    fn clips_that_cannot_be_are_not_played_and_there_is_an_end() {
        let mixer = Mixer::new();
        let ok: Arc<[f32]> = vec![0.1; 100].into();
        for (clip, gain) in [
            (ok.clone(), 0.0),
            (ok.clone(), -1.0),
            (ok.clone(), f32::NAN),
            (Arc::from(Vec::new()), 1.0),
            (vec![0.1, f32::NAN].into(), 1.0),
            (vec![f32::INFINITY].into(), 1.0),
            (vec![0.1; MAX_CLIP + 1].into(), 1.0),
        ] {
            mixer.play(clip, gain);
        }
        assert_eq!(mixer.clips(), 0);
        // More than may play at once: the newest are kept.
        let long: Arc<[f32]> = vec![0.01; RATE as usize].into();
        for _ in 0..MAX_CLIPS {
            mixer.play(long.clone(), 1.0);
        }
        mixer.play(ok.clone(), 1.0);
        listen(&mixer);
        assert_eq!(mixer.clips(), MAX_CLIPS - 1, "the short one ended");
        for _ in 0..1000 {
            mixer.play(long.clone(), f32::MAX);
        }
        assert_eq!(mixer.clips(), MAX_CLIPS);
        let out = listen(&mixer);
        assert!(out.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
    }

    #[test]
    fn a_clip_too_late_is_not_played() {
        let mixer = Mixer::new();
        mixer.play(vec![0.5; 100].into(), 1.0);
        std::thread::sleep(CLIP_LATE + Duration::from_millis(50));
        assert!(listen(&mixer).iter().all(|s| *s == 0.0));
        assert_eq!(mixer.clips(), 0);
    }

    #[test]
    fn many_threads_push_while_one_listens() {
        let mixer = Mixer::new();
        let pushers: Vec<_> = (0..4u64)
            .map(|id| {
                let mixer = mixer.clone();
                std::thread::spawn(move || {
                    let mut voice = Voice::new(300.0 + 100.0 * id as f32);
                    for round in 0..200 {
                        mixer.push(id, &voice.frame(), true);
                        if round % 50 == 49 {
                            mixer.remove(id);
                        }
                    }
                })
            })
            .collect();
        for _ in 0..200 {
            let out = listen(&mixer);
            assert!(out.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
        }
        for pusher in pushers {
            pusher.join().unwrap();
        }
        assert!(mixer.sources() <= 4);
    }

    // fix-09: R13-5, gains go with their source
    // (`docs/review/verify-08-native-memory.md`).

    /// How loud `source` is heard: the RMS of the mix once 200 ms of a
    /// voice were pushed to it.
    fn loudness(mixer: &Mixer, source: u64) -> f32 {
        let mut voice = Voice::new(440.0);
        let mut heard = Vec::new();
        for _ in 0..10 {
            mixer.push(source, &voice.frame(), true);
            heard.extend(listen(mixer));
        }
        rms(&heard[heard.len() - FRAME * 4..])
    }

    #[test]
    fn r13_5_control_a_gain_of_nothing_is_silence() {
        let mixer = Mixer::new();
        let full = loudness(&mixer, 1);
        assert!(full > 0.05, "{full}");
        mixer.set_gain(2, 0.0);
        assert!(loudness(&mixer, 2) < 0.001);
    }

    /// A track id that carried a muted person and is used again for someone
    /// without a volume (for whom no gain is set).
    #[test]
    fn r13_5_a_removed_source_takes_its_gain_with_it() {
        let mixer = Mixer::new();
        let full = loudness(&mixer, 1);
        mixer.set_gain(7, 0.0);
        assert!(loudness(&mixer, 7) < 0.001);
        mixer.remove(7);
        let again = loudness(&mixer, 7);
        assert!(
            again > full * 0.8,
            "the new source 7 is heard at {again}, not {full}"
        );
        // And the end of a call forgets them all.
        mixer.set_gain(8, 0.0);
        mixer.clear();
        let again = loudness(&mixer, 8);
        assert!(again > full * 0.8, "{again}");
    }

    /// 256 tracks of a muted person came and went; the next is muted too.
    #[test]
    fn r13_5_a_muted_person_stays_muted_after_256_tracks() {
        let mixer = Mixer::new();
        for track in 0..(MAX_SOURCES * 4) as u64 {
            mixer.set_gain(track, 0.0);
            mixer.push(track, &Voice::new(440.0).frame(), true);
            mixer.remove(track);
        }
        assert_eq!(mixer.sources(), 0);
        mixer.set_gain(10_000, 0.0);
        let heard = loudness(&mixer, 10_000);
        assert!(heard < 0.001, "the muted person is heard at {heard}");
    }

    /// Gains set and never removed, past what is kept: the newest asked for
    /// still holds, and the map has an end.
    #[test]
    fn r13_5_a_gain_asked_for_holds_when_the_map_is_full() {
        let mixer = Mixer::new();
        for track in 0..(MAX_GAINS * 2) as u64 {
            mixer.set_gain(track, 0.5);
        }
        assert!(lock(&mixer.inner.gains).len() <= MAX_GAINS);
        mixer.set_gain(1 << 40, 0.0);
        assert!(loudness(&mixer, 1 << 40) < 0.001);
    }
}
