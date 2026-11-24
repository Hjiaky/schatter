//! A high-pass: a fourth-order Butterworth, as two biquads.

/// One second-order section, transposed direct form II, in `f64`: at
/// 100 Hz and 48 kHz the poles sit close to the unit circle, where `f32`
/// starts to hum.
#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    s1: f64,
    s2: f64,
}

/// What is smaller than this in a filter's memory is made zero. Long
/// silence lets the memory decay into subnormal numbers, which most
/// processors work through tens of times slower.
const TINY: f64 = 1e-25;

impl Biquad {
    /// A high-pass at `hz` with quality `q` (RBJ's cookbook).
    fn highpass(hz: f64, q: f64, rate: f64) -> Self {
        let w = std::f64::consts::TAU * hz / rate;
        let alpha = w.sin() / (2.0 * q);
        let cos = w.cos();
        let a0 = 1.0 + alpha;
        Biquad {
            b0: (1.0 + cos) / 2.0 / a0,
            b1: -(1.0 + cos) / a0,
            b2: (1.0 + cos) / 2.0 / a0,
            a1: -2.0 * cos / a0,
            a2: (1.0 - alpha) / a0,
            s1: 0.0,
            s2: 0.0,
        }
    }

    /// A band-pass around `hz`, `octaves` wide, 0 dB in the middle.
    fn bandpass(hz: f64, octaves: f64, rate: f64) -> Self {
        let w = std::f64::consts::TAU * hz / rate;
        let alpha = w.sin() * ((2f64.ln() / 2.0) * octaves * w / w.sin()).sinh();
        let a0 = 1.0 + alpha;
        Biquad {
            b0: alpha / a0,
            b1: 0.0,
            b2: -alpha / a0,
            a1: -2.0 * w.cos() / a0,
            a2: (1.0 - alpha) / a0,
            s1: 0.0,
            s2: 0.0,
        }
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.s1;
        self.s1 = self.b1 * x - self.a1 * y + self.s2;
        self.s2 = self.b2 * x - self.a2 * y;
        y
    }

    fn flush(&mut self) {
        // Not finite cannot happen with finite input and a stable filter;
        // should it all the same, the filter starts over instead of
        // passing it on for ever.
        if !(self.s1.abs() >= TINY && self.s1.is_finite()) {
            self.s1 = 0.0;
        }
        if !(self.s2.abs() >= TINY && self.s2.is_finite()) {
            self.s2 = 0.0;
        }
    }
}

/// A fourth-order Butterworth high-pass: 24 dB per octave below the
/// corner, flat above it.
#[derive(Clone)]
pub(crate) struct HighPass {
    stages: [Biquad; 2],
}

impl HighPass {
    pub(crate) fn new(hz: f64, rate: f64) -> Self {
        // The two quality factors of a fourth-order Butterworth:
        // 1 / (2 cos(π/8)) and 1 / (2 cos(3π/8)).
        HighPass {
            stages: [
                Biquad::highpass(hz, 0.541_196_100_146_197, rate),
                Biquad::highpass(hz, 1.306_562_964_876_376_7, rate),
            ],
        }
    }

    /// Filters `samples` in place. They must be finite.
    pub(crate) fn run(&mut self, samples: &mut [f32]) {
        for sample in samples.iter_mut() {
            let mut x = *sample as f64;
            for stage in &mut self.stages {
                x = stage.run(x);
            }
            *sample = x as f32;
        }
        for stage in &mut self.stages {
            stage.flush();
        }
    }
}

/// The middle of each band where a voice has most of what tells it apart
/// (its first formants and the consonants), an octave wide each.
const BANDS: [f64; 4] = [600.0, 1200.0, 2400.0, 4000.0];
/// The floor of a band is the lowest its smoothed energy was in the last
/// `WINDOWS` × `WINDOW` calls (of 10 ms): 1.6 s. Speech dips between
/// syllables far more often than that; a noise that grows is followed
/// within that time.
const WINDOW: u32 = 40;
const WINDOWS: usize = 4;
/// What is nothing at all, in dB.
const NOTHING_DB: f32 = -120.0;

