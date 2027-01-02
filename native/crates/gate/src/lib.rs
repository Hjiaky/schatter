//! What of the microphone is sent. Every 20 ms of capture passes through
//! here on its way to the encoder, and comes out cleaned and delayed by
//! [`DELAY`], or not at all.
//!
//! ```text
//!                           ┌─ noise floor, 4 bands ─────┐
//!   microphone ─ high-pass ─┼─ RNNoise ─ voice? ─────────┼─ gate ───────┐
//!   (20 ms)     (100 Hz)    │     └ noise taken out ─┐   │              │
//!                           └─ the sound as it was ──┴ mix ─ delay 20 ms ─ × gate ─ level ─ encoder
//! ```
//!
//! - **High-pass** at 100 Hz, 24 dB per octave. Below it there is no
//!   voice, and in a bus or a car most of the noise: a loudness measured
//!   with the rumble in it says nothing about the voice.
//! - **RNNoise** (a small neural network, compiled in) does two things
//!   at once for every 10 ms: it says how likely they are a voice, and it
//!   takes noise out of them. What it takes out is limited to
//!   [`SUPPRESSION_DB`]: of the original sound that much always stays, so
//!   that a soft consonant it took for noise is quieter, not gone.
//! - **The gate** opens on what RNNoise takes for a voice, what stands out
//!   of the noise floor, what RNNoise keeps when it takes out noise, and
//!   what is louder than the level the person chose (the threshold) — all four, since
//!   each alone is fooled by something (see `Thresholds`). It stays open
//!   through the pauses between words (the hold, [`HOLD_MS`] unless the
//!   person chose another). The sound is delayed
//!   by [`DELAY`] so that the gate is open before the first sound of a word
//!   arrives: the detector needs to have heard some of it to decide. A
//!   steady sound out of quiet opens it on trial, for the hiss that begins
//!   a word.
//! - **Level**: while someone speaks, the gain moves slowly towards a
//!   conversational level, so a quiet voice is not lost on the other side;
//!   between words it stays where it is, so noise is never pumped up. A
//!   limiter keeps the peaks at -1 dBFS.
//!
//! Everything here is meant for the thread that delivers captured sound:
//! after the first frame nothing is allocated, nothing is locked, and
//! nothing that comes in, however broken, can make it panic or stop.

mod filter;

pub mod corpus;

use filter::{Contrast, HighPass};
use nnnoiseless::DenoiseState;

/// Sample rate, in Hz: the capture's and RNNoise's.
pub const RATE: u32 = 48_000;
/// Samples in one frame: 20 ms, mono.
pub const FRAME: usize = 960;
/// What the gate delays the sound by, in samples: 30 ms. RNNoise itself
/// delays by 10 ms (it works on overlapping windows of 20 ms); the rest
/// is the look-ahead, so that the gate is open when the first sound of a
/// word arrives.
pub const DELAY: usize = 1440;
/// Below this, sound is filtered out, in Hz.
pub const HIGH_PASS_HZ: f64 = 100.0;
/// The most that noise suppression takes away, in dB.
pub const SUPPRESSION_DB: f32 = 20.0;
/// How long the gate stays open after the voice stopped, in ms, unless
/// the person chose another time.
pub const HOLD_MS: u16 = 300;
/// The shortest and the longest hold that can be chosen, in ms, and the
/// step between two that can: the web client's.
pub const MIN_HOLD_MS: u16 = 100;
pub const MAX_HOLD_MS: u16 = 1500;
pub const HOLD_STEP_MS: u16 = 50;
/// The quietest level that opens the gate (-70 dB) and the loudest (-10
/// dB): the web client's whole range of the threshold, in steps of 1 dB.
/// Above -30 dB only the level moves; how sure of a voice the gate must be
/// stays as it is at -30.
pub const MIN_THRESHOLD_DB: i8 = -70;
pub const MAX_THRESHOLD_DB: i8 = -10;
/// The level a gate opens at unless the person chose another.
pub const DEFAULT_THRESHOLD_DB: i8 = -45;

/// The level, in dB, of one of the steps of 4 dB that an older version kept
/// (-5 to 10, more being more sensitive): -10 dB at -5, -30 at 0, -70 at
/// 10. A step out of range is held to it.
pub const fn step_db(step: i8) -> i8 {
    let step = if step < -5 {
        -5
    } else if step > 10 {
        10
    } else {
        step
    };
    -30 - 4 * step
}

