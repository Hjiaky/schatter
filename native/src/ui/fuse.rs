//! Fusing ten items of a tier into one of the next, as the web client has
//! it (`Crucible.svelte`, `lib/fuse.ts`, and what `Collection.svelte` does
//! around it): the crucible with a place for each piece, the pieces that
//! fly into it from the shelf, how they run together, a moment of nothing,
//! and what came of them.
//!
//! It is a mode of the collection ([`super::cases::Collection::fuse`]): the
//! crucible stands where the case stood, and the shelf under it shows the
//! tier that is fused. What it takes is gone for good, so nothing is sent
//! before every place has a piece and the button is pressed. It is the
//! server's: the pieces lean in while it is waited for, only its answer
//! takes them to the end, and a refusal lays them where they were.
//!
//! While it burns the light over it is out, whatever the theme: only in the
//! dark do colours add up to light ([`Fuse::night`]).
//!
//! Everything is drawn from the clock ([`Melt::phase`], [`Flight`]): the
//! window is woken for frames only while something moves, and what stands
//! costs nothing.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use rune::{
    Anim, Color, Cursor, Cx, Easing, El, LineCap, LiveRegion, Shadow, Shape, Spring, SurfaceFit,
    Tx, col, el, row, text,
};
use schatter_core::wire::{Item, Request};

use super::Client;
use super::cases::{
    PATIENCE, Spark, TILE, colour, finish_name, heat_of, keyframes, look_of, sparks, tier_name,
};
use super::i18n::{t, tp};
use super::parts::{self, Kind, Named, Reach};
use super::screens::Fire;
use super::theme::*;
use crate::cases::{Held, takes};
use crate::net::Cmd;
use crate::skin::TIER_COLOUR;
use crate::skin::{self, Look, molten};
use crate::unbox::{self, hush, melt};

/// How far in the pieces lean while the server is waited for: a share of
/// the way to the middle.
const LEAN: f32 = 0.13;
/// How long the leaning takes, a flight, the way back after a refusal, and
/// the fade with less motion, in seconds.
const LEANING: f32 = 1.4;
const FLIGHT: f32 = 0.3;
const BACK: f32 = 0.24;
const FADE_OUT: f64 = 0.26;
const FADE_IN: f64 = 0.52;
/// How long the light over the crucible takes to go out, and to come back
/// (`DIM` in `fuse.ts`), and what it is dark like (`--night`).
const DIM: f32 = 0.35;
const NIGHT: u32 = 0x0c0d12;
/// From here on (a share of the way) the middle grows white: before it, all
/// that is seen is colours (`HOT` in `fuse.ts`).
const HOT: f32 = 0.74;
/// So long nothing under the crucible is pressed after the next choice was
/// asked for: the second press of a double one is not one for what took the
/// button's place.
const HELD: Duration = Duration::from_millis(300);
/// What stands round the crucible goes, and what takes its place comes.
const TURN_OUT: f64 = 0.18;
const TURN_IN: f64 = 0.3;
/// How long the full crucible shakes its head.
const NUDGE: f32 = 0.26;
/// Between two pieces that are filled in.
const POUR: Duration = Duration::from_millis(65);
/// `cubic-bezier(0.2, 0.7, 0.3, 1)`, the web's `--ease`.
const EASE: Easing = Easing::cubic(0.2, 0.7, 0.3, 1.0);
/// The size of a drop of colour, before it is scaled.
const DROP: f32 = 108.0;

/// The crucible at a width: its height, where the pieces lie, and the
/// mould in its middle, from its centre (`rim`).
#[derive(Debug, Clone, PartialEq)]
pub struct Rim {
    height: f32,
    tile: (f32, f32),
    mould: (f32, f32),
    seats: Vec<(f32, f32)>,
}

impl Rim {
    pub fn new(width: f32, n: usize) -> Rim {
        let width = if width.is_finite() {
            width.max(120.0)
        } else {
            548.0
        };
        let k = ((width - 280.0) / 240.0).clamp(0.0, 1.0);
        let mix = |narrow: f32, wide: f32| (narrow + (wide - narrow) * k).round();
        // More than ten pieces lie closer, so they are smaller.
        let crowd = (10.0 / n.max(1) as f32).min(1.0);
        let w = (mix(52.0, 90.0) * crowd).round();
        // Under the picture its tier's colour.
        let tile = (w, (w * 0.32).round() + S1);
        let rx = (width / 2.0 - w / 2.0 - 6.0).min(226.0);
        let ry = mix(96.0, 100.0);
        let seats = (0..n)
            .map(|i| {
                let a = (i as f32 + 0.5) / n as f32 * std::f32::consts::TAU
                    - std::f32::consts::FRAC_PI_2;
                ((rx * a.cos()).round(), (ry * a.sin()).round())
            })
            .collect();
        Rim {
            height: 2.0 * ry + tile.1 + 28.0,
            tile,
            mould: (mix(122.0, 224.0), mix(90.0, 98.0)),
            seats,
        }
    }

    /// Where a piece from `seat` is at `u` (0 to 1) of running together:
    /// round the middle and into it, slowly at first. `from` is the share
    /// of its distance at which it starts (`drawn`).
    fn drawn(&self, seat: (f32, f32), u: f32, from: f32) -> (f32, f32) {
        let most = |of: fn(&(f32, f32)) -> f32| {
            self.seats
                .iter()
                .map(|s| of(s).abs())
                .fold(1.0f32, f32::max)
        };
        let (rx, ry) = (most(|s| s.0), most(|s| s.1));
        let turn = 2.3 * u.powf(1.7);
        let left = from * (1.0 - u.powf(2.4));
        let (x, y) = (seat.0 / rx, seat.1 / ry);
        (
            rx * left * (x * turn.cos() - y * turn.sin()),
            ry * left * (x * turn.sin() + y * turn.cos()),
        )
    }
}

/// A drop of colour on its way (`drop` in `fuse.ts`): from the middle, where
/// it is going (radians), its size, how much of it is seen, and how much of a
/// tail it draws.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Drop {
    at: (f32, f32),
    angle: f32,
    size: f32,
    seen: f32,
    tail: f32,
}

impl Rim {
    /// The `c`th of the three drops that the piece `i` of `n` melts to, at
    /// `v` of its way, each a little behind the one before it. They do not
    /// become one point, but one drop that has all of them in it.
    fn drop(&self, i: usize, n: usize, c: usize, v: f32, from: f32) -> Drop {
        let seat = self.seats.get(i).copied().unwrap_or_default();
        let lag = c as f32 * 0.1;
        let edge = (i * 3 + c) as f32 / (n * 3).max(1) as f32 * std::f32::consts::TAU;
        let at = |v: f32| {
            let w = ((v - lag) / (1.0 - lag)).max(0.0);
            let (x, y) = self.drawn(seat, w, from);
            let out = 13.0 * w.powi(3);
            let turn = edge + w * 3.0;
            (w, (x + out * turn.cos(), y + 0.7 * out * turn.sin()))
        };
        let (w, place) = at(v);
        let ((_, a), (_, b)) = (at((v - 0.01).max(0.0)), at((v + 0.01).min(1.0)));
        Drop {
            at: place,
            angle: (b.1 - a.1).atan2(b.0 - a.0),
            size: (0.42 + 0.5 * (std::f32::consts::PI * (w * 0.86).min(1.0)).sin())
                * (1.0 - c as f32 * 0.1)
                // In a narrow crucible they are smaller, as all in it is.
                * (0.5 + 0.5 * self.mould.0 / 224.0),
            // Their colours stay full until they meet; there each gives way
            // to what all of them become.
            seen: 0.95 * ((w - 0.08) / 0.3).clamp(0.0, 1.0) * (1.0 - 0.5 * w.powi(8)),
            tail: (std::f32::consts::PI * w.powf(1.4)).sin().max(0.0),
        }
    }
}

/// How hard it is struck, by the rank of what came of it (`strike` in
/// `fuse.ts`): how much the crucible is lit in its colour and for how long
/// (seconds), its rings and its sparks. Every tier has the whole of it, and
/// each more than the one before it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Strike {
    light: f32,
    long: f32,
    rings: u32,
    sparks: usize,
}

fn strike(rank: u32) -> Strike {
    let k = rank.clamp(1, 4);
    let i = k as usize - 1;
    Strike {
        light: [0.66, 0.74, 0.84, 0.96][i],
        long: [0.9, 1.15, 1.5, 2.0][i],
        rings: k,
        sparks: [18, 26, 36, 52][i],
    }
}

/// Spark `i` of `n` that fly out of the strike (`spark` in `fuse.ts`): where
/// to (radians), from where and to where (from the middle, where the picture
/// is 300 wide), how long it is and how long it takes (a share each).
fn spark(i: usize, n: usize) -> (f32, f32, f32, f32, f32) {
    let (a, b) = ((i as f32 * 0.618_034) % 1.0, (i as f32 * 0.754_878) % 1.0);
    let angle = (i as f32 + 1.8 * a) / n.max(1) as f32 * std::f32::consts::TAU;
    let edge = 1.0 / (angle.cos() / 164.0).hypot(angle.sin() / 62.0);
    (
        angle,
        edge * (0.6 + 0.4 * a),
        edge * (1.25 + 0.75 * b) + 40.0,
        0.5 + 0.7 * b,
        0.65 + 0.35 * a,
    )
}

/// A piece in the crucible.
#[derive(Debug, Clone, PartialEq)]
struct Piece {
    id: String,
    look: Look,
    /// When it lies there: a flight takes it.
    lands: Instant,
}

/// A piece on its way between the shelf and the crucible, in the window's
/// points.
struct Flight {
    look: Look,
    from: [f32; 4],
    to: [f32; 4],
    start: Instant,
    /// Into the crucible; one that goes back fades where it arrives.
    lands: bool,
}

/// What a request to fuse came to, from the answer on.
struct Melt {
    start: Instant,
    motion: bool,
    made: Look,
    id: String,
    /// Where the pieces were when it began: 1 at their places.
    from: f32,
    /// When what came of it is struck, and when it has been seen in the
    /// crucible and everything round it may speak of it; in seconds from
    /// `start`.
    reveal: f64,
    told: f64,
    sparks: Vec<Spark>,
    shown: bool,
}

