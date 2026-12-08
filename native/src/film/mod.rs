//! The file of the chat that plays: a sound or a film, one at a time, on
//! one thread (`film`), with what a browser's controls offer: pause and
//! play, seeking, a volume, the time.
//!
//! The net thread fetches the file and holds it to the hash its author
//! signed; only then is it handed to [`Player::start`], as its bytes. A
//! film or a sound is read here ([`mp4`], [`mkv`], [`ogg`], [`wav`],
//! [`flac`], [`mpa`]): where every packet lies and when it plays, never
//! more of it decoded than is about to be played. Its pictures are decoded
//! by OpenH264 (H.264), `vp8-decoder` (VP8) or `fabric_vp9` (VP9), its
//! sound by symphonia, libopus or here ([`audio`]). The sound goes to the mixer's track
//! for the file that plays, and the pictures follow what of it the sound
//! card has played; without sound (none, or no card draining it) they
//! follow the wall clock. At most [`QUEUE`] pictures are decoded ahead,
//! each made no larger than [`FIT`]. The window draws the newest picture
//! from one [`Pixels`], and the time and the sliders from Rune's live
//! values, which this thread sets: nothing of the chat is built again
//! while a film plays.
//!
//! Everything in a film is anyone's: what does not read, what is larger or
//! longer than the bounds, and a decoder that fails again and again end
//! the playing with a word why, never the program.

pub mod audio;
pub mod flac;
pub mod heads;
pub mod index;
pub mod mkv;
pub mod mp4;
pub mod mpa;
pub mod ogg;
pub mod stretch;
#[cfg(test)]
mod tests;
pub mod wav;

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rune::{Live, LiveText, Pixels};
use schatter_audio::Mixer;
use schatter_video::{FilmDecoder, FilmPicture};

use index::{Index, Refused, Sample};

/// The largest film fetched and played: the web client's `CHECKED_MAX`.
pub const FILM_BYTES: usize = 64 << 20;
/// The largest sound fetched and played: the same, as on the web.
pub const SOUND_BYTES: usize = 64 << 20;
/// Pictures decoded ahead of the one shown, at most.
pub const QUEUE: usize = 4;
/// A picture is made no larger than this to be kept and drawn.
pub const FIT: (u32, u32) = (1920, 1920);
/// The sound decoded ahead of what is played.
const AHEAD: usize = 48_000 / 2;
/// Held or over this long, the file is let go of.
const IDLE: Duration = Duration::from_secs(600);
/// Pictures in a row that do not decode before the film is given up.
const MAX_BAD_PICTURES: u32 = 48;
/// Packets of sound in a row that do not decode before the sound is.
const MAX_BAD_SOUND: u32 = 64;
/// Without the sound card advancing for this long, the wall clock leads.
const STALL: Duration = Duration::from_millis(250);
/// Pictures this late are given up: the film goes on from the last
/// keyframe due, as a decoder slower than the film has to.
const LATE: i64 = 1_000_000;
/// The speeds a file is played at, as a browser's menu offers them.
pub const RATES: [f32; 8] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];
/// While a film plays, its controls go this long after the pointer last
/// moved over it, as a browser's do.
pub const CONTROLS_STAY: Duration = Duration::from_millis(2500);

/// What is played: its bytes, checked against their hash.
pub enum Media {
    /// A sound: its pictures, if it has any, are not shown.
    Sound(Vec<u8>),
    Film(Vec<u8>),
}

/// Why it does not play, as the window words it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// A format with no decoder here: its name.
    Format(String),
    TooLong,
    TooLarge,
    Damaged,
}

impl From<Refused> for Why {
    fn from(r: Refused) -> Why {
        match r {
            Refused::Format(name) => Why::Format(name),
            Refused::TooLong => Why::TooLong,
            Refused::TooLarge => Why::TooLarge,
            Refused::Damaged(_) => Why::Damaged,
        }
    }
}

/// How the file that plays stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    /// Being read, before anything plays.
    Loading,
    Playing,
    Paused,
    /// At its end, held there; playing again starts it over.
    Ended,
    Failed(Why),
}

/// What the window needs to know of what plays.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    /// `message:hash`.
    pub id: String,
    pub phase: Phase,
    /// A film's picture, upright, as the container says it is shown.
    pub size: Option<(u32, u32)>,
    pub duration_us: i64,
    /// A film shown without its sound: the sound's format.
    pub mute_because: Option<String>,
    pub volume: f32,
    pub muted: bool,
    /// The speed it plays at, one of [`RATES`].
    pub rate: f32,
}

/// A track of a slider, drawn by the window and moved from here: its
/// width as it was laid out, the filled part and the knob.
pub struct Bar {
    width: AtomicU32,
    part: AtomicU32,
    pub fill: Live<[f32; 4]>,
    pub knob: Live<[f32; 2]>,
    pub value: Live<f32>,
}

/// A slider's height, its line's and its knob's.
pub const BAR_H: f32 = 16.0;
pub const LINE_H: f32 = 4.0;
pub const KNOB: f32 = 12.0;

impl Bar {
    fn new(part: f32) -> Bar {
        let bar = Bar {
            width: AtomicU32::new(0f32.to_bits()),
            part: AtomicU32::new(part.to_bits()),
            fill: Live::new([0.0, (BAR_H - LINE_H) / 2.0, 0.0, LINE_H]),
            knob: Live::new([0.0, 0.0]),
            value: Live::new(part),
        };
        bar.show(part);
        bar
    }

