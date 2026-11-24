//! The table: sixteen balls, six pockets, four cushions, all in integers.
//!
//! Lengths are in 1/1024 µm, velocities in those per millisecond. Time
//! goes in steps of one millisecond, each cut into as many sub-steps as it
//! takes for no ball to move more than 2 mm in one, so that nothing passes
//! through a ball (57 mm) or a cushion. Within a sub-step balls move, then
//! every pair of balls is resolved in a fixed order (0–1, 0–2, … 14–15),
//! then cushions and pockets ball by ball; friction once per step. The same
//! table and the same shot give the same table on every machine.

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
/// Rolling resistance: 0.8 m/s², taken off the speed each millisecond.
pub const ROLL: i64 = 819;
/// No ball moves further than this in one sub-step.
const SUB: i64 = 2 * MM;
const MAX_SUBSTEPS: i64 = 8;
/// What of the speed along the line of centres is kept between two balls,
/// as (1 + e) / 2 with e = 0.95.
const BALL_KEEP: (i128, i128) = (39, 40);
/// What a cushion gives back of the speed into it, and of the speed along it.
const RAIL_BACK: (i64, i64) = (3, 4);
const RAIL_ALONG: (i64, i64) = (9, 10);
/// Where the cushion has a gap for a pocket: centres closer than this to a
/// corner, or to the middle of a long side, meet no cushion.
pub const MOUTH_CORNER: i64 = 70 * MM;
pub const MOUTH_MIDDLE: i64 = 45 * MM;
/// A ball whose centre comes this close to a pocket's point drops.
const CORNER_CATCH: i64 = 60 * MM;
const MIDDLE_CATCH: i64 = 52 * MM;
const MIDDLE_DEPTH: i64 = 12 * MM;

/// Where pockets are, and how close a centre must come to drop.
pub const POCKETS: [(i64, i64, i64); 6] = [
    (0, 0, CORNER_CATCH),
    (W / 2, -MIDDLE_DEPTH, MIDDLE_CATCH),
    (W, 0, CORNER_CATCH),
    (0, H, CORNER_CATCH),
    (W / 2, H + MIDDLE_DEPTH, MIDDLE_CATCH),
    (W, H, CORNER_CATCH),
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
    pub on: bool,
}

impl Ball {
    const OFF: Ball = Ball {
        x: 0,
        y: 0,
        vx: 0,
        vy: 0,
        on: false,
    };