/// Where that is.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    /// The pieces run together, this share of the way.
    Melting(f64),
    /// One drop, and nothing: this share of the silence.
    Hush(f64),
    /// What came of it, shown this long ago (seconds).
    Reveal(f64),
}

impl Melt {
    fn phase(&self, now: Instant) -> Phase {
        let t = now.saturating_duration_since(self.start).as_secs_f64();
        if t >= self.reveal {
            return Phase::Reveal(t - self.reveal);
        }
        if !self.motion {
            return Phase::Melting(t / FADE_OUT);
        }
        let long = melt(self.made.tier);
        if t < long {
            Phase::Melting(t / long)
        } else {
            Phase::Hush((t - long) / hush(self.made.tier))
        }
    }

    /// Whether what came of it has been seen, and is there to be read and
    /// acted on.
    fn told(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start).as_secs_f64() >= self.told
    }

    /// How much is seen of what stands round the crucible: it goes just
    /// before what came of it is told there, and what takes its place comes.
    /// The one takes the other's room while neither is seen, so nothing jumps.
    fn around(&self, now: Instant) -> f32 {
        let t = now.saturating_duration_since(self.start).as_secs_f64() - self.told;
        let seen = if t < 0.0 { -t / TURN_OUT } else { t / TURN_IN };
        seen.clamp(0.0, 1.0) as f32
    }

    /// How long after the reveal something still moves.
    fn settles(&self) -> f64 {
        if !self.motion {
            return FADE_IN.max(stand(0, false) + TURN_IN);
        }
        let rank = f64::from(self.made.tier);
        let sparks = self.sparks.iter().map(Spark::gone).fold(0.0, f64::max);
        // The flash, the rings, the sparks that are struck, the light over
        // the whole crucible, and the picture that makes room for its words
        // while the rest comes.
        let hard = strike(self.made.tier);
        sparks
            .max(0.52 + 0.13 * rank)
            .max(0.82 + 0.25 * f64::from(hard.rings - 1))
            .max(0.76 + 0.13 * rank)
            .max(f64::from(hard.long))
            .max(stand(self.made.tier, true) + 0.34)
    }

    fn moving(&self, now: Instant) -> bool {
        match self.phase(now) {
            Phase::Reveal(t) => t < self.settles(),
            _ => true,
        }
    }
}

/// Fusing, on one server's collection.
pub struct Fuse {
    /// The tier that is fused.
    rank: u32,
    slots: Vec<Option<Piece>>,
    flights: Vec<Flight>,
    /// Where the crucible and the dialog's body are, as last read.
    bowl: [f32; 4],
    root: [f32; 4],
    /// The next piece that is filled in, if they are being filled in.
    pouring: Option<Instant>,
    /// The shelf as it was when items were given, until what came of them
    /// is shown.
    frozen: Option<Vec<Item>>,
    asking: Option<Instant>,
    /// Refused: since when the pieces go back, and from where.
    back: Option<(Instant, f32)>,
    pub(super) refusal: Option<&'static str>,
    /// Since when every place has its piece.
    ready: Option<Instant>,
    /// Somebody wanted to put one more into the full crucible: since when it
    /// says so.
    nudged: Option<Instant>,
    /// Since when the light over it goes out, and since when it comes back,
    /// from how dark it was.
    dark: Option<Instant>,
    light: Option<(Instant, f32)>,
    /// When it was begun from what came of the last one ([`HELD`]).
    fresh: Option<Instant>,
    melt: Option<Melt>,
}

impl Fuse {
    fn new(rank: u32, takes: usize) -> Fuse {
        Fuse {
            rank: rank.min(skin::MAX_TIER - 1),
            slots: vec![None; takes],
            flights: Vec::new(),
            bowl: [0.0; 4],
            root: [0.0; 4],
            pouring: None,
            frozen: None,
            asking: None,
            back: None,
            refusal: None,
            ready: None,
            nudged: None,
            dark: None,
            light: None,
            fresh: None,
            melt: None,
        }
    }

    /// How dark it is over the crucible, up to 1. With less motion it goes
    /// with the picture that goes.
    fn night(&self, now: Instant) -> f32 {
        let since = |at: Instant| {
            EASE.eval((now.saturating_duration_since(at).as_secs_f32() / DIM).clamp(0.0, 1.0))
        };
        if let Some(m) = self.melt.as_ref().filter(|m| !m.motion) {
            return if matches!(m.phase(now), Phase::Reveal(_)) {
                1.0
            } else {
                0.0
            };
        }
        match (self.dark, self.light) {
            (Some(at), _) => since(at),
            (None, Some((at, from))) => from * (1.0 - since(at)),
            _ => 0.0,
        }
    }

    fn filled(&self) -> usize {
        self.slots.iter().flatten().count()
    }

    fn full(&self) -> bool {
        self.filled() == self.slots.len()
    }

    /// Whether pieces can be put in and taken out now.
    fn choosing(&self) -> bool {
        self.asking.is_none() && self.melt.is_none()
    }

    /// Whether the shelf shows what can be picked: not any more once what
    /// came of it has been seen.
    pub(super) fn picking(&self, now: Instant) -> bool {
        !self.melt.as_ref().is_some_and(|m| m.told(now))
    }

    /// How much is seen of everything round the crucible ([`Melt::around`]).
    pub(super) fn around(&self, now: Instant) -> f32 {
        self.melt.as_ref().map_or(1.0, |m| m.around(now))
    }

    /// How much of its light what came of it gives: all of it a moment after
    /// it was struck.
    fn shines(&self, now: Instant) -> f32 {
        match self.melt.as_ref().map(|m| (m.motion, m.phase(now))) {
            Some((true, Phase::Reveal(t))) => (t / 0.7).min(1.0) as f32,
            Some((false, Phase::Reveal(_))) => 1.0,
            _ => 0.0,
        }
    }

    /// What the shelf shows while it is not to change.
    pub(super) fn frozen(&self) -> Option<&[Item]> {
        self.frozen.as_deref()
    }

    pub(super) fn rank(&self) -> u32 {
        self.rank
    }

    pub(super) fn holds(&self, id: &str) -> bool {
        self.slots.iter().flatten().any(|p| p.id == id)
    }

    /// Whether there is a place for one more.
    pub(super) fn has_room(&self) -> bool {
        !self.full()
    }

    /// The item that came of it, while it stands in the crucible.
    pub(super) fn made(&self) -> Option<&str> {
        self.melt.as_ref().map(|m| m.id.as_str())
    }

    pub(super) fn locked(&self) -> bool {
        !self.choosing()
    }

    /// Where the pieces are, from where they lie: 1 there, 0 in the middle.
    fn leaning(&self, now: Instant, still: bool) -> f32 {
        if still {
            return 1.0;
        }
        let since = |at: Instant| now.saturating_duration_since(at).as_secs_f32();
        if let Some(at) = self.asking {
            // `cubic-bezier(0.16, 1, 0.3, 1)`: at once, then hardly.
            let u = (since(at) / LEANING).clamp(0.0, 1.0);
            return 1.0 - LEAN * Easing::cubic(0.16, 1.0, 0.3, 1.0).eval(u);
        }
        if let Some((at, from)) = self.back {
            let u = (since(at) / BACK).clamp(0.0, 1.0);
            return from + (1.0 - from) * EASE.eval(u);
        }
        1.0
    }

    /// Whether something moves by itself now.
    fn moving(&self, now: Instant) -> bool {
        let lately = |at: Option<Instant>, long: f32| {
            at.is_some_and(|at| now.saturating_duration_since(at).as_secs_f32() < long)
        };
        !self.flights.is_empty()
            || self.asking.is_some()
            || lately(self.light.map(|(at, _)| at), DIM)
            || lately(self.nudged, NUDGE)
            || self.melt.as_ref().is_some_and(|m| m.moving(now))
            || self
                .back
                .is_some_and(|(at, _)| now.duration_since(at).as_secs_f32() < BACK)
            || self
                .ready
                .is_some_and(|at| now.saturating_duration_since(at).as_secs_f32() < 0.6)
            || self
                .slots
                .iter()
                .flatten()
                .any(|p| now < p.lands + Duration::from_millis(420))
    }
}

/// `keyframes` for a point that is a share `u` of its way, `f32` all along.
fn frames(at: &[f64], values: &[f64], u: f32) -> f32 {
    keyframes(at, values, f64::from(u)) as f32
}

/// How long what was struck stands where the drop was, before it makes room
/// for its words, in seconds; with less motion, until half of it is there.
fn stand(rank: u32, motion: bool) -> f64 {
    if motion {
        0.56 + 0.09 * f64::from(rank)
    } else {
        FADE_IN / 2.0
    }
}

/// A tier's colour, to mix.
fn tint_of(tier: u32) -> u32 {
    TIER_COLOUR[tier.min(skin::MAX_TIER) as usize]
}

/// How much of the crucible's glow and its mould's edge shows with so many
/// pieces in it: from `least` to all of it.
fn heat(filled: usize, of: usize, least: f32) -> f32 {
    let share = filled as f32 / of.max(1) as f32;
    least + (1.0 - least) * share.powf(1.4)
}

/// A drop that glows: a core as `hot` as it is, and its light round it.
fn glow_of(colour: Color, hot: Color, at: (f32, f32), size: f32, seen: f32) -> El {
    let d = DROP * size.max(0.01);
    el().absolute(at.0 - d / 2.0, at.1 - d / 2.0)
        .w(d)
        .h(d)
        .radius(d / 2.0)
        .radial_gradient(
            [0.5, 0.5],
            d / 2.0,
            [
                (0.0, hot.alpha(seen)),
                (0.08, hot.alpha(seen)),
                (0.17, colour.alpha(seen)),
                (0.32, colour.alpha(0.5 * seen)),
                (0.6, colour.alpha(0.15 * seen)),
                (1.0, colour.alpha(0.0)),
            ],
        )
}

