//! Sound of any rate and number of channels made 48 kHz stereo, by
//! straight lines between samples, and cut into frames of 20 ms: for the
//! sound of a shared screen where the system hands it over as it plays it
//! (Windows).

use std::collections::VecDeque;

/// Samples per channel in a frame of 20 ms.
pub const FRAME: usize = 960;
const RATE: u32 = 48_000;
/// The most read and not yet handed on: one second.
const MAX_PENDING: usize = RATE as usize;

/// What takes each frame.
pub type OnFrame = Box<dyn FnMut(&[f32]) + Send>;

/// Takes interleaved samples of `channels` channels at `rate`, hands on
/// frames of [`FRAME`] stereo pairs at 48 kHz: the first two channels, or
/// one channel on both sides.
pub struct Frames {
    channels: usize,
    /// Input samples per output sample.
    step: f64,
    /// Where between the first two pending pairs the next output lies.
    at: f64,
    pending: VecDeque<[f32; 2]>,
    out: Vec<f32>,
    frame: OnFrame,
}

impl Frames {
    pub fn new(rate: u32, channels: usize, frame: OnFrame) -> Self {
        Frames {
            channels: channels.max(1),
            step: f64::from(rate.clamp(8_000, 384_000)) / f64::from(RATE),
            at: 0.0,
            pending: VecDeque::new(),
            out: Vec::with_capacity(FRAME * 2),
            frame,
        }
    }

    pub fn push(&mut self, data: &[f32]) {
        let clean = |s: f32| {
            if s.is_finite() {
                s.clamp(-1.0, 1.0)
            } else {
                0.0
            }
        };
        for one in data.chunks_exact(self.channels) {
            let left = clean(one[0]);
            let right = one.get(1).map_or(left, |s| clean(*s));
            if self.pending.len() >= MAX_PENDING {
                self.pending.pop_front();
            }
            self.pending.push_back([left, right]);
        }
        while self.pending.len() >= 2 {
            let (a, b) = (self.pending[0], self.pending[1]);
            let t = self.at as f32;
            self.out.push(a[0] + (b[0] - a[0]) * t);
            self.out.push(a[1] + (b[1] - a[1]) * t);
            if self.out.len() == FRAME * 2 {
                (self.frame)(&self.out);
                self.out.clear();
            }
            self.at += self.step;
            while self.at >= 1.0 && self.pending.len() >= 2 {
                self.pending.pop_front();
                self.at -= 1.0;
            }
            if self.at >= 1.0 {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn run(rate: u32, channels: usize, seconds: f32, chunk: usize) -> Vec<Vec<f32>> {
        let got = Arc::new(Mutex::new(Vec::new()));
        let into = got.clone();
        let mut frames = Frames::new(
            rate,
            channels,
            Box::new(move |f| into.lock().unwrap().push(f.to_vec())),
        );
        let n = (rate as f32 * seconds) as usize;
        let data: Vec<f32> = (0..n)
            .flat_map(|i| {
                let s = (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 0.5;
                (0..channels).map(move |c| if c == 1 { -s } else { s })
            })
            .collect();
        for part in data.chunks(chunk * channels) {
            frames.push(part);
        }
        drop(frames);
        let got = got.lock().unwrap();
        got.clone()
    }

    #[test]
    fn any_rate_becomes_frames_of_20_ms_at_48_khz() {
        for (rate, channels) in [(48_000, 2), (44_100, 2), (96_000, 6), (16_000, 1)] {
            let frames = run(rate, channels, 1.0, 441);
            assert!(
                (49..=50).contains(&frames.len()),
                "{rate} {channels}: {}",
                frames.len()
            );
            assert!(frames.iter().all(|f| f.len() == FRAME * 2));
            let peak = frames.iter().flatten().fold(0f32, |m, s| m.max(s.abs()));
            assert!((0.45..=0.5).contains(&peak), "{rate}: {peak}");
            // Left and right as they were: opposite with two channels or
            // more, the same with one.
            let f = &frames[10];
            let same = f.chunks(2).all(|p| (p[0] - p[1]).abs() < 1e-6);
            assert_eq!(same, channels == 1, "{rate} {channels}");
        }
    }

    #[test]
    fn what_is_not_sound_is_silence() {
        let got = Arc::new(Mutex::new(Vec::new()));
        let into = got.clone();
        let mut frames = Frames::new(
            0,
            0,
            Box::new(move |f| into.lock().unwrap().push(f.to_vec())),
        );
        frames.push(&vec![f32::NAN; 48_000]);
        frames.push(&[1e30; 7]);
        assert!(
            got.lock()
                .unwrap()
                .iter()
                .flatten()
                .all(|s| s.is_finite() && s.abs() <= 1.0)
        );
    }
}
