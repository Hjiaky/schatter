//! Opening a case, and fusing ten items into one, as the web client lays
//! them out (`client/src/lib/unbox.ts`): when what happens, and how it sounds. The picture and the sound are both
//! laid out from one plan before anything moves, so that a tick falls on
//! the tile it belongs to.
//!
//! It shows a result and decides none: the plan is made from the item the
//! server said was in the case. The other tiles of the strip are thrown
//! here by the published odds and mean nothing.
//!
//! The sound is the web client's, made without a browser's audio graph:
//! the same notes, knocks and noise at the same times, mixed here into
//! one buffer at 48 kHz. Its rooms are smaller things than the browser's
//! convolution (a few combs and all-passes), so it rings a little
//! differently. It is played on this machine only and never sent.

use crate::skin::{Look, ODDS};

/// Seconds, from the press of the button.
pub const JOLT: f64 = 0.55;
pub const ROLL: f64 = 6.2;
/// Nothing, between the last tick and what was in the case.
pub const HOLD: f64 = 0.42;
/// Tiles of the strip, and the one that was in the case.
pub const TILES: usize = 49;
pub const WON: usize = 44;

/// How far along the strip is, 0 to 1, at a share `u` of the roll: fast,
/// then long in coming to rest.
pub fn ease(u: f64) -> f64 {
    1.0 - (1.0 - u.clamp(0.0, 1.0)).powi(4)
}

/// The strip, left to right, with the one that was in the case at
/// [`WON`]; how far it travels, in widths of a tile; and when each tile's
/// edge passes the mark, with that tile's tier.
#[derive(Debug, Clone)]
pub struct Plan {
    pub tiles: Vec<Look>,
    pub travel: f64,
    pub ticks: Vec<(f64, u32)>,
}

/// Numbers from 0 to 1 from the operating system's generator, for what
/// means nothing (the tiles around the one that was in the case).
pub struct Chance(u64);

impl Chance {
    pub fn new() -> Chance {
        let mut seed = [0u8; 8];
        let _ = getrandom::fill(&mut seed);
        Chance(u64::from_le_bytes(seed) | 1)
    }

    pub fn next(&mut self) -> f64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 53) as f64
    }
}

impl Default for Chance {
    fn default() -> Self {
        Chance::new()
    }
}

/// A picture out of a case, by the odds (`roll`).
pub fn roll(next: &mut impl FnMut() -> f64) -> Look {
    let mut at = next() * 100.0;
    let mut tier = 0;
    for (t, odds) in ODDS.iter().enumerate() {
        at -= f64::from(*odds);
        if at < 0.0 {
            tier = t as u32;
            break;
        }
    }
    let seed = (next() * f64::from(u32::MAX)).floor() as u32;
    let heat = (next() * 1000.0).round() as u32;
    Look::of_item(tier, seed, heat.min(1000)).unwrap_or(Look {
        tier: 0,
        seed: "0".into(),
        heat: 0,
    })
}

/// `plan`: the strip is thrown by the same odds as the case, and the
/// picture that was won is put in its place.
#[cfg(test)]
pub fn plan(won: Look, next: &mut impl FnMut() -> f64) -> Plan {
    let tiles: Vec<Look> = (0..TILES)
        .map(|i| if i == WON { won.clone() } else { roll(next) })
        .collect();
    let travel = WON as f64 + 0.15 + next() * 0.7;
    planned(tiles, travel)
}

fn planned(tiles: Vec<Look>, travel: f64) -> Plan {
    let ticks = (1..=travel.floor() as usize)
        .map(|edge| {
            let at = (1.0 - (1.0 - edge as f64 / travel).powf(0.25)) * ROLL;
            (at, tiles[edge.min(TILES - 1)].tier)
        })
        .collect();
    Plan {
        tiles,
        travel,
        ticks,
    }
}

/// A strip thrown before the server has said what was in the case: the
/// tiles before it (`lead`), its own (the one at [`WON`] is a stand-in)
/// and how far it travels. They mean nothing, so they can be thrown, and
/// their pictures made, while the answer is on its way.
#[derive(Debug, Clone)]
pub struct Thrown {
    pub lead: Vec<Look>,
    pub tiles: Vec<Look>,
    pub travel: f64,
}

/// Throws a strip with `lead` tiles before it (at most 16).
pub fn throw(lead: usize, next: &mut impl FnMut() -> f64) -> Thrown {
    let lead = (0..lead.min(16)).map(|_| roll(next)).collect();
    let tiles = (0..TILES).map(|_| roll(next)).collect();
    let travel = WON as f64 + 0.15 + next() * 0.7;
    Thrown {
        lead,
        tiles,
        travel,
    }
}