/// What it draws behind it, where it came from.
fn tail_of(colour: Color, at: (f32, f32), d: &Drop) -> Option<El> {
    let (w, h) = (96.0 * d.size * d.tail, 36.0 * d.size);
    let seen = d.seen * d.tail;
    (w > 2.0 && seen > 0.01).then(|| {
        let (cx, cy) = (
            at.0 - d.angle.cos() * w / 2.0,
            at.1 - d.angle.sin() * w / 2.0,
        );
        el().absolute(cx - w / 2.0, cy - h / 2.0)
            .w(w)
            .h(h)
            .radial_gradient(
                [1.0, 0.5],
                [w, h / 2.0],
                [
                    (0.0, colour.alpha(seen)),
                    (0.45, colour.alpha(0.3 * seen)),
                    (1.0, colour.alpha(0.0)),
                ],
            )
            .rotate(d.angle)
            .rotate_motion(Anim::INSTANT)
    })
}

/// A drop of `colour` about a point: soft at its edge, `size` times its own.
fn drop_of(colour: Color, core: f32, at: (f32, f32), size: f32, seen: f32) -> El {
    let d = DROP * size.max(0.01);
    el().absolute(at.0 - d / 2.0, at.1 - d / 2.0)
        .w(d)
        .h(d)
        .radius(d / 2.0)
        .radial_gradient(
            [0.5, 0.5],
            d / 2.0,
            [
                (0.0, colour.alpha(seen)),
                (core, colour.alpha(seen)),
                (1.0, colour.alpha(0.0)),
            ],
        )
}

impl Client {
    // -------------------------------------------------------- the state

    fn fuse_mut(&mut self) -> Option<&mut Fuse> {
        self.collection_mut().and_then(|d| d.fuse.as_mut())
    }

    fn fuse_key(&self) -> Option<String> {
        match &self.dialog {
            Some(super::Dialog::Collection(d)) => Some(d.server.clone()),
            _ => None,
        }
    }

    /// How many items are fused into one on `key`; none where the server
    /// fuses none.
    pub(super) fn fuse_takes(&self, key: &str) -> usize {
        self.server(key)
            .filter(|s| s.has("case_craft"))
            .and_then(|s| s.state.as_ref())
            .map_or(0, |st| takes(st.server.limits.case_craft))
    }

    /// The tiers that can be fused, and how many of each there are to give.
    fn fuse_counts(&self, key: &str) -> Vec<(u32, usize)> {
        let none = Held::default();
        let held = self.held(key).unwrap_or(&none);
        (0..skin::MAX_TIER)
            .map(|tier| (tier, held.fusable(tier).count()))
            .collect()
    }

    /// What it takes and what there is, where that is too few.
    pub(super) fn fuse_too_few(&self, key: &str) -> String {
        let list: Vec<String> = self
            .fuse_counts(key)
            .into_iter()
            .filter(|(_, n)| *n > 0)
            .map(|(tier, n)| pieces(n, tier))
            .collect();
        let list = if list.is_empty() {
            t("cases.fuse.fewNone")
        } else {
            list.join(", ")
        };
        tp(
            "cases.fuse.few",
            &[("n", &self.fuse_takes(key).to_string()), ("list", &list)],
        )
    }

    /// "Fuse…": into the crucible, for the tier `wanted` where one was
    /// named, or why not.
    pub(super) fn fuse_start(&mut self, wanted: Option<u32>, tx: &mut Tx) {
        // One picture takes the place of the other, and what moves is drawn
        // from the clock: nothing here eases by itself.
        tx.instant();
        let Some(key) = self.fuse_key() else { return };
        let takes = self.fuse_takes(&key);
        if takes == 0 {
            return;
        }
        let on = self.server(&key).is_some_and(|s| s.has("cases"));
        let counts = self.fuse_counts(&key);
        let enough = |tier: &u32| counts.iter().any(|(t, n)| t == tier && *n >= takes);
        // The tier the shelf was showing, where there are enough of it;
        // else the commonest there are.
        let shown = wanted
            .or_else(|| self.collection_mut().and_then(|d| d.only))
            .filter(enough);
        let rank = shown.or_else(|| (0..skin::MAX_TIER).find(enough));
        self.cases_closing();
        let now = Instant::now();
        let still = self.system_calm.get();
        let Some(d) = self.collection_mut() else {
            return;
        };
        // From what came of the last ones: the light comes back.
        let fresh = d.fuse.as_ref().map(|_| now);
        let light = d
            .fuse
            .as_ref()
            .filter(|_| !still)
            .map(|f| (now, f.night(now)));
        let Some(rank) = rank.filter(|_| on) else {
            d.explain = true;
            return;
        };
        d.explain = false;
        d.chosen = None;
        d.scene = None;
        d.choosing = None;
        d.refusal = None;
        d.fuse = Some(Fuse {
            light,
            fresh,
            ..Fuse::new(rank, takes)
        });
        self.trace(|| format!("fuse {rank}"));
        tx.focus_when_shown("fuse-fill", tx.focus_visible());
    }

    /// Out of the crucible, back to the case. Says whether it was there.
    ///
    /// Whoever was here goes on from the button that led in.
    pub(super) fn fuse_leave(&mut self, tx: &mut Tx) -> bool {
        self.cases_closing();
        let left = self
            .collection_mut()
            .is_some_and(|d| d.fuse.take().is_some());
        if left {
            self.trace(|| "fuse left".into());
            if tx.focus_within("collection-fuse") {
                tx.focus_when_shown("fuse-start", tx.focus_visible());
            }
        }
        left
    }

    /// Escape, or a press beside the dialog: whether that left what is being
    /// picked, and so not the dialog.
    pub(super) fn fuse_escape(&mut self, tx: &mut Tx) -> bool {
        tx.instant();
        self.fuse_mut().is_some_and(|f| f.choosing()) && self.fuse_leave(tx)
    }

    fn fuse_tier(&mut self, rank: u32, tx: &mut Tx) {
        tx.instant();
        let Some(key) = self.fuse_key() else { return };
        let takes = self.fuse_takes(&key);
        if let Some(f) = self.fuse_mut().filter(|f| f.choosing()) {
            let (bowl, root) = (f.bowl, f.root);
            *f = Fuse::new(rank, takes);
            (f.bowl, f.root) = (bowl, root);
        }
    }

    /// A sound of the crucible, over what plays.
    fn fuse_tap(&self, n: usize, of: usize, out: bool) {
        let volume = self.fuse_volume();
        if volume > 0.0 {
            self.send(Cmd::Tap(unbox::laid_sound(n, of, out, volume)));
        }
    }

    fn fuse_volume(&self) -> f64 {
        if self.prefs.sounds {
            f64::from(self.prefs.cue_volume.clamp(0.0, 1.0))
        } else {
            0.0
        }
    }

    /// Reads where the crucible, the dialog and `item` on the shelf are, so
    /// that a piece can fly between them: known once `then` runs.
    fn fuse_rects(
        tx: &mut Tx,
        item: &str,
        then: impl FnOnce(&mut Client, Option<[f32; 4]>, &mut Tx) + 'static,
    ) {
        tx.read_presented("fuse-bowl", |c: &mut Client, at, _| {
            if let (Some(f), Some((rect, _))) = (c.fuse_mut(), at) {
                f.bowl = rect;
            }
        });
        tx.read_presented("fuse-root", |c: &mut Client, at, _| {
            if let (Some(f), Some((rect, _))) = (c.fuse_mut(), at) {
                f.root = rect;
            }
        });
        tx.read_presented(format!("item-{item}"), move |c: &mut Client, at, tx| {
            then(c, at.map(|(rect, _)| rect), tx);
        });
    }

    /// Where place `i` is, in the window.
    fn fuse_seat(f: &Fuse, i: usize) -> [f32; 4] {
        let rim = Rim::new(f.bowl[2], f.slots.len());
        let (w, h) = rim.tile;
        let (x, y) = rim.seats.get(i).copied().unwrap_or_default();
        [
            f.bowl[0] + f.bowl[2] / 2.0 + x - w / 2.0,
            f.bowl[1] + f.bowl[3] / 2.0 + y - h / 2.0,
            w,
            h,
        ]
    }

    /// The picture's part of a tile of the shelf; from below the dialog for
    /// one that is out of view.
    fn fuse_shelf(f: &Fuse, tile: Option<[f32; 4]>) -> [f32; 4] {
        let foot = f.root[1] + f.root[3];
        match tile {
            Some([x, y, w, _]) if y < foot && w > 1.0 => [x, y, w, TILE.h + S1],
            _ => [
                f.bowl[0] + f.bowl[2] / 2.0 - TILE.w / 2.0,
                foot,
                TILE.w,
                TILE.h + S1,
            ],
        }
    }

    /// Puts the item `id` in the next free place, or takes it out.
    pub(super) fn fuse_toggle(&mut self, id: &str, tx: &mut Tx) {
        tx.instant();
        let Some(f) = self.fuse_mut().filter(|f| f.choosing()) else {
            return;
        };
        f.pouring = None;
        f.refusal = None;
        let place = f
            .slots
            .iter()
            .position(|p| p.as_ref().is_some_and(|p| p.id == id));
        match place {
            Some(i) => self.fuse_remove(i, tx),
            None => self.fuse_lay(id.to_owned(), tx),
        }
    }

    fn fuse_lay(&mut self, id: String, tx: &mut Tx) {
        let still = self.system_calm.get();
        let Some(key) = self.fuse_key() else { return };
        let Some(look) = self
            .held(&key)
            .filter(|h| h.worn.as_deref() != Some(id.as_str()))
            .and_then(|h| h.item(&id))
            .map(look_of)
        else {
            return;
        };
        let now = Instant::now();
        let Some(f) = self.fuse_mut().filter(|f| f.choosing()) else {
            return;
        };
        let (n, of, rank) = (f.filled(), f.slots.len(), f.rank);
        let Some(i) = f.slots.iter().position(Option::is_none) else {
            f.nudged = (!still).then_some(now);
            self.trace(|| "fuse is full".into());
            tx.announce(t("cases.fuse.full"), LiveRegion::Polite);
            return;
        };
        if look.tier != rank || f.holds(&id) {
            return;
        }
        let lands = if still {
            now
        } else {
            now + Duration::from_secs_f32(FLIGHT)
        };
        f.slots[i] = Some(Piece {
            id: id.clone(),
            look: look.clone(),
            lands,
        });
        if f.full() {
            f.ready = Some(lands);
        }
        self.fuse_tap(n, of, false);
        self.trace(|| format!("fuse pieces {}", n + 1));
        let mut said = tp(
            "cases.fuse.countSaid",
            &[("count", &(n + 1).to_string()), ("n", &of.to_string())],
        );
        if n + 1 == of {
            said = format!("{said}. {}", t("cases.fuse.full"));
        }
        tx.announce(said, LiveRegion::Polite);
        if n + 1 == of && tx.focus_within("fuse-foot") {
            // The button that filled it has nothing left to do.
            tx.focus("fuse-do", tx.focus_visible());
        }
        if still {
            return;
        }
        Self::fuse_rects(tx, &id, move |c, tile, _| {
            if let Some(f) = c.fuse_mut() {
                f.flights.push(Flight {
                    look,
                    from: Self::fuse_shelf(f, tile),
                    to: Self::fuse_seat(f, i),
                    start: now,
                    lands: true,
                });
            }
        });
    }

