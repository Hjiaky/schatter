//! The sound of a film played faster or slower with its pitch kept, as a
//! browser's `playbackRate` with `preservesPitch` does: WSOLA (waveform
//! similarity overlap-add). The sound is cut into pieces of 40 ms that
//! overlap by half; each next piece is taken from where the faster or
//! slower time says, moved by up to 5 ms to where it is most like what the
//! last piece would have gone on with, and laid over the last one's end.
//! So a voice keeps its pitch and nothing clicks where pieces meet.
//!
//! It runs on the `film` thread, on stereo at 48 kHz, as the decoders
//! give it. What it holds is bounded: what it was handed and has not used
//! ([`MAX_IN`]), and half a piece. The likeness is looked for on every
//! second frame of the two channels together, so a second of sound costs
//! about 12 million multiplications.

/// Frames in half a piece (20 ms at 48 kHz): what a piece moves the sound on.
const HOP: usize = 960;
/// How far a piece may be moved to fit, either way (5 ms).
const SEEK: usize = 240;
/// The most frames held that were handed in and not used: a packet of the
/// largest the decoders give (65 536 frames) and two pieces.
pub const MAX_IN: usize = 65_536 + 4 * HOP + 2 * SEEK;
/// The slowest and the fastest a sound is played.
pub const SLOWEST: f32 = 0.25;
pub const FASTEST: f32 = 2.0;

/// A sound stretched or squeezed in time.
pub struct Stretch {
    rate: f64,
    /// Interleaved stereo handed in and not used; frame 0 is `dropped`
    /// frames into the sound.
    input: Vec<f32>,
    /// Where the next piece is meant to start, in frames of `input`.
    nominal: f64,
    /// Where the last piece would have gone on, in frames of `input`:
    /// what the next is made like.
    natural: Option<usize>,
    /// The second half of the last piece, to be laid under the next.
    tail: Vec<f32>,
    /// Windows: how much of the new piece, and of the tail, at each frame.
    rise: Vec<f32>,
}

impl Stretch {
    /// A stretch to `rate` times the speed (held to [`SLOWEST`] and
    /// [`FASTEST`]).
    pub fn new(rate: f32) -> Stretch {
        let rate = if rate.is_finite() {
            rate.clamp(SLOWEST, FASTEST)
        } else {
            1.0
        };
        let rise = (0..HOP)
            .map(|i| {
                let s = (std::f32::consts::FRAC_PI_2 * i as f32 / HOP as f32).sin();
                s * s
            })
            .collect();
        Stretch {
            rate: f64::from(rate),
            input: Vec::new(),
            nominal: 0.0,
            natural: None,
            tail: Vec::new(),
            rise,
        }
    }

    pub fn rate(&self) -> f32 {
        self.rate as f32
    }

    /// Whether it takes more now: what it holds does not make the next
    /// piece.
    pub fn hungry(&self) -> bool {
        let nominal = self.nominal.round().max(0.0) as usize;
        self.input.len() / 2 < nominal + SEEK + 2 * HOP
    }

    /// Hands it `frames` (interleaved stereo); what does not fit
    /// [`MAX_IN`] is left out. Says how many frames it took.
    pub fn push(&mut self, frames: &[f32]) -> usize {
        let room = MAX_IN.saturating_sub(self.input.len() / 2);
        let take = (frames.len() / 2).min(room);
        self.input.extend_from_slice(&frames[..take * 2]);
        take
    }

    /// Lays what can be made of what it holds onto `out`, a hop at a time.
    pub fn pull(&mut self, out: &mut Vec<f32>) {
        loop {
            let nominal = self.nominal.round().max(0.0) as usize;
            // A piece needs what it may be moved over, and a whole piece.
            if self.input.len() / 2 < nominal + SEEK + 2 * HOP {
                break;
            }
            let start = match self.natural {
                None => nominal,
                Some(natural) => self.best(nominal, natural),
            };
            let piece = &self.input[start * 2..(start + 2 * HOP) * 2];
            if self.tail.is_empty() {
                out.extend_from_slice(&piece[..HOP * 2]);
            } else {
                for i in 0..HOP {
                    let (up, down) = (self.rise[i], 1.0 - self.rise[i]);
                    for c in 0..2 {
                        out.push(piece[i * 2 + c] * up + self.tail[i * 2 + c] * down);
                    }
                }
            }
            self.tail.clear();
            self.tail.extend_from_slice(&piece[HOP * 2..]);
            self.natural = Some(start + HOP);
            self.nominal += HOP as f64 * self.rate;
            self.forget();
        }
    }

