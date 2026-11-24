//! The game around the table: whose turn, aiming, the messages that carry
//! shots, the hashes that show both tables are the same, and drawing.
//!
//! Lockstep: a shot is applied when it comes back from the table in the
//! relay's order, the shooter's own included, never when it is made. Every
//! shot names the hash of the table it was aimed at, and every seated
//! player says the hash of the table after each shot; a difference stops
//! the game.

use crate::draw::{Shapes, colour};
use crate::fixed::{TURN, angle_of, cos_sin, isqrt};
use crate::physics::{
    BALLS, Ball, FOOT_SPOT, H, HEAD_SPOT, MAX_SPEED, MM, MOUTH_CORNER, MOUTH_MIDDLE, POCKETS, R,
    Table, W, in_long_mouth, in_short_mouth,
};
use crate::rules::{End, Foul, Group, MAX_SHOTS, Outcome, Rules, What};

/// What the game is given by its host.
pub trait Host {
    /// Hands bytes to everyone at the table; false if the host refused.
    fn send(&mut self, bytes: &[u8]) -> bool;
    fn draw(&mut self, shapes: &[u8]);
    fn log(&mut self, text: &str);
    fn finish(&mut self, text: &str);
    /// One of the host's sounds, 1 to 1000 loud.
    fn sound(&mut self, kind: i32, volume: i32);
}

/// The host's sounds (`native/crates/game/src/sound.rs`).
pub const SOUND_BALL: i32 = 1;
pub const SOUND_CUSHION: i32 = 2;
pub const SOUND_POCKET: i32 = 3;
pub const SOUND_CUE: i32 = 4;

/// The game's own space: the host scales it to the panel.
pub const VIEW_W: i32 = 1200;
pub const VIEW_H: i32 = 720;
/// Where the cloth is drawn, and how many µm-parts one unit is (2 mm).
const CLOTH_X: i64 = 40;
const CLOTH_Y: i64 = 40;
const UNIT: i64 = 2 * MM;

pub const MSG_SHOT: u8 = 1;
pub const MSG_SETTLED: u8 = 2;
pub const SHOT_LEN: usize = 15;
pub const SETTLED_LEN: usize = 11;
const QUEUE: usize = 4;
/// Milliseconds of table simulated per frame call at most: a frame call
/// stays small however far behind the game is. A millisecond early in a
/// break, the dearest there is, takes about 130 000 instructions.
pub const MAX_STEPS_PER_FRAME: u32 = 50;

/// Input kinds and keys as the host passes them.
pub const IN_MOVE: i32 = 1;
pub const IN_DOWN: i32 = 2;
pub const IN_UP: i32 = 3;
pub const IN_KEY: i32 = 4;
/// The wheel: `key` is how many steps, away from the person positive.
pub const IN_WHEEL: i32 = 6;
pub const KEY_ENTER: i32 = 13;
pub const KEY_ESCAPE: i32 = 27;
pub const KEY_SPACE: i32 = 32;
pub const KEY_LEFT: i32 = 37;
pub const KEY_UP: i32 = 38;
pub const KEY_RIGHT: i32 = 39;
pub const KEY_DOWN: i32 = 40;

/// How far the pointer is pulled back, in view units, for full power.
pub const PULL_FULL: i64 = 250;
/// A drag that ends below this power is a click, not a shot.
const MIN_DRAG_POWER: u16 = 10;
/// What a step of the wheel and of the keys changes the power by.
const WHEEL_STEP: i32 = 25;
const KEY_STEP: u16 = 50;

/// What `frame` answers, as bits.
pub const FRAME_AGAIN: i32 = 1;
pub const FRAME_YOUR_TURN: i32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shot {
    pub seat: u8,
    pub number: u16,
    pub angle: u16,
    pub power: u16,
    pub hash: u64,
}

impl Shot {
    pub fn encode(&self) -> [u8; SHOT_LEN] {
        let mut b = [0u8; SHOT_LEN];
        b[0] = MSG_SHOT;
        b[1..3].copy_from_slice(&self.number.to_le_bytes());
        b[3..5].copy_from_slice(&self.angle.to_le_bytes());
        b[5..7].copy_from_slice(&self.power.to_le_bytes());
        b[7..15].copy_from_slice(&self.hash.to_le_bytes());
        b
    }
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    let mut a = [0u8; 2];
    if let Some(s) = b.get(at..at + 2) {
        a.copy_from_slice(s);
    }
    u16::from_le_bytes(a)
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    let mut a = [0u8; 8];
    if let Some(s) = b.get(at..at + 8) {
        a.copy_from_slice(s);
    }
    u64::from_le_bytes(a)
}

