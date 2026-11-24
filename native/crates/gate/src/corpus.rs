//! Made-up sounds to measure the gate with: something close enough to
//! speech that a voice detector takes it for a voice, and noises (a bus, a
//! fan, typing, a crowd, music). Nobody recorded any of this; it comes out
//! the same on every run. After `client/scripts/sounds.mjs`, which the web
//! client's gate is checked with, plus the noises of a bus.
//!
//! The speech is a stand-in: harmonics of a moving pitch under moving
//! formants, with hisses before some syllables. It has what a voice
//! detector listens for and none of the detail of a real voice: no real
//! consonants inside words, no breath, no room. What a person must check
//! by ear is in `docs/testing.md`.
//!
//! Everything is mono at [`RATE`](crate::RATE) in -1..1.

use crate::RATE;

const RATE_F: f64 = RATE as f64;

/// Seeded random numbers in -1..1 (mulberry32, as in `sounds.mjs`).
pub struct Random(u32);

impl Random {
    pub fn new(seed: u32) -> Self {
        Random(seed)
    }

    pub fn float(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6d2b_79f5);
        let mut t = self.0;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        ((t ^ (t >> 14)) as f64 / 2f64.powi(31)) - 1.0
    }
}

pub fn samples(seconds: f64) -> usize {
    (seconds * RATE_F).round().max(0.0) as usize
}

