//! Running sound through a gate and measuring what came out.
#![allow(dead_code)]

use schatter_gate::corpus::{Sentence, mix, samples};
use schatter_gate::{DELAY, FRAME, Gate, Mode, RATE, Settings};

/// What a run gave: the gain of the gate at every sample of the input
/// (already moved back by the gate's delay), and how often it opened.
pub struct Run {
    pub gains: Vec<f32>,
    pub output: Vec<f32>,
    /// Frames sent (not `None`) of all frames.
    pub frames_sent: usize,
    pub frames: usize,
    pub openings: usize,
    pub delay: usize,
}

impl Run {
    /// The share of time (0..1) the gate was more than half open.
    pub fn open_time(&self) -> f64 {
        self.gains.iter().filter(|g| **g >= 0.5).count() as f64 / self.gains.len().max(1) as f64
    }

    /// The share (0..1, by energy) of `sound` that got through: `sound`
    /// is what went in, or one part of a mix that went in.
    pub fn through(&self, sound: &[f32]) -> f64 {
        let mut sent = 0.0;
        let mut all = 0.0;
        for (s, g) in sound.iter().zip(&self.gains) {
            let e = (*s as f64).powi(2);
            sent += e * (*g as f64).powi(2);
            all += e;
        }
        if all == 0.0 { 0.0 } else { sent / all }
    }

    /// Milliseconds from `at` (s) until the gate is at least half open.
    pub fn late_by(&self, at: f64) -> f64 {
        let from = samples(at);
        let mut i = from;
        while i < self.gains.len() && self.gains[i] < 0.5 {
            i += 1;
        }
        (i - from) as f64 * 1000.0 / RATE as f64
    }
}

/// `input` through a new gate with `settings`, followed by enough silence
/// to let the delay out.
pub fn run(input: &[f32], settings: Settings) -> Run {
    let mut gate = Gate::new(settings);
    let mut padded = input.to_vec();
    padded.extend(std::iter::repeat_n(0.0, DELAY + 2 * FRAME));
    let mut gains = Vec::with_capacity(padded.len());
    let mut output = Vec::with_capacity(padded.len());
    let (mut frames, mut sent, mut openings) = (0, 0, 0);
    let mut was = false;
    for frame in padded.as_chunks::<FRAME>().0 {
        frames += 1;
        match gate.process(frame) {
            Some(out) => {
                sent += 1;
                output.extend_from_slice(out);
            }
            None => output.extend(std::iter::repeat_n(0.0, FRAME)),
        }
        gains.extend_from_slice(gate.gains());
        if gate.speaking() && !was {
            openings += 1;
        }
        was = gate.speaking();
    }
    let gains = gains.split_off(DELAY.min(gains.len()));
    Run {
        gains,
        output,
        frames_sent: sent,
        frames,
        openings,
        delay: DELAY,
    }
}

/// A gate that opens at the level of one of the steps of 4 dB an older
/// version kept (-5 to 10, more being more sensitive).
pub fn voice(step: i8) -> Settings {
    Settings {
        mode: Mode::Voice,
        threshold_db: schatter_gate::step_db(step),
        clean: true,
        level: true,
        hold_ms: schatter_gate::HOLD_MS,
    }
}

/// The gate that goes by loudness alone, as the web client's without its
/// detector (and as Schatter's gate was before it had one): open while
/// the level of 128 samples is over `threshold` dBFS, 6 dB less to stay
/// open, held 0.3 s, 10 ms look-ahead, 5 ms to open, 50 ms to close.
/// Returns its gain at every input sample.
pub fn loudness_gate(input: &[f32], threshold: f64) -> Run {
    const BLOCK: usize = 128;
    let rate = RATE as f64;
    let delay = (0.01 * rate) as usize;
    let mut open = false;
    let mut quiet = 0.0;
    let mut gain = 0.0f64;
    let mut gains = vec![0f32; input.len() + delay];
    let mut openings = 0;
    for (b, block) in input.chunks(BLOCK).enumerate() {
        let power = block.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / block.len() as f64;
        let db = if power > 0.0 {
            10.0 * power.log10()
        } else {
            -100.0
        };
        let loud = db >= threshold - if open { 6.0 } else { 0.0 };
        if loud {
            if !open {
                openings += 1;
            }
            open = true;
            quiet = 0.0;
        } else if open {
            quiet += block.len() as f64 / rate;
            if quiet > 0.3 {
                open = false;
            }
        }
        let target = if open { 1.0 } else { 0.0 };
        for i in 0..block.len() {
            if gain < target {
                gain = (gain + 1.0 / (0.005 * rate)).min(target);
            } else if gain > target {
                gain = (gain - 1.0 / (0.05 * rate)).max(target);
            }
            gains[b * BLOCK + i + delay] = gain as f32;
        }
    }
    let gains = gains.split_off(delay);
    Run {
        gains,
        output: Vec::new(),
        frames_sent: 0,
        frames: 0,
        openings,
        delay,
    }
}

