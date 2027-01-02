//! What the phone's own threads have of the call: the microphone, what is
//! to be heard, and the pictures of the screens that are watched.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use schatter_audio::{Mixer, VoiceEncoder};
use schatter_core::voice::VideoCodec;
use schatter_gate::{Gate, Settings};
use tokio::sync::mpsc;

use super::FRAME;
use crate::sounds::Board;

/// A pause in capture longer than this makes the gate forget what it held:
/// it is from before.
const CAPTURE_GAP: Duration = Duration::from_millis(200);
/// Frames of the microphone that may wait for the call: 160 ms. Late sound
/// is worth nothing, so past them they are dropped.
pub(super) const MIC_WAITS: usize = 8;
/// The most volumes kept; one that is 1 is not kept at all.
const MAX_VOLUMES: usize = 4096;
/// Pictures of one screen that may wait for the phone's decoder.
const MAX_PICTURES: usize = 30;
/// Bytes of pictures that may wait, of all screens together.
const MAX_PICTURE_BYTES: usize = 8 * 1024 * 1024;
/// With nobody asking for pictures this long, none are kept, and no whole
/// ones are asked of whoever shares.
const NOBODY_LOOKS: Duration = Duration::from_secs(2);
/// The longest one asks for a picture at a time: well under
/// [`NOBODY_LOOKS`], so that whoever waits counts as looking.
const LOOK_AT_MOST: Duration = Duration::from_secs(1);

/// The doors for sound and pictures: cheap to clone, never waits.
#[derive(Clone)]
pub struct Sound {
    pub(super) shared: Arc<Shared>,
}

/// One encoded picture of a watched screen.
#[derive(Debug)]
pub struct Picture {
    pub user: String,
    /// `video/x-vnd.on2.vp8` or `video/avc`.
    pub mime: &'static str,
    /// Can be shown without the ones before it.
    pub key: bool,
    pub data: Vec<u8>,
}

/// One encoded frame of the microphone, and at which sample it was spoken.
pub(super) type Spoken = (Vec<u8>, u64);

pub(super) struct Shared {
    pub(super) mixer: Mixer,
    /// What makes frames of the microphone's sound. Held by whoever
    /// captures, for as long as that takes: 20 ms of a second one are
    /// dropped.
    capture: Mutex<Capture>,
    /// Where they go while there is a call.
    line: Mutex<Option<mpsc::Sender<Spoken>>>,
    /// [`Settings`], packed.
    gate: AtomicU32,
    /// Whether the microphone is to be sent at all.
    open: AtomicBool,
    /// Whether what is sent now reaches anybody.
    up: AtomicBool,
    /// Whether the gate hears a voice.
    speaking: AtomicBool,
    /// When the microphone and the player last came by, in milliseconds
    /// since `born`.
    born: Instant,
    heard: AtomicU64,
    played: AtomicU64,
    /// The soundboard: what plays of it is mixed in here.
    board: Board,
    /// How loud someone is, or (`true`) the sound of their screen.
    volumes: Mutex<BTreeMap<(String, bool), f32>>,
    pub(super) stage: Stage,
}

struct Capture {
    gate: Gate,
    encoder: Option<VoiceEncoder>,
    /// Where in the microphone's time the next frame lies, in samples: a
    /// pause arrives as a pause, however long nothing was sent.
    at: u64,
    began: Option<Instant>,
    last: Option<Instant>,
    was_open: bool,
}