/// RNNoise works on 10 ms at a time.
const TICK: usize = nnnoiseless::DenoiseState::FRAME_SIZE;
const TICKS: usize = FRAME / TICK;
/// The look-ahead beyond RNNoise's own delay.
const AHEAD: usize = DELAY - TICK;
/// Time for the gate to open and to close, in samples: 5 and 100 ms.
const ATTACK: f32 = 0.005 * RATE as f32;
const RELEASE: f32 = 0.100 * RATE as f32;
/// An open gate stays open for sound this much quieter than the floor.
const HYSTERESIS_DB: f32 = 6.0;
/// Ticks in a row that may be a voice, one of them surely, before a
/// closed gate opens. One frame of a click can look like a voice.
const OPEN_RUN: u32 = 2;
/// An opening on trial: after this many ticks of quiet, a sound that
/// stands out this much more than a voice has to, for this many ticks,
/// without falling by this much from one to the next, opens the gate for
/// this many ticks; a voice has to come within them.
const TRIAL_QUIET: u32 = 20;
const TRIAL_STANDS_DB: f32 = 0.0;
const TRIAL_STEADY: u32 = 3;
const TRIAL_FALL_DB: f32 = 6.0;
const TRIAL_TICKS: u32 = 15;
/// Ticks after the start in which nothing opens the gate: 200 ms.
const WARM_UP: u32 = 20;
/// Level of what is nothing at all, in dBFS.
const SILENT_DB: f32 = -120.0;
/// RNNoise takes samples in the range of 16 bits.
const SCALE: f32 = 32_768.0;
/// A sound 130 dB under full scale, alternating, laid over what RNNoise
/// hears: pure zeros (a microphone muted by its own switch) would run its
/// arithmetic into subnormal numbers, ten times as slow.
const DITHER: f32 = 0.01;
/// Level control: the level of 10 ms of speech it aims for (dBFS), the
/// least and most gain (dB), how fast the gain may move (dB per tick:
/// 6 dB/s up, 10 dB/s down), and how sure the detector has to be.
const LEVEL_TARGET_DB: f32 = -24.0;
const LEVEL_MIN_DB: f32 = -10.0;
const LEVEL_MAX_DB: f32 = 20.0;
const LEVEL_UP_DB: f32 = 0.06;
const LEVEL_DOWN_DB: f32 = 0.10;
const LEVEL_SURE: f32 = 0.7;
/// How loud the person is, learnt from what opened the gate: what is this
/// much quieter is somebody further away, or a smacking of lips, and opens
/// nothing even above the threshold.
const NEAR_DB: f32 = 16.0;
/// By how much that may raise the threshold at most.
const RAISED_MOST_DB: f32 = 15.0;
/// A voice is counted down to this far under the threshold.
const FAINT_DB: f32 = 15.0;
/// Ticks of voice after which its mean is how loud the person is: 1 s. A
/// cough or a knock on the table is shorter.
const OWN_TICKS: u32 = 100;
/// How fast that follows them then, in dB per tick of voice, up and down.
const OWN_UP_DB: f32 = 0.1;
const OWN_DOWN_DB: f32 = 0.01;
/// It is forgotten once this much voice was kept out, in ticks: 3 s, and
/// only 1 s if it was learnt just now, maybe from a laugh.
/// That may be the person, who leant back; whoever it is, nobody is louder.
const OUT_FORGET: f32 = 300.0;
const OUT_LEARNT: f32 = 200.0;
/// What a tick of voice that was loud enough takes off that, and what one
/// without a voice does: somebody next door now and then does not add up.
const OUT_LOUD: f32 = 2.0;
const OUT_FADE: f32 = 0.125;
/// The highest peak let out: -1 dBFS.
const PEAK: f32 = 0.891;

/// When sound is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Always, whatever it is.
    Always,
    /// Only while a voice is heard.
    Voice,
}

