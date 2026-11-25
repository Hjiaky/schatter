//! The table: sixteen balls, six pockets, their cushions, all in integers.
//!
//! Lengths are in 1/1024 µm, velocities in those per millisecond. Time
//! goes in steps of one millisecond, each cut into as many sub-steps as it
//! takes for no ball to move more than 2 mm in one, so that nothing passes
//! through a ball (57 mm) or a cushion. Within a sub-step balls move, then
//! every pair of balls is resolved in a fixed order (0–1, 0–2, … 14–15),
//! then cushions and pockets ball by ball; the cloth once per step. The
//! same table and the same shot give the same table on every machine.
//!
//! A ball slides and rolls. Beside its velocity it has a roll: how fast
//! its spin about the two level axes would carry it, were it rolling
//! without sliding (R·ω, turned a quarter). Where the two differ the ball
//! slides, and the cloth pulls them together, the velocity by its friction
//! and the roll by 5/2 of it the other way (a solid sphere); once they are
//! the same the ball rolls, and only the cloth's small resistance slows
//! it. Two balls meeting change each other's velocity and leave the roll:
//! so a rolling cue ball follows the ball it hit, one struck low comes
//! back, and one that still slides stops dead. Spin about the upright
//! axis (side) is not kept.

use crate::fixed::{cos_sin, isqrt};

/// Parts of a micrometre.
pub const UM: i64 = 1024;
pub const MM: i64 = 1000 * UM;
/// The cloth inside the cushions: an 8-foot table, 2240 × 1120 mm.
pub const W: i64 = 2240 * MM;
pub const H: i64 = 1120 * MM;
/// A ball's radius: 57.15 mm balls.
pub const R: i64 = 28_575 * UM;
/// The fastest a cue ball is struck: 9 m/s, in units per millisecond.
pub const MAX_SPEED: i64 = 9 * MM;
/// What the cloth takes off a sliding ball each millisecond: 0.2 g, or
/// 1.96 m/s² (1 m/s² is 1024 units per millisecond, per millisecond).
pub const SLIDE: i64 = 2009;
/// And off a rolling one: 0.22 m/s², a slow cloth. A table at a club
/// has half of it; here two people wait for every ball to stop.
pub const ROLL: i64 = 225;
/// The roll a cue ball struck as high as a cue can strike it has, as a
/// part of its speed: 5/2 of the tip's height over the radius, the
/// height at most half the radius. The same low, the other way.
pub const SPIN_FULL: (i64, i64) = (5, 4);
/// No ball moves further than this in one sub-step.
const SUB: i64 = 2 * MM;
const MAX_SUBSTEPS: i64 = 8;
/// What of the speed along the line of centres is kept between two balls,
/// as (1 + e) / 2 with e = 0.94.
const BALL_KEEP: (i128, i128) = (97, 100);
/// What a cushion gives back of the speed into it, what it keeps of the
/// speed and the roll along it, and the roll a ball leaves it with, as a
/// part of its speed away: all of it (the cushion's nose is above the
/// ball's middle, and turns it over as it sends it back).
pub const RAIL_BACK: (i64, i64) = (3, 4);
pub const RAIL_ALONG: (i64, i64) = (19, 20);
const RAIL_ROLL: (i64, i64) = (1, 1);
/// The point of a cushion at a pocket gives back less.
const JAW_BACK: (i64, i64) = (1, 2);
/// Where the cushion has a gap for a pocket: centres closer than this to a
/// corner, or to the middle of a long side, meet no cushion. Between the
/// points of the cushions a corner pocket is 134 mm wide, a middle one
/// 144 mm: wide ones.
pub const MOUTH_CORNER: i64 = 95 * MM;
pub const MOUTH_MIDDLE: i64 = 72 * MM;
/// A ball drops when its centre is over the hole: a circle a little
/// outside the corner, and one behind the line of the long cushion, so
/// that a ball running along that cushion passes the middle pocket.
pub const CORNER_OUT: i64 = 8 * MM;
pub const CORNER_CATCH: i64 = 64 * MM;
pub const MIDDLE_OUT: i64 = 26 * MM;
pub const MIDDLE_CATCH: i64 = 50 * MM;
/// No pocket catches a centre further than this from every cushion.
const POCKET_REACH: i64 = 60 * MM;