/// `input` high-passed at 100 Hz as the gate does, for the loudness gate
/// to be compared on the same footing.
pub fn high_passed(input: &[f32]) -> Vec<f32> {
    // Two biquads, as in the gate: a fourth-order Butterworth.
    let rate = RATE as f64;
    let mut out = input.to_vec();
    for q in [0.541_196_1, 1.306_563] {
        let w = std::f64::consts::TAU * 100.0 / rate;
        let alpha = w.sin() / (2.0 * q);
        let cos = w.cos();
        let a0 = 1.0 + alpha;
        let (b0, b1, b2) = (
            (1.0 + cos) / 2.0 / a0,
            -(1.0 + cos) / a0,
            (1.0 + cos) / 2.0 / a0,
        );
        let (a1, a2) = (-2.0 * cos / a0, (1.0 - alpha) / a0);
        let (mut s1, mut s2) = (0.0, 0.0);
        for x in out.iter_mut() {
            let xi = *x as f64;
            let y = b0 * xi + s1;
            s1 = b1 * xi - a1 * y + s2;
            s2 = b2 * xi - a2 * y;
            *x = y as f32;
        }
    }
    out
}

/// Speech laid over a noise that is as long as it.
pub fn over(speech: &Sentence, noise: &[f32]) -> Vec<f32> {
    mix(noise, &speech.samples, 0.0)
}

pub fn percent(x: f64) -> String {
    format!("{:.1} %", 100.0 * x)
}

/// A table printed at the end of a test, and kept in the output of
/// `cargo test -- --nocapture`.
pub struct Table {
    title: &'static str,
    head: [&'static str; 3],
    rows: Vec<[String; 3]>,
}

impl Table {
    pub fn new(title: &'static str, head: [&'static str; 3]) -> Self {
        Table {
            title,
            head,
            rows: Vec::new(),
        }
    }

    pub fn row(&mut self, what: impl Into<String>, a: impl Into<String>, b: impl Into<String>) {
        self.rows.push([what.into(), a.into(), b.into()]);
    }

    pub fn print(&self) {
        let w = self
            .rows
            .iter()
            .map(|r| r[0].chars().count())
            .chain([self.head[0].len()])
            .max()
            .unwrap_or(0);
        println!("\n{}", self.title);
        println!(
            "{:w$}  {:>16}  {:>16}",
            self.head[0], self.head[1], self.head[2]
        );
        for r in &self.rows {
            println!("{:w$}  {:>16}  {:>16}", r[0], r[1], r[2]);
        }
    }
}

/// Levels in dB of `input` unweighted and A-weighted, from its energy in
/// bands of a third of an octave (25 Hz to 20 kHz), as a sound level
/// meter sums them. Only differences between the two mean anything.
pub fn weighted_levels(input: &[f32]) -> (f64, f64) {
    const BANDS: [(f64, f64); 30] = [
        (25.0, -44.7),
        (31.5, -39.4),
        (40.0, -34.6),
        (50.0, -30.2),
        (63.0, -26.2),
        (80.0, -22.5),
        (100.0, -19.1),
        (125.0, -16.1),
        (160.0, -13.4),
        (200.0, -10.9),
        (250.0, -8.6),
        (315.0, -6.6),
        (400.0, -4.8),
        (500.0, -3.2),
        (630.0, -1.9),
        (800.0, -0.8),
        (1000.0, 0.0),
        (1250.0, 0.6),
        (1600.0, 1.0),
        (2000.0, 1.2),
        (2500.0, 1.3),
        (3150.0, 1.2),
        (4000.0, 1.0),
        (5000.0, 0.5),
        (6300.0, -0.1),
        (8000.0, -1.1),
        (10000.0, -2.5),
        (12500.0, -4.3),
        (16000.0, -6.6),
        (20000.0, -9.3),
    ];
    let rate = RATE as f64;
    let (mut z, mut a) = (0.0, 0.0);
    for (hz, weight) in BANDS {
        // A band-pass a third of an octave wide (RBJ, 0 dB at the centre).
        let w = std::f64::consts::TAU * hz / rate;
        let bw = 1.0 / 3.0;
        let alpha = w.sin() * ((2f64.ln() / 2.0) * bw * w / w.sin()).sinh();
        let a0 = 1.0 + alpha;
        let (b0, b2) = (alpha / a0, -alpha / a0);
        let (a1, a2) = (-2.0 * w.cos() / a0, (1.0 - alpha) / a0);
        let (mut s1, mut s2) = (0.0, 0.0);
        let mut power = 0.0;
        for x in input {
            let xi = *x as f64;
            let y = b0 * xi + s1;
            s1 = -a1 * y + s2;
            s2 = b2 * xi - a2 * y;
            power += y * y;
        }
        power /= input.len().max(1) as f64;
        z += power;
        a += power * 10f64.powf(weight / 10.0);
    }
    (10.0 * z.max(1e-30).log10(), 10.0 * a.max(1e-30).log10())
}