    fn fuse_remove(&mut self, i: usize, tx: &mut Tx) {
        tx.instant();
        let still = self.system_calm.get();
        let Some(f) = self.fuse_mut().filter(|f| f.choosing()) else {
            return;
        };
        f.pouring = None;
        let Some(piece) = f.slots.get_mut(i).and_then(Option::take) else {
            return;
        };
        f.ready = None;
        let (n, of) = (f.filled(), f.slots.len());
        // Taken out by the keyboard: on from the next piece, and from the
        // last one to the button that fills it up.
        if tx.focus_within(&format!("fuse-piece-{i}")) {
            let next = (1..of)
                .map(|k| (i + k) % of)
                .find(|&k| f.slots[k].is_some());
            let to = next.map_or_else(|| "fuse-fill".into(), |k| format!("fuse-piece-{k}"));
            tx.focus_when_shown(to, tx.focus_visible());
        }
        self.fuse_tap(n, of, true);
        self.trace(|| format!("fuse pieces {n}"));
        tx.announce(
            tp(
                "cases.fuse.countSaid",
                &[("count", &n.to_string()), ("n", &of.to_string())],
            ),
            LiveRegion::Polite,
        );
        if still {
            return;
        }
        let now = Instant::now();
        Self::fuse_rects(tx, &piece.id, move |c, tile, _| {
            if let Some(f) = c.fuse_mut() {
                f.flights.push(Flight {
                    look: piece.look,
                    from: Self::fuse_seat(f, i),
                    to: Self::fuse_shelf(f, tile),
                    start: now,
                    lands: false,
                });
            }
        });
    }

    /// The oldest that are left, one after another, until every place has
    /// one ([`Client::fuse_poll`]).
    fn fuse_fill(&mut self) {
        if let Some(f) = self.fuse_mut().filter(|f| f.choosing()) {
            f.refusal = None;
            f.pouring = Some(Instant::now());
        }
    }

    /// Asks the server to fuse what lies there.
    fn fuse_ask(&mut self, tx: &mut Tx) {
        tx.instant();
        let Some(key) = self.fuse_key() else { return };
        let now = Instant::now();
        let still = self.system_calm.get();
        let online = self
            .server(&key)
            .is_some_and(|s| s.status == crate::net::ConnStatus::Online);
        let on = self.server(&key).is_some_and(|s| s.has("cases"));
        let items = self.held(&key).map(|h| h.items.clone()).unwrap_or_default();
        let Some(f) = self.fuse_mut().filter(|f| f.choosing() && f.full()) else {
            return;
        };
        if !online || !on {
            f.refusal = Some(if on {
                "cases.fuse.refused.silent"
            } else {
                "cases.refused.off"
            });
            return;
        }
        let ids: Vec<String> = f.slots.iter().flatten().map(|p| p.id.clone()).collect();
        f.refusal = None;
        f.back = None;
        f.pouring = None;
        f.frozen = Some(items);
        f.asking = Some(now);
        f.nudged = None;
        f.dark = (!still).then_some(now);
        self.held_mut(&key).fuse_asked();
        self.send(Cmd::Request {
            server: key,
            request: Request::CaseCraft { ids },
        });
        self.trace(|| "fuse asked".into());
        // In a low window the crucible goes by with the shelf: what happens
        // now happens there.
        tx.scroll_center_in("fuse-all", "fuse-bowl");
        if tx.focus_within("fuse-foot") {
            tx.focus_when_shown("fuse-skip", tx.focus_visible());
        }
        tx.announce(t("cases.fuse.asking"), LiveRegion::Polite);
    }

    /// Nothing came of it: every piece goes back to its place.
    pub(super) fn fuse_refused(&mut self, key: &str, why: &'static str) {
        let still = self.system_calm.get();
        let now = Instant::now();
        if self.fuse_key().as_deref() != Some(key) {
            return;
        }
        if let Some(f) = self.fuse_mut().filter(|f| f.asking.is_some()) {
            f.light = Some((now, f.night(now)));
            f.dark = None;
            f.back = Some((now, f.leaning(now, still)));
            f.asking = None;
            f.frozen = None;
            f.refusal = Some(why);
        }
    }

    /// The server's answer: the pieces run together, and `item` is what
    /// comes of them.
    pub(super) fn fuse_answered(&mut self, key: &str, item: &Item) {
        if self.fuse_key().as_deref() != Some(key) {
            return;
        }
        let motion = !self.system_calm.get();
        let volume = self.fuse_volume();
        let now = Instant::now();
        let made = look_of(item);
        self.picture_ahead(&made);
        let Some(f) = self.fuse_mut().filter(|f| f.asking.is_some()) else {
            return;
        };
        let of = f.slots.len();
        let reveal = if motion {
            melt(made.tier) + hush(made.tier)
        } else {
            FADE_OUT
        };
        f.melt = Some(Melt {
            start: now,
            motion,
            from: f.leaning(now, !motion),
            reveal,
            told: reveal + stand(made.tier, motion),
            sparks: if motion {
                sparks(made.tier, &mut unbox::chance())
            } else {
                Vec::new()
            },
            made: made.clone(),
            id: item.id.clone(),
            shown: false,
        });
        f.asking = None;
        self.trace(|| format!("fuse answered {} {:x} {}", item.tier, item.seed, item.heat));
        self.fuse_play(made, of, volume, motion, now);
    }

    /// The sound of it: what runs together, and what came of it.
    fn fuse_play(&self, made: Look, of: usize, volume: f64, motion: bool, start: Instant) {
        if volume <= 0.0 {
            return;
        }
        self.collection_sound(move |play, _| {
            if motion {
                let mut run = unbox::fuse_sound(&made, of, volume);
                let late = (start.elapsed().as_secs_f64() * 48_000.0) as usize;
                run.drain(..late.min(run.len()));
                play(run);
            }
            play(unbox::reveal_sound(&made, volume));
        });
    }

    /// Whether the buttons under the crucible have been there long enough to
    /// be meant: a press for "Skip" a moment ago, or the second of a double
    /// one on "Fuse more", is not one for what took its place.
    fn fuse_settled(&self) -> bool {
        self.collection()
            .and_then(|d| d.fuse.as_ref())
            .is_none_or(|f| {
                f.around(Instant::now()) >= 1.0 && f.fresh.is_none_or(|at| at.elapsed() >= HELD)
            })
    }

    /// Straight to what came of it. Not in the first moment: the second
    /// press of a double click means nothing.
    fn fuse_skip(&mut self, tx: &mut Tx) {
        tx.instant();
        let volume = self.fuse_volume();
        let now = Instant::now();
        let Some(f) = self.fuse_mut() else { return };
        let of = f.slots.len();
        let Some(m) = &mut f.melt else { return };
        let t = now.saturating_duration_since(m.start).as_secs_f64();
        if m.told(now) || t < 0.4 {
            return;
        }
        if t >= m.reveal {
            // Struck already: only what is said round it is still waited for.
            m.told = t;
            return;
        }
        m.reveal = t;
        m.told = t + stand(m.made.tier, m.motion);
        let made = m.made.clone();
        self.trace(|| "fuse skipped".into());
        self.send(Cmd::Unbox(None));
        self.fuse_play(made, of, volume, false, now);
    }

    /// While the crucible is there: what flies lands, what is filled in
    /// comes piece by piece, what another device of ours gave away is
    /// picked no longer, a server that does not answer is given up, and the
    /// shelf turns to what came of it. Woken for every frame while
    /// something moves and the window is in front.
    pub(super) fn fuse_poll(&mut self, tx: &mut Tx, seen: bool) -> bool {
        let now = Instant::now();
        let Some(key) = self.fuse_key() else {
            return false;
        };
        if self.fuse_mut().is_none() {
            return false;
        }
        let there: HashSet<String> = self
            .held(&key)
            .into_iter()
            .flat_map(|h| h.items.iter())
            .map(|i| i.id.clone())
            .collect();
        let worn = self.held(&key).and_then(|h| h.worn.clone());
        let mut changed = false;
        let mut said = None;
        let mut silent = false;
        let Some(f) = self.fuse_mut() else {
            return false;
        };
        let flying = f.flights.len();
        f.flights
            .retain(|x| now.saturating_duration_since(x.start).as_secs_f32() < FLIGHT);
        changed |= flying != f.flights.len();
        if f.choosing() && f.frozen.is_none() {
            for slot in &mut f.slots {
                if slot
                    .as_ref()
                    .is_some_and(|p| !there.contains(&p.id) || worn.as_deref() == Some(&p.id))
                {
                    *slot = None;
                    f.ready = None;
                    changed = true;
                }
            }
        }
        if f.asking
            .is_some_and(|at| now.duration_since(at) >= PATIENCE)
        {
            silent = true;
        }
        if let Some(m) = &mut f.melt
            && !m.shown
            && m.told(now)
        {
            m.shown = true;
            said = Some((m.id.clone(), m.made.clone()));
            f.frozen = None;
            f.slots.fill(None);
        }
        if f.moving(now) && seen {
            tx.wake_after(Duration::from_millis(16));
            changed = true;
        }
        let pour = f.pouring.filter(|at| *at <= now);
        if silent {
            changed = true;
            self.held_mut(&key).fusing = false;
            self.fuse_refused(&key, "cases.fuse.refused.silent");
            self.trace(|| "fuse unanswered".into());
        }
        if let Some((id, made)) = said {
            changed = true;
            let there = there.contains(&id);
            if let Some(d) = self.collection_mut() {
                d.only = None;
                d.discarding = false;
                d.chosen = there.then_some(id);
            }
            self.trace(|| format!("fuse shown {}", made.tier));
            if tx.focus_within("fuse-foot") {
                tx.focus_when_shown("fuse-wear", tx.focus_visible());
            }
            tx.announce(
                tp(
                    "cases.fuse.madeSaid",
                    &[
                        ("tier", &tier_name(made.tier)),
                        ("finish", &finish_name(made.facts().0)),
                    ],
                ),
                LiveRegion::Polite,
            );
        }
        if pour.is_some() {
            changed = true;
            let next = self.fuse_mut().map(|f| f.rank).and_then(|rank| {
                let f = self.collection()?.fuse.as_ref()?;
                self.held(&key)?
                    .fusable(rank)
                    .find(|i| !f.holds(&i.id))
                    .map(|i| i.id.clone())
            });
            let full = self.fuse_mut().is_none_or(|f| f.full() || !f.choosing());
            match next.filter(|_| !full) {
                Some(id) => {
                    self.fuse_lay(id, tx);
                    if let Some(f) = self.fuse_mut() {
                        f.pouring = Some(now + POUR);
                    }
                }
                None => {
                    if let Some(f) = self.fuse_mut() {
                        f.pouring = None;
                    }
                }
            }
        }
        if let Some(at) = self.fuse_mut().and_then(|f| f.pouring) {
            tx.wake_after(at.saturating_duration_since(now));
        }
        changed
    }