/// 1.0 for the parts of a direction.
const ONE: i64 = 1 << 30;

/// Where pockets are, and how close a centre must come to drop.
pub const POCKETS: [(i64, i64, i64); 6] = [
    (-CORNER_OUT, -CORNER_OUT, CORNER_CATCH),
    (W / 2, -MIDDLE_OUT, MIDDLE_CATCH),
    (W + CORNER_OUT, -CORNER_OUT, CORNER_CATCH),
    (-CORNER_OUT, H + CORNER_OUT, CORNER_CATCH),
    (W / 2, H + MIDDLE_OUT, MIDDLE_CATCH),
    (W + CORNER_OUT, H + CORNER_OUT, CORNER_CATCH),
];

/// Where the cushions end at the pockets: twelve points a ball can meet.
pub const JAWS: [(i64, i64); 12] = [
    (MOUTH_CORNER, 0),
    (W / 2 - MOUTH_MIDDLE, 0),
    (W / 2 + MOUTH_MIDDLE, 0),
    (W - MOUTH_CORNER, 0),
    (MOUTH_CORNER, H),
    (W / 2 - MOUTH_MIDDLE, H),
    (W / 2 + MOUTH_MIDDLE, H),
    (W - MOUTH_CORNER, H),
    (0, MOUTH_CORNER),
    (0, H - MOUTH_CORNER),
    (W, MOUTH_CORNER),
    (W, H - MOUTH_CORNER),
];

/// The cue ball's place at the start, and when it comes back after a
/// scratch.
pub const HEAD_SPOT: (i64, i64) = (W / 4, H / 2);
pub const FOOT_SPOT: (i64, i64) = (3 * W / 4, H / 2);

pub const BALLS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ball {
    pub x: i64,
    pub y: i64,
    pub vx: i64,
    pub vy: i64,
    /// The roll: the velocity its spin would roll it at.
    pub sx: i64,
    pub sy: i64,
    pub on: bool,
}

impl Ball {
    pub const OFF: Ball = Ball {
        x: 0,
        y: 0,
        vx: 0,
        vy: 0,
        sx: 0,
        sy: 0,
        on: false,
    };

    /// A ball at rest at a place.
    pub const fn at(x: i64, y: i64) -> Ball {
        Ball {
            x,
            y,
            on: true,
            ..Ball::OFF
        }
    }

    pub fn moving(&self) -> bool {
        self.on && (self.vx != 0 || self.vy != 0 || self.sx != 0 || self.sy != 0)
    }

    /// A millisecond of cloth.
    fn rub(&mut self) {
        let (ux, uy) = (self.vx - self.sx, self.vy - self.sy);
        if ux != 0 || uy != 0 {
            // Sliding: the cloth takes SLIDE off the velocity and gives
            // 5/2 of it to the roll, 7/2 off the difference in all.
            let u = (isqrt((ux * ux + uy * uy) as u64) as i64).max(1);
            if 2 * u <= 7 * SLIDE {
                // They meet within this millisecond: it rolls from here.
                self.vx = (5 * self.vx + 2 * self.sx) / 7;
                self.vy = (5 * self.vy + 2 * self.sy) / 7;
            } else {
                let (ax, ay) = (SLIDE * ux / u, SLIDE * uy / u);
                self.vx -= ax;
                self.vy -= ay;
                self.sx += 5 * ax / 2;
                self.sy += 5 * ay / 2;
                return;
            }
        } else {
            let speed = isqrt((self.vx * self.vx + self.vy * self.vy) as u64) as i64;
            if speed <= ROLL {
                self.vx = 0;
                self.vy = 0;
            } else {
                self.vx = self.vx * (speed - ROLL) / speed;
                self.vy = self.vy * (speed - ROLL) / speed;
            }
        }
        self.sx = self.vx;
        self.sy = self.vy;
    }