    /// How wide the window laid it out.
    pub fn layout(&self, width: f32) {
        if width.is_finite() && width >= 0.0 {
            self.width.store(width.to_bits(), Ordering::Relaxed);
            self.show(f32::from_bits(self.part.load(Ordering::Relaxed)));
        }
    }

    /// Shows `part` (0 to 1) of it filled.
    pub fn show(&self, part: f32) {
        let part = if part.is_finite() {
            part.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.part.store(part.to_bits(), Ordering::Relaxed);
        let w = f32::from_bits(self.width.load(Ordering::Relaxed));
        self.fill
            .set([0.0, (BAR_H - LINE_H) / 2.0, (w * part).max(0.0), LINE_H]);
        self.knob.set([((w - KNOB) * part).max(0.0), 0.0]);
        self.value.set(part);
    }

    pub fn part(&self) -> f32 {
        f32::from_bits(self.part.load(Ordering::Relaxed))
    }
}

/// What the window asks of the thread, and what the thread says.
struct State {
    round: u64,
    look: Option<Look>,
    /// Asked: a place to go to, in µs.
    seek: Option<i64>,
    /// Asked: held or not.
    paused: bool,
    stop: bool,
    position_us: i64,
    /// Asked: the speed.
    rate: f32,
}

/// The pointer over a film, which its controls follow.
#[derive(Default)]
struct Pointer {
    over: bool,
    moved: Option<Instant>,
    /// A menu of the controls is open: they stay.
    held: bool,
}

type Wake = Box<dyn Fn() + Send + Sync>;

struct Shared {
    state: Mutex<State>,
    asked: Condvar,
    changes: AtomicU64,
    wake: Mutex<Option<Wake>>,
    thread: Mutex<Option<JoinHandle<()>>>,
    pixels: Pixels,
    time: LiveText,
    /// The seek bars in the message and in the large view, and the
    /// volume's.
    bars: [Bar; 4],
    /// Pictures shown since the start, for the trace.
    shown: AtomicU64,
    volume: AtomicU32,
    muted: std::sync::atomic::AtomicBool,
    /// How much the controls of a film show, 0 to 1, and the pointer they
    /// follow.
    controls: Live<f32>,
    pointer: Mutex<Pointer>,
    /// The mixer's track it plays on (of [`schatter_audio::FILES`]), and
    /// when it last started a file, as a count: the oldest makes way.
    slot: usize,
    started: AtomicU64,
}

/// Which slider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slider {
    Seek,
    SeekLarge,
    Volume,
    VolumeLarge,
}

/// The file of the chat that plays, shared by the window, the net thread
/// and the `film` thread.
#[derive(Clone)]
pub struct Player(Arc<Shared>);

impl Default for Player {
    fn default() -> Self {
        Player::on(0)
    }
}

impl Player {
    /// A player on the mixer's track `slot`.
    pub fn on(slot: usize) -> Player {
        Player(Arc::new(Shared {
            state: Mutex::new(State {
                round: 0,
                look: None,
                seek: None,
                paused: false,
                stop: false,
                position_us: 0,
                rate: 1.0,
            }),
            asked: Condvar::new(),
            changes: AtomicU64::new(0),
            wake: Mutex::new(None),
            thread: Mutex::new(None),
            pixels: Pixels::new(),
            time: LiveText::new("0:00 / 0:00"),
            bars: [Bar::new(0.0), Bar::new(0.0), Bar::new(1.0), Bar::new(1.0)],
            shown: AtomicU64::new(0),
            volume: AtomicU32::new(1f32.to_bits()),
            muted: std::sync::atomic::AtomicBool::new(false),
            controls: Live::new(1.0),
            pointer: Mutex::new(Pointer::default()),
            slot,
            started: AtomicU64::new(0),
        }))
    }
}

/// The files of the chat that play at once: one player for each of the
/// mixer's tracks ([`schatter_audio::FILES`]), each with a thread of its
/// own while it holds a file.
#[derive(Clone)]
pub struct Players(Arc<[Player; schatter_audio::FILES]>);

impl Default for Players {
    fn default() -> Self {
        Players(Arc::new(std::array::from_fn(Player::on)))
    }
}

impl Players {
    pub fn iter(&self) -> impl Iterator<Item = &Player> {
        self.0.iter()
    }

    /// The player holding the file `id`.
    pub fn of(&self, id: &str) -> Option<Player> {
        self.0
            .iter()
            .find(|p| p.look().is_some_and(|l| l.id == id))
            .cloned()
    }

    /// The player to play the file `id` on: the one holding it already,
    /// else one holding none, else the one that started longest ago,
    /// which makes way.
    pub fn pick(&self, id: &str) -> Player {
        if let Some(p) = self.of(id) {
            return p;
        }
        if let Some(p) = self.0.iter().find(|p| p.look().is_none() && !p.busy()) {
            return p.clone();
        }
        if let Some(p) = self.0.iter().find(|p| p.look().is_none()) {
            return p.clone();
        }
        self.0
            .iter()
            .min_by_key(|p| p.0.started.load(Ordering::Relaxed))
            .unwrap_or(&self.0[0])
            .clone()
    }

    /// What to call when how one of them stands changes.
    pub fn on_change(&self, wake: impl Fn() + Send + Sync + Clone + 'static) {
        for p in self.0.iter() {
            p.on_change(wake.clone());
        }
    }

    /// A number that is another after every such change of any of them.
    pub fn changes(&self) -> u64 {
        self.0
            .iter()
            .fold(0u64, |sum, p| sum.wrapping_add(p.changes()))
    }