/// What the person chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub mode: Mode,
    /// [`MIN_THRESHOLD_DB`] to [`MAX_THRESHOLD_DB`]: how quiet, and with it
    /// how unsure, a voice may be and still open the gate. Lower is more
    /// sensitive.
    pub threshold_db: i8,
    /// Noise suppression. Off, the sound is sent as it was captured,
    /// filtered only below 100 Hz.
    pub clean: bool,
    /// The level control: a quiet voice is raised (the web client's
    /// "automatic gain").
    pub level: bool,
    /// How long the gate stays open after the voice stopped, in ms:
    /// [`MIN_HOLD_MS`] to [`MAX_HOLD_MS`] in steps of [`HOLD_STEP_MS`].
    pub hold_ms: u16,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            mode: Mode::Voice,
            threshold_db: DEFAULT_THRESHOLD_DB,
            clean: true,
            level: true,
            hold_ms: HOLD_MS,
        }
    }
}

impl Settings {
    /// The settings in one number, for an atomic between threads.
    pub fn pack(self) -> u32 {
        let mode = match self.mode {
            Mode::Always => 0,
            Mode::Voice => 1,
        };
        mode | (u32::from(self.clean) << 1)
            | (u32::from(self.level) << 2)
            | (u32::from(self.threshold_db as u8) << 8)
            | (u32::from(self.hold_steps()) << 16)
    }

    /// The hold as steps above the shortest, held to the range.
    fn hold_steps(self) -> u16 {
        let ms = self.hold_ms.clamp(MIN_HOLD_MS, MAX_HOLD_MS);
        // Rounded to the nearest step.
        (ms - MIN_HOLD_MS).saturating_add(HOLD_STEP_MS / 2) / HOLD_STEP_MS
    }

    /// Ticks an open gate waits for a voice before it closes.
    fn hold_ticks(self) -> usize {
        let ms = usize::from(self.hold_ms.clamp(MIN_HOLD_MS, MAX_HOLD_MS));
        ms.saturating_mul(RATE as usize) / 1000 / TICK
    }

    /// The level a sound has to have to open the gate, in dBFS.
    pub fn floor_db(self) -> f32 {
        f32::from(self.threshold_db.clamp(MIN_THRESHOLD_DB, MAX_THRESHOLD_DB))
    }

    /// The settings packed in `value`. Any number makes valid settings.
    pub fn unpack(value: u32) -> Self {
        Settings {
            mode: if value & 1 == 0 {
                Mode::Always
            } else {
                Mode::Voice
            },
            clean: value & 2 != 0,
            level: value & 4 != 0,
            threshold_db: (((value >> 8) & 0xff) as u8 as i8)
                .clamp(MIN_THRESHOLD_DB, MAX_THRESHOLD_DB),
            hold_ms: {
                let steps = u32::from((MAX_HOLD_MS - MIN_HOLD_MS) / HOLD_STEP_MS);
                let steps = ((value >> 16) & 0xff).min(steps) as u16;
                MIN_HOLD_MS + steps * HOLD_STEP_MS
            },
        }
    }

    /// What a closed gate needs to open, and an open one to stay open.
    fn thresholds(self) -> Thresholds {
        // How sure of a voice the gate must be goes with the level, in
        // steps of 4 dB from -30 (0) to -70 (10), as it did when the level
        // was chosen in those steps; above -30 only the level moves.
        let s = ((-30.0 - self.floor_db()) / 4.0).clamp(0.0, 10.0);
        let voice = 0.85 - 0.06 * s;
        let stands = 8.5 - 0.5 * s;
        Thresholds {
            voice_open: voice,
            voice_keep: voice / 2.0,
            stands_open: stands,
            stands_keep: stands / 2.0,
            kept_db: -6.0 - 0.8 * s,
        }
    }
}

/// What a tick has to show to count as a voice. At a level of -54 dB
/// (the default is -45, the web's): louder than -54 dBFS; RNNoise about 50 % sure it is a
/// voice (25 % to stay open); standing 5.5 dB out of the noise floor
/// (2.75 dB to stay open); and RNNoise keeping at least a twelfth of it
/// (-10.8 dB) when it takes out the noise. Each of these alone lets something through: RNNoise takes a
/// loud steady hiss for a voice and the harmonics of an engine for one,
/// the noise floor is beaten by every bump of the road and every key, a
/// level by everything. All four together, measured on the sounds in
/// [`corpus`], keep the bus, fans, hiss and typing out and let speech
/// through down to about 4 dB under the noise (A-weighted).
#[derive(Debug, Clone, Copy)]
struct Thresholds {
    voice_open: f32,
    voice_keep: f32,
    stands_open: f32,
    stands_keep: f32,
    kept_db: f32,
}