    // -------------------------------------------------------- drawing

    /// A piece as it lies in the crucible or flies: its picture and its
    /// tier's colour, `w` by `h`.
    fn fuse_tile(&self, look: &Look, w: f32, h: f32) -> El {
        let th = &self.th;
        let picture = (h - S1).max(1.0);
        let mut band = el().w(w).h(picture).fill(th.surface_rail);
        // The shelf's own picture of it, made already.
        if let Some(p) = self.skin_pixels(look, TILE, true) {
            band = band.pixels_fit(&p, SurfaceFit::Fill);
        }
        col()
            .w(w)
            .h(h)
            .radius(RADIUS_XS)
            .clip_rounded(RADIUS_XS)
            .child(band)
            .child(el().w(w).h(S1).fill(colour(look.tier)))
    }

    /// The pieces between the shelf and the crucible, over everything else
    /// in the dialog.
    pub(super) fn fuse_flights(&self, f: &Fuse, now: Instant) -> Vec<El> {
        f.flights
            .iter()
            .map(|x| {
                let u =
                    (now.saturating_duration_since(x.start).as_secs_f32() / FLIGHT).clamp(0.0, 1.0);
                // Lifted off, and set down: the web's two halves, each with
                // its own ease.
                let k = if u < 0.45 {
                    0.58 * Easing::cubic(0.3, 0.0, 0.6, 1.0).eval(u / 0.45)
                } else {
                    0.58 + 0.42 * EASE.eval((u - 0.45) / 0.55)
                };
                let lift = 14.0 * (std::f32::consts::PI * u).sin();
                let at = |i: usize| x.from[i] + (x.to[i] - x.from[i]) * k;
                let seen = if x.lands {
                    1.0
                } else {
                    1.0 - ((u - 0.6) / 0.4).clamp(0.0, 1.0)
                };
                self.fuse_tile(&x.look, at(2), at(3))
                    .absolute(at(0) - f.root[0], at(1) - f.root[1] - lift)
                    .opacity(seen)
                    .motion(Spring::NONE)
            })
            .collect()
    }

    /// The crucible: its places, the mould in the colour of what will come
    /// of it, and what is going on in it.
    fn fuse_bowl(&self, f: &Fuse, now: Instant, width: f32) -> El {
        let th = &self.th;
        let n = f.slots.len();
        let rim = Rim::new(width, n);
        let (cx, cy) = (width / 2.0, rim.height / 2.0);
        let still = self.system_calm.get();
        let night = f.night(now);
        let to = f.melt.as_ref().map_or(f.rank + 1, |m| m.made.tier);
        let bowl = el()
            .key("fuse-bowl")
            .w_full()
            .h(rim.height)
            .radius(RADIUS_S)
            .fill(th.surface_rail)
            .clip_rounded(RADIUS_S)
            .motion(Spring::NONE)
            .children((night > 0.0).then(|| {
                // Tinted a little by what will come of it.
                let ground = |share: f32| {
                    mix(Srgb::rgb(tint_of(to)), Srgb::rgb(NIGHT), share)
                        .colour()
                        .alpha(night)
                };
                el().key("fuse-night")
                    .absolute(0.0, 0.0)
                    .w(width)
                    .h(rim.height)
                    .radial_gradient(
                        [0.5, 0.5],
                        [width / 2.0, rim.height / 2.0],
                        [(0.0, ground(0.2)), (1.0, ground(0.07))],
                    )
            }));
        let phase = f.melt.as_ref().map(|m| m.phase(now));
        if let (Some(m), Some(Phase::Reveal(t))) = (&f.melt, phase) {
            return bowl.child(self.fuse_made(m, t, (width, rim.height), n, f.rank));
        }
        let gone = match phase {
            Some(Phase::Melting(u)) if !f.melt.as_ref().is_some_and(|m| m.motion) => {
                // With less motion one picture goes and the other comes.
                return bowl.child(
                    el().w_full()
                        .h(rim.height)
                        .opacity(1.0 - u.clamp(0.0, 1.0) as f32)
                        .child(self.fuse_mould(f, &rim, (cx, cy), 1.0, true, now, still))
                        .children(self.fuse_pieces(f, &rim, (cx, cy), 1.0, now)),
                );
            }
            Some(Phase::Melting(u)) => u as f32,
            Some(Phase::Hush(_)) => 1.0,
            _ => 0.0,
        };
        let mould = self.fuse_mould(
            f,
            &rim,
            (cx, cy),
            1.0 - 0.06 * gone * gone,
            phase.is_none(),
            now,
            still,
        );
        let Some(m) = f.melt.as_ref() else {
            let lean = f.leaning(now, still);
            return bowl
                .child(mould)
                .children(self.fuse_pieces(f, &rim, (cx, cy), lean, now));
        };
        // Running together: each piece on its way, and what it melts to
        // behind it.
        let u = gone;
        // The held breath: one drop that draws itself together, white hot
        // where all of them meet.
        let small = match phase {
            Some(Phase::Hush(u)) => 1.0 - 0.28 * Easing::cubic(0.3, 0.0, 0.6, 1.0).eval(u as f32),
            _ => 1.0,
        };
        let place = |d: &Drop| (cx + d.at.0 * small, cy + d.at.1 * small);
        let mut tiles = Vec::new();
        // The tails lie under the drops, and only the first of a piece has one.
        let mut tails = Vec::new();
        let mut drops = Vec::new();
        for (i, (slot, seat)) in f.slots.iter().zip(&rim.seats).enumerate() {
            let Some(piece) = slot else { continue };
            // One after another, by the clock; all are there at once.
            let late = i as f32 / n as f32 * 0.2;
            let v = ((u - late) / (1.0 - late)).clamp(0.0, 1.0);
            let seen = 1.0 - ((v - 0.4) / 0.35).clamp(0.0, 1.0);
            if seen > 0.0 {
                let (x, y) = rim.drawn(*seat, v, m.from);
                let size = 1.0 - 0.55 * v;
                let (w, h) = (rim.tile.0 * size, rim.tile.1 * size);
                tiles.push(
                    self.fuse_tile(&piece.look, w, h)
                        .absolute(cx + x - w / 2.0, cy + y - h / 2.0)
                        .opacity(seen),
                );
            }
            for (c, tint) in molten(&piece.look).into_iter().enumerate() {
                let drop = rim.drop(i, n, c, v, m.from);
                if drop.seen > 0.0 {
                    let hot = mix(Srgb::rgb(0xffffff), Srgb::rgb(tint), 0.6).colour();
                    if let Some(tail) = (c == 0)
                        .then(|| tail_of(rgb(tint), place(&drop), &drop))
                        .flatten()
                    {
                        tails.push(tail);
                    }
                    drops.push((rgb(tint), hot, drop));
                }
            }
        }
        let core = ((u - HOT) / (1.0 - HOT)).clamp(0.0, 1.0);
        bowl.child(mould)
            .children(tiles)
            .children(tails)
            .children(
                drops
                    .iter()
                    .map(|(tint, hot, d)| glow_of(*tint, *hot, place(d), d.size * small, d.seen)),
            )
            .children((core > 0.0).then(|| {
                // What comes of all of them has a wider light of its own.
                let size = (0.35 + 0.85 * core) * small;
                glow_of(th.on_media, th.on_media, (cx, cy), size, core)
            }))
    }