/// How far a sound stands out of the noise that is always there, band by
/// band. A voice comes and goes with every syllable; the roar of an
/// engine, a fan or a hiss stays, and the floor is where it is. This is
/// what tells a steady noise from a voice when RNNoise cannot: it takes a
/// loud steady hiss that it has heard nothing else against for a voice.
#[derive(Clone)]
pub(crate) struct Contrast {
    filters: [Biquad; BANDS.len()],
    /// Energy of each band, smoothed over a few calls (power).
    smooth: [f64; BANDS.len()],
    /// The lowest level of each band in each of the last windows, and in
    /// the one going on (dB); calls into that one.
    lows: [[f32; WINDOWS]; BANDS.len()],
    low: [f32; BANDS.len()],
    calls: u32,
    started: bool,
}

impl Contrast {
    pub(crate) fn new(rate: f64) -> Self {
        Contrast {
            filters: BANDS.map(|hz| Biquad::bandpass(hz, 1.0, rate)),
            smooth: [0.0; BANDS.len()],
            lows: [[NOTHING_DB; WINDOWS]; BANDS.len()],
            low: [NOTHING_DB; BANDS.len()],
            calls: 0,
            started: false,
        }
    }

    /// Takes the next samples (finite) and says by how many dB they stand
    /// out of the floor: the mean of the two bands that stand out most.
    pub(crate) fn run(&mut self, samples: &[f32]) -> f32 {
        let mut above = [0f32; BANDS.len()];
        let roll = self.calls == 0;
        for (b, filter) in self.filters.iter_mut().enumerate() {
            let mut power = 0.0;
            for s in samples {
                let y = filter.run(*s as f64);
                power += y * y;
            }
            filter.flush();
            power /= samples.len().max(1) as f64;
            self.smooth[b] = 0.5 * self.smooth[b] + 0.5 * power;
            if !(self.smooth[b] >= 1e-30 && self.smooth[b].is_finite()) {
                self.smooth[b] = 0.0;
            }
            let db = if self.smooth[b] > 0.0 {
                ((10.0 * self.smooth[b].log10()) as f32).max(NOTHING_DB)
            } else {
                NOTHING_DB
            };
            if !self.started {
                // Until there is a past, the first sound is the floor.
                self.lows[b] = [db; WINDOWS];
                self.low[b] = db;
            }
            if roll {
                self.lows[b].rotate_right(1);
                self.lows[b][0] = self.low[b];
                self.low[b] = db;
            }
            self.low[b] = self.low[b].min(db);
            let floor = self.lows[b].iter().fold(self.low[b], |m, l| m.min(*l));
            above[b] = db - floor;
        }
        self.started = true;
        self.calls = (self.calls + 1) % WINDOW;
        above.sort_by(|a, b| b.total_cmp(a));
        (above[0] + above[1]) / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How much of a sine at `hz` comes through, in dB.
    fn response(hz: f64) -> f64 {
        let rate = 48_000.0;
        let mut filter = HighPass::new(100.0, rate);
        let mut x: Vec<f32> = (0..48_000)
            .map(|i| (std::f64::consts::TAU * hz * i as f64 / rate).sin() as f32)
            .collect();
        filter.run(&mut x);
        let tail = &x[24_000..];
        let rms =
            (tail.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / tail.len() as f64).sqrt();
        20.0 * (rms * 2f64.sqrt()).log10()
    }

    #[test]
    fn it_is_a_butterworth_at_100_hz() {
        assert!((response(100.0) + 3.01).abs() < 0.1, "{}", response(100.0));
        // An octave below: 24 dB more, so about -24 dB.
        assert!((response(50.0) + 24.1).abs() < 0.5, "{}", response(50.0));
        assert!(response(25.0) < -47.0);
        // Where a voice is, nothing is taken.
        for hz in [200.0, 300.0, 1000.0, 4000.0, 12000.0] {
            assert!(response(hz).abs() < 0.2, "{hz} Hz: {}", response(hz));
        }
    }

    #[test]
    fn silence_after_sound_does_not_leave_subnormals() {
        let mut filter = HighPass::new(100.0, 48_000.0);
        let mut loud = vec![1.0f32; 960];
        filter.run(&mut loud);
        let mut quiet = vec![0.0f32; 960];
        for _ in 0..500 {
            filter.run(&mut quiet);
        }
        for stage in &filter.stages {
            assert!(stage.s1 == 0.0 || stage.s1.is_normal());
            assert!(stage.s2 == 0.0 || stage.s2.is_normal());
        }
        assert!(quiet.iter().all(|s| *s == 0.0 || s.is_normal()));
    }
}