/// What is known of one tick.
struct Evidence {
    /// How likely RNNoise thinks it is a voice, 0 to 1.
    voice: f32,
    /// Its level, dBFS.
    db: f32,
    /// How far it stands out of the noise floor, dB.
    stands: f32,
    /// How much of the tick before it RNNoise kept when it took out the
    /// noise, dB (0 is all of it). One tick late: RNNoise gives back what
    /// it heard 10 ms ago.
    kept: f32,
}

/// The capture pipeline of one call.
pub struct Gate {
    settings: Settings,
    high_pass: HighPass,
    contrast: Contrast,
    denoise: Box<DenoiseState<'static>>,
    /// The last tick as it went into RNNoise (high-passed), to mix back
    /// in at RNNoise's delay.
    dry: [f32; TICK],
    /// Scratch for RNNoise's input and output.
    heard: [f32; TICK],
    denoised: [f32; TICK],
    /// What RNNoise gives back next is from before a reset.
    stale: bool,
    /// The look-ahead: mixed sound waiting to be let out.
    ahead: Box<[f32; AHEAD]>,
    at: usize,
    /// The gate: open or not, ticks that may be a voice in a row and
    /// whether one surely was, ticks since the last voice.
    open: bool,
    run: u32,
    sure: bool,
    quiet: usize,
    /// For an opening on trial: ticks left of it, ticks in a row that
    /// stood out and whether they began out of quiet and held their level,
    /// ticks in a row that did not, and the level of the last tick.
    trial: u32,
    /// Ticks left before anything can open the gate.
    warming: u32,
    sounding: u32,
    steady: bool,
    still: u32,
    last_db: f32,
    /// The gate's gain now, 0 to 1, before shaping.
    gain: f32,
    /// The level control's gain, in dB, and the gain last applied with
    /// the limiter, as a factor.
    level_db: f32,
    applied: f32,
    /// How loud the person is, in dBFS, once known; until then the ticks of
    /// voice heard and the sum of their levels; and since then how much
    /// voice was kept out, in ticks.
    own_db: Option<f32>,
    heard_for: u32,
    heard_db: f32,
    kept_out: f32,
    /// The frame that goes out, the gate's gain at each of its samples,
    /// and the detector's verdicts on its two ticks.
    out: [f32; FRAME],
    /// Whether `out` is to be sent.
    sent: bool,
    gains: [f32; FRAME],
    voice: [f32; TICKS],
    evidence: [[f32; 4]; TICKS],
}

impl Gate {
    pub fn new(settings: Settings) -> Self {
        Gate {
            settings,
            high_pass: HighPass::new(HIGH_PASS_HZ, RATE as f64),
            contrast: Contrast::new(RATE as f64),
            denoise: DenoiseState::new(),
            dry: [0.0; TICK],
            heard: [0.0; TICK],
            denoised: [0.0; TICK],
            stale: false,
            ahead: Box::new([0.0; AHEAD]),
            at: 0,
            open: false,
            run: 0,
            sure: false,
            quiet: 0,
            trial: 0,
            warming: WARM_UP,
            sounding: 0,
            steady: false,
            still: 0,
            last_db: SILENT_DB,
            gain: 0.0,
            level_db: 0.0,
            applied: 1.0,
            own_db: None,
            heard_for: 0,
            heard_db: 0.0,
            kept_out: 0.0,
            out: [0.0; FRAME],
            sent: false,
            gains: [0.0; FRAME],
            voice: [0.0; TICKS],
            evidence: [[0.0; 4]; TICKS],
        }
    }

    pub fn settings(&self) -> Settings {
        self.settings
    }

    /// Takes effect with the next frame, smoothly.
    pub fn set(&mut self, settings: Settings) {
        self.settings = Settings::unpack(settings.pack());
    }