    /// Whether any plays or holds a file.
    pub fn busy(&self) -> bool {
        self.0.iter().any(Player::busy)
    }

    /// Pictures shown since the program started, by all of them.
    #[cfg(test)]
    pub fn shown(&self) -> u64 {
        self.0.iter().map(Player::shown).sum()
    }
}

/// `0:07`, `12:34`, `1:02:03`, as a browser writes a time.
pub fn clock(us: i64) -> String {
    let s = (us.max(0) / 1_000_000) as u64;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

impl Player {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What to call when how it stands changes (not its time).
    pub fn on_change(&self, wake: impl Fn() + Send + Sync + 'static) {
        *self.0.wake.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(wake));
    }

    /// A number that is another after every such change.
    pub fn changes(&self) -> u64 {
        self.0.changes.load(Ordering::Relaxed)
    }

    fn changed(&self) {
        self.0.changes.fetch_add(1, Ordering::Relaxed);
        if let Some(wake) = &*self.0.wake.lock().unwrap_or_else(|e| e.into_inner()) {
            wake();
        }
    }

    pub fn look(&self) -> Option<Look> {
        self.lock().look.clone()
    }

    pub fn pixels(&self) -> &Pixels {
        &self.0.pixels
    }

    pub fn time(&self) -> &LiveText {
        &self.0.time
    }

    pub fn bar(&self, which: Slider) -> &Bar {
        &self.0.bars[which as usize]
    }

    /// Pictures shown since the program started.
    pub fn shown(&self) -> u64 {
        self.0.shown.load(Ordering::Relaxed)
    }

    /// Whether a thread is playing or holding a file.
    pub fn busy(&self) -> bool {
        self.0
            .thread
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|t| !t.is_finished())
    }

    /// Plays `media` for the file `id`. `Err` when the thread of the one
    /// before has not ended half a second after it was asked to: one
    /// plays at a time. (It waits that long on the caller's thread.)
    pub fn start(&self, id: String, media: Media, mixer: Mixer, trace: bool) -> Result<(), String> {
        self.stop();
        let mut thread = self.0.thread.lock().unwrap_or_else(|e| e.into_inner());
        // The one before ends within a picture or a packet once asked; a
        // decoder that does not return keeps its thread, and no other is
        // started beside it.
        let asked = Instant::now();
        while thread.as_ref().is_some_and(|t| !t.is_finished()) {
            if asked.elapsed() > Duration::from_millis(500) {
                return Err("not now".into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        static STARTS: AtomicU64 = AtomicU64::new(0);
        self.0.started.store(
            STARTS.fetch_add(1, Ordering::Relaxed) + 1,
            Ordering::Relaxed,
        );
        let round = {
            let mut st = self.lock();
            st.round = st.round.wrapping_add(1);
            st.stop = false;
            st.seek = None;
            st.paused = false;
            st.position_us = 0;
            // Each file starts at the normal speed, as a browser's does.
            st.rate = 1.0;
            st.look = Some(Look {
                id,
                phase: Phase::Loading,
                size: None,
                duration_us: 0,
                mute_because: None,
                volume: f32::from_bits(self.0.volume.load(Ordering::Relaxed)),
                muted: self.0.muted.load(Ordering::Relaxed),
                rate: 1.0,
            });
            st.round
        };
        self.0.pixels.set(0, 0, Vec::new());
        self.show_time(0, 0);
        // Its controls show as it starts, and go as a browser's do.
        {
            let mut p = self.pointer();
            p.over = true;
            p.moved = Some(Instant::now());
        }
        self.0.controls.set(1.0);
        let me = self.clone();
        let spawned = std::thread::Builder::new()
            .name("film".into())
            .spawn(move || {
                let mut run = Run::new(me.clone(), round, mixer, trace);
                run.go(media);
                run.end();
            });
        match spawned {
            Ok(handle) => {
                *thread = Some(handle);
                drop(thread);
                self.changed();
                Ok(())
            }
            Err(_) => {
                self.lock().look = None;
                Err("not now".into())
            }
        }
    }

    /// Ends what plays; the window is told.
    pub fn stop(&self) {
        let had = {
            let mut st = self.lock();
            st.stop = true;
            st.look.take().is_some()
        };
        self.0.asked.notify_all();
        if had {
            self.changed();
        }
    }

    /// Pause, or play on; at the end, from the start again.
    pub fn toggle(&self) {
        let mut st = self.lock();
        let Some(look) = &mut st.look else { return };
        match look.phase {
            Phase::Ended => {
                st.seek = Some(0);
                st.paused = false;
            }
            Phase::Loading | Phase::Playing | Phase::Paused => st.paused = !st.paused,
            Phase::Failed(_) => return,
        }
        drop(st);
        self.0.asked.notify_all();
    }

    /// Goes to `part` (0 to 1) of the way.
    pub fn seek_to(&self, part: f32) {
        let part = if part.is_finite() {
            part.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mut st = self.lock();
        let Some(look) = &st.look else { return };
        let (duration, ended) = (look.duration_us, matches!(look.phase, Phase::Ended));
        let at = (duration as f64 * f64::from(part)) as i64;
        st.seek = Some(at);
        if ended {
            st.paused = true;
        }
        drop(st);
        self.show_time(at, duration);
        self.0.asked.notify_all();
    }

    /// Goes `by` µs on (or back).
    pub fn seek_by(&self, by: i64) {
        let mut st = self.lock();
        let Some(look) = &st.look else { return };
        let duration = look.duration_us;
        let from = st.seek.unwrap_or(st.position_us);
        let at = from.saturating_add(by).clamp(0, duration);
        st.seek = Some(at);
        drop(st);
        self.show_time(at, duration);
        self.0.asked.notify_all();
    }

    /// Plays at `rate` times the speed: the nearest of [`RATES`]. The sound
    /// keeps its pitch ([`stretch`]).
    pub fn set_rate(&self, rate: f32) {
        let rate = nearest_rate(rate);
        let changed = {
            let mut st = self.lock();
            let Some(look) = &mut st.look else { return };
            if look.rate == rate {
                false
            } else {
                look.rate = rate;
                st.rate = rate;
                true
            }
        };
        if changed {
            self.0.asked.notify_all();
            self.changed();
        }
    }

    /// The speed asked for.
    #[cfg(test)]
    pub fn rate(&self) -> f32 {
        self.lock().rate
    }

    /// How much the controls of a film show (a live value, 0 to 1).
    pub fn controls(&self) -> &Live<f32> {
        &self.0.controls
    }

    fn pointer(&self) -> MutexGuard<'_, Pointer> {
        self.0.pointer.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The pointer moved over the film: its controls show, and stay
    /// [`CONTROLS_STAY`] while it plays.
    pub fn pointer_moved(&self) {
        let mut p = self.pointer();
        p.over = true;
        p.moved = Some(Instant::now());
        drop(p);
        self.0.controls.set(1.0);
    }

    /// The pointer left the film: while it plays, its controls go.
    pub fn pointer_left(&self) {
        self.pointer().over = false;
        self.0.asked.notify_all();
    }

    /// A menu of the controls opened or closed: while it is open, they
    /// stay.
    pub fn hold_controls(&self, held: bool) {
        self.pointer().held = held;
        if held {
            self.0.controls.set(1.0);
        }
        self.0.asked.notify_all();
    }

    /// Whether the controls show: always but while a film plays, and then
    /// while the pointer is over it and moved lately, or a menu of them is
    /// open. Sets them so; says whether they show.
    fn show_controls(&self, playing: bool) -> bool {
        let p = self.pointer();
        let shown =
            !playing || p.held || p.over && p.moved.is_some_and(|t| t.elapsed() < CONTROLS_STAY);
        drop(p);
        self.0.controls.set(if shown { 1.0 } else { 0.0 });
        shown
    }

    /// How loud, 0 to 1; kept for the next file too.
    pub fn set_volume(&self, volume: f32) {
        let volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.0.volume.store(volume.to_bits(), Ordering::Relaxed);
        self.0.muted.store(volume == 0.0, Ordering::Relaxed);
        self.0.bars[Slider::Volume as usize].show(volume);
        self.0.bars[Slider::VolumeLarge as usize].show(volume);
        self.volume_said();
    }

    pub fn toggle_mute(&self) {
        let muted = !self.0.muted.load(Ordering::Relaxed);
        self.0.muted.store(muted, Ordering::Relaxed);
        let volume = f32::from_bits(self.0.volume.load(Ordering::Relaxed));
        let shown = if muted { 0.0 } else { volume };
        self.0.bars[Slider::Volume as usize].show(shown);
        self.0.bars[Slider::VolumeLarge as usize].show(shown);
        self.volume_said();
    }

    /// The volume a file is played at now: 0 while muted.
    fn gain(&self) -> f32 {
        if self.0.muted.load(Ordering::Relaxed) {
            0.0
        } else {
            f32::from_bits(self.0.volume.load(Ordering::Relaxed))
        }
    }

    fn volume_said(&self) {
        let (volume, muted) = (
            f32::from_bits(self.0.volume.load(Ordering::Relaxed)),
            self.0.muted.load(Ordering::Relaxed),
        );
        let changed = {
            let mut st = self.lock();
            match &mut st.look {
                Some(look) if (look.volume, look.muted) != (volume, muted) => {
                    (look.volume, look.muted) = (volume, muted);
                    true
                }
                _ => false,
            }
        };
        self.0.asked.notify_all();
        if changed {
            self.changed();
        }
    }

    fn show_time(&self, at: i64, duration: i64) {
        self.0
            .time
            .set(format!("{} / {}", clock(at), clock(duration)));
        let part = if duration > 0 {
            (at as f64 / duration as f64) as f32
        } else {
            0.0
        };
        self.0.bars[Slider::Seek as usize].show(part);
        self.0.bars[Slider::SeekLarge as usize].show(part);
    }
}

/// The speed of [`RATES`] nearest to `rate`.
pub fn nearest_rate(rate: f32) -> f32 {
    if !rate.is_finite() {
        return 1.0;
    }
    RATES
        .iter()
        .copied()
        .min_by(|a, b| (a - rate).abs().total_cmp(&(b - rate).abs()))
        .unwrap_or(1.0)
}

/// The clock a film's pictures follow: what of its sound was played, or
/// the wall clock where none is; either at the speed it plays.
struct Clock {
    /// The film's time when the mixer's track was last cleared.
    base: i64,
    /// The last true reading, and when it was made.
    anchor: (Instant, i64),
    played: u64,
    held: Option<i64>,
    sound: bool,
    /// The film's time that passes in a second played.
    rate: f64,
    /// The mixer's track it follows.
    slot: usize,
}

impl Clock {
    fn new(at: i64, sound: bool, rate: f32, slot: usize) -> Clock {
        Clock {
            base: at,
            anchor: (Instant::now(), at),
            played: 0,
            held: None,
            sound,
            rate: f64::from(nearest_rate(rate)),
            slot,
        }
    }

    fn now(&mut self, mixer: &Mixer) -> i64 {
        if let Some(at) = self.held {
            return at;
        }
        if self.sound {
            let (_, played) = mixer.track_state(self.slot);
            if played != self.played {
                self.played = played;
                let at = self.base
                    + ((played as f64) * 1_000_000.0 / 48_000.0 * self.rate)
                        .min(i64::MAX as f64 / 2.0) as i64;
                self.anchor = (Instant::now(), at);
                return at;
            }
            if self.anchor.0.elapsed() < STALL {
                return self.anchor.1;
            }
        }
        let gone = (self.anchor.0.elapsed().as_secs_f64() * 1e6 * self.rate)
            .min(i64::MAX as f64 / 2.0) as i64;
        self.anchor.1.saturating_add(gone)
    }

    fn hold(&mut self, mixer: &Mixer) {
        if self.held.is_none() {
            self.held = Some(self.now(mixer));
        }
    }

    fn go_on(&mut self) {
        if let Some(at) = self.held.take() {
            self.anchor = (Instant::now(), at);
        }
    }
}

/// Where the sound comes from.
enum Feed {
    /// Its packets, the next one, what did not fit yet.
    Packets {
        decoder: audio::SoundDecoder,
        samples: Vec<Sample>,
        next: usize,
        spill: Vec<f32>,
        bad: u32,
        /// Played at another speed than its own: the sound stretched,
        /// and what was decoded before it is.
        stretch: Option<Box<stretch::Stretch>>,
        fresh: Vec<f32>,
    },
    None,
}

/// A film's pictures.
struct Pictures {
    decoder: FilmDecoder,
    samples: Vec<Sample>,
    next: usize,
    flushed: bool,
    queue: std::collections::VecDeque<FilmPicture>,
    turn: u8,
    /// After a seek: pictures before this are not shown.
    from: i64,
    /// After a seek while held: one picture is shown all the same.
    show_one: bool,
    bad: u32,
    /// The size of the last picture shown, for the trace.
    size: (u32, u32),
    /// When it was last looked whether the pictures are too late.
    late_checked: Option<Instant>,
}

struct Run {
    player: Player,
    /// The mixer's track it plays on.
    slot: usize,
    round: u64,
    mixer: Mixer,
    trace: bool,
    data: Vec<u8>,
    feed: Feed,
    pictures: Option<Pictures>,
    clock: Clock,
    duration: i64,
    phase: Phase,
    idle_since: Option<Instant>,
    said_second: i64,
    said_shown: u64,
    said_trace: i64,
    gain: f32,
    rate: f32,
    /// Whether the controls showed, as last said to the trace.
    said_controls: Option<bool>,
}

impl Run {
    fn new(player: Player, round: u64, mixer: Mixer, trace: bool) -> Run {
        let slot = player.0.slot;
        Run {
            slot,
            player,
            round,
            mixer,
            trace,
            data: Vec::new(),
            feed: Feed::None,
            pictures: None,
            clock: Clock::new(0, false, 1.0, slot),
            duration: 0,
            phase: Phase::Loading,
            idle_since: None,
            said_second: -1,
            said_shown: 0,
            said_trace: -1,
            gain: -1.0,
            rate: 1.0,
            said_controls: None,
        }
    }

    /// Says a new phase (and the size and length known by now).
    fn set_phase(&mut self, phase: Phase, size: Option<(u32, u32)>, mute: Option<String>) {
        self.phase = phase.clone();
        if self.trace {
            println!(
                "TRACE film {}",
                match &phase {
                    Phase::Loading => "loading".to_string(),
                    Phase::Playing => "playing".into(),
                    Phase::Paused => "paused".into(),
                    Phase::Ended => "ended".into(),
                    Phase::Failed(why) => format!("failed {why:?}"),
                }
            );
        }
        let changed = {
            let mut st = self.player.lock();
            if st.round != self.round {
                return;
            }
            match &mut st.look {
                Some(look) => {
                    let before = look.clone();
                    look.phase = phase;
                    if size.is_some() {
                        look.size = size;
                    }
                    if mute.is_some() {
                        look.mute_because = mute;
                    }
                    look.duration_us = self.duration;
                    *look != before
                }
                None => false,
            }
        };
        if changed {
            self.player.changed();
        }
    }

    fn go(&mut self, media: Media) {
        let (data, sound) = match media {
            Media::Sound(data) => (data, true),
            Media::Film(data) => (data, false),
        };
        if let Err(why) = self.open(data, sound) {
            self.set_phase(Phase::Failed(why), None, None);
            return;
        }
        self.mixer.track_clear(self.slot);
        self.mixer.track_pause(self.slot, false);
        let size = self.pictures.as_ref().map(|p| p.size);
        self.set_phase(Phase::Playing, size.filter(|s| s.0 > 0), None);
        self.player.show_time(0, self.duration);
        self.play();
    }

    /// Reads the film or the sound and makes its decoders.
    fn open(&mut self, mut data: Vec<u8>, sound_only: bool) -> Result<(), Why> {
        let index: Index = if sound_only {
            Index::sound(&mut data)?
        } else {
            Index::film(&mut data)?
        };
        self.duration = index.duration;
        let mute = index.mute_because.clone();
        if let Some(v) = index.video {
            let decoder = FilmDecoder::new(&v.codec, FIT).map_err(|_| Why::Damaged)?;
            let size = (v.width, v.height);
            self.pictures = Some(Pictures {
                decoder,
                samples: v.samples,
                next: 0,
                flushed: false,
                queue: Default::default(),
                turn: v.turn,
                from: 0,
                show_one: false,
                bad: 0,
                size,
                late_checked: None,
            });
            if self.trace {
                println!(
                    "TRACE film {}x{} {} ms",
                    size.0,
                    size.1,
                    self.duration / 1000
                );
            }
        }
        let mut sound = false;
        if let Some(a) = index.audio {
            if self.trace {
                println!("TRACE film sound {} Hz {} channels", a.rate, a.channels);
            }
            match audio::SoundDecoder::new(&a) {
                Ok(decoder) => {
                    sound = true;
                    self.feed = Feed::Packets {
                        decoder,
                        samples: a.samples,
                        next: 0,
                        spill: Vec::new(),
                        bad: 0,
                        stretch: None,
                        fresh: Vec::new(),
                    };
                }
                Err(e) if self.pictures.is_some() => {
                    let name = match e {
                        Refused::Format(n) => n,
                        _ => "?".into(),
                    };
                    self.set_phase(Phase::Loading, None, Some(name));
                }
                Err(e) => return Err(e.into()),
            }
        } else if mute.is_some() {
            self.set_phase(Phase::Loading, None, mute);
        }
        self.data = data;
        self.clock = Clock::new(0, sound, 1.0, self.slot);
        Ok(())
    }

    /// The loop: asks, sound, pictures, the end.
    fn play(&mut self) {
        loop {
            // What was asked.
            let (stop, seek, paused, rate) = {
                let mut st = self.player.lock();
                if st.round != self.round {
                    return;
                }
                (st.stop, st.seek.take(), st.paused, st.rate)
            };
            if stop {
                return;
            }
            if rate != self.rate {
                self.set_rate(rate);
            }
            let gain = self.player.gain();
            if gain != self.gain {
                self.gain = gain;
                self.mixer.track_gain(self.slot, gain);
            }
            if let Some(at) = seek {
                self.seek(at.clamp(0, self.duration));
            }
            let held = paused || matches!(self.phase, Phase::Ended);
            self.controls(!held && self.pictures.is_some());
            if paused && self.phase == Phase::Playing {
                self.clock.hold(&self.mixer);
                self.mixer.track_pause(self.slot, true);
                self.set_phase(Phase::Paused, None, None);
            } else if !paused && self.phase == Phase::Paused {
                self.clock.go_on();
                self.mixer.track_pause(self.slot, false);
                self.set_phase(Phase::Playing, None, None);
            }
            if held {
                self.idle_since.get_or_insert_with(Instant::now);
                if self.idle_since.is_some_and(|t| t.elapsed() > IDLE) {
                    return;
                }
                // A picture asked for by a seek is shown all the same.
                let mut more = false;
                if let Some(p) = &mut self.pictures
                    && p.show_one
                {
                    more = self.picture_while_held();
                }
                if !more {
                    self.wait(Duration::from_millis(500));
                }
                continue;
            }
            self.idle_since = None;
            let now = self.clock.now(&self.mixer);
            self.say_time(now);
            let sound_busy = self.feed_sound(now);
            let (picture_busy, next_due) = match self.pictures_step(now) {
                Ok(step) => step,
                Err(why) => {
                    self.set_phase(Phase::Failed(why), None, None);
                    return;
                }
            };
            if self.over(now) {
                self.mixer.track_clear(self.slot);
                self.clock = Clock::new(self.duration, false, self.rate, self.slot);
                self.clock.held = Some(self.duration);
                self.player.show_time(self.duration, self.duration);
                self.player.lock().position_us = self.duration;
                self.set_phase(Phase::Ended, None, None);
                continue;
            }
            if !sound_busy && !picture_busy {
                let wait = next_due
                    .map(|due| (due - now).clamp(1_000, 20_000))
                    .unwrap_or(20_000);
                self.wait(Duration::from_micros(wait as u64));
            }
        }
    }

    /// Shows or hides the controls as the pointer and the film stand; tells
    /// the trace when that changes.
    fn controls(&mut self, playing: bool) {
        let shown = self.player.show_controls(playing);
        if self.said_controls != Some(shown) {
            self.said_controls = Some(shown);
            if self.trace {
                println!(
                    "TRACE film controls {}",
                    if shown { "shown" } else { "hidden" }
                );
            }
        }
    }

    /// Plays at `rate`: the sound is taken up again where the film is, at
    /// the new speed and with its pitch kept; the pictures follow.
    fn set_rate(&mut self, rate: f32) {
        let rate = nearest_rate(rate);
        self.rate = rate;
        if self.trace {
            println!("TRACE film rate {rate}");
        }
        let now = self.clock.now(&self.mixer).clamp(0, self.duration.max(0));
        let held = self.clock.held;
        self.mixer.track_clear(self.slot);
        let mut base = now;
        if let Feed::Packets {
            decoder,
            samples,
            next,
            spill,
            stretch,
            fresh,
            ..
        } = &mut self.feed
        {
            *next = samples.partition_point(|s| s.at < now);
            spill.clear();
            fresh.clear();
            decoder.reset();
            *stretch = (rate != 1.0).then(|| Box::new(stretch::Stretch::new(rate)));
            if let Some(s) = samples.get(*next) {
                base = s.at.max(0);
            }
        }
        let sound = !matches!(self.feed, Feed::None);
        self.clock = Clock::new(base, sound, rate, self.slot);
        if held.is_some() {
            self.clock.held = Some(base);
        }
    }

    /// Waits for an ask, or `most`.
    fn wait(&self, most: Duration) {
        let st = self.player.lock();
        if st.round != self.round || st.stop || st.seek.is_some() || st.rate != self.rate {
            return;
        }
        let paused = st.paused;
        let rate = self.rate;
        let _ = self.player.0.asked.wait_timeout_while(st, most, |st| {
            st.round == self.round
                && !st.stop
                && st.seek.is_none()
                && st.paused == paused
                && st.rate == rate
        });
    }

    /// The time and the seek bar, as it plays.
    fn say_time(&mut self, now: i64) {
        let now = now.clamp(0, self.duration);
        self.player.lock().position_us = now;
        // The bars move smoothly enough at ten steps a second.
        let tenth = now / 100_000;
        if tenth != self.said_second {
            self.said_second = tenth;
            self.player.show_time(now, self.duration);
        }
        let shown = self.player.shown();
        if self.trace && now / 1_000_000 != self.said_trace && self.pictures.is_some() {
            self.said_trace = now / 1_000_000;
            if shown != self.said_shown {
                self.said_shown = shown;
                println!("TRACE film pictures {shown} at {} ms", now / 1000);
            }
        }
    }

    /// Hands the mixer the sound up to [`AHEAD`]; says whether there is
    /// more to do at once.
    fn feed_sound(&mut self, _now: i64) -> bool {
        let (queued, _) = self.mixer.track_state(self.slot);
        if queued >= AHEAD {
            return false;
        }
        match &mut self.feed {
            Feed::None => false,
            Feed::Packets {
                decoder,
                samples,
                next,
                spill,
                bad,
                stretch,
                fresh,
            } => {
                if !spill.is_empty() {
                    let took = self.mixer.track_push(self.slot, spill);
                    spill.drain(..took);
                    return spill.is_empty();
                }
                // At another speed: what the stretch can make of what it
                // holds first, and more only when it is hungry.
                if let Some(st) = stretch {
                    st.pull(spill);
                    if !spill.is_empty() {
                        let took = self.mixer.track_push(self.slot, spill);
                        spill.drain(..took);
                        return true;
                    }
                    if !st.hungry() {
                        return false;
                    }
                }
                let Some(s) = samples.get(*next) else {
                    if let Some(st) = stretch {
                        st.finish(spill);
                        if !spill.is_empty() {
                            let took = self.mixer.track_push(self.slot, spill);
                            spill.drain(..took);
                            return true;
                        }
                    }
                    return false;
                };
                *next += 1;
                let bytes = self
                    .data
                    .get(s.offset..s.offset + s.size as usize)
                    .unwrap_or_default();
                let into = if stretch.is_some() {
                    &mut *fresh
                } else {
                    &mut *spill
                };
                if decoder.decode(bytes, into) {
                    *bad = 0;
                } else {
                    *bad += 1;
                }
                if !decoder.alive() || *bad > MAX_BAD_SOUND {
                    // The sound is given up; the pictures follow the wall.
                    self.feed = Feed::None;
                    self.clock.sound = false;
                    return true;
                }
                if let Some(st) = stretch {
                    st.push(fresh);
                    fresh.clear();
                    st.pull(spill);
                }
                let took = self.mixer.track_push(self.slot, spill);
                spill.drain(..took);
                true
            }
        }
    }

    /// Shows the picture due and decodes the next; says whether there is
    /// more to do at once, and when the next picture is due.
    fn pictures_step(&mut self, now: i64) -> Result<(bool, Option<i64>), Why> {
        let Some(p) = &mut self.pictures else {
            return Ok((false, None));
        };
        // The newest of those due is shown; those before it are late.
        let mut due = None;
        while p.queue.front().is_some_and(|f| f.at <= now) {
            due = p.queue.pop_front();
        }
        if let Some(picture) = due {
            show(&self.player, p, picture);
        }
        let next_due = p.queue.front().map(|f| f.at);
        if p.queue.len() >= QUEUE {
            return Ok((false, next_due));
        }
        if p.queue.is_empty() {
            catch_up(p, now);
        }
        Ok((decode_next(p, &self.data)?, next_due))
    }

    /// After a seek while held: decodes until a picture of that place is
    /// there and shows it. Says whether to go on at once.
    fn picture_while_held(&mut self) -> bool {
        let Some(p) = &mut self.pictures else {
            return false;
        };
        if let Some(picture) = p.queue.pop_front() {
            p.show_one = false;
            show(&self.player, p, picture);
            return false;
        }
        match decode_next(p, &self.data) {
            Ok(true) => true,
            _ => {
                p.show_one = false;
                false
            }
        }
    }

    /// Whether everything was played.
    fn over(&mut self, now: i64) -> bool {
        let pictures_done = self
            .pictures
            .as_ref()
            .is_none_or(|p| p.flushed && p.queue.is_empty());
        let sound_done = match &self.feed {
            Feed::None => true,
            Feed::Packets {
                samples,
                next,
                spill,
                stretch,
                ..
            } => {
                *next >= samples.len()
                    && spill.is_empty()
                    && stretch.as_ref().is_none_or(|s| s.drained())
            }
        };
        let (queued, _) = self.mixer.track_state(self.slot);
        // Past its length it is over, whether or not a sound card took
        // the rest of its sound.
        pictures_done && ((sound_done && queued == 0) || now >= self.duration)
    }

    fn seek(&mut self, at: i64) {
        self.mixer.track_clear(self.slot);
        let mut base = at;
        match &mut self.feed {
            Feed::Packets {
                decoder,
                samples,
                next,
                spill,
                stretch,
                fresh,
                ..
            } => {
                *next = samples.partition_point(|s| s.at < at);
                spill.clear();
                fresh.clear();
                if let Some(st) = stretch {
                    **st = stretch::Stretch::new(st.rate());
                }
                if at == 0 {
                    decoder.rewind();
                } else {
                    decoder.reset();
                }
                if let Some(s) = samples.get(*next) {
                    base = s.at.max(0);
                }
            }
            Feed::None => {}
        }
        if let Some(p) = &mut self.pictures {
            // The last place to start from at or before it.
            let start = p
                .samples
                .iter()
                .rposition(|s| s.key && s.at <= at)
                .unwrap_or(0);
            p.next = start;
            p.flushed = false;
            p.queue.clear();
            p.from = at - 20_000;
            p.bad = 0;
            p.show_one = true;
            let _ = p.decoder.reset();
        }
        let sound = !matches!(self.feed, Feed::None);
        let held = self.clock.held.is_some() || self.phase == Phase::Ended;
        self.clock = Clock::new(base, sound, self.rate, self.slot);
        if held {
            self.clock.held = Some(base);
        }
        self.player.lock().position_us = at;
        self.player.show_time(at, self.duration);
        self.said_second = -1;
        if self.phase == Phase::Ended {
            self.mixer.track_pause(self.slot, true);
            let paused = self.player.lock().paused;
            if paused {
                self.set_phase(Phase::Paused, None, None);
            } else {
                self.clock.go_on();
                self.mixer.track_pause(self.slot, false);
                self.set_phase(Phase::Playing, None, None);
            }
        }
    }

    /// The thread's end: what it held is let go of, and the window told
    /// unless another file plays already.
    fn end(&mut self) {
        let mine = self.player.lock().round == self.round;
        if !mine {
            return;
        }
        self.mixer.track_clear(self.slot);
        self.mixer.track_pause(self.slot, false);
        let failed = matches!(self.phase, Phase::Failed(_));
        if !failed {
            let had = self.player.lock().look.take().is_some();
            self.player.0.pixels.set(0, 0, Vec::new());
            if had {
                self.player.changed();
            }
        }
    }
}

/// Where the next picture to decode is more than [`LATE`] behind `now`
/// (a decoder slower than the film), goes on from the last keyframe due
/// instead, if there is one after it. Looked at twice a second at most.
fn catch_up(p: &mut Pictures, now: i64) {
    let Some(next) = p.samples.get(p.next) else {
        return;
    };
    if next.at.saturating_add(LATE) >= now
        || p.late_checked
            .is_some_and(|t| t.elapsed() < Duration::from_millis(500))
    {
        return;
    }
    p.late_checked = Some(Instant::now());
    let rest = &p.samples[p.next..];
    let due = rest.partition_point(|s| s.at <= now);
    if let Some(k) = rest[..due].iter().rposition(|s| s.key)
        && k > 0
    {
        p.next += k;
        p.from = now.saturating_sub(LATE / 2);
        let _ = p.decoder.reset();
    }
}

/// Decodes the next sample of the pictures into the queue; says whether
/// there is more. `Err` when too many in a row do not decode.
fn decode_next(p: &mut Pictures, data: &[u8]) -> Result<bool, Why> {
    let Some(s) = p.samples.get(p.next).copied() else {
        if !p.flushed {
            p.flushed = true;
            for picture in p.decoder.flush() {
                if p.queue.len() >= QUEUE * 2 {
                    break;
                }
                queue(p, picture);
            }
        }
        return Ok(false);
    };
    p.next += 1;
    let bytes = data
        .get(s.offset..s.offset + s.size as usize)
        .unwrap_or_default();
    match p.decoder.decode(bytes, s.at, s.key) {
        Ok(Some(picture)) => {
            p.bad = 0;
            queue(p, picture);
        }
        Ok(None) => {}
        Err(_) => {
            p.bad += 1;
            if p.bad > MAX_BAD_PICTURES {
                return Err(Why::Damaged);
            }
        }
    }
    Ok(true)
}

fn queue(p: &mut Pictures, picture: FilmPicture) {
    if picture.at < p.from {
        return;
    }
    let picture = turned(picture, p.turn);
    p.queue.push_back(picture);
}

fn show(player: &Player, p: &mut Pictures, picture: FilmPicture) {
    p.size = (picture.width, picture.height);
    player
        .0
        .pixels
        .set(picture.width, picture.height, picture.rgba);
    player.0.shown.fetch_add(1, Ordering::Relaxed);
}

/// The picture turned `turn` quarters clockwise.
pub fn turned(picture: FilmPicture, turn: u8) -> FilmPicture {
    let (w, h) = (picture.width as usize, picture.height as usize);
    if turn.is_multiple_of(4) || picture.rgba.len() != w * h * 4 {
        return picture;
    }
    let src = picture.rgba.as_chunks::<4>().0;
    let mut out = vec![0u8; w * h * 4];
    let dst = out.as_chunks_mut::<4>().0;
    let (nw, nh) = if turn % 2 == 1 { (h, w) } else { (w, h) };
    for y in 0..h {
        for x in 0..w {
            let (nx, ny) = match turn % 4 {
                1 => (h - 1 - y, x),
                2 => (w - 1 - x, h - 1 - y),
                _ => (y, w - 1 - x),
            };
            dst[ny * nw + nx] = src[y * w + x];
        }
    }
    FilmPicture {
        at: picture.at,
        width: nw as u32,
        height: nh as u32,
        rgba: out,
    }
}