/// FNV-1a over the settled table and the rules: the state hash.
pub fn hash(table: &Table, rules: &Rules) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |bytes: &[u8]| {
        for b in bytes {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for ball in &table.balls {
        eat(&[u8::from(ball.on)]);
        eat(&ball.x.to_le_bytes());
        eat(&ball.y.to_le_bytes());
        eat(&ball.vx.to_le_bytes());
        eat(&ball.vy.to_le_bytes());
    }
    let group = |g: Option<Group>| match g {
        None => 0u8,
        Some(Group::Solids) => 1,
        Some(Group::Stripes) => 2,
    };
    let outcome = match rules.outcome {
        Outcome::Playing => [0u8, 0],
        Outcome::Won(s) => [1, s],
        Outcome::Draw => [2, 0],
    };
    eat(&[rules.turn, group(rules.groups[0]), group(rules.groups[1])]);
    eat(&rules.shots.to_le_bytes());
    eat(&outcome);
    h
}

pub struct Game {
    pub table: Table,
    pub rules: Rules,
    seats: u8,
    /// This client's seat, or none when it watches.
    me: Option<u8>,
    rolling: bool,
    queue: [Option<Shot>; QUEUE],
    /// The hash after each shot (0: the rack), and what the others said.
    hashes: [u64; MAX_SHOTS as usize + 1],
    theirs: [[u64; MAX_SHOTS as usize + 1]; 2],
    known: [[bool; MAX_SHOTS as usize + 1]; 2],
    sent: bool,
    aim: u32,
    power: u16,
    pointer: (i32, i32),
    /// Where a drag began, and the power before it, which a drag that is
    /// let go of without pulling gives back.
    drag: Option<(i32, i32)>,
    held: u16,
    last_now: Option<i64>,
    stopped: Option<Stop>,
    finished: bool,
    shapes: Shapes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Differ(u16),
    Overrun,
}

impl Game {
    pub const fn new() -> Game {
        Game {
            table: Table::EMPTY,
            rules: Rules::START,
            seats: 2,
            me: None,
            rolling: false,
            queue: [None; QUEUE],
            hashes: [0; MAX_SHOTS as usize + 1],
            theirs: [[0; MAX_SHOTS as usize + 1]; 2],
            known: [[false; MAX_SHOTS as usize + 1]; 2],
            sent: false,
            aim: 0,
            power: 600,
            pointer: (0, 0),
            drag: None,
            held: 600,
            last_now: None,
            stopped: None,
            finished: false,
            shapes: Shapes::new(),
        }
    }

    pub fn start(&mut self, seats: i32, me: i32) {
        *self = Game::new();
        self.seats = seats.clamp(0, 2) as u8;
        self.me = (0..i32::from(self.seats)).contains(&me).then_some(me as u8);
        self.table = Table::racked();
        self.hashes[0] = hash(&self.table, &self.rules);
    }

    /// The hash of the table after `shot` shots, if this client got there.
    pub fn hash_after(&self, shot: u16) -> Option<u64> {
        if shot > self.rules.shots {
            return None;
        }
        self.hashes.get(usize::from(shot)).copied()
    }

    /// The power the next shot would have, 0 to 1000.
    pub fn power(&self) -> u16 {
        self.power
    }

    pub fn stopped(&self) -> Option<Stop> {
        self.stopped
    }

    fn over(&self) -> bool {
        self.rules.outcome != Outcome::Playing || self.stopped.is_some()
    }

    pub fn my_turn(&self) -> bool {
        self.me == Some(self.rules.turn)
            && !self.rolling
            && !self.sent
            && self.queue[0].is_none()
            && !self.over()
    }

    fn stop(&mut self, why: Stop, host: &mut dyn Host) {
        if self.stopped.is_none() {
            self.stopped = Some(why);
            self.rolling = false;
            match why {
                Stop::Differ(n) => {
                    let mut text = Text::new();
                    text.push("Stopped: your games differ after shot ");
                    text.number(i64::from(n));
                    host.finish(text.as_str());
                }
                Stop::Overrun => host.finish("Stopped: too many shots arrived at once"),
            }
        }
    }

    /// A message from `seat`, in the table's order.
    pub fn message(&mut self, seat: i32, bytes: &[u8], host: &mut dyn Host) {
        if self.stopped.is_some() {
            return;
        }
        let Ok(seat) = u8::try_from(seat) else { return };
        if seat >= self.seats {
            return;
        }
        match (bytes.first(), bytes.len()) {
            (Some(&MSG_SHOT), SHOT_LEN) => {
                let shot = Shot {
                    seat,
                    number: u16_at(bytes, 1),
                    angle: u16_at(bytes, 3),
                    power: u16_at(bytes, 5),
                    hash: u64_at(bytes, 7),
                };
                if seat == self.me.unwrap_or(u8::MAX) {
                    self.sent = false;
                }
                match self.queue.iter_mut().find(|q| q.is_none()) {
                    Some(free) => *free = Some(shot),
                    None => self.stop(Stop::Overrun, host),
                }
                self.next_shot(host);
            }
            (Some(&MSG_SETTLED), SETTLED_LEN) => {
                let n = usize::from(u16_at(bytes, 1));
                if n == 0 || n > usize::from(MAX_SHOTS) || Some(seat) == self.me {
                    return;
                }
                let s = usize::from(seat);
                self.theirs[s][n] = u64_at(bytes, 3);
                self.known[s][n] = true;
                self.compare(n, host);
            }
            _ => host.log("a message that is not a shot was left aside"),
        }
    }

    fn compare(&mut self, n: usize, host: &mut dyn Host) {
        if n > usize::from(self.rules.shots) {
            return;
        }
        for s in 0..2 {
            if self.known[s][n] && self.theirs[s][n] != self.hashes[n] {
                self.stop(Stop::Differ(n as u16), host);
            }
        }
    }

    /// Starts the first shot that waits, if the table is still.
    fn next_shot(&mut self, host: &mut dyn Host) {
        while !self.rolling && !self.over() {
            let Some(shot) = self.queue[0] else { return };
            self.queue.rotate_left(1);
            self.queue[QUEUE - 1] = None;
            let n = self.rules.shots;
            if shot.seat != self.rules.turn || shot.number != n {
                // An honest client never sends this; it changes nothing.
                host.log("a shot out of turn was left aside");
                continue;
            }
            if shot.hash != self.hashes[usize::from(n)] {
                self.stop(Stop::Differ(n), host);
                return;
            }
            self.table.strike(shot.angle, shot.power);
            self.rolling = true;
            host.sound(SOUND_CUE, 200 + i32::from(shot.power.min(1000)) * 4 / 5);
        }
    }

    fn settle(&mut self, host: &mut dyn Host) {
        self.rolling = false;
        self.rules.settle(&mut self.table);
        let n = usize::from(self.rules.shots);
        let h = hash(&self.table, &self.rules);
        if let Some(slot) = self.hashes.get_mut(n) {
            *slot = h;
        }
        if self.me.is_some() {
            let mut b = [0u8; SETTLED_LEN];
            b[0] = MSG_SETTLED;
            b[1..3].copy_from_slice(&(n as u16).to_le_bytes());
            b[3..11].copy_from_slice(&h.to_le_bytes());
            host.send(&b);
        }
        let mut line = Text::new();
        line.push("settled ");
        line.number(n as i64);
        line.push(" ");
        line.hex(h);
        host.log(line.as_str());
        self.compare(n, host);
        if !self.finished && self.stopped.is_none() {
            let text = ending(&self.rules);
            if !text.as_str().is_empty() {
                self.finished = true;
                host.finish(text.as_str());
            }
        }
        // Aim from where the cue ball now is.
        self.aim_at(self.pointer);
    }

    pub fn input(&mut self, kind: i32, x: i32, y: i32, key: i32, host: &mut dyn Host) {
        match kind {
            IN_MOVE => {
                self.pointer = (x, y);
                match self.drag {
                    Some(from) => self.power = self.pulled(from, (x, y)),
                    None => self.aim_at((x, y)),
                }
            }
            IN_DOWN if self.my_turn() => {
                self.pointer = (x, y);
                self.aim_at((x, y));
                self.drag = Some((x, y));
                self.held = self.power;
                self.power = 0;
            }
            IN_UP => {
                if self.drag.take().is_some() {
                    if self.power > MIN_DRAG_POWER {
                        self.shoot(host);
                    } else {
                        // A click, not a shot: the power is what it was.
                        self.power = self.held;
                    }
                }
            }
            IN_WHEEL if self.drag.is_none() => {
                let steps = key.clamp(-10, 10);
                self.power = (i32::from(self.power) + steps * WHEEL_STEP).clamp(0, 1000) as u16;
            }
            IN_KEY => match key {
                KEY_ESCAPE => {
                    if self.drag.take().is_some() {
                        self.power = self.held;
                    }
                }
                KEY_LEFT => self.aim = self.aim.wrapping_sub(1 << 22),
                KEY_RIGHT => self.aim = self.aim.wrapping_add(1 << 22),
                KEY_UP => self.power = (self.power + KEY_STEP).min(1000),
                KEY_DOWN => self.power = self.power.saturating_sub(KEY_STEP),
                KEY_SPACE | KEY_ENTER => self.shoot(host),
                _ => {}
            },
            _ => {}
        }
    }

    /// The power of a drag from `from` to `to`: how far the pointer was
    /// pulled back, away from where the cue points. Sideways counts for
    /// nothing, forwards for less than nothing.
    fn pulled(&self, from: (i32, i32), to: (i32, i32)) -> u16 {
        let (c, s) = cos_sin(self.aim);
        let dx = i64::from(from.0) - i64::from(to.0);
        let dy = i64::from(from.1) - i64::from(to.1);
        let back = (dx * c + dy * s + (1 << 29)) >> 30;
        (back * 1000 / PULL_FULL).clamp(0, 1000) as u16
    }

    fn aim_at(&mut self, (x, y): (i32, i32)) {
        let cue = self.table.balls[0];
        if !cue.on {
            return;
        }
        let (cx, cy) = view_of(&cue);
        if (x, y) != (cx, cy) {
            self.aim = angle_of(i64::from(x) - i64::from(cx), i64::from(y) - i64::from(cy));
        }
    }

    fn shoot(&mut self, host: &mut dyn Host) {
        if !self.my_turn() || self.power == 0 {
            return;
        }
        let shot = Shot {
            seat: self.rules.turn,
            number: self.rules.shots,
            angle: (self.aim >> 16) as u16,
            power: self.power,
            hash: self.hashes[usize::from(self.rules.shots)],
        };
        if host.send(&shot.encode()) {
            self.sent = true;
        }
    }

    /// Time passes: the table moves, and the frame is drawn.
    pub fn frame(&mut self, now_ms: i64, host: &mut dyn Host) -> i32 {
        let elapsed = match self.last_now {
            Some(last) => now_ms.saturating_sub(last).clamp(0, 1000),
            None => 16,
        };
        self.last_now = Some(now_ms);
        // Twice as fast as life, and never more than so much per call.
        let mut budget = (elapsed * 2).clamp(1, i64::from(MAX_STEPS_PER_FRAME)) as u32;
        while self.rolling && budget > 0 {
            self.table.step();
            budget -= 1;
            if self.table.settled() {
                self.settle(host);
                self.next_shot(host);
            }
        }
        // What the frame's milliseconds sounded like: the hardest of each,
        // a ball going down first, should the host hear only so many.
        let noise = self.table.noise.take();
        for (kind, speed, least) in [
            (SOUND_POCKET, noise.pocket, 300),
            (SOUND_BALL, noise.ball, 0),
            (SOUND_CUSHION, noise.cushion, 0),
        ] {
            let volume = loudness(speed);
            if volume > 0 {
                host.sound(kind, volume.max(least));
            }
        }
        self.draw(host);
        let mut out = 0;
        if self.rolling || self.queue[0].is_some() {
            out |= FRAME_AGAIN;
        }
        if self.my_turn() {
            out |= FRAME_YOUR_TURN;
        }
        out
    }

    fn draw(&mut self, host: &mut dyn Host) {
        let my_turn = self.my_turn();
        let (status, said) = self.status();
        let (table, rules, me) = (self.table, self.rules, self.me);
        let playing = rules.outcome == Outcome::Playing && self.stopped.is_none();
        let show_power = my_turn || self.drag.is_some();
        let s = &mut self.shapes;
        s.clear();
        s.fill(BACKGROUND);
        draw_table(s);
        let r = (R / UNIT) as i32;
        // Shadows first, so that none falls on a ball; where the cue ball
        // would go, for whoever shoots from here, on the cloth under the
        // balls; the cue over them.
        for ball in table.balls.iter().filter(|b| b.on) {
            let (x, y) = view_of(ball);
            s.circle(x + 2, y + 3, r, SHADOW, 0);
        }
        let cue = table.balls[0];
        let aiming = my_turn && cue.on;
        if aiming {
            draw_guide(s, &table, self.aim);
        }
        for (i, ball) in table.balls.iter().enumerate() {
            if ball.on {
                let (x, y) = view_of(ball);
                draw_ball(s, i, x, y, r, true);
            }
        }
        if aiming {
            draw_cue(s, cue, self.aim, self.power);
        }

        // Along the bottom: what goes on, the players, the power.
        let y = VIEW_H - 76;
        s.text(40, y, 18, TEXT, status.as_str());
        s.text(40, y + 34, 15, DIM, said.as_str());
        for seat in 0..2u8 {
            let cy = y + 11 + 32 * i32::from(seat);
            let x = 600;
            let up = playing && rules.turn == seat;
            if up {
                s.polygon(&[(x, cy - 6), (x + 9, cy), (x, cy + 6)], ACCENT);
            }
            let mut name = Text::new();
            player(&mut name, seat);
            if me == Some(seat) {
                name.push(" (you)");
            }
            s.text(
                x + 16,
                cy - 9,
                15,
                if up { TEXT } else { DIM },
                name.as_str(),
            );
            let bx = x + 152;
            match rules.left(seat, &table) {
                (Some(group), _, on_eight) => {
                    for (k, b) in (1..16u8).filter(|b| group.has(*b)).enumerate() {
                        let x = bx + 19 * k as i32;
                        if table.balls[usize::from(b)].on {
                            draw_ball(s, usize::from(b), x, cy, 8, false);
                        } else {
                            s.circle(x, cy, 7, GONE, 1);
                        }
                    }
                    if on_eight {
                        // Ringed, to be seen on the dark.
                        let x = bx + 19 * 7 + 6;
                        s.circle(x, cy, 10, DIM, 0);
                        draw_ball(s, 8, x, cy, 8, false);
                    }
                }
                (None, _, _) => s.text(bx - 8, cy - 9, 15, DIM, "open table"),
            }
        }
        let px = VIEW_W - 240;
        if show_power {
            s.rect(px, y + 4, 200, 14, TRACK, 4, 0);
            s.rect(px, y + 4, i32::from(self.power) / 5, 14, ACCENT, 4, 0);
            let mut t = Text::new();
            t.push("power ");
            t.number(i64::from(self.power) / 10);
            t.push("%");
            s.text(px, y + 34, 15, DIM, t.as_str());
        }
        let mut t = Text::new();
        t.push("shot ");
        t.number(i64::from(rules.shots) + i64::from(playing));
        s.text(px + 130, y + 34, 15, DIM, t.as_str());
        host.draw(s.bytes());
    }

    /// The two lines along the bottom: what is going on, and what the
    /// last shot did.
    pub fn status(&self) -> (Text, Text) {
        let my_turn = self.my_turn();
        let rules = &self.rules;
        let mut now = Text::new();
        let mut said = Text::new();
        match (self.stopped, rules.outcome) {
            (Some(Stop::Differ(n)), _) => {
                now.push("Stopped: your games differ after shot ");
                now.number(i64::from(n));
            }
            (Some(Stop::Overrun), _) => now.push("Stopped: too many shots arrived at once"),
            (None, Outcome::Won(_) | Outcome::Draw) => now = ending(rules),
            (None, Outcome::Playing) => {
                player(&mut now, rules.turn);
                if self.rolling {
                    now.push(" shoots…");
                    return (now, said);
                }
                if rules.shots == 0 {
                    now.push(" to break");
                } else if rules.left(rules.turn, &self.table).2 {
                    now.push(" to shoot, on the eight");
                } else {
                    now.push(" to shoot");
                }
                if my_turn && rules.shots == 0 {
                    said.push("Aim with the pointer, press and pull back to shoot.");
                }
            }
        }
        if let Some(last) = rules.last.filter(|_| rules.outcome == Outcome::Playing) {
            match last.what {
                What::Foul(foul) => {
                    said.push("Foul by ");
                    player(&mut said, last.seat);
                    said.push(match foul {
                        Foul::Scratch => ": the cue ball went in.",
                        Foul::NoHit => ": no ball was hit.",
                        Foul::First(_) => ": the ",
                    });
                    if let Foul::First(ball) = foul {
                        said.number(i64::from(ball));
                        said.push(" was hit first.");
                    }
                }
                What::Potted => {
                    player(&mut said, last.seat);
                    said.push(match last.took {
                        Some(Group::Solids) => " takes solids and shoots again.",
                        Some(Group::Stripes) => " takes stripes and shoots again.",
                        None => " potted and shoots again.",
                    });
                }
                What::Missed => {
                    player(&mut said, last.seat);
                    said.push(if self.table.events.potted().is_empty() {
                        " potted nothing."
                    } else {
                        " potted none of theirs."
                    });
                }
            }
            if rules.shots == 1 && self.table.events.was_potted(8) {
                said.push(" The eight is back on its spot.");
            }
        }
        (now, said)
    }
}

impl Default for Game {
    fn default() -> Self {
        Self::new()
    }
}

/// How loud a meeting at `speed` (units per millisecond) sounds, 1 to
/// 1000: by the square root of its part of the fastest a ball is struck,
/// so that a soft touch is still heard. Nothing below 2 cm/s.
fn loudness(speed: i64) -> i32 {
    if speed < MM / 50 {
        return 0;
    }
    let part = speed.min(MAX_SPEED) * 1_000_000 / MAX_SPEED;
    (isqrt(part as u64) as i32).clamp(1, 1000)
}

/// "Player 1" for seat 0.
fn player(t: &mut Text, seat: u8) {
    t.push("Player ");
    t.number(i64::from(seat) + 1);
}

/// How the game ended, in words; empty while it goes on.
fn ending(rules: &Rules) -> Text {
    let mut t = Text::new();
    match rules.outcome {
        Outcome::Playing => {}
        Outcome::Draw => t.push("A draw: the game ran out of shots"),
        Outcome::Won(seat) => {
            player(&mut t, seat);
            t.push(" wins");
            match rules.end {
                Some(End::Eight) => t.push(": the eight is down"),
                Some(End::EightEarly) => {
                    t.push(": ");
                    player(&mut t, seat ^ 1);
                    t.push(" potted the eight early");
                }
                Some(End::EightOnFoul) => {
                    t.push(": ");
                    player(&mut t, seat ^ 1);
                    t.push(" potted the eight on a foul");
                }
                Some(End::Shots) | None => {}
            }
        }
    }
    t
}

/// A place on the table in the game's view units.
fn to_view(x: i64, y: i64) -> (i32, i32) {
    ((CLOTH_X + x / UNIT) as i32, (CLOTH_Y + y / UNIT) as i32)
}

fn view_of(ball: &Ball) -> (i32, i32) {
    to_view(ball.x, ball.y)
}

/// `d` view units from `(x, y)` along an angle's cosine and sine (each
/// times 2^30), rounded.
fn along((x, y): (i32, i32), (c, s): (i64, i64), d: i64) -> (i32, i32) {
    let half = 1 << 29;
    (
        x + ((c * d + half) >> 30) as i32,
        y + ((s * d + half) >> 30) as i32,
    )
}

/// The wood, the cushions with their gaps, the cloth, the pockets, the
/// sights on the rails and the spots.
fn draw_table(s: &mut Shapes) {
    let (x0, y0) = (CLOTH_X as i32, CLOTH_Y as i32);
    let (cw, ch) = ((W / UNIT) as i32, (H / UNIT) as i32);
    s.rect(x0 - 30, y0 - 30, cw + 60, ch + 60, WOOD, 18, 0);
    s.rect(x0 - 14, y0 - 14, cw + 28, ch + 28, WOOD_DARK, 7, 0);
    s.rect(x0 - 12, y0 - 12, cw + 24, ch + 24, CUSHION, 5, 0);
    s.rect(x0, y0, cw, ch, CLOTH, 0, 0);
    for k in 1..8 {
        if k != 4 {
            let x = x0 + cw * k / 8;
            s.circle(x, y0 - 22, 3, SIGHT, 0);
            s.circle(x, y0 + ch + 22, 3, SIGHT, 0);
        }
    }
    for k in 1..4 {
        let y = y0 + ch * k / 4;
        s.circle(x0 - 22, y, 3, SIGHT, 0);
        s.circle(x0 + cw + 22, y, 3, SIGHT, 0);
    }
    let head = to_view(HEAD_SPOT.0, HEAD_SPOT.1);
    let foot = to_view(FOOT_SPOT.0, FOOT_SPOT.1);
    s.line(head.0, y0, head.0, y0 + ch, 1, CLOTH_LINE);
    s.circle(head.0, head.1, 2, CLOTH_LINE, 0);
    s.circle(foot.0, foot.1, 2, CLOTH_LINE, 0);
    // Where a pocket opens the cushion, the cloth runs on into it.
    let corner = (MOUTH_CORNER / UNIT) as i32;
    let middle = (MOUTH_MIDDLE / UNIT) as i32;
    for (x, y) in [(x0 - 12, y0 - 12), (x0 + cw - corner, y0 - 12)] {
        s.rect(x, y, corner + 12, 12, CLOTH, 0, 0);
        s.rect(x, y + ch + 12, corner + 12, 12, CLOTH, 0, 0);
    }
    for (x, y) in [(x0 - 12, y0 - 12), (x0 + cw, y0 - 12)] {
        s.rect(x, y, 12, corner + 12, CLOTH, 0, 0);
        s.rect(x, y + ch - corner + 12, 12, corner + 12, CLOTH, 0, 0);
    }
    for y in [y0 - 12, y0 + ch] {
        s.rect(x0 + cw / 2 - middle, y, 2 * middle, 12, CLOTH, 0, 0);
    }
    for (px, py, catch) in POCKETS {
        let (x, y) = to_view(px, py);
        let r = (catch / UNIT) as i32 - 2;
        s.circle(x, y, r + 3, POCKET_RIM, 0);
        s.circle(x, y, r, POCKET, 0);
    }
}

/// Ball `i` at `(x, y)`, of radius `r`, with its number or without.
fn draw_ball(s: &mut Shapes, i: usize, x: i32, y: i32, r: i32, number: bool) {
    let Some(&base) = BALL_COLOURS.get(i) else {
        return;
    };
    if (9..BALLS).contains(&i) {
        s.circle(x, y, r, IVORY, 0);
        s.polygon(&stripe(x, y, r), base);
    } else {
        s.circle(x, y, r, base, 0);
    }
    // Light from above, to the left.
    s.circle(x - r / 2, y - r / 2, (r / 5).max(1), HIGHLIGHT, 0);
    if number && i > 0 {
        s.circle(x, y, r * 11 / 20, IVORY, 0);
        let mut t = Text::new();
        t.number(i as i64);
        // Two digits a little smaller, to stay on the white.
        let (size, digits) = if i >= 10 {
            (r * 4 / 7, 2)
        } else {
            (r * 5 / 7, 1)
        };
        s.text(
            x - size * 11 * digits / 40,
            y - size * 3 / 5,
            size,
            INK,
            t.as_str(),
        );
    }
}

const STRIPE_STEPS: usize = 6;

/// The coloured band of a striped ball: what of its circle lies within
/// 3/5 of its radius of the middle line.
fn stripe(x: i32, y: i32, r: i32) -> [(i32, i32); 2 * (STRIPE_STEPS + 1)] {
    // sin a = 3/5.
    let a = angle_of(4 << 26, 3 << 26);
    let step = 2 * a / STRIPE_STEPS as u32;
    let mut points = [(0, 0); 2 * (STRIPE_STEPS + 1)];
    for k in 0..=STRIPE_STEPS {
        let turn = step.wrapping_mul(k as u32);
        // Down the right side, then up the left.
        points[k] = along(
            (x, y),
            cos_sin(a.wrapping_neg().wrapping_add(turn)),
            i64::from(r),
        );
        points[STRIPE_STEPS + 1 + k] = along(
            (x, y),
            cos_sin(((TURN / 2) as u32).wrapping_sub(a).wrapping_add(turn)),
            i64::from(r),
        );
    }
    points
}

/// Where the cue ball would go: a line to the first ball it would touch,
/// with a ghost of the cue ball where they meet, the way that ball would
/// go and the way the cue ball would glance off; or a line to the first
/// cushion and the way back from it. Only drawn: it knows nothing of
/// friction, and changes nothing.
fn draw_guide(s: &mut Shapes, table: &Table, aim: u32) {
    let cue = table.balls[0];
    let (c, sn) = cos_sin(aim);
    let (c1, s1) = (i128::from(c), i128::from(sn));
    let reach = 2 * i128::from(R);
    let mut hit: Option<(i128, usize)> = None;
    for (j, b) in table.balls.iter().enumerate().skip(1) {
        if !b.on {
            continue;
        }
        let (dx, dy) = (i128::from(b.x - cue.x), i128::from(b.y - cue.y));
        let ahead = (dx * c1 + dy * s1) >> 30;
        let aside = (dx * s1 - dy * c1) >> 30;
        if ahead <= 0 || aside.abs() >= reach {
            continue;
        }
        let back = i128::from(isqrt((reach * reach - aside * aside) as u64));
        let d = (ahead - back).max(0);
        if hit.is_none_or(|(best, _)| d < best) {
            hit = Some((d, j));
        }
    }
    let to_cushion = |at: i64, dir: i128, size: i64| match dir {
        0 => i128::MAX,
        _ if dir > 0 => (i128::from(size - R - at) << 30) / dir,
        _ => (i128::from(R - at) << 30) / dir,
    };
    let (dx_wall, dy_wall) = (to_cushion(cue.x, c1, W), to_cushion(cue.y, s1, H));
    let wall = dx_wall.min(dy_wall).max(0);
    let d = hit.map_or(wall, |(d, _)| d.min(wall));
    let gx = cue.x + ((c1 * d) >> 30) as i64;
    let gy = cue.y + ((s1 * d) >> 30) as i64;
    let start = to_view(cue.x, cue.y);
    let ghost = to_view(gx, gy);
    let r = R / UNIT;
    if d > 2 * i128::from(R) {
        let (ax, ay) = along(start, (c, sn), r + 2);
        let (bx, by) = along(ghost, (c, sn), -(r + 2));
        s.line(ax, ay, bx, by, 2, GUIDE);
    }
    s.circle(ghost.0, ghost.1, r as i32, GUIDE, 2);
    match hit {
        Some((dh, j)) if dh <= wall => {
            // The ball goes along the line of centres, with what of the
            // speed lies along it; the cue ball glances off across it.
            let b = table.balls[j];
            let (nx, ny) = (b.x - gx, b.y - gy);
            let len = (isqrt((nx * nx + ny * ny) as u64) as i64).max(1);
            let n = ((nx << 30) / len, (ny << 30) / len);
            let cos = ((c * n.0 + sn * n.1) >> 30).max(0);
            let ball = view_of(&b);
            let (ax, ay) = along(ball, n, r + 2);
            let (bx, by) = along(ball, n, r + 2 + ((150 * cos) >> 30));
            s.line(ax, ay, bx, by, 2, GUIDE);
            let t = (c - ((cos * n.0) >> 30), sn - ((cos * n.1) >> 30));
            let (tx, ty) = along(ghost, t, 110);
            if (tx, ty) != ghost {
                s.line(ghost.0, ghost.1, tx, ty, 1, GUIDE_FAINT);
            }
        }
        _ => {
            // Off the cushion, unless it is a pocket's mouth.
            let side = dx_wall <= dy_wall;
            let mouth = if side {
                in_short_mouth(gy)
            } else {
                in_long_mouth(gx)
            };
            if !mouth {
                let back = if side { (-c, sn) } else { (c, -sn) };
                let (bx, by) = along(ghost, back, 90);
                s.line(ghost.0, ghost.1, bx, by, 1, GUIDE_FAINT);
            }
        }
    }
}

/// The cue behind the cue ball, drawn back further the harder the shot.
fn draw_cue(s: &mut Shapes, cue: Ball, aim: u32, power: u16) {
    let at = view_of(&cue);
    let dir = cos_sin(aim);
    let r = R / UNIT;
    let gap = r + 6 + i64::from(power) * 60 / 1000;
    let mut part = |from: i64, to: i64, width: i32, colour: u32, shift: i32| {
        let (ax, ay) = along(at, dir, -(gap + from));
        let (bx, by) = along(at, dir, -(gap + to));
        s.line(
            ax + shift,
            ay + shift,
            bx + shift,
            by + shift,
            width,
            colour,
        );
    };
    part(0, 400, 7, SHADOW, 4);
    part(0, 3, 5, CHALK, 0);
    part(3, 9, 5, IVORY, 0);
    part(9, 210, 6, SHAFT, 0);
    part(210, 216, 7, IVORY, 0);
    part(216, 400, 8, BUTT, 0);
}

const BACKGROUND: u32 = colour(0x15, 0x17, 0x1b);
const WOOD: u32 = colour(0x5a, 0x34, 0x1c);
const WOOD_DARK: u32 = colour(0x3a, 0x21, 0x11);
const CUSHION: u32 = colour(0x1a, 0x63, 0x36);
const CLOTH: u32 = colour(0x23, 0x80, 0x46);
const CLOTH_LINE: u32 = 0x55ff_ffff;
const SIGHT: u32 = colour(0xe6, 0xdc, 0xc4);
const POCKET: u32 = colour(0x08, 0x08, 0x08);
const POCKET_RIM: u32 = colour(0x24, 0x18, 0x10);
const SHADOW: u32 = 0x50_00_00_00;
const HIGHLIGHT: u32 = 0x99ff_ffff;
const IVORY: u32 = colour(0xf2, 0xee, 0xe0);
const INK: u32 = colour(0x10, 0x10, 0x10);
const GUIDE: u32 = 0xa0ff_ffff;
const GUIDE_FAINT: u32 = 0x60ff_ffff;
const CHALK: u32 = colour(0x3a, 0x6e, 0xc8);
const SHAFT: u32 = colour(0xd8, 0xb3, 0x7a);
const BUTT: u32 = colour(0x3b, 0x1f, 0x10);
const TEXT: u32 = colour(0xe6, 0xe8, 0xec);
const DIM: u32 = colour(0x9a, 0xa0, 0xae);
const ACCENT: u32 = colour(0xd9, 0x8a, 0x2b);
const TRACK: u32 = colour(0x30, 0x33, 0x3b);
const GONE: u32 = colour(0x4a, 0x4f, 0x5c);

const BALL_COLOURS: [u32; BALLS] = [
    colour(0xf4, 0xf1, 0xe6),
    colour(0xf2, 0xc0, 0x1e),
    colour(0x1f, 0x4f, 0xc8),
    colour(0xd3, 0x2f, 0x2f),
    colour(0x6a, 0x2d, 0x9c),
    colour(0xf0, 0x7a, 0x1a),
    colour(0x1e, 0x8a, 0x4c),
    colour(0x7b, 0x1f, 0x22),
    colour(0x10, 0x10, 0x10),
    colour(0xf2, 0xc0, 0x1e),
    colour(0x1f, 0x4f, 0xc8),
    colour(0xd3, 0x2f, 0x2f),
    colour(0x6a, 0x2d, 0x9c),
    colour(0xf0, 0x7a, 0x1a),
    colour(0x1e, 0x8a, 0x4c),
    colour(0x7b, 0x1f, 0x22),
];

/// A short text without an allocator.
pub struct Text {
    buf: [u8; 128],
    len: usize,
}

impl Text {
    pub const fn new() -> Text {
        Text {
            buf: [0; 128],
            len: 0,
        }
    }

    pub fn push(&mut self, s: &str) {
        for &b in s.as_bytes() {
            if self.len < self.buf.len() {
                self.buf[self.len] = b;
                self.len += 1;
            }
        }
    }

    pub fn number(&mut self, n: i64) {
        if n < 0 {
            self.push("-");
        }
        let mut digits = [0u8; 20];
        let mut k = 0;
        let mut v = n.unsigned_abs();
        loop {
            digits[k] = b'0' + (v % 10) as u8;
            k += 1;
            v /= 10;
            if v == 0 || k == digits.len() {
                break;
            }
        }
        while k > 0 {
            k -= 1;
            if self.len < self.buf.len() {
                self.buf[self.len] = digits[k];
                self.len += 1;
            }
        }
    }

    pub fn hex(&mut self, v: u64) {
        for k in (0..16).rev() {
            let d = ((v >> (k * 4)) & 0xf) as u8;
            if self.len < self.buf.len() {
                self.buf[self.len] = if d < 10 { b'0' + d } else { b'a' + d - 10 };
                self.len += 1;
            }
        }
    }

    pub fn as_str(&self) -> &str {
        // Only whole ASCII strings and digits are pushed, but a cut in the
        // middle of a character would end at the last whole one.
        match core::str::from_utf8(&self.buf[..self.len]) {
            Ok(s) => s,
            Err(e) => core::str::from_utf8(&self.buf[..e.valid_up_to()]).unwrap_or(""),
        }
    }
}

impl Default for Text {
    fn default() -> Self {
        Self::new()
    }
}

/// The view in the game's units, as one number for the host.
pub const fn view() -> i32 {
    (VIEW_W << 16) | VIEW_H
}