    /// Forgets the sound it holds and closes the gate, for after a gap in
    /// capture (muted, or a device that stalled): what it held is from
    /// before the gap and is not sent after it. What it learnt of the
    /// noise, of the level and of the person stays.
    pub fn reset(&mut self) {
        self.ahead.fill(0.0);
        self.dry = [0.0; TICK];
        self.stale = true;
        self.open = false;
        self.run = 0;
        self.sure = false;
        self.quiet = 0;
        self.trial = 0;
        self.sounding = 0;
        self.steady = false;
        self.gain = 0.0;
    }

    /// Forgets how loud the person is: for another microphone, or a new call.
    pub fn forget(&mut self) {
        self.own_db = None;
        self.heard_for = 0;
        self.heard_db = 0.0;
        self.kept_out = 0.0;
    }

    /// Whether a voice is heard now (in either mode).
    pub fn speaking(&self) -> bool {
        self.open
    }

    /// Takes one frame of exactly [`FRAME`] samples and gives back what is
    /// to be sent for it, [`DELAY`] later; or `None`: send nothing. A frame
    /// of another length is refused (`None`) and changes nothing. Samples
    /// that are not numbers count as silence; the rest is held to -1..1.
    pub fn process(&mut self, frame: &[f32]) -> Option<&[f32]> {
        if frame.len() != FRAME {
            return None;
        }
        let mut sound = [0f32; FRAME];
        for (to, from) in sound.iter_mut().zip(frame) {
            *to = if from.is_finite() {
                from.clamp(-1.0, 1.0)
            } else {
                0.0
            };
        }
        self.high_pass.run(&mut sound);

        let mut sent = false;
        for (tick, part) in sound.as_chunks::<TICK>().0.iter().enumerate() {
            let at = tick * TICK;
            let voice = self.listen(part);
            self.voice[tick] = voice;
            let evidence = Evidence {
                voice,
                db: level_db(part),
                stands: self.contrast.run(part),
                kept: level_db(&self.denoised) - level_db(&self.dry),
            };
            self.decide(&evidence);
            self.evidence[tick] = [evidence.voice, evidence.db, evidence.stands, evidence.kept];
            let mixed = self.mix(part);
            sent |= self.let_out(&mixed, at, voice);
        }
        self.sent = sent;
        sent.then_some(&self.out[..])
    }

    /// RNNoise on one tick: how likely it is a voice. Its output (the
    /// tick before, without noise) is left in `denoised`.
    fn listen(&mut self, part: &[f32]) -> f32 {
        for (i, (to, from)) in self.heard.iter_mut().zip(part).enumerate() {
            let dither = if i % 2 == 0 { DITHER } else { -DITHER };
            *to = from * SCALE + dither;
        }
        let voice = self.denoise.process_frame(&mut self.denoised, &self.heard);
        let mut broken = !voice.is_finite();
        for sample in self.denoised.iter_mut() {
            if sample.is_finite() {
                *sample /= SCALE;
            } else {
                *sample = 0.0;
                broken = true;
            }
        }
        if broken {
            // Cannot happen with finite input, which is all it gets; if it
            // does all the same, RNNoise's memory holds something that
            // would stay there, and it starts over.
            self.denoise = DenoiseState::new();
            self.denoised = [0.0; TICK];
            return 0.0;
        }
        voice.clamp(0.0, 1.0)
    }

