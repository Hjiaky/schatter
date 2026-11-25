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
use crate::physics::{
    BALLS, Ball, FOOT_SPOT, H, HEAD_SPOT, MAX_SPEED, MM, MOUTH_CORNER, MOUTH_MIDDLE, POCKETS, R,
    RAIL_ALONG, RAIL_BACK, ROLL, SLIDE, SPIN_FULL, Table, W, in_long_mouth, in_short_mouth,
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

/// The picture is laid out in steps of 2 mm of table and drawn three
/// times as fine, 2/3 mm to a unit: finer than a pixel of most panels, so
/// that a slow ball glides rather than hops, and the pointer aims finely.
pub const FINE: i32 = 3;
/// A length of the layout in the units of the view.
const fn u(n: i32) -> i32 {
    n * FINE
}
/// The game's own space: the host scales it to the panel.
pub const VIEW_W: i32 = u(1200);
pub const VIEW_H: i32 = u(720);
/// Where the cloth is drawn, and how many µm-parts one step of the layout
/// is (2 mm).
const CLOTH_X: i64 = u(40) as i64;
const CLOTH_Y: i64 = u(40) as i64;
const UNIT: i64 = 2 * MM;
/// A ball's radius in the view.
const BALL_R: i32 = ((R * FINE as i64 + UNIT / 2) / UNIT) as i32;

pub const MSG_SHOT: u8 = 1;
pub const MSG_SETTLED: u8 = 2;
pub const SHOT_LEN: usize = 17;
pub const SETTLED_LEN: usize = 11;
const QUEUE: usize = 4;
/// Milliseconds of table simulated per frame call at most: a frame call
/// stays small however far behind the game is. A millisecond early in a
/// break, the dearest there is, takes about 150 000 instructions.
pub const MAX_STEPS_PER_FRAME: i64 = 40;
/// Milliseconds of table owed at most: the table runs with the clock, and
/// what one call could not simulate the next ones do, up to this much. A
/// longer wait (a window put away) is not caught up: the balls go on from
/// where they were.
pub const MAX_OWED: i64 = 250;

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
/// Letters come as their lower case: W strikes the cue ball higher, S
/// lower.
pub const KEY_W: i32 = b'w' as i32;
pub const KEY_S: i32 = b's' as i32;

/// How far the pointer is pulled back, in view units, for full power.
pub const PULL_FULL: i64 = u(250) as i64;
/// A drag that ends below this power is a click, not a shot.
const MIN_DRAG_POWER: u16 = 10;
/// What a step of the wheel and of the keys changes the power by.
const WHEEL_STEP: i32 = 25;
const KEY_STEP: u16 = 50;
/// What a key turns the cue by (a tenth of a degree, about), and changes
/// the spin by.
const AIM_STEP: u32 = 1 << 20;
const SPIN_STEP: i16 = 100;
/// The power a game starts with.
const POWER_START: u16 = 600;

/// Where the spin is shown and set: a cue ball in the panel, with a dot
/// where the cue will strike it.
const SPIN_AT: (i32, i32) = (u(906), VIEW_H - u(76) + u(15));
const SPIN_R: i32 = u(20);
/// How far from its middle the dot is at full spin.
const SPIN_REACH: i32 = u(12);

/// What `frame` answers, as bits.
pub const FRAME_AGAIN: i32 = 1;
pub const FRAME_YOUR_TURN: i32 = 2;
/// More of the table is owed than this call simulated: the host may call
/// again at once (a host that does not know the bit calls at its pace).
pub const FRAME_BEHIND: i32 = 4;

/// How long the cue takes to strike once a shot is let go of, how long it
/// is still seen after the ball has left, and how long a ball takes to
/// drop out of sight, in milliseconds.
const STROKE_MS: i64 = 90;
const CUE_FADE_MS: i64 = 350;
const FALL_MS: i64 = 220;

/// 1.0 for the parts of a ball's turn.
const Q: i32 = 1 << 14;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shot {
    pub seat: u8,
    pub number: u16,
    pub angle: u16,
    pub power: u16,
    /// -1000 (low: it comes back) to 1000 (high: it follows).
    pub spin: i16,
    pub hash: u64,
}

impl Shot {
    pub fn encode(&self) -> [u8; SHOT_LEN] {
        let mut b = [0u8; SHOT_LEN];
        b[0] = MSG_SHOT;
        b[1..3].copy_from_slice(&self.number.to_le_bytes());
        b[3..5].copy_from_slice(&self.angle.to_le_bytes());
        b[5..7].copy_from_slice(&self.power.to_le_bytes());
        b[7..9].copy_from_slice(&self.spin.to_le_bytes());
        b[9..17].copy_from_slice(&self.hash.to_le_bytes());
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
        eat(&ball.sx.to_le_bytes());
        eat(&ball.sy.to_le_bytes());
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

/// How a ball lies: where its number points, and for a striped ball the
/// axis of its stripe, each a direction of length 2^14 (x and y as on the
/// table, z up, towards whoever looks). Only for drawing; nothing on the
/// table depends on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lie {
    p: [i32; 3],
    q: [i32; 3],
}

impl Lie {
    /// The number up, the stripe across.
    const UP: Lie = Lie {
        p: [0, 0, Q],
        q: [0, Q, 0],
    };

    /// As a ball lies in the rack: every one a little differently.
    fn racked(ball: usize) -> Lie {
        let turn = cos_sin((ball as u32).wrapping_mul(0x9e37_79b9));
        let lean = cos_sin((ball as u32).wrapping_mul(0x51ed_270b));
        let (c, s) = ((turn.0 >> 16) as i32, (turn.1 >> 16) as i32);
        let mut lie = Lie {
            p: [c * 2 / 5, s * 2 / 5, Q * 9 / 10],
            q: [(lean.0 >> 16) as i32, (lean.1 >> 16) as i32, 0],
        };
        lie.square();
        lie
    }

    /// Both of length one again, and the axis square to the number.
    fn square(&mut self) {
        unit(&mut self.p);
        let d = (self.q[0] * self.p[0] + self.q[1] * self.p[1] + self.q[2] * self.p[2]) >> 14;
        for a in 0..3 {
            self.q[a] -= (self.p[a] * d) >> 14;
        }
        unit(&mut self.q);
    }

    /// A millisecond of a ball's roll (`sx`, `sy`): it turns about the
    /// level axis square to it, by its roll over its radius.
    fn turn(&mut self, sx: i64, sy: i64) {
        let wx = (-sy * i64::from(Q) / R) as i32;
        let wy = (sx * i64::from(Q) / R) as i32;
        for v in [&mut self.p, &mut self.q] {
            let [x, y, z] = *v;
            *v = [
                x + ((wy * z) >> 14),
                y - ((wx * z) >> 14),
                z + ((wx * y - wy * x) >> 14),
            ];
        }
        self.square();
    }

    /// The third direction, square to both.
    fn third(&self) -> [i32; 3] {
        let (p, q) = (self.p, self.q);
        [
            (p[1] * q[2] - p[2] * q[1]) >> 14,
            (p[2] * q[0] - p[0] * q[2]) >> 14,
            (p[0] * q[1] - p[1] * q[0]) >> 14,
        ]
    }
}

/// Brings a direction back to length 2^14; one of no length points up.
fn unit(v: &mut [i32; 3]) {
    let [x, y, z] = v.map(i64::from);
    let len = isqrt((x * x + y * y + z * z) as u64) as i64;
    *v = if len == 0 {
        [0, 0, Q]
    } else {
        [x, y, z].map(|a| (a * i64::from(Q) / len) as i32)
    };
}

/// What the pointer holds while it is down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drag {
    /// The cue, pulled back from here.
    Cue(i32, i32),
    /// The dot on the cue ball in the panel.
    Spin,
}

/// The last strike, for drawing the cue go through: where the cue ball
/// was, where the cue pointed, and when.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Struck {
    at: (i32, i32),
    aim: u32,
    when: i64,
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
    spin: i16,
    pointer: (i32, i32),
    /// What the pointer holds, and the power before a pull, which a pull
    /// that is let go of without pulling gives back.
    drag: Option<Drag>,
    held: u16,
    last_now: Option<i64>,
    /// Milliseconds of table the clock is ahead of the table.
    owed: i64,
    stopped: Option<Stop>,
    finished: bool,
    /// For drawing only, none of it in the state hash: the milliseconds
    /// the frames have counted, how each ball lies, when each last
    /// dropped, when this seat's cue began its stroke, and the last strike.
    clock: i64,
    lies: [Lie; BALLS],
    fell: [Option<i64>; BALLS],
    stroke: Option<i64>,
    struck: Option<Struck>,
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
            power: POWER_START,
            spin: 0,
            pointer: (0, 0),
            drag: None,
            held: POWER_START,
            last_now: None,
            owed: 0,
            stopped: None,
            finished: false,
            clock: 0,
            lies: [Lie::UP; BALLS],
            fell: [None; BALLS],
            stroke: None,
            struck: None,
            shapes: Shapes::new(),
        }
    }

    pub fn start(&mut self, seats: i32, me: i32) {
        *self = Game::new();
        self.seats = seats.clamp(0, 2) as u8;
        self.me = (0..i32::from(self.seats)).contains(&me).then_some(me as u8);
        self.table = Table::racked();
        self.hashes[0] = hash(&self.table, &self.rules);
        for (ball, lie) in self.lies.iter_mut().enumerate() {
            *lie = Lie::racked(ball);
        }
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

    /// The spin the next shot would have, -1000 to 1000.
    pub fn spin(&self) -> i16 {
        self.spin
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
                    spin: u16_at(bytes, 7) as i16,
                    hash: u64_at(bytes, 9),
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
            self.struck = Some(Struck {
                at: view_of(&self.table.balls[0]),
                aim: u32::from(shot.angle) << 16,
                when: self.clock,
            });
            self.stroke = None;
            if Some(shot.seat) == self.me {
                // The next shot is struck in the middle unless asked.
                self.spin = 0;
            }
            self.table.strike(shot.angle, shot.power, shot.spin);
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
                    Some(Drag::Cue(fx, fy)) => self.power = self.pulled((fx, fy), (x, y)),
                    Some(Drag::Spin) => self.spin_at(y),
                    None => self.aim_at((x, y)),
                }
            }
            IN_DOWN if self.my_turn() => {
                self.pointer = (x, y);
                let (dx, dy) = (
                    i64::from(x) - i64::from(SPIN_AT.0),
                    i64::from(y) - i64::from(SPIN_AT.1),
                );
                let reach = i64::from(SPIN_R + u(6));
                if dx.abs() <= reach && dy.abs() <= reach {
                    self.drag = Some(Drag::Spin);
                    self.spin_at(y);
                } else {
                    self.aim_at((x, y));
                    self.drag = Some(Drag::Cue(x, y));
                    self.held = self.power;
                    self.power = 0;
                }
            }
            IN_UP => {
                if let Some(Drag::Cue(..)) = self.drag.take() {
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
                    if let Some(Drag::Cue(..)) = self.drag.take() {
                        self.power = self.held;
                    }
                }
                KEY_LEFT => self.aim = self.aim.wrapping_sub(AIM_STEP),
                KEY_RIGHT => self.aim = self.aim.wrapping_add(AIM_STEP),
                KEY_UP => self.power = (self.power + KEY_STEP).min(1000),
                KEY_DOWN => self.power = self.power.saturating_sub(KEY_STEP),
                KEY_W => self.spin = (self.spin + SPIN_STEP).min(1000),
                KEY_S => self.spin = (self.spin - SPIN_STEP).max(-1000),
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

    /// The spin of a pointer at height `y` over the cue ball in the panel:
    /// above its middle is high.
    fn spin_at(&mut self, y: i32) {
        let up = (i64::from(SPIN_AT.1) - i64::from(y))
            .clamp(-i64::from(SPIN_REACH), i64::from(SPIN_REACH));
        self.spin = (up * 1000 / i64::from(SPIN_REACH)) as i16;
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
            spin: self.spin,
            hash: self.hashes[usize::from(self.rules.shots)],
        };
        if host.send(&shot.encode()) {
            self.sent = true;
            self.stroke = Some(self.clock);
        }
    }

    /// Time passes: the table moves with the clock, and the frame is drawn.
    pub fn frame(&mut self, now_ms: i64, host: &mut dyn Host) -> i32 {
        let elapsed = match self.last_now {
            Some(last) => now_ms.saturating_sub(last).clamp(0, 1000),
            None => 16,
        };
        self.last_now = Some(now_ms);
        self.clock = self.clock.saturating_add(elapsed);
        // As fast as life: every millisecond of the clock is one of the
        // table, and what a call cannot simulate is owed to the next. A
        // table with shots waiting is behind the others': it hurries.
        self.owed = match (self.rolling, self.queue[0]) {
            (false, _) => 0,
            (true, Some(_)) => MAX_OWED,
            (true, None) => (self.owed + elapsed).min(MAX_OWED),
        };
        let mut budget = self.owed.min(MAX_STEPS_PER_FRAME);
        while self.rolling && budget > 0 {
            let potted = usize::from(self.table.events.n_potted);
            self.table.step();
            budget -= 1;
            self.owed -= 1;
            for (lie, ball) in self.lies.iter_mut().zip(&self.table.balls) {
                if ball.on && (ball.sx != 0 || ball.sy != 0) {
                    lie.turn(ball.sx, ball.sy);
                }
            }
            for ball in self.table.events.potted().iter().skip(potted) {
                if let Some(fell) = self.fell.get_mut(usize::from(*ball)) {
                    *fell = Some(self.clock);
                }
            }
            if self.table.settled() {
                self.settle(host);
                self.next_shot(host);
            }
        }
        if !self.rolling {
            self.owed = 0;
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
        // What is still being shown of what is over.
        let clock = self.clock;
        let mut showing = false;
        for fell in &mut self.fell {
            if fell.is_some_and(|at| clock - at >= FALL_MS) {
                *fell = None;
            }
            showing |= fell.is_some();
        }
        if self.struck.is_some_and(|s| clock - s.when >= CUE_FADE_MS) {
            self.struck = None;
        }
        showing |= self.struck.is_some();
        showing |= self.stroke.is_some_and(|at| clock - at < STROKE_MS);
        self.draw(host);
        let mut out = 0;
        if self.rolling || self.queue[0].is_some() || showing {
            out |= FRAME_AGAIN;
        }
        if self.rolling && self.owed > 0 {
            out |= FRAME_BEHIND;
        }
        if self.my_turn() {
            out |= FRAME_YOUR_TURN;
        }
        out
    }

    fn draw(&mut self, host: &mut dyn Host) {
        let my_turn = self.my_turn();
        let (status, said) = self.status();
        let (table, rules, me, clock) = (self.table, self.rules, self.me, self.clock);
        let playing = rules.outcome == Outcome::Playing && self.stopped.is_none();
        let show_power = my_turn || self.drag.is_some();
        let s = &mut self.shapes;
        s.clear();
        s.fill(BACKGROUND);
        draw_table(s);
        let r = BALL_R;
        // Balls on their way down a pocket: smaller and darker as they go.
        for (i, fell) in self.fell.iter().enumerate() {
            let Some(at) = *fell else { continue };
            let t = (clock - at).clamp(0, FALL_MS);
            let (x, y) = table.sunk[i];
            let Some(&(px, py, _)) = POCKETS
                .iter()
                .min_by_key(|(px, py, _)| (px - x).abs() + (py - y).abs())
            else {
                continue;
            };
            let (x, y) = (x + (px - x) * t / FALL_MS, y + (py - y) * t / FALL_MS);
            let (vx, vy) = to_view(x, y);
            let small = r - (i64::from(r) * 2 * t / (5 * FALL_MS)) as i32;
            draw_ball(s, i, vx, vy, small, &self.lies[i], true);
            let dark = (200 * t / FALL_MS) as u32;
            s.circle(vx, vy, small + 1, dark << 24, 0);
        }
        // Shadows first, so that none falls on a ball; where the cue ball
        // would go, for whoever shoots from here, on the cloth under the
        // balls; the cue over them.
        for ball in table.balls.iter().filter(|b| b.on) {
            let (x, y) = view_of(ball);
            s.circle(x + u(2), y + u(3), r, SHADOW, 0);
        }
        let cue = table.balls[0];
        let aiming = my_turn && cue.on;
        if aiming {
            draw_guide(s, &table, self.aim, self.power, self.spin);
        }
        for (i, ball) in table.balls.iter().enumerate() {
            if ball.on {
                let (x, y) = view_of(ball);
                draw_ball(s, i, x, y, r, &self.lies[i], true);
            }
        }
        // The cue: drawn back by the power while it aims; forward to the
        // ball once the shot is let go of, until the table says it was
        // played; and through where the ball was for a moment after any
        // strike, this seat's or another's.
        let back = i64::from(u(6)) + i64::from(self.power) * i64::from(u(60)) / 1000;
        if aiming {
            draw_cue(s, view_of(&cue), self.aim, back, 255);
        } else if self.sent && cue.on && !self.rolling {
            let t = self
                .stroke
                .map_or(STROKE_MS, |at| (clock - at).clamp(0, STROKE_MS));
            let left = (STROKE_MS - t) * (STROKE_MS - t);
            draw_cue(
                s,
                view_of(&cue),
                self.aim,
                back * left / (STROKE_MS * STROKE_MS),
                255,
            );
        } else if let Some(struck) = self.struck {
            let t = (clock - struck.when).clamp(0, CUE_FADE_MS);
            let through = -i64::from(u(14)) * t.min(120) / 120;
            let alpha = 255 - 255 * t / CUE_FADE_MS;
            draw_cue(s, struck.at, struck.aim, through, alpha as u32);
        }

        // Along the bottom: what goes on, the players, the spin, the power.
        let y = VIEW_H - u(76);
        s.text(u(40), y, u(18), TEXT, status.as_str());
        s.text(u(40), y + u(34), u(15), DIM, said.as_str());
        for seat in 0..2u8 {
            let cy = y + u(11) + u(32) * i32::from(seat);
            let x = u(548);
            let up = playing && rules.turn == seat;
            if up {
                s.polygon(&[(x, cy - u(6)), (x + u(9), cy), (x, cy + u(6))], ACCENT);
            }
            let mut name = Text::new();
            player(&mut name, seat);
            if me == Some(seat) {
                name.push(" (you)");
            }
            s.text(
                x + u(16),
                cy - u(9),
                u(15),
                if up { TEXT } else { DIM },
                name.as_str(),
            );
            let bx = x + u(152);
            match rules.left(seat, &table) {
                (Some(group), _, on_eight) => {
                    for (k, b) in (1..16u8).filter(|b| group.has(*b)).enumerate() {
                        let x = bx + u(19) * k as i32;
                        if table.balls[usize::from(b)].on {
                            draw_ball(s, usize::from(b), x, cy, u(8), &Lie::UP, false);
                        } else {
                            s.circle(x, cy, u(7), GONE, u(1));
                        }
                    }
                    if on_eight {
                        // Ringed, to be seen on the dark.
                        let x = bx + u(19) * 7 + u(6);
                        s.circle(x, cy, u(10), DIM, 0);
                        draw_ball(s, 8, x, cy, u(8), &Lie::UP, false);
                    }
                }
                (None, _, _) => s.text(bx - u(8), cy - u(9), u(15), DIM, "open table"),
            }
        }
        let px = VIEW_W - u(250);
        if show_power {
            // Where the cue strikes the cue ball: above its middle the
            // ball follows, below it comes back.
            let (sx, sy) = SPIN_AT;
            s.circle(sx, sy, SPIN_R, IVORY, 0);
            s.circle(sx, sy, SPIN_R, RIM, u(1));
            s.line(sx - u(4), sy, sx + u(4), sy, u(1), SPIN_MARK);
            s.line(sx, sy - u(4), sx, sy + u(4), u(1), SPIN_MARK);
            let dot = sy - i32::from(self.spin) * SPIN_REACH / 1000;
            s.circle(sx, dot, u(5), CHALK, 0);
            s.text(sx - u(14), y + u(40), u(12), DIM, "W / S");
            s.rect(px, y + u(4), u(200), u(14), TRACK, u(4), 0);
            s.rect(
                px,
                y + u(4),
                i32::from(self.power) * u(200) / 1000,
                u(14),
                ACCENT,
                u(4),
                0,
            );
            let mut t = Text::new();
            t.push("power ");
            t.number(i64::from(self.power) / 10);
            t.push("%");
            s.text(px, y + u(34), u(15), DIM, t.as_str());
        }
        let mut t = Text::new();
        t.push("shot ");
        t.number(i64::from(rules.shots) + i64::from(playing));
        s.text(px + u(130), y + u(34), u(15), DIM, t.as_str());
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
                    said.push("Aim with the pointer, pull back to shoot. W/S: spin.");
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
    let fine = i64::from(FINE);
    (
        (CLOTH_X + (x * fine).div_euclid(UNIT)) as i32,
        (CLOTH_Y + (y * fine).div_euclid(UNIT)) as i32,
    )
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

/// How deep a cushion is drawn, and how far its ends at a corner and at a
/// middle pocket run back along it: the faces of the pockets.
const CUSHION_DEEP: i64 = 24 * MM;
const CORNER_FACE: i64 = 32 * MM;
const MIDDLE_FACE: i64 = 6 * MM;

/// The wood, the cloth, the cushions with their gaps, the pockets, the
/// sights on the rails and the spots.
fn draw_table(s: &mut Shapes) {
    let (x0, y0) = (CLOTH_X as i32, CLOTH_Y as i32);
    let (cw, ch) = (
        (W * i64::from(FINE) / UNIT) as i32,
        (H * i64::from(FINE) / UNIT) as i32,
    );
    let deep = (CUSHION_DEEP * i64::from(FINE) / UNIT) as i32;
    s.rect(
        x0 - u(38),
        y0 - u(38),
        cw + u(76),
        ch + u(76),
        WOOD,
        u(22),
        0,
    );
    s.rect(
        x0 - deep - u(2),
        y0 - deep - u(2),
        cw + 2 * deep + u(4),
        ch + 2 * deep + u(4),
        WOOD_DARK,
        u(5),
        0,
    );
    // The cloth runs under the cushions and on into the pockets.
    s.rect(
        x0 - deep,
        y0 - deep,
        cw + 2 * deep,
        ch + 2 * deep,
        CLOTH,
        u(3),
        0,
    );
    let head = to_view(HEAD_SPOT.0, HEAD_SPOT.1);
    let foot = to_view(FOOT_SPOT.0, FOOT_SPOT.1);
    s.line(head.0, y0, head.0, y0 + ch, u(1), CLOTH_LINE);
    s.circle(head.0, head.1, u(2), CLOTH_LINE, 0);
    s.circle(foot.0, foot.1, u(2), CLOTH_LINE, 0);
    for (px, py, catch) in POCKETS {
        let (x, y) = to_view(px, py);
        // A ball drops with its centre over the hole: a little before
        // the edge that is drawn.
        let r = ((catch - 10 * MM) * i64::from(FINE) / UNIT) as i32;
        s.circle(x, y, r + u(2), POCKET_RIM, 0);
        s.circle(x, y, r, POCKET, 0);
    }
    // Six cushions: two along each long side, one along each short one,
    // each with its nose on the edge of the cloth and its ends cut back.
    for flip_y in [false, true] {
        for flip_x in [false, true] {
            let at = |x: i64, y: i64| {
                to_view(
                    if flip_x { W - x } else { x },
                    if flip_y { H - y } else { y },
                )
            };
            let nose = [at(MOUTH_CORNER, 0), at(W / 2 - MOUTH_MIDDLE, 0)];
            s.polygon(
                &[
                    nose[0],
                    nose[1],
                    at(W / 2 - MOUTH_MIDDLE + MIDDLE_FACE, -CUSHION_DEEP),
                    at(MOUTH_CORNER - CORNER_FACE, -CUSHION_DEEP),
                ],
                CUSHION,
            );
            s.line(
                nose[0].0,
                nose[0].1,
                nose[1].0,
                nose[1].1,
                u(1),
                CUSHION_NOSE,
            );
            if !flip_y {
                let nose = [at(0, MOUTH_CORNER), at(0, H - MOUTH_CORNER)];
                s.polygon(
                    &[
                        nose[0],
                        nose[1],
                        at(-CUSHION_DEEP, H - MOUTH_CORNER + CORNER_FACE),
                        at(-CUSHION_DEEP, MOUTH_CORNER - CORNER_FACE),
                    ],
                    CUSHION,
                );
                s.line(
                    nose[0].0,
                    nose[0].1,
                    nose[1].0,
                    nose[1].1,
                    u(1),
                    CUSHION_NOSE,
                );
            }
        }
    }
    for k in 1..8 {
        if k != 4 {
            let x = x0 + cw * k / 8;
            s.circle(x, y0 - u(26), u(3), SIGHT, 0);
            s.circle(x, y0 + ch + u(26), u(3), SIGHT, 0);
        }
    }
    for k in 1..4 {
        let y = y0 + ch * k / 4;
        s.circle(x0 - u(26), y, u(3), SIGHT, 0);
        s.circle(x0 + cw + u(26), y, u(3), SIGHT, 0);
    }
}

/// Twenty-four directions round a circle: cosine and sine, times 2^14.
const RING: [(i32, i32); 24] = [
    (16384, 0),
    (15826, 4240),
    (14189, 8192),
    (11585, 11585),
    (8192, 14189),
    (4240, 15826),
    (0, 16384),
    (-4240, 15826),
    (-8192, 14189),
    (-11585, 11585),
    (-14189, 8192),
    (-15826, 4240),
    (-16384, 0),
    (-15826, -4240),
    (-14189, -8192),
    (-11585, -11585),
    (-8192, -14189),
    (-4240, -15826),
    (0, -16384),
    (4240, -15826),
    (8192, -14189),
    (11585, -11585),
    (14189, -8192),
    (15826, -4240),
];

/// What one sees from above of a round patch on a ball at `(x, y)` of
/// radius `r`: the patch lies round the direction `c` and is as wide as
/// the angle whose cosine and sine are `cos` and `sin` (times 2^14). What
/// of its edge is on the far side is drawn along the ball's rim.
fn patch(
    s: &mut Shapes,
    (x, y, r): (i32, i32, i32),
    c: [i32; 3],
    (cos, sin): (i32, i32),
    colour: u32,
) {
    // Two directions square to `c` and to each other.
    let level = isqrt((c[0] * c[0] + c[1] * c[1]) as u64) as i32;
    let e1 = if level < 64 {
        [Q, 0, 0]
    } else {
        [c[1] * Q / level, -c[0] * Q / level, 0]
    };
    let e2 = [
        (-c[2] * e1[1]) >> 14,
        (c[2] * e1[0]) >> 14,
        (c[0] * e1[1] - c[1] * e1[0]) >> 14,
    ];
    let mut points = [(0, 0); RING.len()];
    let mut seen = false;
    for (point, (ct, st)) in points.iter_mut().zip(RING) {
        let mut v = [0i32; 3];
        for a in 0..3 {
            v[a] = (c[a] * cos + ((e1[a] * ct + e2[a] * st) >> 14) * sin) >> 14;
        }
        if v[2] >= 0 {
            seen = true;
        } else {
            let flat = isqrt((v[0] * v[0] + v[1] * v[1]) as u64) as i32;
            if flat > 0 {
                v[0] = v[0] * Q / flat;
                v[1] = v[1] * Q / flat;
            }
        }
        *point = (
            x + ((v[0] * r + Q / 2) >> 14),
            y + ((v[1] * r + Q / 2) >> 14),
        );
    }
    if seen {
        s.polygon(&points, colour);
    }
}

/// How wide the patches are: a stripe leaves a white cap of 48° at each
/// end of its axis (narrower than on a real ball, so that some of its
/// colour shows however it lies, and it is never taken for the cue ball);
/// the white round a number is 25° wide; the cue ball's spots are 9°
/// wide.
const CAP: (i32, i32) = (10963, 12176);
const SPOT_STRIPE: (i32, i32) = (14849, 6924);
const SPOT_PLAIN: (i32, i32) = (14849, 6924);
const SPECK: (i32, i32) = (16182, 2563);

/// Ball `i` at `(x, y)`, of radius `r`, lying as `lie` says, with its
/// number or without.
fn draw_ball(s: &mut Shapes, i: usize, x: i32, y: i32, r: i32, lie: &Lie, number: bool) {
    let Some(&base) = BALL_COLOURS.get(i) else {
        return;
    };
    let at = (x, y, r);
    s.circle(x, y, r, base, 0);
    let striped = (9..BALLS).contains(&i);
    if striped {
        patch(s, at, lie.q, CAP, IVORY);
        patch(s, at, lie.q.map(|a| -a), CAP, IVORY);
    }
    if i == 0 && number {
        // The cue ball has six spots, to see how it turns.
        let third = lie.third();
        for c in [lie.p, lie.q, third] {
            patch(s, at, c, SPECK, CUE_SPOT);
            patch(s, at, c.map(|a| -a), SPECK, CUE_SPOT);
        }
    }
    if number && i > 0 {
        patch(
            s,
            at,
            lie.p,
            if striped { SPOT_STRIPE } else { SPOT_PLAIN },
            IVORY,
        );
        // The number itself while it faces up enough to be read.
        if lie.p[2] > Q * 7 / 10 {
            let mut t = Text::new();
            t.number(i as i64);
            // Two digits a little smaller, to stay on the white.
            let (size, digits) = if i >= 10 {
                (r * 4 / 7, 2)
            } else {
                (r * 5 / 7, 1)
            };
            let size = size * lie.p[2] / Q;
            s.text(
                x + ((lie.p[0] * r) >> 14) - size * 11 * digits / 40,
                y + ((lie.p[1] * r) >> 14) - size * 3 / 5,
                size,
                INK,
                t.as_str(),
            );
        }
    }
    // Light from above, to the left, and the rim a little darker.
    s.circle(x - r * 2 / 5, y - r * 2 / 5, (r / 5).max(1), HIGHLIGHT, 0);
    s.circle(x, y, r, RIM, (r / 14).max(1));
}

/// The speed and the roll a cue ball struck at `v0` with the roll `s0`
/// (both along its way) has after `d` of it; or how far it gets, if it
/// stops before. As the table would have it, but for the rounding.
fn arrive(v0: i64, s0: i64, d: i64) -> Result<(i64, i64), i64> {
    // It slides until velocity and roll are the same, then rolls.
    let slide_ms = 2 * (v0 - s0).abs() / (7 * SLIDE);
    let rolling = (5 * v0 + 2 * s0) / 7;
    let slid = (v0 + rolling) / 2 * slide_ms;
    if d < slid {
        let gain = if v0 > s0 { -1 } else { 1 };
        let v = isqrt((v0 * v0 + gain * 2 * SLIDE * d).max(0) as u64) as i64;
        return Ok((v, s0 + 5 * (v0 - v) / 2));
    }
    let left = rolling * rolling - 2 * ROLL * (d - slid);
    if left <= 0 {
        return Err(slid + rolling * rolling / (2 * ROLL));
    }
    let v = isqrt(left as u64) as i64;
    Ok((v, v))
}

/// Where the cue ball would go: a line to the first ball it would touch,
/// with a ghost of the cue ball where they meet, the way that ball would
/// go and the way the cue ball would go on, bending as its roll takes
/// hold: forward when it rolls or was struck high, back when it was struck
/// low; or a line to the first cushion and the way back from it; or to
/// where it would stop, if it gets nowhere. Only drawn: it knows nothing
/// of the balls behind the first, and changes nothing.
fn draw_guide(s: &mut Shapes, table: &Table, aim: u32, power: u16, spin: i16) {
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
    let mut d = hit.map_or(wall, |(d, _)| d.min(wall));
    // How it gets there: still sliding, rolling, or not at all.
    let v0 = Table::speed_of(power);
    let s0 = v0 * i64::from(spin.clamp(-1000, 1000)) * SPIN_FULL.0 / (1000 * SPIN_FULL.1);
    let there = arrive(v0, s0, d.min(i128::from(4 * W)) as i64);
    if let Err(stops) = there {
        d = d.min(i128::from(stops));
    }
    let gx = cue.x + ((c1 * d) >> 30) as i64;
    let gy = cue.y + ((s1 * d) >> 30) as i64;
    let start = to_view(cue.x, cue.y);
    let ghost = to_view(gx, gy);
    let r = i64::from(BALL_R);
    let gap = r + i64::from(u(2));
    if d > 2 * i128::from(R) {
        let (ax, ay) = along(start, (c, sn), gap);
        let (bx, by) = along(ghost, (c, sn), -gap);
        s.line(ax, ay, bx, by, u(2), GUIDE);
    }
    s.circle(ghost.0, ghost.1, BALL_R, GUIDE, u(2));
    let Ok((v, roll)) = there else { return };
    match hit {
        Some((dh, j)) if dh <= wall => {
            // The ball goes along the line of centres, with what of the
            // speed lies along it.
            let b = table.balls[j];
            let (nx, ny) = (b.x - gx, b.y - gy);
            let len = (isqrt((nx * nx + ny * ny) as u64) as i64).max(1);
            let n = ((nx << 30) / len, (ny << 30) / len);
            let cos = ((c * n.0 + sn * n.1) >> 30).max(0);
            let ball = view_of(&b);
            let (ax, ay) = along(ball, n, gap);
            let (bx, by) = along(ball, n, gap + ((i64::from(u(150)) * cos) >> 30));
            s.line(ax, ay, bx, by, u(2), GUIDE);
            // The cue ball keeps what lies across it, and its roll: the
            // cloth bends its way until the two agree.
            let given = ((v * cos) >> 30) * 97 / 100;
            let (wx, wy) = (
                ((v * c) >> 30) - ((given * n.0) >> 30),
                ((v * sn) >> 30) - ((given * n.1) >> 30),
            );
            let (rx, ry) = ((roll * c) >> 30, (roll * sn) >> 30);
            draw_bend(s, (gx, gy), (wx, wy), (rx, ry));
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
                let (into, keep) = (
                    RAIL_BACK.0 * 20 / RAIL_BACK.1,
                    RAIL_ALONG.0 * 20 / RAIL_ALONG.1,
                );
                let back = if side {
                    (-c * into / 20, sn * keep / 20)
                } else {
                    (c * keep / 20, -sn * into / 20)
                };
                let (bx, by) = along(ghost, back, i64::from(u(110)));
                s.line(ghost.0, ghost.1, bx, by, u(1), GUIDE_FAINT);
            }
        }
    }
}

/// The way of a ball from `from` with the velocity `v` and the roll `roll`
/// while the cloth brings the two together, and a little of the straight
/// way after.
fn draw_bend(s: &mut Shapes, from: (i64, i64), v: (i64, i64), roll: (i64, i64)) {
    const STEPS: i64 = 24;
    let (ux, uy) = (v.0 - roll.0, v.1 - roll.1);
    let slip = (isqrt((ux * ux + uy * uy) as u64) as i64).max(1);
    let slide_ms = 2 * slip / (7 * SLIDE);
    let (ax, ay) = (SLIDE * ux / slip, SLIDE * uy / slip);
    let on_cloth = |x: i64, y: i64| (R..=W - R).contains(&x) && (R..=H - R).contains(&y);
    let mut last = to_view(from.0, from.1);
    for k in 1..=STEPS {
        let t = slide_ms * k / STEPS;
        let (x, y) = (
            from.0 + v.0 * t - ax * t * t / 2,
            from.1 + v.1 * t - ay * t * t / 2,
        );
        if !on_cloth(x, y) {
            return;
        }
        let next = to_view(x, y);
        if next != last {
            s.line(last.0, last.1, next.0, next.1, u(1), GUIDE_FAINT);
        }
        last = next;
    }
    let (fx, fy) = ((5 * v.0 + 2 * roll.0) / 7, (5 * v.1 + 2 * roll.1) / 7);
    let speed = isqrt((fx * fx + fy * fy) as u64) as i64;
    if speed > MM / 20 {
        let (ex, ey) = along(
            last,
            ((fx << 30) / speed, (fy << 30) / speed),
            i64::from(u(70)),
        );
        s.line(last.0, last.1, ex, ey, u(1), GUIDE_FAINT);
    }
}

/// The cue behind a ball at `at`, its tip `back` view units from the ball
/// (less than nothing: through where the ball was), as solid as `alpha`
/// of 255.
fn draw_cue(s: &mut Shapes, at: (i32, i32), aim: u32, back: i64, alpha: u32) {
    let dir = cos_sin(aim);
    let gap = i64::from(BALL_R) + back;
    let fade = |colour: u32| {
        let a = (colour >> 24) * alpha.min(255) / 255;
        (colour & 0x00ff_ffff) | (a << 24)
    };
    let mut part = |from: i32, to: i32, width: i32, colour: u32, shift: i32| {
        let (ax, ay) = along(at, dir, -(gap + i64::from(u(from))));
        let (bx, by) = along(at, dir, -(gap + i64::from(u(to))));
        s.line(
            ax + shift,
            ay + shift,
            bx + shift,
            by + shift,
            u(width),
            fade(colour),
        );
    };
    part(0, 400, 7, SHADOW, u(4));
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
const CUSHION_NOSE: u32 = 0x30ff_ffff;
const RIM: u32 = 0x4000_0000;
const CUE_SPOT: u32 = colour(0xc0, 0x39, 0x2b);
const SPIN_MARK: u32 = 0x3000_0000;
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