    /// The mould: the shape and the colour of what will come of it, the
    /// clearer the more is in it, the fire and the count.
    #[allow(clippy::too_many_arguments)]
    fn fuse_mould(
        &self,
        f: &Fuse,
        rim: &Rim,
        (cx, cy): (f32, f32),
        size: f32,
        words: bool,
        now: Instant,
        still: bool,
    ) -> El {
        let th = &self.th;
        let to = colour(f.rank + 1);
        // What is written on it is light once it is dark.
        let dark = f.night(now) > 0.4;
        let n = f.slots.len();
        // It heats slowly, not at once: what was in it before the last piece
        // landed, going over into what is in it now.
        let filled = f.filled();
        let since = f
            .slots
            .iter()
            .flatten()
            .map(|p| now.saturating_duration_since(p.lands).as_secs_f32())
            .fold(f32::INFINITY, f32::min);
        let k = if still {
            1.0
        } else {
            EASE.eval((since / 0.4).clamp(0.0, 1.0))
        };
        let warm = |least: f32| {
            let before = heat(filled.saturating_sub(1), n, least);
            before + (heat(filled, n, least) - before) * k
        };
        // A piece that lands is felt; the last one says that it is ready.
        let mut size = size;
        if !still && f.choosing() {
            size *= match f.ready {
                Some(at) if now >= at => {
                    let u = now.duration_since(at).as_secs_f32() / 0.52;
                    frames(&[0.0, 0.3, 1.0], &[1.0, 1.09, 1.0], u)
                }
                _ => 1.0 + 0.03 * (1.0 - (since / 0.2).clamp(0.0, 1.0)),
            };
        }
        let (w, h) = (rim.mould.0 * size, rim.mould.1 * size);
        // Full, and one more was to go in: it shakes its head.
        let shake = f.nudged.map_or(0.0, |at| {
            let u = now.saturating_duration_since(at).as_secs_f32() / NUDGE;
            frames(&[0.0, 0.25, 0.6, 1.0], &[0.0, -5.0, 4.0, 0.0], u)
        });
        let (gw, gh) = (rim.mould.0 * 1.56, rim.mould.1 * 1.92);
        let glow = el()
            .absolute(cx - gw / 2.0, cy - gh / 2.0)
            .w(gw)
            .h(gh)
            .radial_gradient(
                [0.5, 0.5],
                [gw / 2.0, gh / 2.0],
                [(0.0, to.alpha(0.52 * warm(0.12))), (1.0, to.alpha(0.0))],
            );
        let edge = warm(0.1);
        let mut mould = col()
            .key("fuse-mould")
            .absolute(cx - w / 2.0 + shake, cy - h / 2.0)
            .w(w)
            .h(h)
            .center()
            .radius(RADIUS_S)
            // The ring alone, as the web's `box-shadow` is outside the box.
            .border(2.0, to.alpha(edge))
            .box_shadow(Shadow {
                blur: 26.0,
                // It lies under the box too here, where a browser leaves
                // that out: so there is less of it.
                color: to.alpha(0.24 * edge),
                ..Shadow::default()
            });
        if words {
            let flicker = f
                .asking
                .filter(|_| !still)
                .map_or(0, |at| now.duration_since(at).as_millis() as usize / 180);
            let fire = match filled {
                0 => Fire::Embers,
                k if k * 2 > n => Fire::High,
                _ => Fire::Low,
            };
            let ink = match filled {
                _ if dark => th.on_media,
                0 => th.text_3,
                _ => th.text,
            };
            mould = mould
                .child(
                    // Lines of one length, one under the other: centred each by
                    // itself they would lose the spaces at their ends.
                    col().items_start().children(
                        fire.art(filled + flicker)
                            .lines()
                            .map(|l| {
                                text(l.to_owned())
                                    .font(TEXT_S.mono().lh(FS_S))
                                    .color(ink)
                                    .nowrap()
                            })
                            .collect::<Vec<_>>(),
                    ),
                )
                .child(
                    parts::small(
                        tp(
                            "cases.fuse.count",
                            &[("count", &filled.to_string()), ("n", &n.to_string())],
                        ),
                        match f.full() {
                            _ if dark => th.on_media,
                            true => th.text,
                            false => th.text_2,
                        },
                    )
                    .key("fuse-count"),
                );
        }
        el().absolute(0.0, 0.0)
            .w(cx * 2.0)
            .h(cy * 2.0)
            .child(glow)
            .child(mould)
    }

    /// The places round the mould: a hollow each, and the piece in it.
    fn fuse_pieces(
        &self,
        f: &Fuse,
        rim: &Rim,
        (cx, cy): (f32, f32),
        lean: f32,
        now: Instant,
    ) -> Vec<El> {
        let th = &self.th;
        let (w, h) = rim.tile;
        let choosing = f.choosing();
        let mut out = Vec::new();
        for (i, (slot, (x, y))) in f.slots.iter().zip(&rim.seats).enumerate() {
            if choosing {
                out.push(
                    el().absolute(cx + x - w / 2.0, cy + y - h / 2.0)
                        .w(w)
                        .h(h)
                        .radius(RADIUS_XS)
                        .fill(th.fill_hover.alpha(0.8)),
                );
            }
            // On its way still: the flight shows it.
            let Some(piece) = slot.as_ref().filter(|p| now >= p.lands) else {
                continue;
            };
            let since = now.duration_since(piece.lands).as_secs_f32();
            let calm = self.system_calm.get();
            let size = if calm {
                1.0
            } else {
                1.0 + 0.12 * (1.0 - (since / 0.16).clamp(0.0, 1.0))
            };
            // Ready: all of them lift a little, once.
            let lift = match f.ready {
                Some(at) if !calm && now >= at => {
                    let u = now.duration_since(at).as_secs_f32() / 0.42;
                    frames(&[0.0, 0.35, 1.0], &[0.0, 3.0, 0.0], u)
                }
                _ => 0.0,
            };
            let (tw, tall) = (w * size, h * size);
            // Round the picture, which is cut to its shape, and so would cut
            // off the ring of the keyboard's focus.
            let mut tile = el()
                .key(format!("fuse-piece-{i}"))
                .absolute(cx + x * lean - tw / 2.0, cy + y * lean - tall / 2.0 - lift)
                .w(tw)
                .h(tall)
                .radius(RADIUS_XS)
                .child(self.fuse_tile(&piece.look, tw, tall));
            if choosing {
                let look = &piece.look;
                let (finish, pattern) = look.facts();
                let said = tp(
                    "cases.item.said",
                    &[
                        ("tier", &tier_name(look.tier)),
                        ("finish", &finish_name(finish)),
                        ("pattern", &pattern.to_string()),
                        ("heat", &heat_of(look)),
                    ],
                );
                tile = tile
                    .reachable()
                    .focus_ring(2.0, 2.0, th.accent)
                    .focus_ring_radius(RADIUS_XS + 2.0)
                    .cursor(Cursor::Pointer)
                    .hover_group()
                    .named(tp("cases.fuse.takeOut", &[("item", &said)]))
                    .on_press_tx(move |c: &mut Client, tx| c.fuse_remove(i, tx));
            }
            out.push(tile);
        }
        out
    }

