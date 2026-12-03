//! The sounds a game may ask for, and how they are made.
//!
//! A game does not send sound: it names one of a few sounds the host has
//! and says how loud (`schatter.sound(kind, volume)`), and the host makes
//! it. So a game cannot play anything but these, nor anything long, and
//! the host decides whether it is heard at all.
//!
//! The sounds are made here from a few decaying tones and a little noise,
//! at 48 kHz, mono, each in a few variants that differ a little in pitch,
//! so that a run of them does not sound like one sound repeated. Nothing
//! is read from a file.

use std::f32::consts::TAU;
use std::sync::Arc;

/// Sample rate of the sounds, in Hz.
pub const RATE: u32 = 48_000;
/// Variants of each sound.
pub const VARIANTS: usize = 4;
/// The loudest a game may ask for.
pub const FULL: i32 = 1000;

/// What a game may ask to be heard. The numbers are the interface's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Two hard balls meeting: a short, bright klack.
    Ball = 1,
    /// A ball against a cushion: a dull thud.
    Cushion = 2,
    /// A ball dropping into a pocket and rolling to rest.
    Pocket = 3,
    /// A cue's tip on a ball: a soft tock.
    Cue = 4,
    Cascade = 5,
    FuseChime = 6,
    HeavyBlast = 7,
    DroneMotor = 8,
    Flyover = 9,
}

impl Kind {
    pub const ALL: [Kind; 9] = [
        Kind::Ball,
        Kind::Cushion,
        Kind::Pocket,
        Kind::Cue,
        Kind::Cascade,
        Kind::FuseChime,
        Kind::HeavyBlast,
        Kind::DroneMotor,
        Kind::Flyover,
    ];

    /// The kind a game named, if it is one.
    pub fn from_i32(kind: i32) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| *k as i32 == kind)
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Ball => "ball",
            Kind::Cushion => "cushion",
            Kind::Pocket => "pocket",
            Kind::Cue => "cue",
            Kind::Cascade => "cascade",
            Kind::FuseChime => "fuse-chime",
            Kind::HeavyBlast => "heavy-blast",
            Kind::DroneMotor => "drone-motor",
            Kind::Flyover => "flyover",
        }
    }
}

/// A sound a game asked for: which, and how loud (1 to [`FULL`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sound {
    pub kind: Kind,
    pub volume: u16,
}

impl Sound {
    /// What a game asked for, held to what can be: `None` for a kind there
    /// is not, or for no volume at all.
    pub fn asked(kind: i32, volume: i32) -> Option<Sound> {
        let kind = Kind::from_i32(kind)?;
        let volume = volume.clamp(0, FULL);
        (volume > 0).then_some(Sound {
            kind,
            volume: volume as u16,
        })
    }

    /// The volume as a gain from 0 to 1.
    pub fn gain(self) -> f32 {
        f32::from(self.volume.min(FULL as u16)) / FULL as f32
    }
}

/// Every sound, made once: [`VARIANTS`] of each kind.
pub struct Bank {
    clips: Vec<(Kind, Vec<Arc<[f32]>>)>,
}

impl Bank {
    pub fn new() -> Bank {
        let clips = Kind::ALL
            .into_iter()
            .map(|kind| {
                let variants = (0..VARIANTS).map(|v| make(kind, v).into()).collect();
                (kind, variants)
            })
            .collect();
        Bank { clips }
    }

    /// Variant `n` (any number; taken round) of `kind`, mono at [`RATE`].
    pub fn clip(&self, kind: Kind, n: usize) -> Arc<[f32]> {
        self.clips
            .iter()
            .find(|(k, _)| *k == kind)
            .and_then(|(_, variants)| variants.get(n % VARIANTS.max(1)).cloned())
            .unwrap_or_else(|| Arc::from(Vec::new()))
    }
}

impl Default for Bank {
    fn default() -> Self {
        Self::new()
    }
}

/// A tone that dies away: `hz`, how loud at first, and the time in seconds
/// after which it is down to a third.
struct Ring {
    hz: f32,
    amp: f32,
    decay: f32,
}