fn gain(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// A resonance at `hz` with bandwidth `bw` (two poles), sample by sample.
struct Resonator {
    y1: f64,
    y2: f64,
    a1: f64,
    a2: f64,
    b0: f64,
}

impl Resonator {
    fn new(hz: f64, bw: f64) -> Self {
        let mut r = Resonator {
            y1: 0.0,
            y2: 0.0,
            a1: 0.0,
            a2: 0.0,
            b0: 0.0,
        };
        r.tune(hz, bw);
        r
    }

    fn tune(&mut self, hz: f64, bw: f64) {
        let r = (-std::f64::consts::PI * bw / RATE_F).exp();
        self.a1 = 2.0 * r * (std::f64::consts::TAU * hz / RATE_F).cos();
        self.a2 = -r * r;
        self.b0 = 1.0 - self.a1 - self.a2;
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.a1 * self.y1 + self.a2 * self.y2;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// A one-pole low-pass at `hz`.
struct LowPass {
    a: f64,
    y: f64,
}

impl LowPass {
    fn new(hz: f64) -> Self {
        LowPass {
            a: (-std::f64::consts::TAU * hz / RATE_F).exp(),
            y: 0.0,
        }
    }

    fn run(&mut self, x: f64) -> f64 {
        self.y = self.a * self.y + (1.0 - self.a) * x;
        self.y
    }
}

/// The RMS of `a`, as a factor.
pub fn rms(a: &[f32]) -> f64 {
    if a.is_empty() {
        return 0.0;
    }
    (a.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / a.len() as f64).sqrt()
}

/// Scales `a` so that its RMS is `db` dBFS.
pub fn at_level(mut a: Vec<f32>, db: f64) -> Vec<f32> {
    let g = gain(db) / rms(&a).max(1e-12);
    for x in &mut a {
        *x = (*x as f64 * g) as f32;
    }
    a
}

/// Scales `a` so that its sounding part (10 ms frames within 30 dB of the
/// loudest) averages `db` dBFS: the active level of speech.
pub fn at_active_level(mut a: Vec<f32>, db: f64) -> Vec<f32> {
    let frames: Vec<f64> = a
        .as_chunks::<480>()
        .0
        .iter()
        .map(|f| f.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / 480.0)
        .collect();
    let top = frames.iter().cloned().fold(0.0, f64::max);
    let active: Vec<f64> = frames.into_iter().filter(|f| *f > top / 1000.0).collect();
    let mean = active.iter().sum::<f64>() / active.len().max(1) as f64;
    let g = gain(db) / mean.sqrt().max(1e-12);
    for x in &mut a {
        *x = (*x as f64 * g) as f32;
    }
    a
}

/// Scales `a` so that its loudest 128-sample block is at `db` dBFS.
fn loudest_block_at(mut a: Vec<f32>, db: f64) -> Vec<f32> {
    let max = a
        .as_chunks::<128>()
        .0
        .iter()
        .map(|b| b.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / 128.0)
        .fold(0.0, f64::max);
    let g = gain(db) / max.sqrt().max(1e-12);
    for x in &mut a {
        *x = (*x as f64 * g) as f32;
    }
    a
}

pub fn silence(seconds: f64) -> Vec<f32> {
    vec![0.0; samples(seconds)]
}

/// `b` laid over `a` from `at` seconds on, cut where `a` ends.
pub fn mix(a: &[f32], b: &[f32], at: f64) -> Vec<f32> {
    let mut out = a.to_vec();
    let from = samples(at);
    for (i, x) in b.iter().enumerate() {
        if let Some(o) = out.get_mut(from + i) {
            *o += x;
        }
    }
    out
}

/// One key stroke, 60 ms: a broadband snap that dies within milliseconds
/// and a rattle in two wide bands that dies within 20 ms. Its loudest
/// 128-sample block is at `db` dBFS.
pub fn click(db: f64, seed: u32) -> Vec<f32> {
    let mut rnd = Random::new(seed);
    let n = samples(0.06);
    let mut cap = Resonator::new(4000.0 + 3000.0 * rnd.float().abs(), 3000.0);
    let mut board = Resonator::new(600.0 + 600.0 * rnd.float().abs(), 800.0);
    let out = (0..n)
        .map(|i| {
            let t = i as f64 / RATE_F;
            let rattle = rnd.float() * (-t / 0.006).exp();
            (rnd.float() * (-t / 0.002).exp() + cap.run(rattle) + 0.7 * board.run(rattle)) as f32
        })
        .collect();
    loudest_block_at(out, db)
}

/// Typing: `per_second` keys with uneven gaps, each a press and a softer
/// release, the loudest at `db` dBFS and the others up to 8 dB below.
pub fn typing(seconds: f64, per_second: f64, db: f64, seed: u32) -> Vec<f32> {
    let mut rnd = Random::new(seed);
    let mut out = silence(seconds);
    let mut t = 0.05;
    let mut n = 0u32;
    while t < seconds - 0.2 {
        let level = db - 8.0 * rnd.float().abs();
        out = mix(&out, &click(level, seed * 1000 + n), t);
        n += 1;
        let release = t + 0.07 + 0.04 * rnd.float().abs();
        out = mix(&out, &click(level - 6.0, seed * 1000 + n), release);
        n += 1;
        t += (1.0 / per_second) * (1.0 + 0.6 * rnd.float());
    }
    out
}

/// A fan or the hum of a room: steady noise, mostly low, at `db` dBFS.
pub fn fan(seconds: f64, db: f64, seed: u32) -> Vec<f32> {
    let mut rnd = Random::new(seed);
    let mut low = 0.0;
    let out = (0..samples(seconds))
        .map(|_| {
            low = 0.97 * low + 0.03 * rnd.float();
            (low + 0.02 * rnd.float()) as f32
        })
        .collect();
    at_level(out, db)
}

/// Noise with equal power in every band of a third of an octave, at `db`.
pub fn pink(seconds: f64, db: f64, seed: u32) -> Vec<f32> {
    let mut rnd = Random::new(seed);
    // Paul Kellet's filter.
    let (mut b0, mut b1, mut b2, mut b3, mut b4, mut b5, mut b6) =
        (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    let out = (0..samples(seconds))
        .map(|_| {
            let w = rnd.float();
            b0 = 0.99886 * b0 + w * 0.0555179;
            b1 = 0.99332 * b1 + w * 0.0750759;
            b2 = 0.96900 * b2 + w * 0.1538520;
            b3 = 0.86650 * b3 + w * 0.3104856;
            b4 = 0.55000 * b4 + w * 0.5329522;
            b5 = -0.7616 * b5 - w * 0.0168980;
            let y = b0 + b1 + b2 + b3 + b4 + b5 + b6 + w * 0.5362;
            b6 = w * 0.115926;
            y as f32
        })
        .collect();
    at_level(out, db)
}

/// The inside of a city bus, at `db` dBFS unweighted: most of the energy
/// below 200 Hz, and none of it steady.
///
/// - The engine: a firing frequency that wanders between about 25 and
///   60 Hz as the bus idles, pulls away and changes gear, with its
///   harmonics, louder under load.
/// - The road: noise below about 150 Hz whose level follows the speed and
///   jumps over bumps.
/// - Rattles: windows and fittings, short knocks of a few hundred hertz
///   now and then, more over bumps.
/// - The cabin: a broad hiss of air and tyres, 25 dB under the rest.
///
/// Measured against the research this was built for: an unweighted level
/// 15 dB above that of quiet speech close to the microphone, and about
/// 7 dB less of that difference above 100 Hz.
pub fn bus(seconds: f64, db: f64, seed: u32) -> Vec<f32> {
    bus_parts(seconds, db, seed, [1.0, 1.0, 1.0, 1.0])
}

#[doc(hidden)]
pub fn bus_parts(seconds: f64, db: f64, seed: u32, parts: [f64; 4]) -> Vec<f32> {
    let mut rnd = Random::new(seed);
    let n = samples(seconds);
    let mut out = vec![0f32; n];
    let mut road_low = LowPass::new(60.0);
    let mut road_low2 = LowPass::new(150.0);
    let mut hiss = LowPass::new(3000.0);
    let mut rattle = Resonator::new(350.0, 120.0);
    let mut rattle2 = Resonator::new(900.0, 300.0);
    let mut phase = 0.0f64;
    let mut knock = 0.0f64;
    let mut bump = 0.0f64;
    // A drive: idle, pull away (the engine climbs), change gear (it
    // drops), cruise, brake, idle; over and over, each a little different.
    let mut segment_left = 0usize;
    let (mut rpm_from, mut rpm_to, mut load_from, mut load_to) = (28.0, 28.0, 0.3, 0.3);
    let mut segment_len = 1usize;
    for o in out.iter_mut() {
        if segment_left == 0 {
            rpm_from = rpm_to;
            load_from = load_to;
            let kind = (rnd.float().abs() * 4.0) as u32;
            (rpm_to, load_to) = match kind {
                0 => (26.0 + 4.0 * rnd.float(), 0.3),
                1 => (50.0 + 10.0 * rnd.float(), 1.0),
                2 => (34.0 + 6.0 * rnd.float(), 0.8),
                _ => (42.0 + 6.0 * rnd.float(), 0.6),
            };
            segment_len = samples(1.0 + 2.0 * rnd.float().abs());
            segment_left = segment_len;
        }
        let x = 1.0 - segment_left as f64 / segment_len as f64;
        segment_left -= 1;
        let rpm = rpm_from + (rpm_to - rpm_from) * x;
        let load = load_from + (load_to - load_from) * x;
        phase += rpm / RATE_F;
        if phase > 1.0 {
            phase -= 1.0;
        }
        let p = std::f64::consts::TAU * phase;
        // A firing frequency and its harmonics, fading towards 300 Hz.
        let engine = (p.sin()
            + 0.7 * (2.0 * p).sin()
            + 0.5 * (3.0 * p + 0.3).sin()
            + 0.35 * (4.0 * p + 1.1).sin()
            + 0.2 * (6.0 * p + 2.0).sin())
            * (0.5 + 0.5 * load)
            * (1.0 + 0.1 * rnd.float());
        // Bumps: now and then a jolt that decays over a few tenths of a second.
        if rnd.float() > 0.99993 {
            bump = 1.0 + rnd.float().abs();
        }
        bump *= 0.99985;
        let road = road_low2.run(road_low.run(rnd.float()) * 40.0) * (0.6 + 0.4 * load + bump);
        if rnd.float() > 0.9997 - 0.001 * bump.min(1.0) {
            knock = 0.5 + rnd.float().abs();
        }
        knock *= 0.995;
        let knocks =
            (rattle.run(knock * rnd.float()) + 0.5 * rattle2.run(knock * rnd.float())) * 0.6;
        let cabin = hiss.run(rnd.float()) * 0.25;
        *o = (engine * 0.9 * parts[0]
            + road * 1.2 * parts[1]
            + knocks * parts[2]
            + cabin * parts[3]) as f32;
    }
    at_level(out, db)
}

/// Music: chords of a few notes with their overtones, a bass line, and a
/// drum on every beat, at `db` dBFS.
pub fn music(seconds: f64, db: f64, seed: u32) -> Vec<f32> {
    let mut rnd = Random::new(seed);
    let n = samples(seconds);
    let mut out = vec![0f32; n];
    let beat = samples(0.5);
    let chords: [[f64; 3]; 4] = [
        [261.6, 329.6, 392.0],
        [220.0, 261.6, 329.6],
        [174.6, 220.0, 261.6],
        [196.0, 246.9, 293.7],
    ];
    let mut phases = [0f64; 4];
    let mut drum = Resonator::new(80.0, 40.0);
    let mut snare = Resonator::new(2500.0, 3000.0);
    for (i, o) in out.iter_mut().enumerate() {
        let bar = (i / (beat * 4)) % chords.len();
        let in_beat = (i % beat) as f64 / RATE_F;
        let chord = chords[bar];
        let bass = chord[0] / 2.0;
        let envelope = (-(in_beat) / 0.6).exp() * 0.8 + 0.2;
        let mut y = 0.0;
        for (k, hz) in chord.iter().chain(std::iter::once(&bass)).enumerate() {
            phases[k] = (phases[k] + hz / RATE_F).fract();
            let p = std::f64::consts::TAU * phases[k];
            y += (p.sin() + 0.5 * (2.0 * p).sin() + 0.25 * (3.0 * p).sin()) * envelope;
        }
        let hit = if i % beat < samples(0.004) { 1.0 } else { 0.0 };
        let backbeat = if (i / beat) % 2 == 1 && i % beat < samples(0.003) {
            rnd.float()
        } else {
            0.0
        };
        y += drum.run(hit * 30.0) * 3.0 + snare.run(backbeat * 3.0);
        *o = y as f32;
    }
    at_level(out, db)
}

/// Formants (Hz) of a few vowels of a man's voice.
const VOWELS: [(char, [f64; 4]); 5] = [
    ('a', [730.0, 1090.0, 2440.0, 3400.0]),
    ('i', [270.0, 2290.0, 3010.0, 3600.0]),
    ('u', [300.0, 870.0, 2240.0, 3300.0]),
    ('e', [530.0, 1840.0, 2480.0, 3500.0]),
    ('o', [570.0, 840.0, 2410.0, 3300.0]),
];

fn vowel(name: char) -> [f64; 4] {
    VOWELS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, f)| *f)
        .unwrap_or(VOWELS[0].1)
}

/// A hiss before a vowel: where it sits, how long it lasts, how loud it is
/// against the vowel, and for a `t` a short burst.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Onset {
    S,
    Sh,
    F,
    T,
}

impl Onset {
    fn shape(self) -> (f64, f64, f64, f64, Option<f64>) {
        match self {
            Onset::S => (6500.0, 2500.0, 0.12, -12.0, None),
            Onset::Sh => (3000.0, 1500.0, 0.12, -10.0, None),
            Onset::F => (8000.0, 6000.0, 0.10, -22.0, None),
            Onset::T => (4500.0, 3000.0, 0.05, -12.0, Some(0.012)),
        }
    }
}

struct Syllable {
    onset: Option<Onset>,
    vowels: (char, char),
    f0: (f64, f64),
    seconds: f64,
}

/// One syllable: an optional hiss, then voiced sound gliding from one
/// vowel to another while the pitch moves. The samples, and where the
/// voiced part starts (s).
fn syllable(s: &Syllable, pitch: f64, seed: u32) -> (Vec<f32>, f64) {
    let mut rnd = Random::new(seed);
    let lead = s.onset.map(|o| samples(o.shape().2)).unwrap_or(0);
    let body = samples(s.seconds);
    let mut out = vec![0f32; lead + body];
    let from = vowel(s.vowels.0);
    let to = vowel(s.vowels.1);
    let mut formants: Vec<Resonator> = from
        .iter()
        .enumerate()
        .map(|(k, hz)| Resonator::new(*hz, 70.0 + 40.0 * k as f64))
        .collect();
    let (mut phase, mut tilt, mut tilt2) = (0.0f64, 0.0f64, 0.0f64);
    for i in 0..body {
        let x = i as f64 / body as f64;
        if i % 48 == 0 {
            for (k, f) in formants.iter_mut().enumerate() {
                f.tune(from[k] + (to[k] - from[k]) * x, 70.0 + 40.0 * k as f64);
            }
        }
        let hz = (s.f0.0 + (s.f0.1 - s.f0.0) * x) * pitch * (1.0 + 0.01 * rnd.float());
        phase += hz / RATE_F;
        let mut pulse = 0.0;
        if phase >= 1.0 {
            phase -= 1.0;
            pulse = 1.0;
        }
        tilt = 0.9 * tilt + pulse + 0.004 * rnd.float();
        tilt2 = 0.9 * tilt2 + tilt;
        let y: f64 = formants
            .iter_mut()
            .enumerate()
            .map(|(k, f)| f.run(tilt2) / (1.0 + k as f64))
            .sum();
        let envelope = (i as f64 / samples(0.02) as f64)
            .min((body - i) as f64 / samples(0.06) as f64)
            .min(1.0);
        out[lead + i] = (y * envelope) as f32;
    }
    let vowel_rms = rms(&out[lead..]).max(1e-12);
    if let Some(onset) = s.onset {
        let (hz, bw, _, db, burst) = onset.shape();
        let mut band = Resonator::new(hz, bw);
        let hiss: Vec<f64> = (0..lead)
            .map(|i| {
                let steady = (i as f64 / samples(0.01) as f64)
                    .min((lead - i) as f64 / samples(0.01) as f64)
                    .min(1.0);
                let envelope = match burst {
                    Some(b) => (-(i as f64) / samples(b) as f64).exp().max(0.3 * steady),
                    None => steady,
                };
                band.run(rnd.float()) * envelope
            })
            .collect();
        let hiss_rms = (hiss.iter().map(|x| x * x).sum::<f64>() / lead as f64).sqrt();
        let g = vowel_rms * gain(db) / hiss_rms.max(1e-12);
        for (o, h) in out.iter_mut().zip(&hiss) {
            *o = (h * g) as f32;
        }
    }
    (out, lead as f64 / RATE_F)
}

/// Where a syllable lies in a sentence, in seconds.
#[derive(Clone, Copy, Debug)]
pub struct Mark {
    pub onset: Option<Onset>,
    /// Where it starts, its hiss included.
    pub at: f64,
    /// Where its voiced part starts.
    pub voiced_at: f64,
    pub end: f64,
    /// Whether a pause of at least 0.3 s comes before it: the gate finds
    /// it closed.
    pub after_pause: bool,
}

pub struct Sentence {
    pub samples: Vec<f32>,
    pub marks: Vec<Mark>,
}

/// Eight syllables in four groups with pauses between, most starting with
/// a hiss, at an active level of `db` dBFS. `pitch` scales the pitch (1 is
/// a man's voice), `pauses` the pauses, `seed` the small irregularities.
pub fn sentence(db: f64, pitch: f64, pauses: f64, seed: u32) -> Sentence {
    use Onset::*;
    // Pause before, hiss, vowels, pitch, length.
    type Word = (f64, Option<Onset>, (char, char), (f64, f64), f64);
    let words: [Word; 8] = [
        (0.4, None, ('a', 'i'), (125.0, 110.0), 0.32),
        (0.05, Some(S), ('i', 'e'), (118.0, 104.0), 0.28),
        (0.35, Some(T), ('a', 'o'), (130.0, 100.0), 0.30),
        (0.08, None, ('o', 'u'), (108.0, 96.0), 0.26),
        (0.45, Some(Sh), ('u', 'a'), (122.0, 112.0), 0.30),
        (0.06, Some(F), ('e', 'i'), (116.0, 98.0), 0.34),
        (0.5, Some(S), ('o', 'a'), (128.0, 102.0), 0.30),
        (0.07, Some(T), ('i', 'a'), (112.0, 94.0), 0.36),
    ];
    let mut out = Vec::new();
    let mut marks = Vec::new();
    for (n, (pause, onset, vowels, f0, seconds)) in words.into_iter().enumerate() {
        out.extend(silence(pause * pauses));
        let at = out.len() as f64 / RATE_F;
        let syl = Syllable {
            onset,
            vowels,
            f0,
            seconds,
        };
        let (s, voiced) = syllable(&syl, pitch, seed.wrapping_add(11 + n as u32));
        marks.push(Mark {
            onset,
            at,
            voiced_at: at + voiced,
            end: at + s.len() as f64 / RATE_F,
            after_pause: pause * pauses >= 0.3,
        });
        out.extend(s);
    }
    out.extend(silence(0.6 * pauses));
    Sentence {
        samples: at_active_level(out, db),
        marks,
    }
}

/// Several sentences one after the other, `gap` seconds apart, with their
/// marks moved to where they are.
pub fn talk(sentences: Vec<Sentence>, gap: f64) -> Sentence {
    let mut out = Vec::new();
    let mut marks = Vec::new();
    for s in sentences {
        let at = out.len() as f64 / RATE_F;
        marks.extend(s.marks.iter().map(|m| Mark {
            at: m.at + at,
            voiced_at: m.voiced_at + at,
            end: m.end + at,
            ..*m
        }));
        out.extend(s.samples);
        out.extend(silence(gap));
    }
    Sentence {
        samples: out,
        marks,
    }
}

/// A crowd: `voices` people talking at once at different pitches and
/// times, at `db` dBFS together.
pub fn babble(seconds: f64, voices: u32, db: f64, seed: u32) -> Vec<f32> {
    let mut rnd = Random::new(seed);
    let mut out = silence(seconds);
    for v in 0..voices {
        let pitch = 0.8 + 1.2 * rnd.float().abs();
        let mut t = rnd.float().abs() * 1.5;
        while t < seconds {
            let s = sentence(
                -30.0,
                pitch,
                0.4 + 0.4 * rnd.float().abs(),
                seed * 100 + v * 7,
            );
            out = mix(&out, &s.samples, t);
            t += s.samples.len() as f64 / RATE_F + 0.2 * rnd.float().abs();
        }
    }
    at_level(out, db)
}

/// `a` as a 16-bit WAV file, to listen to.
pub fn wav(a: &[f32]) -> Vec<u8> {
    let data = (a.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + a.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for x in a {
        let s = (x.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}