    /// What came of it, `t` seconds after it was struck ([`strike`]): the
    /// whole crucible lit in the new colour, once, and only fading from
    /// there; a flash, rings and sparks; then the picture makes room for what is said of it.
    fn fuse_made(&self, m: &Melt, t: f64, (width, height): (f32, f32), n: usize, from: u32) -> El {
        let th = &self.th;
        let made = &m.made;
        let rank = made.tier.min(skin::MAX_TIER);
        let r = rank as f32;
        let tint = colour(rank);
        let (pw, ph) = ((width - 2.0 * S4).min(300.0), 0.0);
        let ph = ph + (pw * 96.0 / 300.0).round();
        let words = 74.0;
        // Where it stands in the end, and where the drop was.
        let rest = (height - ph - S3 - words) / 2.0;
        let middle = (height - ph) / 2.0;
        let still = stand(rank, m.motion) as f32;
        let t = t as f32;
        let up = if m.motion {
            EASE.eval(((t - still) / 0.34).clamp(0.0, 1.0))
        } else {
            1.0
        };
        let y = middle + (rest - middle) * up;
        let x = (width - pw) / 2.0;
        let (cx, cy) = (width / 2.0, y + ph / 2.0);
        // What came of it is what lights the crucible from then on, and it
        // stands still: round the piece, on the ground under it and on the
        // walls (`.ember`). It is what the strike leaves.
        let glows = if m.motion { (t / 0.7).min(1.0) } else { 1.0 };
        let round = |at: [f32; 2], radius: [f32; 2], share: f32| {
            el().absolute(0.0, 0.0).w(width).h(height).radial_gradient(
                at,
                radius,
                [(0.0, tint.alpha(share * glows)), (1.0, tint.alpha(0.0))],
            )
        };
        let mut out = el()
            .w(width)
            .h(height)
            .child(round([0.5, 0.3], [0.64 * width, 0.66 * height], 0.32).key("fuse-ember"))
            .child(round([0.5, 1.0], [0.58 * width, 0.2 * height], 0.46).key("fuse-ground"))
            .child(
                el().key("fuse-walls")
                    .absolute(0.0, 0.0)
                    .w(width)
                    .h(height)
                    .radius(RADIUS_S)
                    .border(2.0, tint.alpha(0.34 * glows))
                    .box_shadow(Shadow {
                        blur: 38.0,
                        color: tint.alpha(0.26 * glows),
                        inset: true,
                        ..Shadow::default()
                    }),
            );
        if m.motion {
            let out_of = |long: f32, late: f32| ((t - late) / long).clamp(0.0, 1.0);
            let hard = strike(rank);
            let seen = if t < 0.07 {
                hard.light * t / 0.07
            } else {
                let u = out_of(hard.long - 0.07, 0.07);
                hard.light * (1.0 - Easing::cubic(0.2, 0.5, 0.4, 1.0).eval(u))
            };
            if seen > 0.0 {
                let lit = |k: f32, a: f32| {
                    mix(Srgb::rgb(0xffffff), Srgb::rgb(tint_of(rank)), k)
                        .colour()
                        .alpha(a * seen)
                };
                out = out.child(
                    el().key("fuse-lit")
                        .absolute(0.0, 0.0)
                        .w(width)
                        .h(height)
                        .radial_gradient(
                            [0.5, 0.5],
                            [width / 2.0, height / 2.0],
                            [
                                (0.0, lit(0.3, 1.0)),
                                (0.45, lit(0.0, 1.0)),
                                (1.0, lit(0.0, 0.78)),
                            ],
                        ),
                );
            }
            let u = out_of(0.52 + 0.13 * r, 0.0);
            if u < 1.0 {
                let k = Easing::cubic(0.1, 0.7, 0.3, 1.0).eval(u);
                let size = 0.9 + (1.7 + 1.1 * r) * k;
                let (w, h) = (pw * size, ph * size);
                out = out.child(
                    el().key("fuse-flash")
                        .absolute(cx - w / 2.0, cy - h / 2.0)
                        .w(w)
                        .h(h)
                        .radial_gradient(
                            [0.5, 0.5],
                            [w / 2.0, h / 2.0],
                            [
                                (0.0, th.on_media.alpha(1.0 - k)),
                                (0.32, tint.alpha(1.0 - k)),
                                (0.6, tint.alpha(0.4 * (1.0 - k))),
                                (1.0, tint.alpha(0.0)),
                            ],
                        ),
                );
            }
            for ring in 0..hard.rings {
                let i = ring as f32;
                let u = out_of(0.82 + 0.12 * i, 0.13 * i);
                if u <= 0.0 || u >= 1.0 {
                    continue;
                }
                let k = Easing::cubic(0.1, 0.6, 0.3, 1.0).eval(u);
                // The first has the size of the mould: that is what bursts.
                let size = 0.75 + (1.35 + 0.2 * i) * k;
                let (w, h) = (pw * size, ph * size);
                let seen = 1.0 - ((k - 0.3) / 0.7).clamp(0.0, 1.0);
                out = out.child(
                    el().key(format!("fuse-ring-{ring}"))
                        .absolute(cx - w / 2.0, cy - h / 2.0)
                        .w(w)
                        .h(h)
                        .radius(RADIUS_S * size.max(1.0))
                        .border(4.0, tint.alpha(seen))
                        .box_shadow(Shadow {
                            blur: 30.0,
                            // Under the box too, where a browser leaves it
                            // out: so there is less of it.
                            color: tint.alpha(0.35 * seen),
                            ..Shadow::default()
                        }),
                );
            }
            // Sparks, that fly out from behind the picture.
            let scale = pw / 300.0;
            let mut flying = Shape::new();
            for i in 0..hard.sparks {
                let (angle, near, far, long, slow) = spark(i, hard.sparks);
                let u = out_of((0.76 + 0.13 * r) * slow, 0.0);
                if u >= 1.0 {
                    continue;
                }
                let k = Easing::cubic(0.12, 0.6, 0.35, 1.0).eval(u);
                let from = (near + (far - near) * k) * scale;
                let long = 44.0 * long * (0.6 - 0.3 * k);
                let seen = 1.0 - ((k - 0.5) / 0.5).clamp(0.0, 1.0);
                let point = |way: f32| [cx + angle.cos() * way, cy + angle.sin() * way];
                flying = flying
                    .line(
                        point(from),
                        point(from + long),
                        4.0,
                        LineCap::Round,
                        tint.alpha(0.8 * seen),
                    )
                    .line(
                        point(from + 0.55 * long),
                        point(from + long),
                        3.0,
                        LineCap::Round,
                        th.on_media.alpha(seen),
                    );
            }
            if !flying.is_empty() {
                out = out.child(
                    el().key("fuse-sparks")
                        .absolute(0.0, 0.0)
                        .w(width)
                        .h(height)
                        .shape(flying),
                );
            }
        }
        let ink = th.on_media;
        let prize = self.prize_view(made, f64::from(t), m.motion, &m.sparks, (pw, ph), ink);
        // Each part by its name: they come and go, and what stays is not to be
        // taken for what stood there before it.
        out = out.child(
            el().key("fuse-prize")
                .absolute(x, y)
                .w(pw)
                .h(ph)
                .child(prize),
        );
        if m.motion && t < 0.32 {
            // The drop itself, for the moment in which it is struck.
            let u = t / 0.32;
            let size = frames(&[0.0, 0.3, 1.0], &[0.5, 1.4, 2.4], u);
            let seen = frames(&[0.0, 0.3, 1.0], &[1.0, 0.9, 0.0], u);
            out = out.child(drop_of(th.on_media, 0.22, (cx, cy), size, seen).key("fuse-flare"));
        }
        let (finish, pattern) = made.facts();
        let said = |words: String| parts::hint(words, th).color(ink.alpha(0.86));
        let about = col()
            .key("fuse-about")
            .absolute(S4, rest + ph + S3)
            .w(width - 2.0 * S4)
            .h(words)
            .center()
            .opacity(up)
            // What the piece shines on is dimmed where something is written.
            .radial_gradient(
                [0.5, 0.5],
                [150.0, words / 2.0 + 6.0],
                [
                    (0.0, rgb(NIGHT).alpha(0.62)),
                    (0.55, rgb(NIGHT).alpha(0.62)),
                    (1.0, rgb(NIGHT).alpha(0.0)),
                ],
            )
            .child(
                row()
                    .key("fuse-tier")
                    .center_y()
                    .gap(S2)
                    .child(parts::swatch(Some(tint), true, th))
                    .child(text(tier_name(rank)).font(TEXT_L).color(ink)),
            )
            .child(said(tp(
                "cases.item.about",
                &[
                    ("finish", &finish_name(finish)),
                    ("pattern", &pattern.to_string()),
                    ("heat", &heat_of(made)),
                ],
            )))
            .child(said(tp(
                "cases.fuse.made",
                &[("count", &n.to_string()), ("tier", &tier_name(from))],
            )));
        let seen = if m.motion {
            1.0
        } else {
            (t / FADE_IN as f32).clamp(0.0, 1.0)
        };
        out.child(about).key("fuse-won").opacity(seen)
    }

    /// The crucible with what belongs to it: the tiers to choose from, what
    /// comes of what, and the buttons.
    pub(super) fn fuse_stage(&self, key: &str, f: &Fuse, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let now = Instant::now();
        let n = f.slots.len();
        let on = self.server(key).is_some_and(|s| s.has("cases"));
        let counts = match &f.frozen {
            Some(items) => {
                let held = Held {
                    items: items.clone(),
                    worn: self.held(key).and_then(|h| h.worn.clone()),
                    ..Held::default()
                };
                (0..skin::MAX_TIER)
                    .map(|tier| (tier, held.fusable(tier).count()))
                    .collect()
            }
            None => self.fuse_counts(key),
        };
        let width = cx
            .layout_size("fuse-bowl")
            .map_or(588.0, |size| size[0])
            .max(1.0);
        let stage = col()
            .key("fuse-stage")
            .label(t("cases.fuse.do"))
            .w_full()
            .gap(S3)
            .child(
                // What came of it shines a little on the page as well, so that
                // the dark is the inside of something. Round the crucible,
                // which is cut to its shape. Downwards, as on the web.
                el().w_full()
                    .radius(RADIUS_S)
                    .box_shadow(Shadow {
                        y: 10.0,
                        blur: 24.0,
                        spread: -4.0,
                        color: colour(f.melt.as_ref().map_or(0, |m| m.made.tier))
                            .alpha(0.5 * f.shines(now)),
                        ..Shadow::default()
                    })
                    .motion(Spring::NONE)
                    .child(self.fuse_bowl(f, now, width)),
            );
        let revealed = f.melt.as_ref().filter(|m| m.told(now));
        let mut foot = row()
            .key("fuse-foot")
            .w_full()
            .center_y()
            .gap(S3)
            .flex_wrap();
        // As a button that cannot be pressed now looks everywhere here.
        let off = |b: El, ground: Color| {
            b.disabled(true)
                .opacity(0.5)
                .hover_fill(ground)
                .cursor(Cursor::Default)
        };
        if let Some(m) = revealed {
            let held = self.held(key);
            if held.is_some_and(|h| h.worn.as_deref() == Some(m.id.as_str())) {
                foot = foot.child(parts::hint(t("cases.onCard"), th).key("fuse-worn"));
            } else if held.is_some_and(|h| h.item(&m.id).is_some()) {
                let (k, id) = (key.to_owned(), m.id.clone());
                foot = foot.child(
                    parts::btn("fuse-wear", t("cases.wear"), Kind::Primary, th).on_press(
                        move |c: &mut Client| {
                            if c.fuse_settled() {
                                c.wear(&k, Some(id.clone()));
                            }
                        },
                    ),
                );
            }
            if on && counts.iter().any(|(_, have)| *have >= n) {
                foot = foot.child(
                    parts::btn("fuse-more", t("cases.fuse.more"), Kind::Plain, th).on_press_tx(
                        |c: &mut Client, tx| {
                            if c.fuse_settled() {
                                c.fuse_start(None, tx);
                            }
                        },
                    ),
                );
            }
            foot = foot.child(
                parts::btn("fuse-done", t("common.done"), Kind::Quiet, th).on_press_tx(
                    |c: &mut Client, tx| {
                        tx.instant();
                        if !c.fuse_settled() {
                            return;
                        }
                        c.fuse_leave(tx);
                    },
                ),
            );
        }

        // The tiers and what comes of what stay as they are when what came of
        // it is there, so that nothing under the crucible moves; a tier is
        // the way to the next.
        let choosing = f.choosing();
        let mut under = col().w_full().gap(S3);
        under = under.child(
            parts::seg(th)
                .key("fuse-tiers")
                .role("radiogroup")
                .label(t("cases.fuse.tiers"))
                .children(counts.iter().map(|(tier, have)| {
                    let (tier, have) = (*tier, *have);
                    let chosen = tier == f.rank;
                    let can = have >= n && (choosing || revealed.is_some() && on);
                    let name =
                        parts::small(tier_name(tier), if chosen { th.text } else { th.text_2 });
                    let option = row()
                        .key(format!("fuse-tier-{tier}"))
                        .role("radio")
                        .checked(chosen)
                        .label(tp(
                            "cases.fuse.tierSaid",
                            &[("tier", &tier_name(tier)), ("count", &have.to_string())],
                        ))
                        .grow(1.0)
                        .min_w(0.0)
                        .h(H_ICON)
                        .center()
                        .gap(S1)
                        .radius(RADIUS_XS)
                        .child(parts::swatch(Some(colour(tier)), true, th))
                        .child(name)
                        .child(parts::small(have.to_string(), th.text_3));
                    let option = if chosen {
                        option.fill(th.surface)
                    } else {
                        option
                    };
                    if can {
                        option
                            .focusable(true)
                            .press_on_return()
                            .cursor(Cursor::Pointer)
                            .on_press_tx(move |c: &mut Client, tx| {
                                let Some(f) = c.collection().and_then(|d| d.fuse.as_ref()) else {
                                    return;
                                };
                                if f.melt.is_some() {
                                    if c.fuse_settled() {
                                        c.fuse_start(Some(tier), tx);
                                    }
                                } else if f.rank != tier && c.fuse_settled() {
                                    c.fuse_tier(tier, tx);
                                }
                            })
                    } else {
                        option
                            .disabled(true)
                            .opacity(if chosen { 1.0 } else { 0.55 })
                    }
                })),
        );
        let part = |count: usize, tier: u32| {
            row()
                .center_y()
                .gap(S2)
                .child(parts::swatch(Some(colour(tier)), true, th))
                .child(parts::small(pieces(count, tier), th.text).nowrap())
        };
        let recipe = row()
            .key("fuse-recipe")
            // Done, it says what is no more: it goes, and its place stays.
            .opacity(if revealed.is_some() {
                0.0
            } else {
                f.around(now)
            })
            .center_y()
            .flex_wrap()
            .gap(S2)
            .child(part(n, f.rank))
            .child(parts::small(t("cases.fuse.become"), th.text_2))
            .child(part(1, f.rank + 1))
            .child(parts::small(t("cases.fuse.final"), th.text_2));
        under = under.child(if revealed.is_some() {
            recipe.a11y_hidden()
        } else {
            recipe
        });
        let have = counts
            .iter()
            .find(|(tier, _)| *tier == f.rank)
            .map_or(0, |(_, have)| *have);
        if choosing {
            let go = parts::btn("fuse-do", t("cases.fuse.do"), Kind::Primary, th);
            foot = foot.child(if f.full() && on {
                go.on_press_tx(|c: &mut Client, tx| {
                    if c.fuse_settled() {
                        c.fuse_ask(tx);
                    }
                })
            } else {
                off(go, th.accent)
            });
            let fill = parts::btn("fuse-fill", t("cases.fuse.fill"), Kind::Plain, th);
            foot = foot.child(if f.full() || have <= f.filled() {
                off(fill, th.fill)
            } else {
                fill.on_press(|c: &mut Client| {
                    if c.fuse_settled() {
                        c.fuse_fill();
                    }
                })
            });
            foot = foot.child(
                parts::btn("fuse-cancel", t("common.cancel"), Kind::Quiet, th).on_press_tx(
                    |c: &mut Client, tx| {
                        tx.instant();
                        if c.fuse_settled() {
                            c.fuse_leave(tx);
                        }
                    },
                ),
            );
        } else if revealed.is_none() {
            let words = t(if f.asking.is_some() {
                "cases.fuse.asking"
            } else {
                "cases.fuse.skip"
            });
            foot = foot.child(
                parts::btn("fuse-skip", words, Kind::Plain, th)
                    .aria_disabled(f.asking.is_some())
                    .on_press_tx(|c: &mut Client, tx| c.fuse_skip(tx)),
            );
        }
        under = under.child(foot.opacity(f.around(now)));
        if let Some(why) = f.refusal {
            under = under.child(parts::error_text(t(why), th).key("fuse-refused"));
        } else if choosing && !on {
            under = under.child(parts::error_text(t("cases.refused.off"), th).key("fuse-off"));
        } else if choosing && have < n {
            under = under.child(parts::hint(self.fuse_too_few(key), th).key("fuse-few"));
        }
        stage.child(under)
    }
}