/// One sound, variant `v`.
fn make(kind: Kind, v: usize) -> Vec<f32> {
    // Each variant a few percent higher or lower.
    let pitch = 1.0 + (v as f32 - (VARIANTS as f32 - 1.0) / 2.0) * 0.03;
    let mut noise = Noise(0x9e37_79b9 ^ (kind as u32) << 8 ^ v as u32);
    match kind {
        Kind::Ball => {
            // Phenolic balls: bright, short, a little ring above 2 kHz.
            let mut out = rings(
                0.045,
                pitch,
                &[
                    Ring {
                        hz: 2_650.0,
                        amp: 0.30,
                        decay: 0.006,
                    },
                    Ring {
                        hz: 4_350.0,
                        amp: 0.20,
                        decay: 0.004,
                    },
                    Ring {
                        hz: 6_900.0,
                        amp: 0.10,
                        decay: 0.0025,
                    },
                    Ring {
                        hz: 1_300.0,
                        amp: 0.08,
                        decay: 0.008,
                    },
                ],
            );
            burst(&mut out, &mut noise, 0.25, 0.0008, 1.0);
            out
        }
        Kind::Cushion => {
            // Rubber under cloth: low and soft, a muffled attack.
            let mut out = rings(
                0.14,
                pitch,
                &[
                    Ring {
                        hz: 170.0,
                        amp: 0.30,
                        decay: 0.030,
                    },
                    Ring {
                        hz: 410.0,
                        amp: 0.16,
                        decay: 0.018,
                    },
                    Ring {
                        hz: 900.0,
                        amp: 0.05,
                        decay: 0.008,
                    },
                ],
            );
            burst(&mut out, &mut noise, 0.18, 0.006, 0.08);
            out
        }
        Kind::Pocket => {
            // A thud as it drops, then two smaller knocks as it rolls in.
            let mut out = rings(
                0.30,
                pitch,
                &[
                    Ring {
                        hz: 125.0,
                        amp: 0.30,
                        decay: 0.045,
                    },
                    Ring {
                        hz: 310.0,
                        amp: 0.14,
                        decay: 0.025,
                    },
                ],
            );
            burst(&mut out, &mut noise, 0.15, 0.010, 0.05);
            for (at, amp) in [(0.085, 0.45), (0.165, 0.25)] {
                let knock = rings(
                    0.05,
                    pitch,
                    &[
                        Ring {
                            hz: 1_150.0,
                            amp: 0.20 * amp,
                            decay: 0.006,
                        },
                        Ring {
                            hz: 240.0,
                            amp: 0.25 * amp,
                            decay: 0.015,
                        },
                    ],
                );
                let start = (at * RATE as f32) as usize;
                for (to, from) in out.iter_mut().skip(start).zip(knock) {
                    *to += from;
                }
            }
            out
        }
        Kind::Cascade => {
            let mut out = rings(
                0.26,
                pitch,
                &[
                    Ring {
                        hz: 190.0,
                        amp: 0.30,
                        decay: 0.034,
                    },
                    Ring {
                        hz: 810.0,
                        amp: 0.18,
                        decay: 0.017,
                    },
                ],
            );
            for (at, gain) in [(0, 1.0), (2500, 0.75), (5100, 0.6)] {
                burst(&mut out[at..], &mut noise, 0.34 * gain, 0.013, 0.85);
            }
            out
        }
        Kind::FuseChime => rings(
            0.29,
            pitch,
            &[
                Ring {
                    hz: 523.25,
                    amp: 0.25,
                    decay: 0.051,
                },
                Ring {
                    hz: 659.25,
                    amp: 0.18,
                    decay: 0.047,
                },
                Ring {
                    hz: 783.99,
                    amp: 0.13,
                    decay: 0.042,
                },
            ],
        ),
        Kind::DroneMotor => {
            let mut out = rings(
                0.24,
                pitch,
                &[
                    Ring {
                        hz: 168.0,
                        amp: 0.30,
                        decay: 0.058,
                    },
                    Ring {
                        hz: 501.0,
                        amp: 0.17,
                        decay: 0.038,
                    },
                    Ring {
                        hz: 841.0,
                        amp: 0.12,
                        decay: 0.032,
                    },
                ],
            );
            for (i, sample) in out.iter_mut().enumerate() {
                let phase = i as f32 * TAU * 46.0 / RATE as f32;
                *sample *= 0.75 + 0.25 * phase.cos();
            }
            out
        }
        Kind::Flyover => {
            let mut out = rings(0.30, pitch, &[]);
            for (i, sample) in out.iter_mut().enumerate() {
                let t = i as f32 / RATE as f32;
                let envelope = (t / 0.035).min(1.0) * (-t / 0.060).exp();
                *sample = 0.48 * envelope * (TAU * pitch * t * (690.0 - 760.0 * t)).sin();
            }
            burst(&mut out, &mut noise, 0.19, 0.042, 0.31);
            out
        }
        Kind::HeavyBlast => {
            let mut out = rings(
                0.30,
                pitch,
                &[
                    Ring {
                        hz: 54.0,
                        amp: 0.47,
                        decay: 0.069,
                    },
                    Ring {
                        hz: 118.0,
                        amp: 0.18,
                        decay: 0.049,
                    },
                ],
            );
            burst(&mut out, &mut noise, 0.40, 0.038, 0.27);
            out
        }
        Kind::Cue => {
            // Leather on phenolic: duller than two balls, and shorter.
            let mut out = rings(
                0.04,
                pitch,
                &[
                    Ring {
                        hz: 1_250.0,
                        amp: 0.26,
                        decay: 0.006,
                    },
                    Ring {
                        hz: 2_300.0,
                        amp: 0.12,
                        decay: 0.004,
                    },
                    Ring {
                        hz: 520.0,
                        amp: 0.10,
                        decay: 0.010,
                    },
                ],
            );
            burst(&mut out, &mut noise, 0.15, 0.0015, 0.3);
            out
        }
    }
}