    /// Off something whose face looks along (`nx`, `ny`), a direction of
    /// length 2^30: what it had of speed into it comes back as `back` of
    /// it. How fast it went in; 0 if it was not going in.
    fn bounce(&mut self, nx: i64, ny: i64, back: (i64, i64)) -> i64 {
        let into = (self.vx * nx + self.vy * ny) >> 30;
        if into >= 0 {
            return 0;
        }
        let spin = (self.sx * nx + self.sy * ny) >> 30;
        let along =
            |v: i64, part: i64, n: i64| (v - ((part * n) >> 30)) * RAIL_ALONG.0 / RAIL_ALONG.1;
        let out = -into * back.0 / back.1;
        let roll = out * RAIL_ROLL.0 / RAIL_ROLL.1;
        self.vx = along(self.vx, into, nx) + ((out * nx) >> 30);
        self.vy = along(self.vy, into, ny) + ((out * ny) >> 30);
        self.sx = along(self.sx, spin, nx) + ((roll * nx) >> 30);
        self.sy = along(self.sy, spin, ny) + ((roll * ny) >> 30);
        -into
    }
}

/// What happened during a shot, for the rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Events {
    /// The first ball the cue ball touched.
    pub first_hit: Option<u8>,
    /// Balls that dropped, in the order they did.
    pub potted: [u8; BALLS],
    pub n_potted: u8,
    /// Times any ball met a cushion.
    pub rails: u16,
}

impl Events {
    pub const NONE: Events = Events {
        first_hit: None,
        potted: [0; BALLS],
        n_potted: 0,
        rails: 0,
    };

    pub fn potted(&self) -> &[u8] {
        &self.potted[..usize::from(self.n_potted).min(BALLS)]
    }

    pub fn was_potted(&self, ball: u8) -> bool {
        self.potted().contains(&ball)
    }
}

/// How hard things met since the noise was last taken, for the sounds:
/// the fastest meeting of each kind, in units per millisecond. Nothing on
/// the table depends on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Noise {
    /// Two balls coming together, along the line of their centres.
    pub ball: i64,
    /// A ball into a cushion.
    pub cushion: i64,
    /// A ball as it dropped into a pocket.
    pub pocket: i64,
}

impl Noise {
    pub const NONE: Noise = Noise {
        ball: 0,
        cushion: 0,
        pocket: 0,
    };

