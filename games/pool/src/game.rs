//! The game around the table: whose turn, aiming, the messages that carry
//! shots, the hashes that show both tables are the same, and drawing.
//!
//! Lockstep: a shot is applied when it comes back from the table in the
//! relay's order, the shooter's own included, never when it is made. Every
//! shot names the hash of the table it was aimed at, and every seated
//! player says the hash of the table after each shot; a difference stops
//! the game.

use crate::draw::{Shapes, colour};
use crate::fixed::{angle_of, cos_sin, isqrt};
use crate::physics::{BALLS, H, MM, POCKETS, R, Table, W};
use crate::rules::{Group, Last, MAX_SHOTS, Outcome, Rules};

/// What the game is given by its host.
pub trait Host {
    /// Hands bytes to everyone at the table; false if the host refused.
    fn send(&mut self, bytes: &[u8]) -> bool;
    fn draw(&mut self, shapes: &[u8]);
    fn log(&mut self, text: &str);
    fn finish(&mut self, text: &str);
}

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
pub const KEY_ENTER: i32 = 13;
pub const KEY_SPACE: i32 = 32;
pub const KEY_LEFT: i32 = 37;
pub const KEY_UP: i32 = 38;
pub const KEY_RIGHT: i32 = 39;
pub const KEY_DOWN: i32 = 40;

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
    drag: Option<(i32, i32)>,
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
            let mut text = Text::new();
            match self.rules.outcome {
                Outcome::Won(seat) => {
                    text.push("Player ");
                    text.number(i64::from(seat) + 1);
                    text.push(" wins");
                }
                Outcome::Draw => text.push("A draw: the game ran out of shots"),
                Outcome::Playing => {}
            }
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
                    Some((dx, dy)) => {
                        let (ex, ey) = (i64::from(x - dx), i64::from(y - dy));
                        let dist = isqrt((ex * ex + ey * ey) as u64) as i64;
                        self.power = (dist * 1000 / 250).clamp(0, 1000) as u16;
                    }
                    None => self.aim_at((x, y)),
                }
            }
            IN_DOWN if self.my_turn() => {
                self.aim_at((x, y));
                self.drag = Some((x, y));
                self.power = 0;
            }
            IN_UP => {
                if self.drag.take().is_some() && self.power > 10 {
                    self.shoot(host);
                }
            }
            IN_KEY => match key {
                KEY_LEFT => self.aim = self.aim.wrapping_sub(1 << 22),
                KEY_RIGHT => self.aim = self.aim.wrapping_add(1 << 22),
                KEY_UP => self.power = (self.power + 50).min(1000),
                KEY_DOWN => self.power = self.power.saturating_sub(50),
                KEY_SPACE | KEY_ENTER => self.shoot(host),
                _ => {}
            },
            _ => {}
        }
    }

    fn aim_at(&mut self, (x, y): (i32, i32)) {
        let cue = self.table.balls[0];
        if !cue.on {
            return;
        }
        let (cx, cy) = to_view(cue.x, cue.y);
        if (x, y) != (cx as i32, cy as i32) {
            self.aim = angle_of(i64::from(x) - cx, i64::from(y) - cy);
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
        let s = &mut self.shapes;
        s.clear();
        s.fill(colour(0x15, 0x17, 0x1b));
        // Wood, cloth, pockets.
        let (x0, y0) = (CLOTH_X as i32, CLOTH_Y as i32);
        let (cw, ch) = ((W / UNIT) as i32, (H / UNIT) as i32);
        s.rect(
            x0 - 30,
            y0 - 30,
            cw + 60,
            ch + 60,
            colour(0x5a, 0x34, 0x1c),
            18,
            0,
        );
        s.rect(
            x0 - 12,
            y0 - 12,
            cw + 24,
            ch + 24,
            colour(0x1d, 0x6b, 0x3a),
            6,
            0,
        );
        s.rect(x0, y0, cw, ch, colour(0x23, 0x80, 0x46), 0, 0);
        for (px, py, _) in POCKETS {
            let (vx, vy) = to_view(px, py);
            s.circle(vx as i32, vy as i32, 26, colour(0x08, 0x08, 0x08), 0);
        }
        let (hx, _) = to_view(W / 4, 0);
        s.line(
            hx as i32,
            y0,
            hx as i32,
            y0 + ch,
            1,
            colour(0x3f, 0x9a, 0x60),
        );
        let r = (R / UNIT) as i32;
        for (i, ball) in self.table.balls.iter().enumerate() {
            if !ball.on {
                continue;
            }
            let (vx, vy) = to_view(ball.x, ball.y);
            let (bx, by) = (vx as i32, vy as i32);
            let base = BALL_COLOURS[i];
            if (9..BALLS).contains(&i) {
                s.circle(bx, by, r, colour(0xf2, 0xee, 0xe0), 0);
                s.circle(bx, by, r * 2 / 3, base, 0);
            } else {
                s.circle(bx, by, r, base, 0);
            }
            if i > 0 {
                s.circle(bx, by, r / 2, colour(0xf2, 0xee, 0xe0), 0);
                let mut t = Text::new();
                t.number(i as i64);
                let off = if i >= 10 { 5 } else { 3 };
                s.text(bx - off, by - 5, 10, colour(0x10, 0x10, 0x10), t.as_str());
            }
        }
        // The cue and the line of aim, for whoever shoots from here.
        let cue = self.table.balls[0];
        if my_turn && cue.on {
            let (cx, cy) = to_view(cue.x, cue.y);
            let (c, sn) = cos_sin(self.aim);
            let at = |d: i64| {
                (
                    (cx + ((c * d) >> 30)) as i32,
                    (cy + ((sn * d) >> 30)) as i32,
                )
            };
            let (ax, ay) = at(i64::from(r) + 4);
            let (bx, by) = at(260);
            s.line(ax, ay, bx, by, 1, colour(0xff, 0xff, 0xff) & 0x80ff_ffff);
            let pull = 12 + i64::from(self.power) * 60 / 1000;
            let (tx, ty) = at(-(i64::from(r) + pull));
            let (ex, ey) = at(-(i64::from(r) + pull + 300));
            s.line(tx, ty, ex, ey, 7, colour(0xd8, 0xb3, 0x7a));
            s.line(
                tx,
                ty,
                at(-(i64::from(r) + pull + 12)).0,
                at(-(i64::from(r) + pull + 12)).1,
                7,
                colour(0x3a, 0x6e, 0xc8),
            );
        }
        // What is going on, along the bottom.
        let y = VIEW_H - 64;
        let mut t = Text::new();
        match (self.stopped, self.rules.outcome) {
            (Some(Stop::Differ(n)), _) => {
                t.push("Stopped: your games differ after shot ");
                t.number(i64::from(n));
            }
            (Some(Stop::Overrun), _) => t.push("Stopped: too many shots arrived at once"),
            (None, Outcome::Won(seat)) => {
                t.push("Player ");
                t.number(i64::from(seat) + 1);
                t.push(" wins!");
            }
            (None, Outcome::Draw) => t.push("A draw"),
            (None, Outcome::Playing) => {
                t.push("Player ");
                t.number(i64::from(self.rules.turn) + 1);
                if self.rolling {
                    t.push(" shot");
                } else if my_turn {
                    t.push(
                        " to shoot: aim with the pointer, drag back for power, or arrows and space",
                    );
                } else {
                    t.push(" to shoot");
                }
            }
        }
        s.text(40, y, 22, colour(0xe6, 0xe8, 0xec), t.as_str());
        let mut info = Text::new();
        for seat in 0..2u8 {
            info.push("Player ");
            info.number(i64::from(seat) + 1);
            info.push(match self.rules.groups[usize::from(seat)] {
                None => ": open",
                Some(Group::Solids) => ": solids",
                Some(Group::Stripes) => ": stripes",
            });
            info.push("   ");
        }
        info.push("shot ");
        info.number(i64::from(self.rules.shots));
        info.push(match self.rules.last {
            Last::None => "",
            Last::Potted => " (potted)",
            Last::Missed => " (missed)",
            Last::Foul => " (foul)",
        });
        s.text(40, y + 32, 16, colour(0x9a, 0xa0, 0xae), info.as_str());
        // Power.
        let px = VIEW_W - 260;
        s.rect(px, y + 2, 200, 18, colour(0x30, 0x33, 0x3b), 4, 0);
        s.rect(
            px,
            y + 2,
            i32::from(self.power) / 5,
            18,
            colour(0xd9, 0x8a, 0x2b),
            4,
            0,
        );
        s.text(px, y + 30, 16, colour(0x9a, 0xa0, 0xae), "power");
        host.draw(s.bytes());
    }
}

impl Default for Game {
    fn default() -> Self {
        Self::new()
    }
}

/// A place on the table in the game's view units.
fn to_view(x: i64, y: i64) -> (i64, i64) {
    (CLOTH_X + x / UNIT, CLOTH_Y + y / UNIT)
}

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