    /// The gate's state after a tick.
    fn decide(&mut self, tick: &Evidence) {
        let t = self.settings.thresholds();
        let floor_db = self.floor_db();
        let loud = tick.db >= floor_db - if self.open { HYSTERESIS_DB } else { 0.0 };
        let kept = tick.kept >= t.kept_db;
        let clear = kept && tick.voice >= t.voice_open && tick.stands >= t.stands_open;
        let sure = loud && clear;
        let maybe = loud && kept && tick.voice >= t.voice_keep && tick.stands >= t.stands_keep;

        // A sound that starts out of quiet and holds its level could be the
        // hiss that begins a word ("s", "f", "sh"): no voice to RNNoise,
        // and by the time the vowel convinces it, the hiss has passed the
        // look-ahead. A key click does not hold its level; typing that
        // goes on does not start out of quiet.
        let standing = tick.db >= floor_db && tick.stands >= t.stands_open + TRIAL_STANDS_DB;
        if standing {
            if self.sounding == 0 {
                self.steady = self.still >= TRIAL_QUIET;
            } else if tick.db < self.last_db - TRIAL_FALL_DB {
                self.steady = false;
            }
            self.sounding = self.sounding.saturating_add(1);
        } else {
            self.sounding = 0;
        }
        if tick.db < floor_db {
            self.still = self.still.saturating_add(1);
        } else {
            self.still = 0;
        }
        self.last_db = tick.db;

        if self.warming > 0 {
            // RNNoise's first verdicts come from a memory of nothing, and
            // the noise floor has no past yet: a key pressed at once would
            // look like a voice.
            self.warming -= 1;
            return;
        }
        self.learn(tick.db, clear, loud);
        if self.trial > 0 && !sure {
            // On trial: a voice has to follow, or the gate shuts again at
            // once, without the hold.
            self.trial -= 1;
            if self.trial == 0 || !standing {
                self.trial = 0;
                self.open = false;
            }
            return;
        }
        self.trial = 0;
        if self.open {
            if maybe {
                self.quiet = 0;
            } else {
                self.quiet = self.quiet.saturating_add(1);
                if self.quiet > self.settings.hold_ticks() {
                    self.open = false;
                    self.run = 0;
                    self.sure = false;
                }
            }
        } else {
            if maybe {
                self.run = self.run.saturating_add(1);
                self.sure |= sure;
                if self.run >= OPEN_RUN && self.sure {
                    self.open = true;
                    self.quiet = 0;
                }
            } else {
                self.run = 0;
                self.sure = false;
            }
            if !self.open && self.steady && self.sounding == TRIAL_STEADY {
                self.open = true;
                self.trial = TRIAL_TICKS;
            }
        }
    }

    /// The level that opens the gate now, in dBFS: the one that was chosen,
    /// raised where the person is much louder than that.
    fn floor_db(&self) -> f32 {
        let chosen = self.settings.floor_db();
        self.own_db.map_or(chosen, |own| {
            (own - NEAR_DB).clamp(chosen, chosen + RAISED_MOST_DB)
        })
    }

    /// A tick at `db`, a `voice` or not, `loud` enough or not.
    fn learn(&mut self, db: f32, voice: bool, loud: bool) {
        if !voice {
            self.kept_out = (self.kept_out - OUT_FADE).max(0.0);
            return;
        }
        if loud && let Some(own) = &mut self.own_db {
            *own += (db - *own).clamp(-OWN_DOWN_DB, OWN_UP_DB);
            self.kept_out = (self.kept_out - OUT_LOUD).max(0.0);
        } else if db < self.settings.floor_db() - FAINT_DB {
            // Too quiet to be anybody at this microphone.
        } else if self.own_db.is_some() {
            self.kept_out += 1.0;
            if self.kept_out >= OUT_FORGET {
                self.forget();
            }
        } else {
            self.heard_for += 1;
            self.heard_db += db;
            if self.heard_for >= OWN_TICKS {
                let own = self.heard_db / self.heard_for as f32;
                self.forget();
                self.own_db = Some(own);
                self.kept_out = OUT_LEARNT;
            }
        }
    }

    /// The tick before `part`, which RNNoise just gave back: without noise
    /// down to the limit, or as it was.
    fn mix(&mut self, part: &[f32]) -> [f32; TICK] {
        let mut mixed = self.dry;
        if self.stale {
            // RNNoise's output is from before a reset.
            self.stale = false;
            self.denoised = [0.0; TICK];
        }
        if self.settings.clean {
            let keep = 10f32.powf(-SUPPRESSION_DB / 20.0);
            for (m, d) in mixed.iter_mut().zip(&self.denoised) {
                *m = keep * *m + (1.0 - keep) * d;
            }
        }
        self.dry.copy_from_slice(part);
        mixed
    }