/// What a run made of speech laid over a noise.
pub struct Heard {
    /// Share of the speech's energy that got through.
    pub speech: f64,
    /// Starts after a pause whose vowel was cut by more than 20 ms, of all.
    pub vowels_cut: usize,
    pub starts: usize,
    /// Of the hiss before a vowel after a pause, the most cut, in ms, and
    /// the median.
    pub hiss_cut_max: f64,
    pub hiss_cut_median: f64,
    /// Share of the time the gate was open in the pauses, from 0.45 s
    /// after a syllable (hold and closing are over) to the next.
    pub open_in_pauses: f64,
    /// The same from 0.75 s after a syllable: what is not the gate being
    /// slow to close but noise opening it.
    pub open_late_in_pauses: f64,
    /// Openings beyond one per group of syllables.
    pub extra_openings: i64,
}

pub fn heard(r: &Run, speech: &Sentence, length: usize) -> Heard {
    let starts: Vec<_> = speech.marks.iter().filter(|m| m.after_pause).collect();
    let vowels_cut = starts
        .iter()
        .filter(|m| r.late_by(m.voiced_at) > 20.0)
        .count();
    let mut hiss: Vec<f64> = starts
        .iter()
        .filter(|m| m.onset.is_some())
        .map(|m| r.late_by(m.at).min((m.voiced_at - m.at) * 1000.0))
        .collect();
    hiss.sort_by(|a, b| a.total_cmp(b));
    let open_after = |after: f64| {
        let mut pause = vec![false; length];
        let mut from = 0usize;
        for m in &speech.marks {
            let to = samples(m.at - 0.03).min(length);
            for p in pause.iter_mut().take(to).skip(from) {
                *p = true;
            }
            from = samples(m.end + after);
        }
        for p in pause.iter_mut().skip(from) {
            *p = true;
        }
        // The time before anyone speaks counts too.
        let in_pauses = pause.iter().filter(|p| **p).count();
        let open = pause
            .iter()
            .zip(&r.gains)
            .filter(|(p, g)| **p && **g >= 0.5)
            .count();
        open as f64 / in_pauses.max(1) as f64
    };
    Heard {
        speech: r.through(&speech.samples),
        vowels_cut,
        starts: starts.len(),
        hiss_cut_max: hiss.last().copied().unwrap_or(0.0),
        hiss_cut_median: hiss.get(hiss.len() / 2).copied().unwrap_or(0.0),
        open_in_pauses: open_after(0.45),
        open_late_in_pauses: open_after(0.75),
        extra_openings: r.openings as i64 - starts.len() as i64,
    }
}

/// Three sentences, three voices (a man's, a higher, a woman's), at an
/// active level of `db`, starting at `start` s, with pauses of 0.3 to
/// 0.9 s.
pub fn three_voices(db: f64, start: f64) -> Sentence {
    use schatter_gate::corpus::{sentence, silence, talk};
    let s = talk(
        vec![
            sentence(db, 1.0, 1.0, 1),
            sentence(db, 1.4, 1.2, 2),
            sentence(db, 1.9, 0.8, 3),
        ],
        0.3,
    );
    let mut samples = silence(start);
    samples.extend(s.samples);
    Sentence {
        samples,
        marks: s
            .marks
            .into_iter()
            .map(|m| schatter_gate::corpus::Mark {
                at: m.at + start,
                voiced_at: m.voiced_at + start,
                end: m.end + start,
                ..m
            })
            .collect(),
    }
}