/// These locks guard what stays usable whatever happened to a thread.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The lock, or nothing if someone holds it: for threads that must not wait.
fn try_lock<T>(mutex: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    match mutex.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

impl Default for Sound {
    fn default() -> Self {
        let settings = Settings::default();
        Self {
            shared: Arc::new(Shared {
                mixer: Mixer::new(),
                capture: Mutex::new(Capture {
                    gate: Gate::new(settings),
                    encoder: VoiceEncoder::new()
                        .map_err(|e| log::error!("no opus encoder: {e}"))
                        .ok(),
                    at: 0,
                    began: None,
                    last: None,
                    was_open: false,
                }),
                line: Mutex::new(None),
                gate: AtomicU32::new(settings.pack()),
                open: AtomicBool::new(false),
                up: AtomicBool::new(false),
                speaking: AtomicBool::new(false),
                born: Instant::now(),
                heard: AtomicU64::new(0),
                played: AtomicU64::new(0),
                board: Board::default(),
                volumes: Mutex::new(BTreeMap::new()),
                stage: Stage::default(),
            }),
        }
    }
}

impl Sound {
    pub fn new() -> Self {
        Self::default()
    }

    /// 20 ms from the microphone, one channel, −1 to 1. To be handed over
    /// while muted too: nothing of it is looked at then.
    pub fn mic(&self, samples: &[f32]) {
        if samples.len() != FRAME {
            return;
        }
        let shared = &self.shared;
        shared.heard.store(shared.now(), Ordering::Relaxed);
        shared.capture(Some(samples));
    }

    /// What comes from now on is another microphone: how loud the person is
    /// on this one the gate has yet to learn.
    pub fn new_mic(&self) {
        lock(&self.shared.capture).gate.forget();
    }

    /// Fills `out` (two channels, one after the other in turn) with what is
    /// to be heard now.
    pub fn speaker(&self, out: &mut [f32]) {
        let shared = &self.shared;
        shared.played.store(shared.now(), Ordering::Relaxed);
        // 20 ms at a time through the mixer's own queue, so that it is as long
        // as it is, and as loud as it is now.
        let mut board = [0f32; FRAME];
        if shared.board.hear(&mut board) {
            shared.mixer.play_local(&board);
        }
        shared.mixer.mix(out);
    }

    /// The next picture of a watched screen, if one is there in time. The
    /// first of each screen, and the first after any that were lost, is a
    /// whole one. For one taker, who waits a second at most.
    pub fn picture(&self, within: Duration) -> Option<Picture> {
        self.shared.stage.take(within.min(LOOK_AT_MOST))
    }

    /// A picture did not reach the decoder: the screen goes on with a whole
    /// one.
    pub(crate) fn lost(&self, user: &str) {
        self.shared.stage.broken(user);
    }

    /// Plays a sound of the soundboard (one channel, 48 kHz) to everyone in
    /// the call and here, in place of one that plays, and whether or not the
    /// microphone is open. Says whether it plays: not outside a call, nor for
    /// someone who is not passed on. While muted it is heard here only, as in
    /// the other clients: the server passes on nothing of someone shown as
    /// muted.
    pub fn play(&self, samples: Arc<[f32]>, gain: f32) -> bool {
        let shared = &self.shared;
        if !shared.up.load(Ordering::Relaxed) || samples.is_empty() {
            return false;
        }
        shared.mixer.stop_local();
        shared.board.volume(gain);
        shared.board.play(samples);
        true
    }

    /// How loud the soundboard is, 0 to 1: what plays takes it at once.
    pub fn volume(&self, gain: f32) {
        self.shared.board.volume(gain);
    }

    /// Stops the sound of the soundboard.
    pub fn stop(&self) {
        self.shared.board.stop();
        self.shared.mixer.stop_local();
    }

    /// Whether a sound of the soundboard is still being sent.
    pub fn playing(&self) -> bool {
        self.shared.board.sending()
    }

    /// A short tone (two seconds at most) heard here only, over whatever
    /// else plays, and also while deafened: someone came, or left.
    pub fn cue(&self, samples: Arc<[f32]>) {
        self.shared.mixer.play_cue(samples);
    }
}

impl Shared {
    fn now(&self) -> u64 {
        u64::try_from(self.born.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn since(&self, at: &AtomicU64) -> Duration {
        Duration::from_millis(self.now().saturating_sub(at.load(Ordering::Relaxed)))
    }

    /// How long nobody took sound to play, and gave none of a microphone.
    pub(super) fn player_away(&self) -> Duration {
        self.since(&self.played)
    }

    pub(super) fn mic_away(&self) -> Duration {
        self.since(&self.heard)
    }

    /// 20 ms of the call's sound of its own: the microphone if it is there
    /// and open, through the gate, and the soundboard over it. What the
    /// gate does not let through is not sent at all.
    pub(super) fn capture(&self, mic: Option<&[f32]>) {
        let Some(mut capture) = try_lock(&self.capture) else {
            return;
        };
        let line = try_lock(&self.line).and_then(|line| line.clone());
        let Some(line) = line else {
            capture.was_open = false;
            return;
        };
        let Capture {
            gate,
            encoder,
            at,
            began,
            last,
            was_open,
        } = &mut *capture;
        let now = Instant::now();
        if last.is_some_and(|last| now.duration_since(last) > CAPTURE_GAP) {
            gate.reset();
            // Nothing came for a while: the clock went on. Whole frames,
            // from when capture began, so that jitter does not show.
            let since = began.map_or(0, |b| now.duration_since(b).as_millis());
            let frames = u64::try_from(since / 20).unwrap_or(0);
            *at = (*at).max(frames.saturating_mul(FRAME as u64));
        }
        began.get_or_insert(now);
        *last = Some(now);
        let this = *at;
        *at = at.saturating_add(FRAME as u64);

        let open = mic.is_some() && self.open.load(Ordering::Relaxed);
        if open && !*was_open {
            gate.reset();
        }
        *was_open = open;
        let wanted = Settings::unpack(self.gate.load(Ordering::Relaxed));
        if wanted != gate.settings() {
            gate.set(wanted);
        }
        let voice = match mic {
            Some(pcm) if open => gate.process(pcm).is_some(),
            _ => false,
        };
        self.speaking
            .store(open && gate.speaking(), Ordering::Relaxed);

        let mut out = [0f32; FRAME];
        let playing = self.board.send(&mut out);
        if voice && let Some(voice) = gate.sent() {
            for (to, from) in out.iter_mut().zip(voice) {
                *to = (*to + from).clamp(-1.0, 1.0);
            }
        }
        if (voice || playing)
            && let Some(encoder) = encoder
            && let Ok(frame) = encoder.encode(&out)
        {
            let _ = line.try_send((frame, this));
        }
    }

    /// Whether this person is heard to speak now, or a sound of theirs.
    pub(super) fn speaking(&self) -> bool {
        (self.speaking.load(Ordering::Relaxed)
            && self.open.load(Ordering::Relaxed)
            && self.mic_away() < CAPTURE_GAP)
            || self.board_plays()
    }

    pub(super) fn board_plays(&self) -> bool {
        self.board.sending()
    }

    /// Where the microphone's frames go from here on; `None`: nowhere, and
    /// nothing is heard of it.
    pub(super) fn set_line(&self, line: Option<mpsc::Sender<Spoken>>) {
        if line.is_none() {
            self.open.store(false, Ordering::Relaxed);
            self.up.store(false, Ordering::Relaxed);
            // The next call may be held in the other hand.
            lock(&self.capture).gate.forget();
        }
        let old = std::mem::replace(&mut *lock(&self.line), line);
        drop(old);
    }

    pub(super) fn set_open(&self, open: bool) {
        self.open.store(open, Ordering::Relaxed);
    }

    pub(super) fn set_up(&self, up: bool) {
        self.up.store(up, Ordering::Relaxed);
    }

    pub(super) fn set_gate(&self, settings: Settings) {
        self.gate.store(settings.pack(), Ordering::Relaxed);
    }

    pub(super) fn set_volume(&self, user: String, screen: bool, gain: f32) {
        let gain = if gain.is_finite() {
            gain.clamp(0.0, 2.0)
        } else {
            1.0
        };
        let mut volumes = lock(&self.volumes);
        let key = (user, screen);
        if gain == 1.0 {
            volumes.remove(&key);
        } else if volumes.len() < MAX_VOLUMES || volumes.contains_key(&key) {
            volumes.insert(key, gain);
        }
    }

    pub(super) fn volume(&self, user: &str, screen: bool) -> f32 {
        let key = (user.to_owned(), screen);
        lock(&self.volumes).get(&key).copied().unwrap_or(1.0)
    }
}

/// The pictures on their way to the phone's decoder.
#[derive(Default)]
pub(super) struct Stage {
    screens: Mutex<Screens>,
    came: Condvar,
}

#[derive(Default)]
struct Screens {
    queue: VecDeque<Picture>,
    /// Bytes in `queue`.
    bytes: usize,
    /// The screens that are watched. Pictures of others are not taken.
    watched: BTreeMap<String, Screen>,
    /// When a picture was last asked for.
    looked: Option<Instant>,
}

#[derive(Default)]
struct Screen {
    waiting: usize,
    /// Going on: a whole picture was taken and nothing lost since. What
    /// follows a lost picture builds on something that is not there.
    going: bool,
}

impl Screens {
    fn looks(&self) -> bool {
        self.looked.is_some_and(|at| at.elapsed() < NOBODY_LOOKS)
    }

    /// Drops what waits of a screen; it goes on with a whole picture.
    fn cut(&mut self, user: &str) {
        if let Some(screen) = self.watched.get_mut(user) {
            screen.going = false;
            if screen.waiting == 0 {
                return;
            }
            screen.waiting = 0;
        }
        self.queue.retain(|p| p.user != user);
        self.bytes = self.queue.iter().map(|p| p.data.len()).sum();
    }
}

impl Stage {
    pub(super) fn watch(&self, user: &str) {
        lock(&self.screens)
            .watched
            .entry(user.to_owned())
            .or_default();
    }

    pub(super) fn unwatch(&self, user: &str) {
        let mut screens = lock(&self.screens);
        screens.cut(user);
        screens.watched.remove(user);
    }

    pub(super) fn clear(&self) {
        let mut screens = lock(&self.screens);
        screens.watched.clear();
        screens.queue.clear();
        screens.bytes = 0;
    }

    pub(super) fn watched(&self, user: &str) -> bool {
        lock(&self.screens).watched.contains_key(user)
    }

    /// The decoder could not go on with a screen.
    pub(super) fn broken(&self, user: &str) {
        lock(&self.screens).cut(user);
    }

    /// Whether a whole picture is to be asked for: the screen cannot go on
    /// without one, and somebody looks.
    pub(super) fn wants_whole(&self, user: &str) -> bool {
        let screens = lock(&self.screens);
        screens.looks() && screens.watched.get(user).is_some_and(|s| !s.going)
    }

    /// Takes a picture that came, or drops it: of a screen nobody watches,
    /// one that cannot be shown for want of another, or one too many.
    pub(super) fn put(&self, user: &str, codec: VideoCodec, data: &[u8], contiguous: bool) {
        let key = is_whole(codec, data);
        let mut guard = lock(&self.screens);
        let screens = &mut *guard;
        let looks = screens.looks();
        let bytes = screens.bytes.saturating_add(data.len());
        let Some(screen) = screens.watched.get_mut(user) else {
            return;
        };
        if !looks || screen.waiting >= MAX_PICTURES || bytes > MAX_PICTURE_BYTES {
            screens.cut(user);
        } else if !contiguous {
            // What waits already can still be shown.
            screen.going = false;
        }
        let room = screens.bytes.saturating_add(data.len()) <= MAX_PICTURE_BYTES;
        let Some(screen) = screens.watched.get_mut(user) else {
            return;
        };
        if !looks || !room || !(key || screen.going) {
            return;
        }
        screen.going = true;
        screen.waiting += 1;
        screens.bytes += data.len();
        screens.queue.push_back(Picture {
            user: user.to_owned(),
            mime: match codec {
                VideoCodec::Vp8 => "video/x-vnd.on2.vp8",
                VideoCodec::H264 => "video/avc",
            },
            key,
            data: data.to_vec(),
        });
        drop(guard);
        self.came.notify_one();
    }

    fn take(&self, within: Duration) -> Option<Picture> {
        let until = Instant::now() + within;
        let mut screens = lock(&self.screens);
        loop {
            screens.looked = Some(Instant::now());
            if let Some(picture) = screens.queue.pop_front() {
                screens.bytes = screens.bytes.saturating_sub(picture.data.len());
                if let Some(screen) = screens.watched.get_mut(&picture.user) {
                    screen.waiting = screen.waiting.saturating_sub(1);
                }
                return Some(picture);
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            screens = self
                .came
                .wait_timeout(screens, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

/// Whether a picture can be shown without the ones before it.
fn is_whole(codec: VideoCodec, data: &[u8]) -> bool {
    match codec {
        VideoCodec::Vp8 => data.first().is_some_and(|b| b & 1 == 0),
        // A NAL unit of type 5 (IDR) after a start code.
        VideoCodec::H264 => data
            .windows(4)
            .any(|w| matches!(w, [0, 0, 1, nal] if nal & 0x1f == 5)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: [u8; 3] = [0x10, 1, 2];
    const DELTA: [u8; 3] = [0x11, 1, 2];

    fn put(stage: &Stage, user: &str, data: &[u8]) {
        stage.put(user, VideoCodec::Vp8, data, true);
    }

    fn take(stage: &Stage) -> Option<Picture> {
        stage.take(Duration::ZERO)
    }

    #[test]
    fn a_screen_starts_and_goes_on_with_a_whole_picture() {
        let stage = Stage::default();
        put(&stage, "ada", &WHOLE);
        assert!(take(&stage).is_none(), "nobody watches her");
        stage.watch("ada");
        assert!(stage.wants_whole("ada"));
        put(&stage, "ada", &DELTA);
        assert!(take(&stage).is_none());
        put(&stage, "ada", &WHOLE);
        put(&stage, "ada", &DELTA);
        assert!(!stage.wants_whole("ada"));
        assert!(take(&stage).unwrap().key);
        assert!(!take(&stage).unwrap().key);

        // One was lost on the way.
        stage.put("ada", VideoCodec::Vp8, &DELTA, false);
        assert!(stage.wants_whole("ada"));
        put(&stage, "ada", &DELTA);
        assert!(take(&stage).is_none());
        put(&stage, "ada", &WHOLE);
        assert!(take(&stage).unwrap().key);

        // The decoder gave up; and nobody watches any more.
        stage.broken("ada");
        assert!(stage.wants_whole("ada"));
        put(&stage, "ada", &WHOLE);
        stage.unwatch("ada");
        assert!(take(&stage).is_none());
    }

    #[test]
    fn what_waits_has_an_end() {
        let stage = Stage::default();
        for user in ["ada", "ben"] {
            stage.watch(user);
        }
        // Nobody asks for pictures: none are kept, and none asked for.
        put(&stage, "ada", &WHOLE);
        assert!(!stage.wants_whole("ada"));
        assert_eq!(lock(&stage.screens).bytes, 0);
        assert!(take(&stage).is_none());

        put(&stage, "ada", &WHOLE);
        put(&stage, "ben", &WHOLE);
        for _ in 0..1000 {
            put(&stage, "ada", &DELTA);
        }
        // Hers ran over and waits for a whole one; his is still there.
        assert_eq!(take(&stage).unwrap().user, "ben");
        assert!(take(&stage).is_none() && stage.wants_whole("ada"));

        let mut large = vec![0u8; MAX_PICTURE_BYTES / 2];
        for _ in 0..5 {
            put(&stage, "ada", &large);
            assert!(lock(&stage.screens).bytes <= MAX_PICTURE_BYTES);
        }
        large.resize(MAX_PICTURE_BYTES + 1, 0);
        put(&stage, "ben", &large);
        assert!(lock(&stage.screens).bytes <= MAX_PICTURE_BYTES);
        stage.clear();
        assert!(take(&stage).is_none());
        assert_eq!(lock(&stage.screens).bytes, 0);
    }

    #[test]
    fn whoever_waits_for_a_picture_is_woken() {
        let sound = Sound::new();
        let stage = sound.clone();
        stage.shared.stage.watch("ada");
        let waits = std::thread::spawn(move || sound.picture(Duration::from_secs(60)));
        std::thread::sleep(Duration::from_millis(50));
        put(&stage.shared.stage, "ada", &WHOLE);
        assert!(waits.join().unwrap().is_some());
    }

    #[test]
    fn without_a_call_nothing_is_taken() {
        let sound = Sound::new();
        assert!(!sound.play([0.5; 480].into(), 1.0) && !sound.playing());
        sound.mic(&[0.5; FRAME]);
        sound.mic(&[f32::NAN; 3]);
        let mut out = [1.0; FRAME * 2];
        sound.speaker(&mut out);
        assert!(out.iter().all(|s| *s == 0.0));
    }

    /// How loud someone was in one call, or at one microphone, keeps nobody
    /// out of the next.
    #[test]
    fn a_new_call_and_a_new_microphone_learn_the_person_anew() {
        use schatter_gate::corpus::sentence;
        let sound = Sound::new();
        let shared = &sound.shared;
        let sent = |db: f64| {
            let said = sentence(db, 1.0, 1.0, 4).samples;
            let (frames, _) = said.as_chunks::<FRAME>();
            let open = |frame: &&[f32; FRAME]| {
                sound.mic(&frame[..]);
                shared.speaking()
            };
            frames.iter().filter(open).count()
        };
        let begin = || {
            let (line, spoken) = mpsc::channel(8);
            shared.set_line(Some(line));
            shared.set_open(true);
            spoken
        };
        let call = begin();
        let first = sent(-43.0);
        assert!(first > 50, "{first} frames");
        for _ in 0..4 {
            sent(-15.0);
        }
        shared.set_line(None);
        drop(call);
        let _call = begin();
        let again = sent(-43.0);
        assert!(
            again * 10 > first * 9,
            "{again} of {first} in the next call"
        );
        for _ in 0..4 {
            sent(-15.0);
        }
        sound.new_mic();
        let again = sent(-43.0);
        assert!(
            again * 10 > first * 9,
            "{again} of {first} at the next microphone"
        );
    }

    #[test]
    fn volumes_are_held_to_a_range_and_a_number() {
        let sound = Sound::new();
        let shared = &sound.shared;
        shared.set_volume("ada".into(), false, 9.0);
        shared.set_volume("ada".into(), true, f32::NAN);
        assert_eq!(shared.volume("ada", false), 2.0);
        assert_eq!(shared.volume("ada", true), 1.0);
        for n in 0..MAX_VOLUMES * 2 {
            shared.set_volume(n.to_string(), false, 0.5);
        }
        assert_eq!(lock(&shared.volumes).len(), MAX_VOLUMES);
        shared.set_volume("ada".into(), false, 1.0);
        assert_eq!(shared.volume("ada", false), 1.0);
    }
}