    pub fn moving(&self) -> bool {
        self.on && (self.vx != 0 || self.vy != 0)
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
                table.balls[usize::from(*ball)] = Ball {
                    x: FOOT_SPOT.0 + k * row_step,
                    y: FOOT_SPOT.1 + (2 * i - k) * r,
                    vx: 0,
                    vy: 0,
                    on: true,
                };
            }
        }
        table.balls[0] = Ball {
            x: HEAD_SPOT.0,
            y: HEAD_SPOT.1,
            ..Ball::OFF
        };
        table.balls[0].on = true;
        table
    }

    pub fn settled(&self) -> bool {
        !self.balls.iter().any(Ball::moving)
    }

    /// Strikes the cue ball: `angle` a part of a turn (2^16 a full one),
    /// `power` from 0 to 1000.
    pub fn strike(&mut self, angle: u16, power: u16) {
        let power = i64::from(power.min(1000));
        let (c, s) = cos_sin(u32::from(angle) << 16);
        let speed = MAX_SPEED * power / 1000;
        let cue = &mut self.balls[0];
        cue.vx = (speed * c) >> 30;
        cue.vy = (speed * s) >> 30;
        self.events = Events::NONE;
        self.time = 0;
    }

    /// Twice the kinetic energy, in units of mass and of velocity squared.
    pub fn energy(&self) -> i64 {
        self.balls
            .iter()
            .filter(|b| b.on)
            .map(|b| b.vx * b.vx + b.vy * b.vy)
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
        for ball in self.balls.iter_mut().filter(|b| b.on) {
            let speed = isqrt((ball.vx * ball.vx + ball.vy * ball.vy) as u64) as i64;
            if speed <= ROLL {
                ball.vx = 0;
                ball.vy = 0;
            } else {
                ball.vx = ball.vx * (speed - ROLL) / speed;
                ball.vy = ball.vy * (speed - ROLL) / speed;
            }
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

    fn cushion(&mut self, i: usize) {
        let ball = &mut self.balls[i];
        if !ball.on {
            return;
        }
        let mut hit = false;
        // How fast it went into the cushion, for the sound.
        let mut into = 0;
        if !in_long_mouth(ball.x) {
            if ball.y < R {
                ball.y = R;
                if ball.vy < 0 {
                    into = into.max(-ball.vy);
                    ball.vy = -ball.vy * RAIL_BACK.0 / RAIL_BACK.1;
                    ball.vx = ball.vx * RAIL_ALONG.0 / RAIL_ALONG.1;
                    hit = true;
                }
            } else if ball.y > H - R {
                ball.y = H - R;
                if ball.vy > 0 {
                    into = into.max(ball.vy);
                    ball.vy = -ball.vy * RAIL_BACK.0 / RAIL_BACK.1;
                    ball.vx = ball.vx * RAIL_ALONG.0 / RAIL_ALONG.1;
                    hit = true;
                }
            }
        }
        if !in_short_mouth(ball.y) {
            if ball.x < R {
                ball.x = R;
                if ball.vx < 0 {
                    into = into.max(-ball.vx);
                    ball.vx = -ball.vx * RAIL_BACK.0 / RAIL_BACK.1;
                    ball.vy = ball.vy * RAIL_ALONG.0 / RAIL_ALONG.1;
                    hit = true;
                }
            } else if ball.x > W - R {
                ball.x = W - R;
                if ball.vx > 0 {
                    into = into.max(ball.vx);
                    ball.vx = -ball.vx * RAIL_BACK.0 / RAIL_BACK.1;
                    ball.vy = ball.vy * RAIL_ALONG.0 / RAIL_ALONG.1;
                    hit = true;
                }
            }
        }
        if hit {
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
        let reach = MOUTH_CORNER;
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
        self.balls[ball] = Ball {
            x,
            y,
            vx: 0,
            vy: 0,
            on: true,
        };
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
            table.step();
            steps += 1;
            let now = table.energy();
            assert!(
                now <= energy,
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
        table.strike(0, 1000);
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
            table.balls[0] = Ball {
                x: 200 * MM,
                y: H / 3,
                vx: 0,
                vy: 0,
                on: true,
            };
            table.balls[5] = Ball {
                x: target_x,
                y: H / 3,
                vx: 0,
                vy: 0,
                on: true,
            };
            table.strike(0, 1000);
            run(&mut table);
            assert_eq!(table.events.first_hit, Some(5));
            // The cue ball stopped short of where the other was.
            assert!(table.balls[0].x < target_x);
        }
        // Straight into each cushion, away from pockets.
        for angle in [0u16, 16384, 32768, 49152] {
            let mut table = Table::EMPTY;
            table.balls[0] = Ball {
                x: W / 3,
                y: H / 3,
                vx: 0,
                vy: 0,
                on: true,
            };
            table.strike(angle, 1000);
            run(&mut table);
            assert!(table.balls[0].on, "angle {angle}: through the cushion");
            assert!(table.events.rails >= 1);
        }
    }

    #[test]
    fn pocketed_balls_leave_and_stay_gone() {
        let mut table = Table::EMPTY;
        // Straight into the far right corner.
        table.balls[0] = Ball {
            x: W - 300 * MM,
            y: H - 300 * MM,
            vx: 0,
            vy: 0,
            on: true,
        };
        table.strike(8192, 500);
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
                table.strike(rng.next() as u16, (rng.next() % 1001) as u16);
                run(&mut table);
            }
        }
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
                table.strike(a, p);
                while !table.settled() {
                    table.step();
                }
            }
            table
        };
        assert_eq!(play(), play());
    }
}