/// "10 × Grey".
fn pieces(count: usize, tier: u32) -> String {
    tp(
        "cases.fuse.pieces",
        &[("count", &count.to_string()), ("tier", &tier_name(tier))],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same as `client/scripts/look.check.mjs` holds the web client to:
    /// inside the crucible at every width, none on another, none on the
    /// mould; and all of them end in the middle.
    #[test]
    fn the_pieces_lie_round_the_mould_and_end_in_it() {
        for width in [250.0f32, 280.0, 312.0, 420.0, 548.0, 588.0, 700.0] {
            for n in [2usize, 5, 10, 20] {
                let r = Rim::new(width, n);
                assert_eq!(r.seats.len(), n);
                let apart = |a: (f32, f32), b: (f32, f32), w: f32, h: f32| {
                    (a.0 - b.0).abs() >= w || (a.1 - b.1).abs() >= h
                };
                for (i, seat) in r.seats.iter().enumerate() {
                    assert!(
                        seat.0.abs() + r.tile.0 / 2.0 <= width / 2.0
                            && seat.1.abs() + r.tile.1 / 2.0 <= r.height / 2.0,
                        "{width} {n} {i}"
                    );
                    if n <= 10 {
                        for other in &r.seats[i + 1..] {
                            assert!(apart(*seat, *other, r.tile.0, r.tile.1), "{width} {n} {i}");
                        }
                    }
                    if n <= 10 && width >= 280.0 {
                        let (w, h) = ((r.tile.0 + r.mould.0) / 2.0, (r.tile.1 + r.mould.1) / 2.0);
                        assert!(apart(*seat, (0.0, 0.0), w, h), "{width} {n} {i}");
                    }
                    let (x, y) = r.drawn(*seat, 0.0, 1.0);
                    assert!((x - seat.0).abs() < 1e-3 && (y - seat.1).abs() < 1e-3);
                    let (x, y) = r.drawn(*seat, 1.0, 0.87);
                    assert!(x.abs() < 1e-3 && y.abs() < 1e-3);
                }
            }
        }
        // Widths and counts that cannot be are laid out all the same.
        for width in [f32::NAN, f32::INFINITY, -5.0, 0.0] {
            assert!(Rim::new(width, 0).height.is_finite());
            assert!(Rim::new(width, 10).seats.iter().all(|s| s.0.is_finite()));
        }
    }

    #[test]
    fn what_is_fused_ends_and_stands_still() {
        let start = Instant::now();
        for tier in 1..=skin::MAX_TIER {
            let m = Melt {
                start,
                motion: true,
                made: Look::of_item(tier, 7, 500).unwrap(),
                id: "new".into(),
                from: 0.9,
                reveal: melt(tier) + hush(tier),
                told: melt(tier) + hush(tier) + stand(tier, true),
                sparks: sparks(tier, &mut unbox::dice("fuse")),
                shown: false,
            };
            let at = |s: f64| start + Duration::from_secs_f64(s);
            assert!(matches!(m.phase(start), Phase::Melting(_)));
            assert!(matches!(m.phase(at(melt(tier) + 0.05)), Phase::Hush(_)));
            assert!(matches!(m.phase(at(m.reveal + 0.01)), Phase::Reveal(_)));
            // It is seen in the crucible before anything round it speaks of
            // it, and that is while it still moves; the one is gone when the
            // other takes its room.
            assert_eq!(m.around(at(m.reveal)), 1.0);
            assert!(m.around(at(m.told - 0.001)) < 0.02);
            assert!(m.around(at(m.told + 0.001)) < 0.02);
            assert_eq!(m.around(at(m.told + TURN_IN + 0.01)), 1.0);
            assert!(!m.told(at(m.reveal + 0.5)));
            assert!(m.told(at(m.reveal + 1.0)) && m.moving(at(m.told)));
            assert!(m.moving(at(m.reveal + 0.3)));
            // Two to four seconds in all, longer the rarer, and then still.
            let whole = m.reveal + m.settles();
            assert!((2.0..5.5).contains(&whole), "{tier}: {whole}");
            assert!(!m.moving(at(whole + 0.01)));
            let calm = Melt {
                motion: false,
                reveal: FADE_OUT,
                told: FADE_OUT + stand(tier, false),
                sparks: Vec::new(),
                ..m
            };
            assert!(matches!(calm.phase(at(0.3)), Phase::Reveal(_)));
            assert!(calm.told(at(0.6)));
            assert!(!calm.moving(at(FADE_OUT + calm.settles() + 0.01)));
            assert!(calm.settles() < 0.7);
        }
    }

    /// Every tier is struck with all there is, each harder than the one
    /// before it, and brightens once; a drop is where the web client's is
    /// (`client/scripts/look.check.mjs`).
    #[test]
    fn it_is_struck_harder_the_rarer_and_melts_as_the_web_client_s() {
        let all = [1, 2, 3, 4].map(strike);
        for (k, s) in all.iter().enumerate() {
            assert!((0.6..=1.0).contains(&s.light) && s.rings == k as u32 + 1 && s.sparks >= 16);
            if k > 0 {
                let before = all[k - 1];
                assert!(s.light > before.light && s.long > before.long && s.sparks > before.sparks);
            }
            for i in 0..s.sparks {
                let (_, near, far, _, slow) = spark(i, s.sparks);
                assert!(far > near + 40.0 && (0.6..=1.0).contains(&slow));
            }
        }
        assert_eq!((strike(0), strike(9)), (all[0], all[3]));
        let rim = Rim::new(548.0, 10);
        let d = rim.drop(3, 10, 1, 0.5, 0.87);
        for (is, web) in [
            (d.at.0, 54.674),
            (d.at.1, 67.905),
            (d.size, 0.798),
            (d.seen, 0.949),
            (d.tail, 0.847),
        ] {
            assert!((is - web).abs() < 0.002, "{is} {web}");
        }
        for i in 0..10 {
            for c in 0..3 {
                let (from, to) = (rim.drop(i, 10, c, 0.0, 0.87), rim.drop(i, 10, c, 1.0, 0.87));
                assert!(from.seen == 0.0 && from.tail < 0.001 && to.tail < 0.001);
                assert!(to.at.0.hypot(to.at.1) < 13.01);
            }
        }
    }

    /// The light goes out when the server is asked, and comes back when it
    /// refuses; with less motion it is dark only once what came of it is there.
    #[test]
    fn it_burns_in_the_dark() {
        let start = Instant::now();
        let at = |s: f32| start + Duration::from_secs_f32(s);
        let mut f = Fuse::new(0, 10);
        assert_eq!(f.night(start), 0.0);
        f.dark = Some(start);
        assert!(f.night(at(0.1)) > 0.0 && f.night(at(DIM)) == 1.0);
        (f.dark, f.light) = (None, Some((at(1.0), 1.0)));
        assert!(f.night(at(1.1)) < 1.0 && f.moving(at(1.1)));
        assert!(f.night(at(1.0 + DIM)) == 0.0 && !f.moving(at(1.1 + DIM)));
    }

    #[test]
    fn the_glow_grows_with_every_piece() {
        assert!((heat(0, 10, 0.1) - 0.1).abs() < 1e-6);
        assert!((heat(10, 10, 0.1) - 1.0).abs() < 1e-6);
        assert!((0..10).all(|n| heat(n, 10, 0.1) < heat(n + 1, 10, 0.1)));
        assert!(heat(0, 0, 0.1).is_finite());
    }
}