    /// Puts a tick into the look-ahead and takes the oldest out, through
    /// the gate and the level control, into `out` at `at`. Whether any of
    /// it is sound to send.
    fn let_out(&mut self, mixed: &[f32; TICK], at: usize, voice: f32) -> bool {
        let target = match self.settings.mode {
            Mode::Always => 1.0,
            Mode::Voice => {
                if self.open {
                    1.0
                } else {
                    0.0
                }
            }
        };

        // The level control learns only from what is surely a voice.
        if self.settings.level && self.open && self.trial == 0 && voice >= LEVEL_SURE {
            let db = level_db(mixed) + self.level_db;
            if db > SILENT_DB / 2.0 {
                let step = (LEVEL_TARGET_DB - db).clamp(-LEVEL_DOWN_DB, LEVEL_UP_DB);
                self.level_db = (self.level_db + step).clamp(LEVEL_MIN_DB, LEVEL_MAX_DB);
            }
        }
        let level = if self.settings.level {
            10f32.powf(self.level_db / 20.0)
        } else {
            1.0
        };

        // What comes out now went in 30 ms ago; the look-ahead also holds
        // the next 20 ms, so the limiter sees a peak coming and is down
        // by the time it arrives.
        let mut peak = 0f32;
        for s in self.ahead.iter().chain(mixed.iter()) {
            peak = peak.max(s.abs());
        }
        let wanted = if peak * level > PEAK {
            PEAK / peak
        } else {
            level
        };
        let from = self.applied;
        let step = (wanted - from) / TICK as f32;

        let mut sent = false;
        for (i, sample) in mixed.iter().enumerate() {
            let oldest = self.ahead[self.at];
            self.ahead[self.at] = *sample;
            self.at = (self.at + 1) % AHEAD;
            if self.gain < target {
                self.gain = (self.gain + 1.0 / ATTACK).min(target);
            } else if self.gain > target {
                self.gain = (self.gain - 1.0 / RELEASE).max(target);
            }
            // Smoothstep: no corner where the gain starts or stops moving.
            let g = self.gain * self.gain * (3.0 - 2.0 * self.gain);
            let gain = from + step * (i + 1) as f32;
            self.out[at + i] = (oldest * g * gain).clamp(-1.0, 1.0);
            self.gains[at + i] = g;
            sent |= g > 0.0;
        }
        self.applied = wanted;
        sent
    }

    /// What [`process`](Self::process) gave back for the last frame it
    /// took (a refused frame is not taken), again.
    pub fn sent(&self) -> Option<&[f32]> {
        self.sent.then_some(&self.out[..])
    }

    /// The gate's gain at each sample of the last frame given out, 0 to 1,
    /// without the level control. For measuring.
    #[doc(hidden)]
    pub fn gains(&self) -> &[f32] {
        &self.gains
    }

    /// The detector's verdict on each 10 ms of the last frame, 0 to 1.
    #[doc(hidden)]
    pub fn voice(&self) -> &[f32] {
        &self.voice
    }

    /// What was known of each 10 ms of the last frame: RNNoise's verdict,
    /// the level (dBFS), how far it stood out of the noise floor (dB), how
    /// much of the tick before RNNoise kept (dB). For measuring.
    #[doc(hidden)]
    pub fn evidence(&self) -> &[[f32; 4]] {
        &self.evidence
    }

    /// The level control's gain now, in dB.
    #[doc(hidden)]
    pub fn level_db(&self) -> f32 {
        self.level_db
    }
}