    /// What was heard since the last time, and silence from now.
    pub fn take(&mut self) -> Noise {
        core::mem::replace(self, Noise::NONE)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Table {
    pub balls: [Ball; BALLS],
    pub events: Events,
    /// Milliseconds since the shot.
    pub time: u32,
    pub noise: Noise,
    /// Where each ball was when it last dropped, for drawing it go down.
    /// Like the noise, nothing on the table depends on it.
    pub sunk: [(i64, i64); BALLS],
}

/// The rack: rows from the apex at the foot spot away from the cue ball.
/// The eight in the middle, a solid and a stripe in the back corners.
const RACK: [&[u8]; 5] = [
    &[1],
    &[10, 2],
    &[3, 8, 11],
    &[12, 4, 13, 5],
    &[6, 14, 7, 15, 9],
];

impl Table {
    pub const EMPTY: Table = Table {
        balls: [Ball::OFF; BALLS],
        events: Events::NONE,
        time: 0,
        noise: Noise::NONE,
        sunk: [(0, 0); BALLS],
    };

    pub fn racked() -> Table {
        let mut table = Table::EMPTY;
        // A hair apart, so that the rack does not start pressed together.
        let r = R + 50 * UM;
        let row_step = isqrt((3 * r * r) as u64) as i64;
        for (k, row) in RACK.iter().enumerate() {
            let k = k as i64;
            for (i, ball) in row.iter().enumerate() {
                let i = i as i64;
                table.balls[usize::from(*ball)] =
                    Ball::at(FOOT_SPOT.0 + k * row_step, FOOT_SPOT.1 + (2 * i - k) * r);
            }
        }
        table.balls[0] = Ball::at(HEAD_SPOT.0, HEAD_SPOT.1);
        table
    }

    pub fn settled(&self) -> bool {
        !self.balls.iter().any(Ball::moving)
    }

    /// How fast the cue ball leaves a strike of `power` (0 to 1000): the
    /// lower half of the power is the lower third of the speed, where a
    /// little more or less matters most.
    pub fn speed_of(power: u16) -> i64 {
        let power = i64::from(power.min(1000));
        MAX_SPEED * power * (power + 500) / 1_500_000
    }

    /// Strikes the cue ball: `angle` a part of a turn (2^16 a full one),
    /// `power` from 0 to 1000, `spin` from -1000 (as low as a cue can
    /// strike it: it comes back) to 1000 (as high: it follows), 0 the
    /// middle.
    pub fn strike(&mut self, angle: u16, power: u16, spin: i16) {
        let (c, s) = cos_sin(u32::from(angle) << 16);
        let speed = Table::speed_of(power);
        let spin = i64::from(spin.clamp(-1000, 1000));
        let cue = &mut self.balls[0];
        cue.vx = (speed * c) >> 30;
        cue.vy = (speed * s) >> 30;
        cue.sx = cue.vx * spin * SPIN_FULL.0 / (1000 * SPIN_FULL.1);
        cue.sy = cue.vy * spin * SPIN_FULL.0 / (1000 * SPIN_FULL.1);
        self.events = Events::NONE;
        self.time = 0;
    }

    /// Ten times the kinetic energy, of moving and of turning (a solid
    /// sphere's turning is 2/5 of its roll squared), in units of mass and
    /// of velocity squared.
    pub fn energy(&self) -> i64 {
        self.balls
            .iter()
            .filter(|b| b.on)
            .map(|b| 5 * (b.vx * b.vx + b.vy * b.vy) + 2 * (b.sx * b.sx + b.sy * b.sy))
            .sum()
    }

    /// One millisecond.
    pub fn step(&mut self) {
        let fastest = self
            .balls
            .iter()
            .filter(|b| b.on)
            .map(|b| b.vx.abs().max(b.vy.abs()))
            .max()
            .unwrap_or(0);
        let n = ((fastest + SUB - 1) / SUB).clamp(1, MAX_SUBSTEPS);
        for k in 0..n {
            for ball in self.balls.iter_mut().filter(|b| b.on) {
                // Exactly v over the whole step, however it is cut.
                ball.x += ball.vx * (k + 1) / n - ball.vx * k / n;
                ball.y += ball.vy * (k + 1) / n - ball.vy * k / n;
            }
            self.collide_all();
            for i in 0..BALLS {
                self.cushion(i);
                self.pocket(i);
            }
        }
        for ball in self.balls.iter_mut().filter(|b| b.moving()) {
            ball.rub();
        }
        self.time = self.time.saturating_add(1);
    }

    /// Every pair that may touch, in a fixed order (0–1, 0–2, … 14–15).
    fn collide_all(&mut self) {
        // Which balls are on and which move, as bits: the test of a pair
        // that cannot touch is then a few instructions.
        let mut on = 0u32;
        let mut moving = 0u32;
        for (k, b) in self.balls.iter().enumerate() {
            on |= u32::from(b.on) << k;
            moving |= u32::from(b.moving()) << k;
        }
        for i in 0..BALLS {
            if on & (1 << i) == 0 {
                continue;
            }
            for j in i + 1..BALLS {
                // Two balls at rest stay at rest: they never touch (a ball
                // is only put back where it touches none).
                if on & (1 << j) == 0 || moving & ((1 << i) | (1 << j)) == 0 {
                    continue;
                }
                let (a, b) = (&self.balls[i], &self.balls[j]);
                let (dx, dy) = (b.x - a.x, b.y - a.y);
                if dx.abs() >= 2 * R || dy.abs() >= 2 * R || dx * dx + dy * dy >= 4 * R * R {
                    continue;
                }
                self.collide(i, j);
                moving |= u32::from(self.balls[i].moving()) << i;
                moving |= u32::from(self.balls[j].moving()) << j;
            }
        }
    }

    /// Two balls that touch or overlap: they push each other and part.
    #[inline(never)]
    fn collide(&mut self, i: usize, j: usize) {
        let (a, b) = (&self.balls[i], &self.balls[j]);
        let (mut dx, mut dy) = (b.x - a.x, b.y - a.y);
        let (rvx, rvy) = (b.vx - a.vx, b.vy - a.vy);
        let mut d2 = dx * dx + dy * dy;
        if d2 == 0 {
            // One on top of the other: part them along x.
            (dx, dy, d2) = (1, 0, 1);
        }
        let d = (isqrt(d2 as u64) as i64).max(1);
        if i == 0 && self.events.first_hit.is_none() {
            self.events.first_hit = Some(j as u8);
        }
        // Speed along the line of centres; only balls coming together push.
        let dot = i128::from(rvx) * i128::from(dx) + i128::from(rvy) * i128::from(dy);
        if dot < 0 {
            let speed = (-dot / i128::from(d)) as i64;
            self.noise.ball = self.noise.ball.max(speed);
            let den = BALL_KEEP.1 * i128::from(d2);
            let kx = (dot * i128::from(dx) * BALL_KEEP.0 / den) as i64;
            let ky = (dot * i128::from(dy) * BALL_KEEP.0 / den) as i64;
            self.balls[i].vx += kx;
            self.balls[i].vy += ky;
            self.balls[j].vx -= kx;
            self.balls[j].vy -= ky;
        }
        // And apart, so that they just touch.
        let push = (2 * R - d) / 2 + 1;
        let (px, py) = (dx * push / d, dy * push / d);
        self.balls[i].x -= px;
        self.balls[i].y -= py;
        self.balls[j].x += px;
        self.balls[j].y += py;
    }

    /// The cushions, and their points at the pockets.
    fn cushion(&mut self, i: usize) {
        let ball = &mut self.balls[i];
        // Every cushion and every point of one lies on the cloth's edge.
        if !ball.on || (ball.x >= R && ball.x <= W - R && ball.y >= R && ball.y <= H - R) {
            return;
        }
        // How fast it went in, for the sound.
        let mut into = 0;
        if !in_long_mouth(ball.x) {
            if ball.y < R {
                ball.y = R;
                into = into.max(ball.bounce(0, ONE, RAIL_BACK));
            } else if ball.y > H - R {
                ball.y = H - R;
                into = into.max(ball.bounce(0, -ONE, RAIL_BACK));
            }
        }
        if !in_short_mouth(ball.y) {
            if ball.x < R {
                ball.x = R;
                into = into.max(ball.bounce(ONE, 0, RAIL_BACK));
            } else if ball.x > W - R {
                ball.x = W - R;
                into = into.max(ball.bounce(-ONE, 0, RAIL_BACK));
            }
        }
        for (jx, jy) in JAWS {
            let (dx, dy) = (ball.x - jx, ball.y - jy);
            if dx.abs() >= R || dy.abs() >= R {
                continue;
            }
            let d2 = dx * dx + dy * dy;
            if d2 >= R * R || d2 == 0 {
                continue;
            }
            // Around the point: away from it, to where it only touches.
            let d = (isqrt(d2 as u64) as i64).max(1);
            let (nx, ny) = ((dx << 30) / d, (dy << 30) / d);
            ball.x = jx + ((nx * R) >> 30);
            ball.y = jy + ((ny * R) >> 30);
            into = into.max(ball.bounce(nx, ny, JAW_BACK));
        }
        if into > 0 {
            self.events.rails = self.events.rails.saturating_add(1);
            self.noise.cushion = self.noise.cushion.max(into);
        }
    }

    fn pocket(&mut self, i: usize) {
        let ball = &self.balls[i];
        if !ball.on {
            return;
        }
        // Far from every cushion is far from every pocket.
        let reach = POCKET_REACH;
        if ball.x > reach && ball.x < W - reach && ball.y > reach && ball.y < H - reach {
            return;
        }
        // Past the line of the cushions is only possible through a gap,
        // and through a gap is into a pocket.
        let out = ball.x < 0 || ball.x > W || ball.y < 0 || ball.y > H;
        let caught = POCKETS.iter().any(|(px, py, catch)| {
            let (dx, dy) = (ball.x - px, ball.y - py);
            dx.abs() < *catch && dy.abs() < *catch && dx * dx + dy * dy < catch * catch
        });
        if out || caught {
            let speed = isqrt((ball.vx * ball.vx + ball.vy * ball.vy) as u64) as i64;
            self.noise.pocket = self.noise.pocket.max(speed);
            self.sunk[i] = (ball.x, ball.y);
            self.balls[i] = Ball::OFF;
            let n = usize::from(self.events.n_potted);
            if n < BALLS {
                self.events.potted[n] = i as u8;
                self.events.n_potted += 1;
            }
        }
    }

    /// Puts `ball` back at `spot`, or the nearest free place behind it
    /// along the long axis, then anywhere free.
    pub fn respot(&mut self, ball: usize, spot: (i64, i64), toward: i64) {
        let free = |table: &Table, x: i64, y: i64| {
            table.balls.iter().enumerate().all(|(k, b)| {
                k == ball || !b.on || {
                    let (dx, dy) = (b.x - x, b.y - y);
                    dx.abs() >= 2 * R + MM || dy.abs() >= 2 * R + MM || {
                        dx * dx + dy * dy >= (2 * R + MM) * (2 * R + MM)
                    }
                }
            })
        };
        let mut place = None;
        let step = 2 * R + 2 * MM;
        for k in 0..40 {
            let x = spot.0 + toward * k * step;
            if (R..=W - R).contains(&x) && free(self, x, spot.1) {
                place = Some((x, spot.1));
                break;
            }
        }
        if place.is_none() {
            'grid: for gy in 1..(H / step) {
                for gx in 1..(W / step) {
                    if free(self, gx * step, gy * step) {
                        place = Some((gx * step, gy * step));
                        break 'grid;
                    }
                }
            }
        }
        // Sixteen balls always leave room on this table.
        let (x, y) = place.unwrap_or(spot);
        self.balls[ball] = Ball::at(x, y);
    }
}

pub fn in_long_mouth(x: i64) -> bool {
    !(MOUTH_CORNER..=W - MOUTH_CORNER).contains(&x) || (x - W / 2).abs() < MOUTH_MIDDLE
}

pub fn in_short_mouth(y: i64) -> bool {
    !(MOUTH_CORNER..=H - MOUTH_CORNER).contains(&y)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small, fixed generator for test shots.
    pub struct Lcg(pub u64);
    impl Lcg {
        pub fn next(&mut self) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 33) as u32
        }
    }

    fn check_on_table(table: &Table) {
        for (i, b) in table.balls.iter().enumerate() {
            if !b.on {
                continue;
            }
            assert!(
                (0..=W).contains(&b.x) && (0..=H).contains(&b.y),
                "ball {i} left: {b:?}"
            );
            if !in_short_mouth(b.y) {
                assert!(
                    (R..=W - R).contains(&b.x),
                    "ball {i} in a short cushion: {b:?}"
                );
            }
            if !in_long_mouth(b.x) {
                assert!(
                    (R..=H - R).contains(&b.y),
                    "ball {i} in a long cushion: {b:?}"
                );
            }
        }
    }

    fn check_apart(table: &Table) {
        // Never deeper into each other than two sub-steps of travel.
        for i in 0..BALLS {
            for j in i + 1..BALLS {
                let (a, b) = (table.balls[i], table.balls[j]);
                if a.on && b.on {
                    let (dx, dy) = (b.x - a.x, b.y - a.y);
                    let d = isqrt((dx * dx + dy * dy) as u64) as i64;
                    assert!(d > 2 * R - 2 * SUB, "balls {i} and {j} overlap: {d}");
                }
            }
        }
    }

    /// Runs a shot to its end, checking after every millisecond.
    fn run(table: &mut Table) -> u32 {
        let mut energy = table.energy();
        let mut steps = 0;
        while !table.settled() {
            let before = table.balls;
            table.step();
            steps += 1;
            // No ball jumps: none is further in a millisecond than the
            // fastest goes, and a push out of another ball.
            for (i, (a, b)) in before.iter().zip(&table.balls).enumerate() {
                if a.on && b.on {
                    let far = (a.x - b.x).abs().max((a.y - b.y).abs());
                    assert!(
                        far < MAX_SPEED + 2 * SUB,
                        "ball {i} jumped {far}: {a:?} {b:?}"
                    );
                }
            }
            // Energy only goes: but for what the rounding of a touch
            // between two balls that hardly move may add.
            let now = table.energy();
            assert!(
                now <= energy + energy / 1000 + 1_000_000,
                "energy rose from {energy} to {now} at {steps} ms"
            );
            energy = now;
            check_on_table(table);
            check_apart(table);
            assert!(steps < 120_000, "a shot that never ends");
        }
        steps
    }

    #[test]
    fn a_break_scatters_the_rack() {
        let mut table = Table::racked();
        table.strike(0, 1000, 0);
        let ms = run(&mut table);
        // The rack is no longer a rack: most balls moved far from it.
        let start = Table::racked();
        let moved = (1..BALLS)
            .filter(|&i| {
                let (a, b) = (start.balls[i], table.balls[i]);
                !b.on || (a.x - b.x).abs() + (a.y - b.y).abs() > 100 * MM
            })
            .count();
        assert!(moved >= 10, "only {moved} balls moved; took {ms} ms");
        assert!(ms > 1000, "a break that stops in {ms} ms");
    }

    #[test]
    fn a_ball_at_full_speed_does_not_pass_through_a_ball_or_a_cushion() {
        // Straight at a single ball, from far away, at full power.
        for target_x in [W / 2 + R * 3, W - 3 * R] {
            let mut table = Table::EMPTY;
            table.balls[0] = Ball::at(200 * MM, H / 3);
            table.balls[5] = Ball::at(target_x, H / 3);
            table.strike(0, 1000, 0);
            run(&mut table);
            assert_eq!(table.events.first_hit, Some(5));
            // The cue ball did not get past where the other was by much:
            // it followed it, or stopped.
            assert!(table.balls[0].x < W - R);
        }
        // Straight into each cushion, away from pockets.
        for angle in [0u16, 16384, 32768, 49152] {
            let mut table = Table::EMPTY;
            table.balls[0] = Ball::at(W / 3, H / 3);
            table.strike(angle, 1000, 0);
            run(&mut table);
            assert!(table.balls[0].on, "angle {angle}: through the cushion");
            assert!(table.events.rails >= 1);
        }
    }

    #[test]
    fn pocketed_balls_leave_and_stay_gone() {
        let mut table = Table::EMPTY;
        // Straight into the far right corner.
        table.balls[0] = Ball::at(W - 300 * MM, H - 300 * MM);
        table.strike(8192, 500, 0);
        run(&mut table);
        assert!(!table.balls[0].on);
        assert_eq!(table.events.potted(), &[0]);
        table.step();
        assert!(!table.balls[0].on);
    }

    #[test]
    fn random_shots_keep_every_rule_of_the_table() {
        let mut rng = Lcg(7);
        for _ in 0..12 {
            let mut table = Table::racked();
            for _ in 0..6 {
                if !table.balls[0].on {
                    table.respot(0, HEAD_SPOT, -1);
                }
                let spin = (rng.next() % 2001) as i16 - 1000;
                table.strike(rng.next() as u16, (rng.next() % 1001) as u16, spin);
                run(&mut table);
            }
        }
    }

    /// The cue ball 60 cm from a ball it meets full, the two in a line
    /// along the table, struck at `power` with `spin`: how far past where
    /// they met the cue ball is a second after.
    fn past_the_hit(power: u16, spin: i16) -> i64 {
        let mut table = Table::EMPTY;
        table.balls[0] = Ball::at(400 * MM, H / 2);
        table.balls[3] = Ball::at(1000 * MM, H / 2);
        table.strike(0, power, spin);
        while table.events.first_hit.is_none() {
            table.step();
            assert!(table.time < 20_000, "the ball never got there");
        }
        for _ in 0..1000 {
            table.step();
        }
        table.balls[0].x - (1000 * MM - 2 * R)
    }

    #[test]
    fn a_cue_ball_follows_stops_or_comes_back_by_how_it_was_struck() {
        // Struck high it follows the ball it hit; low, it comes back.
        assert!(past_the_hit(400, 1000) > 150 * MM);
        assert!(past_the_hit(400, -1000) < -100 * MM);
        // Struck a little low, so that it neither rolls nor turns back
        // when it gets there, it stops where it hit.
        let stops = (-1000..0)
            .step_by(50)
            .map(|spin| past_the_hit(400, spin).abs())
            .min()
            .unwrap();
        assert!(stops < 15 * MM, "{stops}");
        // Struck in the middle and softly, it rolls by then, and follows.
        assert!(past_the_hit(200, 0) > 20 * MM);
        // More of either does more.
        assert!(past_the_hit(400, 1000) > past_the_hit(400, 500));
        assert!(past_the_hit(400, -1000) < past_the_hit(400, -500));
    }

    #[test]
    fn a_ball_slides_and_then_rolls() {
        let mut table = Table::EMPTY;
        table.balls[0] = Ball::at(300 * MM, H / 2);
        table.strike(0, 500, 0);
        let v0 = table.balls[0].vx;
        assert_eq!((table.balls[0].sx, table.balls[0].sy), (0, 0));
        // The cloth slows it and turns it over, until the two are one.
        let mut slid = 0;
        while table.balls[0].vx != table.balls[0].sx {
            let before = table.balls[0];
            table.step();
            slid += 1;
            assert!(table.balls[0].vx < before.vx && table.balls[0].sx > before.sx);
            assert!(slid < 2000);
        }
        // A solid sphere rolls at 5/7 of what it slid off at.
        let rolling = table.balls[0].vx;
        assert!((rolling - v0 * 5 / 7).abs() < v0 / 100, "{v0} {rolling}");
        // From there the cloth only takes its little, evenly.
        let before = table.balls[0].vx;
        for _ in 0..100 {
            table.step();
        }
        assert_eq!(table.balls[0].vx, table.balls[0].sx);
        assert!((before - table.balls[0].vx - 100 * ROLL).abs() < 100);
        // Struck at 2/5 of its radius above the middle it rolls from the
        // start.
        table.strike(0, 500, 800);
        assert_eq!(table.balls[0].vx, table.balls[0].sx);
    }

    #[test]
    fn a_ball_along_a_long_cushion_passes_the_middle_pocket_and_drops_in_the_corner() {
        let mut table = Table::EMPTY;
        table.balls[0] = Ball::at(W / 2 + 600 * MM, R);
        table.strike(32768, 400, 0);
        let mut passed = false;
        while !table.settled() {
            table.step();
            let cue = table.balls[0];
            passed |= cue.on && cue.x < W / 2 - MOUTH_MIDDLE;
            // It stays on the line of the cushion all the way.
            assert!(!cue.on || (cue.y - R).abs() < MM, "{cue:?}");
        }
        assert!(passed);
        assert_eq!(table.events.potted(), &[0]);
    }

    #[test]
    fn the_point_of_a_cushion_turns_a_ball_away() {
        // Straight at the point where the long cushion ends at the middle
        // pocket, from the cloth: it comes back, and has met a cushion.
        let (jx, jy) = JAWS[2];
        let mut table = Table::EMPTY;
        table.balls[0] = Ball::at(jx, jy + 400 * MM);
        table.strike(49152, 300, 0);
        let mut nearest = i64::MAX;
        while !table.settled() {
            table.step();
            let cue = table.balls[0];
            assert!(cue.on, "it went through the point");
            let (dx, dy) = (cue.x - jx, cue.y - jy);
            nearest = nearest.min(isqrt((dx * dx + dy * dy) as u64) as i64);
        }
        assert!(table.events.rails >= 1);
        // Never further into the point than a sub-step carries it.
        assert!(nearest > R - SUB, "{nearest}");
        assert!(table.balls[0].y > R + 50 * MM);
        // And into the middle of the pocket it drops.
        let mut table = Table::EMPTY;
        table.balls[0] = Ball::at(W / 2, 400 * MM);
        table.strike(49152, 300, 0);
        run(&mut table);
        assert_eq!(table.events.potted(), &[0]);
        assert_eq!(table.events.rails, 0);
    }

    #[test]
    fn the_same_shots_give_the_same_table() {
        let mut rng = Lcg(99);
        let shots: Vec<(u16, u16)> = (0..20)
            .map(|_| (rng.next() as u16, (rng.next() % 1001) as u16))
            .collect();
        let play = || {
            let mut table = Table::racked();
            for &(a, p) in &shots {
                if !table.balls[0].on {
                    table.respot(0, HEAD_SPOT, -1);
                }
                table.strike(a, p, 0);
                while !table.settled() {
                    table.step();
                }
            }
            table
        };
        assert_eq!(play(), play());
    }
}