impl Thrown {
    /// Every picture of the strip, left to right, with `won` in its place.
    pub fn plan(&self, won: Look) -> Plan {
        let mut tiles = self.tiles.clone();
        tiles.resize_with(TILES, || won.clone());
        tiles[WON] = won;
        let travel = if self.travel.is_finite() {
            self.travel.clamp(WON as f64 + 0.15, WON as f64 + 0.85)
        } else {
            WON as f64 + 0.5
        };
        planned(tiles, travel)
    }
}

/// How long what was in the case is heard, by tier, in seconds.
pub const STINGER: [f64; 5] = [1.6, 2.0, 2.6, 3.6, 5.0];

// ------------------------------------------------------------ the sound

const RATE: f64 = 48_000.0;

const C2: f64 = 65.41;
const G2: f64 = 98.0;
const C3: f64 = 130.81;
const G3: f64 = 196.0;
const C4: f64 = 261.63;
const E4: f64 = 329.63;
const G4: f64 = 392.0;
const C5: f64 = 523.25;

/// Mallets on wood: seconds after the knock, the note, and how hard.
const STRIKES: [&[(f64, f64, f64)]; 5] = [
    &[(0.0, C3, 0.16), (0.0, C4, 0.26)],
    &[(0.0, C3, 0.15), (0.0, C4, 0.24), (0.12, G4, 0.22)],
    &[
        (0.02, C3, 0.2),
        (0.065, G3, 0.19),
        (0.11, C4, 0.2),
        (0.155, E4, 0.2),
        (0.2, G4, 0.2),
    ],
    &[
        (0.02, C4, 0.18),
        (0.1, E4, 0.17),
        (0.18, G4, 0.17),
        (0.76, G3, 0.09),
        (0.86, C4, 0.1),
        (0.96, E4, 0.1),
    ],
    &[
        (0.02, C3, 0.18),
        (0.08, G3, 0.18),
        (0.14, C4, 0.22),
        (0.2, E4, 0.22),
        (0.26, G4, 0.2),
        (0.32, C5, 0.15),
    ],
];
const STARS: [f64; 7] = [G3, C4, E4, G4, C4, E4, G4];
const RING: [f64; 5] = [1.9, 2.3, 2.7, 2.8, 2.8];
const HALL: [f64; 5] = [1.0, 1.2, 1.6, 2.1, 2.6];
const DRUM: [(f64, f64, f64, f64); 5] = [
    (C3, 0.3, 0.26, 1.6),
    (C3, 0.3, 0.32, 1.6),
    (C2, 0.4, 0.5, 2.4),
    (C2, 0.36, 0.7, 2.4),
    (C2, 0.34, 0.95, 2.4),
];
const SPARKS: [usize; 5] = [0, 4, 9, 0, 0];
const LEVEL: f64 = 0.9;
const STRIP: f64 = 1.6;
const PRIZE: [f64; 5] = [1.0, 1.0, 0.94, 1.06, 1.0];

/// Numbers from -1 to 1 that follow from the seed alone (xorshift).
struct Noise(u32);

impl Noise {
    fn new(seed: u32) -> Noise {
        Noise(if seed == 0 { 1 } else { seed })
    }

    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        f64::from(self.0) / f64::from(u32::MAX) * 2.0 - 1.0
    }
}

/// A number that follows from a text (FNV-1a).
fn hash(text: &str) -> u32 {
    let mut h: u32 = 2_166_136_261;
    for unit in text.encode_utf16() {
        h = (h ^ u32::from(unit)).wrapping_mul(16_777_619);
    }
    h
}

#[derive(Clone, Copy, PartialEq)]
enum Wave {
    Sine,
    Triangle,
}

#[derive(Clone, Copy)]
enum Pass {
    Band,
    Low,
}