/// `seconds` of decaying tones, each starting at full amplitude after a
/// ramp of half a millisecond (no click at the start).
fn rings(seconds: f32, pitch: f32, rings: &[Ring]) -> Vec<f32> {
    let n = (seconds * RATE as f32) as usize;
    let ramp = RATE as f32 * 0.0005;
    (0..n)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            let attack = (i as f32 / ramp).min(1.0);
            let s: f32 = rings
                .iter()
                .map(|r| r.amp * (-t / r.decay).exp() * (TAU * r.hz * pitch * t).sin())
                .sum();
            s * attack
        })
        .collect()
}

/// Adds a burst of noise at the start: `amp`, dying away to a third in
/// `decay` seconds, smoothed by `bright` (1: as it is, near 0: dull).
fn burst(out: &mut [f32], noise: &mut Noise, amp: f32, decay: f32, bright: f32) {
    let mut smooth = 0f32;
    for (i, s) in out.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        let env = amp * (-t / decay).exp();
        if env < 1e-4 {
            break;
        }
        smooth += (noise.next() - smooth) * bright.clamp(0.001, 1.0);
        *s += env * smooth;
    }
}

/// A small fixed generator: the same sounds on every run.
struct Noise(u32);

impl Noise {
    /// From -1 to 1.
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_game_asks_is_held_to_what_can_be() {
        assert_eq!(
            Sound::asked(1, 500),
            Some(Sound {
                kind: Kind::Ball,
                volume: 500
            })
        );
        assert_eq!(Sound::asked(4, i32::MAX).map(|s| s.volume), Some(1000));
        for (kind, volume) in [
            (0, 500),
            (10, 500),
            (-1, 500),
            (i32::MIN, 1),
            (1, 0),
            (2, -7),
        ] {
            assert_eq!(Sound::asked(kind, volume), None, "{kind} {volume}");
        }
        assert_eq!(Sound::asked(2, 1000).unwrap().gain(), 1.0);
    }

    #[test]
    fn the_sounds_are_short_quiet_enough_and_not_all_alike() {
        let bank = Bank::new();
        for kind in Kind::ALL {
            let a = bank.clip(kind, 0);
            let b = bank.clip(kind, 1);
            assert_eq!(bank.clip(kind, VARIANTS), a, "variants go round");
            assert!(
                !a.is_empty() && a.len() <= RATE as usize * 3 / 10,
                "{kind:?}"
            );
            assert!(a.iter().all(|s| s.is_finite() && s.abs() < 0.9), "{kind:?}");
            let peak = a.iter().fold(0f32, |m, s| m.max(s.abs()));
            assert!(peak > 0.15, "{kind:?} is too quiet: {peak}");
            // Quiet at the end: no click when it stops.
            assert!(a.last().unwrap().abs() < 0.01, "{kind:?}");
            assert_ne!(a, b, "{kind:?}");
        }
        // A ball's klack is brighter than a cushion's thud: more of it
        // changes sign from sample to sample.
        let crossings =
            |c: &[f32]| c.windows(2).filter(|w| w[0] * w[1] < 0.0).count() as f32 / c.len() as f32;
        assert!(
            crossings(&bank.clip(Kind::Ball, 0)) > 3.0 * crossings(&bank.clip(Kind::Cushion, 0))
        );
    }
}