    /// What is left at the end of the sound: the last piece's end.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        out.append(&mut self.tail);
        self.input.clear();
        self.nominal = 0.0;
        self.natural = None;
    }

    /// Whether all it was handed was laid out ([`Stretch::finish`]).
    pub fn drained(&self) -> bool {
        self.tail.is_empty() && self.input.is_empty()
    }

    /// Where near `nominal` a piece is most like what goes on from
    /// `natural`.
    fn best(&self, nominal: usize, natural: usize) -> usize {
        let from = nominal.saturating_sub(SEEK);
        let to = nominal + SEEK;
        let like = &self.input[natural * 2..(natural + HOP) * 2];
        let mut best = (f32::MIN, nominal);
        for start in from..=to {
            let here = &self.input[start * 2..(start + HOP) * 2];
            let (mut dot, mut energy) = (0.0f32, 0.0f32);
            // Every second frame, both channels at once.
            for (a, b) in here.as_chunks::<4>().0.iter().zip(like.as_chunks::<4>().0) {
                let x = a[0] + a[1];
                dot += x * (b[0] + b[1]);
                energy += x * x;
            }
            let score = if energy > 1e-9 {
                dot / energy.sqrt()
            } else {
                0.0
            };
            if score.is_finite() && score > best.0 {
                best = (score, start);
            }
        }
        best.1
    }

    /// Lets go of what no piece will take again.
    fn forget(&mut self) {
        let nominal = self.nominal.round().max(0.0) as usize;
        let keep = nominal
            .saturating_sub(SEEK)
            .min(self.natural.unwrap_or(nominal));
        if keep >= 4 * HOP {
            self.input.drain(..keep * 2);
            self.nominal -= keep as f64;
            self.natural = self.natural.map(|n| n - keep);
        }
    }

    /// Frames held that were handed in and not used.
    #[cfg(test)]
    pub fn held(&self) -> usize {
        self.input.len() / 2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let v = (i as f32 * hz * std::f32::consts::TAU / 48_000.0).sin() * 0.5;
                [v, v]
            })
            .collect()
    }

    /// The pitch of the left channel, by where it crosses zero going up.
    fn pitch(frames: &[f32]) -> f32 {
        let left: Vec<f32> = frames.iter().step_by(2).copied().collect();
        let ups = left
            .windows(2)
            .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
            .count();
        ups as f32 * 48_000.0 / left.len() as f32
    }

    fn played(rate: f32, input: &[f32]) -> Vec<f32> {
        let mut s = Stretch::new(rate);
        let mut out = Vec::new();
        for packet in input.chunks(1024 * 2) {
            assert_eq!(s.push(packet), packet.len() / 2);
            s.pull(&mut out);
            assert!(s.held() <= MAX_IN);
        }
        s.finish(&mut out);
        out
    }

    #[test]
    fn faster_and_slower_keep_the_pitch_and_change_the_length() {
        let input = tone(440.0, 48_000 * 2);
        for rate in [0.25, 0.5, 0.75, 1.25, 1.5, 2.0] {
            let out = played(rate, &input);
            let frames = out.len() / 2;
            let expected = 96_000.0 / rate;
            assert!(
                (frames as f32 - expected).abs() < expected * 0.05 + 3000.0,
                "{rate}: {frames} frames for {expected}"
            );
            let p = pitch(&out[..out.len().min(48_000 * 2)]);
            assert!((p - 440.0).abs() < 8.0, "{rate}: {p} Hz");
            assert!(out.iter().all(|v| v.is_finite() && v.abs() <= 0.51));
        }
    }

    #[test]
    fn what_it_holds_is_bounded_whatever_it_is_handed() {
        let mut s = Stretch::new(2.0);
        let big = vec![0.25f32; 200_000 * 2];
        let took = s.push(&big);
        assert_eq!(took, MAX_IN);
        assert_eq!(s.push(&big), 0);
        assert!(!s.hungry());
        let mut out = Vec::new();
        s.pull(&mut out);
        assert!(s.hungry());
        assert!(s.held() <= MAX_IN);
        // What is not a number is not made one, and odd halves are left.
        let mut s = Stretch::new(f32::NAN);
        assert_eq!(s.rate(), 1.0);
        assert_eq!(s.push(&[f32::NAN; 3]), 1);
        let mut out = Vec::new();
        s.pull(&mut out);
        s.finish(&mut out);
        assert_eq!(Stretch::new(100.0).rate(), FASTEST);
        assert_eq!(Stretch::new(0.0).rate(), SLOWEST);
    }
}