/// A filter as a browser's `BiquadFilterNode` is (the Audio EQ Cookbook).
#[derive(Clone, Copy, Default)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Biquad {
    fn new(pass: Pass, hz: f64, q: f64) -> Biquad {
        let mut f = Biquad::default();
        f.tune(pass, hz, q);
        f
    }

    fn tune(&mut self, pass: Pass, hz: f64, q: f64) {
        let w = 2.0 * std::f64::consts::PI * (hz / RATE).clamp(1e-5, 0.49);
        let (sin, cos) = w.sin_cos();
        let q = q.max(1e-3);
        let alpha = sin / (2.0 * q);
        let a0 = 1.0 + alpha;
        let b = match pass {
            Pass::Band => [alpha, 0.0, -alpha],
            Pass::Low => [(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0],
        };
        self.b = [b[0] / a0, b[1] / a0, b[2] / a0];
        self.a = [-2.0 * cos / a0, (1.0 - alpha) / a0];
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// Where a sound goes: straight out, or into a room by its length.
#[derive(Clone, Copy)]
struct To {
    dry: f64,
    room: Option<(usize, f64)>,
}

/// One buffer of an opening, and the rooms sent to.
struct Mix {
    dry: Vec<f64>,
    rooms: Vec<(f64, Vec<f64>)>,
    hiss: Noise,
}

impl Mix {
    fn new(seconds: f64) -> Mix {
        Mix {
            dry: vec![0.0; (seconds * RATE) as usize],
            rooms: Vec::new(),
            hiss: Noise::new(0x02f6_e2b1),
        }
    }

    fn room(&mut self, seconds: f64) -> usize {
        if let Some(i) = self.rooms.iter().position(|(s, _)| *s == seconds) {
            return i;
        }
        self.rooms.push((seconds, vec![0.0; self.dry.len()]));
        self.rooms.len() - 1
    }

    fn put(&mut self, i: usize, v: f64, to: &[To]) {
        for t in to {
            if let Some(slot) = self.dry.get_mut(i) {
                *slot += v * t.dry;
            }
            if let Some((room, share)) = t.room
                && let Some(slot) = self.rooms.get_mut(room).and_then(|(_, r)| r.get_mut(i))
            {
                *slot += v * share;
            }
        }
    }

    /// A tone that rises in `attack` and falls to nothing in `decay`, its
    /// pitch falling from `from` to `hz` within `fall` if it was struck.
    #[allow(clippy::too_many_arguments)]
    fn tone(
        &mut self,
        at: f64,
        hz: f64,
        peak: f64,
        decay: f64,
        to: &[To],
        wave: Wave,
        from: Option<(f64, f64)>,
        attack: f64,
    ) {
        let start = (at.max(0.0) * RATE) as usize;
        let end = (((at + decay + 0.05) * RATE) as usize).min(self.dry.len());
        let mut phase = 0.0f64;
        for i in start..end {
            let t = i as f64 / RATE - at;
            let f = match from {
                Some((from, fall)) if t < fall => from * (hz / from).powf(t / fall),
                _ => hz,
            };
            phase = (phase + f / RATE).fract();
            let v = match wave {
                Wave::Sine => (phase * std::f64::consts::TAU).sin(),
                Wave::Triangle => 1.0 - 4.0 * (phase - 0.5).abs(),
            };
            let g = if t < attack {
                peak * t / attack
            } else if t < decay {
                peak * (0.0001 / peak.max(1e-6)).powf((t - attack) / (decay - attack).max(1e-6))
            } else {
                0.0
            };
            self.put(i, v * g, to);
        }
    }

    /// Noise through a filter, at `peak`, falling to nothing in `decay`.
    #[allow(clippy::too_many_arguments)]
    fn burst(&mut self, at: f64, hz: f64, q: f64, peak: f64, decay: f64, pass: Pass, to: &[To]) {
        let start = (at.max(0.0) * RATE) as usize;
        let end = (((at + decay + 0.02) * RATE) as usize).min(self.dry.len());
        let mut filter = Biquad::new(pass, hz, q);
        for i in start..end {
            let t = i as f64 / RATE - at;
            let g = if t < decay {
                peak * (0.0001 / peak.max(1e-6)).powf(t / decay)
            } else {
                0.0
            };
            let v = filter.run(self.hiss.next());
            self.put(i, v * g, to);
        }
    }

    /// Noise that swells for `rise` and sinks for `fade`, through a band
    /// that moves over three pitches.
    #[allow(clippy::too_many_arguments)]
    fn swell(&mut self, at: f64, rise: f64, peak: f64, fade: f64, hz: [f64; 3], q: f64, to: &[To]) {
        let start = (at.max(0.0) * RATE) as usize;
        let end = (((at + rise + fade) * RATE) as usize).min(self.dry.len());
        let mut band = Biquad::new(Pass::Band, hz[0], q);
        let mut dull = Biquad::new(Pass::Low, 1500.0, 1.0);
        for i in start..end {
            let t = i as f64 / RATE - at;
            let (hz, g) = if t < rise {
                let u = t / rise;
                (
                    hz[0] * (hz[1] / hz[0]).powf(u),
                    0.0001 * (peak / 0.0001).powf(u),
                )
            } else {
                let u = ((t - rise) / fade).min(1.0);
                (
                    hz[1] * (hz[2] / hz[1]).powf(u),
                    peak * (0.0001 / peak).powf(u),
                )
            };
            if i % 64 == 0 {
                band.tune(Pass::Band, hz, q);
            }
            let v = dull.run(band.run(self.hiss.next()));
            self.put(i, v * g, to);
        }
    }

    /// Everything, with its rooms, under the ceiling, at `volume`.
    fn done(mut self, volume: f64) -> Vec<f32> {
        for (seconds, wet) in std::mem::take(&mut self.rooms) {
            let rung = reverb(&wet, seconds);
            for (d, r) in self.dry.iter_mut().zip(rung) {
                *d += r;
            }
        }
        let volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.dry
            .iter()
            .map(|&x| {
                let x = x * LEVEL;
                // What stays under 0.8 passes; what is louder is bent towards 1.
                let over = x.abs() - 0.8;
                let x = if over <= 0.0 {
                    x
                } else {
                    x.signum() * (0.8 + 0.2 * (over / 0.2).tanh())
                };
                (x * volume) as f32
            })
            .collect()
    }
}

/// A room of `seconds`: four combs and two all-passes, falling by 60 dB in
/// four fifths of it, its high part first.
fn reverb(input: &[f64], seconds: f64) -> Vec<f64> {
    let fall = seconds * 0.8;
    let mut out = vec![0.0; input.len()];
    for (k, delay) in [1557usize, 1617, 1491, 1422].into_iter().enumerate() {
        let delay = delay + k * 7;
        let gain = 10f64.powf(-3.0 * delay as f64 / RATE / fall);
        let mut line = vec![0.0; delay];
        let mut damp = 0.0;
        for (i, x) in input.iter().enumerate() {
            let at = i % delay;
            let y = line[at];
            damp += (y - damp) * 0.6;
            line[at] = x + damp * gain;
            out[i] += y * 0.25;
        }
    }
    for delay in [225usize, 556] {
        let mut line = vec![0.0; delay];
        for (i, v) in out.iter_mut().enumerate() {
            let at = i % delay;
            let (x, y) = (*v, line[at]);
            line[at] = x + y * 0.5;
            *v = y - x * 0.5;
        }
    }
    out
}

/// The latch, the strip running past, its ticks, and the held breath: the
/// sound until what was in the case (`sound` up to `reveal`).
pub fn roll_sound(p: &Plan, volume: f64) -> Vec<f32> {
    let length = JOLT + ROLL + HOLD;
    let mut mix = Mix::new(length);
    let won = &p.tiles[WON.min(p.tiles.len() - 1)];
    let rank = won.tier.min(4) as usize;
    let out = To {
        dry: 1.0,
        room: None,
    };
    let box_room = mix.room(0.55);
    let near = |share: f64| To {
        dry: 0.0,
        room: Some((box_room, share)),
    };

    for (after, hz, peak) in [(0.02, C5, 0.26), (0.16, G4, 0.3)] {
        mix.burst(after, 1800.0, 1.5, 0.1, 0.012, Pass::Band, &[out]);
        mix.tone(
            after,
            hz,
            peak,
            0.045,
            &[out, near(0.3)],
            Wave::Triangle,
            None,
            0.004,
        );
        mix.tone(
            after,
            hz * 2.7,
            peak * 0.2,
            0.02,
            &[out],
            Wave::Sine,
            None,
            0.004,
        );
    }
    let lid = JOLT - 0.12;
    mix.tone(
        lid,
        58.0,
        0.5,
        0.24,
        &[out],
        Wave::Sine,
        Some((150.0, 0.07)),
        0.004,
    );
    mix.tone(
        lid,
        G3,
        0.2,
        0.1,
        &[out, near(0.3)],
        Wave::Sine,
        None,
        0.004,
    );
    mix.tone(lid, 318.0, 0.08, 0.06, &[out], Wave::Sine, None, 0.004);
    mix.burst(lid, 650.0, 0.8, 0.34, 0.1, Pass::Low, &[out, near(0.3)]);

    // The strip running past: air, loud and bright while it is fast.
    let start = JOLT;
    let strip = To {
        dry: STRIP,
        room: None,
    };
    {
        let from = (start * RATE) as usize;
        let to = (((start + ROLL) * RATE) as usize).min(mix.dry.len());
        let mut band = Biquad::new(Pass::Band, 880.0, 0.7);
        for i in from..to {
            let u = (i - from) as f64 / (ROLL * RATE);
            let speed = (1.0 - u).powi(3);
            if i % 64 == 0 {
                band.tune(Pass::Band, 180.0 + 700.0 * speed, 0.7);
            }
            let v = band.run(mix.hiss.next()) * 0.13 * speed;
            mix.put(i, v, &[strip]);
        }
    }
    let mut vary = Noise::new(hash(&won.seed) ^ (p.travel * 1e6).round() as u32);
    let mut last = 0.0;
    for &(tick, tier) in &p.ticks {
        let at = start + tick;
        let slow = tick / ROLL;
        let gap = tick - last;
        last = tick;
        let heavy = (((gap - 0.1) / 0.4).clamp(0.0, 1.0) * 4.0).round() / 4.0;
        let tune = 1.0 + vary.next() * 0.02;
        let hit = 1.0 + vary.next() * 0.1;
        let thick = (0.5 + (gap - 0.035) * 10.0).min(1.0);
        mix.burst(
            at,
            (3400.0 - 900.0 * slow) * tune,
            5.0,
            0.34 * hit * thick,
            0.018,
            Pass::Band,
            &[strip],
        );
        let peak = (0.16 + 0.05 * (slow * 1.4).min(1.0)) * hit;
        let decay = 0.03 + 0.05 * slow;
        if heavy > 0.0 {
            mix.tone(
                at,
                (1250.0 - 380.0 * slow) * tune,
                peak,
                decay,
                &[strip, near(0.3 * heavy)],
                Wave::Triangle,
                None,
                0.004,
            );
            mix.tone(
                at,
                120.0,
                0.25 * heavy,
                0.07 + 0.03 * heavy,
                &[strip],
                Wave::Sine,
                Some((190.0, 0.07 + 0.03 * heavy)),
                0.004,
            );
        } else {
            mix.tone(
                at,
                (1250.0 - 380.0 * slow) * tune,
                peak,
                decay,
                &[strip],
                Wave::Triangle,
                None,
                0.004,
            );
        }
        let passing = tier.min(4) as usize;
        if passing >= 2 {
            let ring = [
                To {
                    dry: 0.3,
                    room: None,
                },
                near(0.5),
            ];
            mix.tone(
                at,
                [E4, G4, C4][passing - 2],
                0.05 + 0.02 * passing as f64,
                0.3,
                &ring,
                Wave::Sine,
                None,
                0.006,
            );
            if passing == 4 {
                mix.tone(at, G4, 0.09, 0.3, &ring, Wave::Sine, None, 0.006);
            }
        }
    }
    // A low note under the strip as it creeps to rest, gone before it stands.
    {
        let from = ((start + ROLL * 0.3) * RATE) as usize;
        let grown = start + ROLL - 0.7;
        let to = (((start + ROLL + 0.3) * RATE) as usize).min(mix.dry.len());
        for i in from..to {
            let t = i as f64 / RATE;
            let u = ((t - (start + ROLL * 0.3)) / (grown - start - ROLL * 0.3)).clamp(0.0, 1.0);
            let mut g = u * u;
            if t > start + ROLL - 0.699 {
                g *= (-(t - (start + ROLL - 0.699)) / 0.12).exp();
            }
            let v: f64 = [(G2, 0.032), (G3, 0.018), (G3 + 0.7, 0.012)]
                .iter()
                .map(|(hz, level)| (std::f64::consts::TAU * hz * t).sin() * level)
                .sum();
            mix.put(i, v * g, &[out, near(0.5)]);
        }
    }
    // From the middle tier on, a breath is drawn just before what was in it.
    if rank >= 2 {
        let reveal = length;
        let hall = mix.room(HALL[rank]);
        let stage = To {
            dry: PRIZE[rank],
            room: Some((hall, 0.3 * PRIZE[rank])),
        };
        mix.swell(
            reveal - 0.34,
            0.34,
            0.06 + 0.03 * rank as f64,
            0.03,
            [220.0, 520.0, 520.0],
            0.9,
            &[stage],
        );
    }
    mix.done(volume)
}

/// What was in the case: a knock, a drum, mallets, for the rarest a bowl
/// and the stars (`sound` from `reveal` on).
pub fn reveal_sound(won: &Look, volume: f64) -> Vec<f32> {
    let rank = won.tier.min(4) as usize;
    let mut mix = Mix::new(STINGER[rank]);
    let hall = mix.room(HALL[rank]);
    let prize = PRIZE[rank];
    let stage = To {
        dry: prize,
        room: None,
    };
    let staged = |dry: f64, wet: f64| To {
        dry: dry * prize,
        room: Some((hall, wet * prize)),
    };
    let mut dice = Noise::new(hash(&won.seed));
    let knock = 1.0 + 0.2 * rank as f64;
    let r = rank as f64;
    mix.burst(
        0.0,
        1400.0,
        2.5,
        0.5 * knock,
        0.014,
        Pass::Band,
        &[staged(1.0, 0.2)],
    );
    mix.tone(
        0.0,
        C5,
        0.26 * knock,
        0.06,
        &[staged(1.0, 0.2)],
        Wave::Sine,
        None,
        0.002,
    );
    mix.tone(
        0.0,
        2.0 * C5,
        0.17 * knock,
        0.025,
        &[stage],
        Wave::Sine,
        None,
        0.002,
    );
    let (deep, boom, long, above) = DRUM[rank];
    mix.tone(
        0.0,
        deep,
        boom,
        long,
        &[stage],
        Wave::Sine,
        Some((deep * above, 0.05)),
        0.008,
    );
    mix.tone(
        0.0,
        deep * 2.0,
        boom * 0.45,
        long * 0.6,
        &[stage],
        Wave::Sine,
        Some((deep * 2.0 * above.sqrt(), 0.04)),
        0.008,
    );
    mix.burst(
        0.0,
        480.0 + 40.0 * r,
        0.8,
        0.14 + 0.02 * r,
        0.09,
        Pass::Low,
        &[stage],
    );

    let mallet = |mix: &mut Mix, at: f64, hz: f64, peak: f64, ring: f64, side: bool| {
        mix.tone(
            at,
            hz,
            peak,
            ring,
            &[staged(1.0, 0.2 + 0.04 * r)],
            Wave::Sine,
            None,
            0.006,
        );
        if hz > C4 || side {
            return;
        }
        mix.tone(
            at,
            hz * 2.0,
            peak * 0.14,
            ring * 0.5,
            &[stage],
            Wave::Sine,
            None,
            0.006,
        );
        mix.tone(
            at,
            hz * 4.0,
            peak * 0.1,
            (ring * 0.15).min(0.2),
            &[stage],
            Wave::Sine,
            None,
            0.003,
        );
    };
    for &(after, hz, peak) in STRIKES[rank] {
        mallet(&mut mix, after, hz, peak, RING[rank], false);
    }
    // A bowl, struck: each tone two a little apart, swelling and sinking.
    if rank >= 3 {
        for (at, hz, peak, ring, tones) in
            [(0.0, C3, 0.19, 1.2 + r, 3usize), (0.03, G3, 0.13, r, 2)]
        {
            for &(n, level, life, apart) in [
                (1.0, 1.0, 1.0, 0.8),
                (2.0, 0.5, 0.6, 1.3),
                (3.0, 0.4, 0.45, 2.1),
            ]
            .iter()
            .take(tones)
            {
                let length = ring * life;
                mix.tone(
                    at,
                    hz * n,
                    peak * level,
                    length,
                    &[staged(1.0, 0.3)],
                    Wave::Sine,
                    None,
                    0.025,
                );
                mix.tone(
                    at,
                    hz * n + apart,
                    peak * level * 0.35,
                    length,
                    &[staged(1.0, 0.3)],
                    Wave::Sine,
                    None,
                    0.025,
                );
            }
        }
    }
    let air = |rise, peak, fade, hz, q| (rise, peak, fade, hz, q);
    let swell = match rank {
        1 => Some((air(0.06, 0.08, 0.7, [280.0, 480.0, 240.0], 0.7), 0.6, 0.3)),
        2 => Some((air(0.08, 0.2, 1.0, [280.0, 600.0, 220.0], 0.7), 0.6, 0.4)),
        3 => Some((air(0.35, 0.12, 1.8, [300.0, 520.0, 380.0], 1.2), 0.5, 0.5)),
        4 => Some((air(0.1, 0.18, 1.6, [260.0, 560.0, 300.0], 0.8), 0.6, 0.5)),
        _ => None,
    };
    if let Some(((rise, peak, fade, hz, q), dry, wet)) = swell {
        mix.swell(0.0, rise, peak, fade, hz, q, &[staged(dry, wet)]);
    }
    for _ in 0..SPARKS[rank] {
        let at = 0.1 + dice.next().abs().powf(1.7) * (0.25 + 0.35 * r);
        let hz = 800.0 + dice.next().abs() * 1100.0;
        let peak = 0.02 + dice.next().abs() * 0.05;
        let decay = 0.006 + dice.next().abs() * 0.01;
        mix.burst(at, hz, 3.5, peak, decay, Pass::Band, &[staged(1.0, 0.25)]);
    }
    if rank == 4 {
        let mut last = 0.0;
        for i in 0..14 {
            let mut hz =
                STARS[((dice.next().abs() * STARS.len() as f64) as usize).min(STARS.len() - 1)];
            if hz == last {
                let at = STARS.iter().position(|&s| s == hz).unwrap_or(0);
                hz = STARS[(at + 1) % STARS.len()];
            }
            if i == 13 {
                hz = C4;
            }
            last = hz;
            let at = 0.5 + 2.6 * (f64::from(i) / 13.0).powf(1.4) + dice.next() * 0.02;
            mallet(&mut mix, at, hz, 0.15 - 0.006 * f64::from(i), 1.4, true);
            if i == 13 {
                mallet(&mut mix, at, C3, 0.05, 1.4, true);
            }
        }
    }
    mix.done(volume)
}

/// Seconds that what is fused takes to run together, and the silence
/// before it is struck into its new colour, by the tier of what comes of
/// it: the rarer, the longer it is waited for (`melt`, `hush`).
pub fn melt(rank: u32) -> f64 {
    1.15 + 0.12 * f64::from(rank.min(4))
}

pub fn hush(rank: u32) -> f64 {
    0.28 + 0.05 * f64::from(rank.min(4))
}

/// What the pieces sound, in the order they are laid down (`LADDER`).
const LADDER: [f64; 10] = [C3, C3, G3, G3, C4, C4, E4, E4, G4, G4];

/// The note of the `n`th piece (from 0) of `of`.
fn rung(n: usize, of: usize) -> f64 {
    LADDER[(n.saturating_mul(LADDER.len()) / of.max(1)).min(LADDER.len() - 1)]
}

const STRAIGHT: To = To {
    dry: 1.0,
    room: None,
};

/// A piece laid into the crucible, the `n`th (from 0) of `of`, or taken
/// out of it again (`laid`): wood on wood, a step higher with every one,
/// and the last answered by a drum.
pub fn laid_sound(n: usize, of: usize, out: bool, volume: f64) -> Vec<f32> {
    let ready = !out && n.saturating_add(1) >= of;
    let mut mix = Mix::new(if ready { 1.2 } else { 0.5 });
    let small = mix.room(0.55);
    let near = To {
        dry: 0.0,
        room: Some((small, 0.35)),
    };
    let both = [STRAIGHT, near];
    let hz = rung(n, of);
    let sine = Wave::Sine;
    if out {
        mix.burst(0.0, 900.0, 2.0, 0.08, 0.014, Pass::Band, &both);
        mix.tone(0.0, hz / 2.0, 0.12, 0.16, &both, sine, None, 0.004);
    } else {
        mix.burst(0.0, 1700.0, 2.0, 0.16, 0.014, Pass::Band, &both);
        mix.tone(0.0, hz, 0.18, 0.34, &both, sine, None, 0.004);
    }
    if ready {
        mix.tone(0.12, C3, 0.2, 0.9, &both, sine, None, 0.008);
        mix.tone(0.12, G3, 0.12, 0.9, &both, sine, None, 0.008);
        let fall = Some((C2 * 2.0, 0.05));
        mix.tone(0.12, C2, 0.26, 0.4, &[STRAIGHT], sine, fall, 0.008);
    }
    mix.done(volume)
}

/// `of` pieces that run together into `made`, and the silence after them
/// (`fusing` up to `reveal`): what came of it is [`reveal_sound`].
pub fn fuse_sound(made: &Look, of: usize, volume: f64) -> Vec<f32> {
    let of = of.clamp(1, 64);
    let long = melt(made.tier);
    let mut mix = Mix::new(long + hush(made.tier));
    let small = mix.room(0.55);
    let near = To {
        dry: 0.0,
        room: Some((small, 0.4)),
    };
    let both = [STRAIGHT, near];
    let sine = Wave::Sine;
    // The fire takes hold: air that rises until all of it is one, and a
    // low note under it.
    let band = [170.0, 760.0, 500.0];
    mix.swell(0.0, long - 0.04, 0.34, 0.05, band, 0.8, &both);
    let grown = long * 0.85;
    mix.tone(0.0, G2, 0.16, long + 0.02, &[STRAIGHT], sine, None, grown);
    mix.tone(0.0, G3, 0.07, long + 0.02, &both, sine, None, grown);
    // Each piece as it goes in, closer and closer.
    let mut vary = Noise::new(hash(&made.seed));
    for i in 0..of {
        let at = 0.06 + (long - 0.2) * (i as f64 / of as f64).powf(0.72);
        let hz = 1500.0 + vary.next() * 250.0;
        mix.burst(at, hz, 2.0, 0.13, 0.012, Pass::Band, &both);
        mix.tone(at, rung(i, of), 0.15, 0.3, &both, sine, None, 0.004);
    }
    mix.done(volume)
}

/// Throws for a strip: the operating system's dice, for what means nothing.
pub fn chance() -> impl FnMut() -> f64 {
    let mut chance = Chance::new();
    move || chance.next()
}

/// The same throws again and again, for tests.
#[cfg(test)]
pub fn dice(seed: &str) -> impl FnMut() -> f64 {
    let mut dice = crate::skin::Dice::new(seed);
    move || dice.next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_strip_thrown_before_the_answer_ends_on_what_was_in_the_case() {
        let thrown = throw(4, &mut dice("early"));
        assert_eq!(thrown.lead.len(), 4);
        assert_eq!(thrown.tiles.len(), TILES);
        let won = Look::of_item(4, 0xfeed, 1000).unwrap();
        let p = thrown.plan(won.clone());
        assert_eq!(p.tiles.len(), TILES);
        assert_eq!(p.tiles[WON], won);
        // The rest is what was thrown, the pictures already made of it.
        assert_eq!(p.tiles[..WON], thrown.tiles[..WON]);
        assert_eq!(p.tiles[WON + 1..], thrown.tiles[WON + 1..]);
        assert_eq!(p.travel, thrown.travel);
        assert_eq!(p.ticks.len(), WON);
        // However it was made, it ends where it may.
        let bent = Thrown {
            lead: Vec::new(),
            tiles: Vec::new(),
            travel: f64::NAN,
        };
        let p = bent.plan(won.clone());
        assert_eq!(p.tiles.len(), TILES);
        assert_eq!(p.tiles[WON], won);
        assert!(p.travel > WON as f64 && p.travel < WON as f64 + 1.0);
        assert_eq!(throw(1000, &mut dice("many")).lead.len(), 16);
    }

    #[test]
    fn the_strip_ends_on_what_was_in_the_case() {
        let won = Look::of_item(3, 0xabc, 420).unwrap();
        let p = plan(won.clone(), &mut dice("strip"));
        assert_eq!(p.tiles.len(), TILES);
        assert_eq!(p.tiles[WON], won);
        assert!(p.travel > WON as f64 + 0.1 && p.travel < WON as f64 + 0.9);
        assert_eq!(p.ticks.len(), WON);
        // Each tick after the one before, the last within the roll.
        assert!(p.ticks.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(p.ticks.last().unwrap().0 < ROLL);
        assert!((ease(1.0) - 1.0).abs() < 1e-12 && ease(-1.0) == 0.0 && ease(f64::NAN).is_nan());
    }

    #[test]
    fn tiles_come_by_the_odds() {
        let mut next = dice("odds");
        let mut count = [0u32; 5];
        for _ in 0..20_000 {
            count[roll(&mut next).tier as usize] += 1;
        }
        // 60, 25, 10, 4, 1 of a hundred, within a little.
        for (got, odds) in count.iter().zip(ODDS) {
            let expected = 200 * odds;
            assert!(got.abs_diff(expected) < expected / 5 + 60, "{count:?}");
        }
    }

    #[test]
    fn the_sound_is_bounded_and_quiet_enough() {
        let mut next = dice("sound");
        for tier in 0..5 {
            let won = Look::of_item(tier, 77, 500).unwrap();
            let p = plan(won.clone(), &mut next);
            let roll = roll_sound(&p, 1.0);
            let reveal = reveal_sound(&won, 1.0);
            // Each is within the ten seconds the mixer keeps of one's own.
            assert!(roll.len() as f64 / RATE <= 7.2 && reveal.len() as f64 / RATE <= 5.0);
            for s in roll.iter().chain(&reveal) {
                assert!(s.is_finite() && s.abs() <= 1.0);
            }
            assert!(
                reveal.iter().any(|s| s.abs() > 0.05),
                "tier {tier} is silent"
            );
            assert!(roll_sound(&p, 0.0).iter().all(|s| *s == 0.0));
        }
        // Fusing: heard, within bounds, and over before what came of it.
        for tier in 1..5 {
            let made = Look::of_item(tier, 78, 500).unwrap();
            let fused = fuse_sound(&made, 10, 1.0);
            let whole = melt(tier) + hush(tier);
            assert!((fused.len() as f64 / RATE - whole).abs() < 0.001);
            assert!(whole < 2.3);
            assert!(fused.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
            let loudest = |part: &[f32]| part.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            let still = ((melt(tier) + 0.15) * RATE) as usize;
            assert!(loudest(&fused) > 0.1, "{tier}");
            assert!(loudest(&fused[still..]) < 0.06, "{tier}: no silence");
        }
        for n in 0..10 {
            let (put, taken) = (laid_sound(n, 10, false, 1.0), laid_sound(n, 10, true, 1.0));
            assert!(put.len() as f64 / RATE <= 1.2 && taken.len() as f64 / RATE <= 0.5);
            for s in put.iter().chain(&taken) {
                assert!(s.is_finite() && s.abs() <= 1.0);
            }
        }
        // Counts that cannot be are no panic.
        assert!(!laid_sound(usize::MAX, 0, false, 1.0).is_empty());
        assert!(!fuse_sound(&Look::of_item(1, 1, 1).unwrap(), 0, 1.0).is_empty());
    }
}