/// The level of some samples, in dBFS (RMS).
fn level_db(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return SILENT_DB;
    }
    let power = samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32;
    if power > 0.0 {
        (10.0 * power.log10()).max(SILENT_DB)
    } else {
        SILENT_DB
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hold_is_packed_and_held_to_its_range() {
        assert_eq!(Settings::default().hold_ms, 300);
        assert_eq!(Settings::default().hold_ticks(), 30);
        for hold_ms in (MIN_HOLD_MS..=MAX_HOLD_MS).step_by(usize::from(HOLD_STEP_MS)) {
            for threshold_db in MIN_THRESHOLD_DB..=MAX_THRESHOLD_DB {
                let chosen = Settings {
                    hold_ms,
                    threshold_db,
                    ..Settings::default()
                };
                assert_eq!(Settings::unpack(chosen.pack()), chosen);
            }
        }
        let held = |hold_ms| {
            Settings::unpack(
                Settings {
                    hold_ms,
                    ..Settings::default()
                }
                .pack(),
            )
            .hold_ms
        };
        assert_eq!(held(0), MIN_HOLD_MS);
        assert_eq!(held(u16::MAX), MAX_HOLD_MS);
        assert_eq!(held(320), 300);
        assert_eq!(held(330), 350);
        // Any number makes valid settings.
        for value in [0, 1, 0x00ff_0000, 0x001d_0000, u32::MAX, 0xdead_beef] {
            let s = Settings::unpack(value);
            assert!((MIN_HOLD_MS..=MAX_HOLD_MS).contains(&s.hold_ms), "{value}");
            assert_eq!((s.hold_ms - MIN_HOLD_MS) % HOLD_STEP_MS, 0, "{value}");
            assert!(
                (MIN_THRESHOLD_DB..=MAX_THRESHOLD_DB).contains(&s.threshold_db),
                "{value}"
            );
            assert_eq!(Settings::unpack(s.pack()), s, "{value}");
        }
        // The web client's, out of the box (`gateThreshold: -45`).
        assert_eq!(Settings::default().floor_db(), -45.0);
        // The web client's whole range, -70 to -10 dB.
        let at = |threshold_db| Settings {
            threshold_db,
            ..Settings::default()
        };
        assert_eq!(at(MAX_THRESHOLD_DB).floor_db(), -10.0);
        assert_eq!(at(-30).floor_db(), -30.0);
        assert_eq!(at(-47).floor_db(), -47.0);
        assert_eq!(at(MIN_THRESHOLD_DB).floor_db(), -70.0);
        // A level out of range is held to it.
        assert_eq!(at(127).floor_db(), -10.0);
        assert_eq!(at(-128).floor_db(), -70.0);
        // The steps of 4 dB an older version kept are the same levels.
        assert_eq!(step_db(-5), -10);
        assert_eq!(step_db(0), -30);
        assert_eq!(step_db(6), -54);
        assert_eq!(step_db(10), -70);
        assert_eq!((step_db(-100), step_db(100)), (-10, -70));
        // A level between two steps asks a voice between theirs.
        let sure = |db| at(db).thresholds().voice_open;
        assert_eq!(sure(step_db(6)), 0.85 - 0.06 * 6.0);
        assert!(sure(-58) < sure(-55) && sure(-55) < sure(-54));
        assert_eq!(sure(-10), sure(-30));
    }

    /// Ticks an open gate stays open with no voice left.
    fn open_for(hold_ms: u16) -> usize {
        let mut gate = Gate::new(Settings {
            hold_ms,
            ..Settings::default()
        });
        gate.warming = 0;
        let tick = |voice: bool| Evidence {
            voice: if voice { 1.0 } else { 0.0 },
            db: if voice { -20.0 } else { SILENT_DB },
            stands: if voice { 30.0 } else { 0.0 },
            kept: 0.0,
        };
        for _ in 0..OPEN_RUN {
            gate.decide(&tick(true));
        }
        assert!(gate.speaking());
        let mut ticks = 0;
        while gate.speaking() && ticks < 10_000 {
            gate.decide(&tick(false));
            ticks += 1;
        }
        ticks
    }

    /// `rule.txt` is what the web client's gate makes of the same ticks.
    #[test]
    fn the_person_is_learnt_as_in_the_web_client() {
        let mut gate = Gate::new(Settings::default());
        gate.warming = 0;
        for line in include_str!("rule.txt").lines() {
            if line.starts_with('#') {
                continue;
            }
            let [db, voice, ticks, own, floor] = line.split(' ').collect::<Vec<_>>()[..] else {
                panic!("{line}");
            };
            let number = |x: &str| x.parse::<f32>().unwrap();
            for _ in 0..ticks.parse().unwrap() {
                gate.decide(&Evidence {
                    voice: number(voice),
                    db: number(db),
                    stands: 30.0,
                    kept: 0.0,
                });
            }
            assert_eq!(gate.own_db.is_none(), own == "-", "{line}");
            if let Some(known) = gate.own_db {
                assert!((known - number(own)).abs() < 0.05, "{line}: {known}");
            }
            assert!((gate.floor_db() - number(floor)).abs() < 0.05, "{line}");
        }
    }

    #[test]
    fn a_longer_hold_keeps_the_gate_open_longer() {
        // One tick more than the hold: the one that closes it.
        assert_eq!(open_for(HOLD_MS), 31);
        assert_eq!(open_for(MIN_HOLD_MS), 11);
        assert_eq!(open_for(1000), 101);
        assert_eq!(open_for(MAX_HOLD_MS), 151);
        assert_eq!(open_for(u16::MAX), 151);
    }
}
