//! The game as its host sees it: a lobby in which every player picks a
//! team, then the match. Only commands travel; every client applies them
//! when they come back from the table, in the table's order, its own
//! included, and each then computes the same arena.

use crate::data::*;
use crate::draw::{Shapes, Text};
use crate::fixed::angle_of;
use crate::world::*;

/// What a game gets from its host.
pub trait Host {
    fn send(&mut self, bytes: &[u8]) -> bool;
    fn draw(&mut self, shapes: &[u8]);
    fn log(&mut self, text: &str);
    fn finish(&mut self, text: &str);
    fn sound(&mut self, kind: i32, volume: i32);
    /// Bytes this machine made up; never part of what is shared but through a message.
    fn random(&mut self, out: &mut [u8]);
}

pub const VIEW_W: i32 = 3840;
pub const VIEW_H: i32 = 2160;
/// Where the bar along the bottom begins.
pub const HUD_Y: i32 = 1640;

pub const fn view() -> i32 {
    VIEW_W << 16 | VIEW_H
}

pub const IN_MOVE: i32 = 1;
pub const IN_DOWN: i32 = 2;
pub const IN_UP: i32 = 3;
pub const IN_KEY: i32 = 4;
/// A key let go of.
pub const IN_KEY_UP: i32 = 5;
pub const IN_WHEEL: i32 = 6;
/// The language of the window, as the host says it once: 0 English, 1 German.
pub const IN_LANGUAGE: i32 = 7;
pub const KEY_ENTER: i32 = 13;
pub const KEY_SPACE: i32 = 32;
pub const KEY_LEFT: i32 = 37;
pub const KEY_UP: i32 = 38;
pub const KEY_RIGHT: i32 = 39;

pub const FRAME_AGAIN: i32 = 1;
pub const FRAME_YOUR_TURN: i32 = 2;
pub const FRAME_BEHIND: i32 = 4;

pub const MSG_READY: u8 = 1;
pub const MSG_WALK: u8 = 2;
pub const MSG_JUMP: u8 = 3;
pub const MSG_ACT: u8 = 4;
pub const MSG_END: u8 = 5;
pub const MSG_SETTLED: u8 = 6;
pub const MSG_SIZE: u8 = 7;
pub const MSG_GUIDE: u8 = C_GUIDE;
pub const READY_LEN: usize = 20;

pub const MIN_SEATS: u8 = 2;
pub const MAX_SEATS: u8 = 8;
const QUEUE: usize = 48;
const TURNS: usize = 1024;
/// A turn's time, and how much longer the others wait before they end it.
pub const TURN_MS: i64 = 30_000;
pub const GRACE_MS: i64 = 10_000;
/// How far one walk command goes while a key is held.
const CHUNK: i32 = U * 35 / 100;
const MAX_OWED: i64 = 250;
const STEPS_PER_FRAME: i64 = 3;

pub const STAGE_LOBBY: u8 = 0;
pub const STAGE_PLAY: u8 = 1;

pub const STOP_DIFFER: u8 = 1;
pub const STOP_OVERRUN: u8 = 2;
pub const STOP_SEATS: u8 = 3;

// Buttons.
pub const B_FIGHTER: u8 = 1;
pub const B_ACT: u8 = 2;
pub const B_LEFT: u8 = 3;
pub const B_RIGHT: u8 = 4;
pub const B_JUMP: u8 = 5;
pub const B_ZOOM: u8 = 6;
pub const B_LANG: u8 = 7;
pub const B_END: u8 = 8;
pub const B_FIRE: u8 = 9;
pub const B_SIZE: u8 = 10;
pub const B_MODEL: u8 = 11;
pub const B_ARSENAL: u8 = 12;
pub const B_READY: u8 = 13;

#[derive(Clone, Copy, Default)]
pub struct Btn {
    pub id: u8,
    pub arg: i8,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

pub const MAX_BTN: usize = 40;

/// Where the arena is seen from: the point in the middle of what is shown
/// of it, and how many units of the view a cell is, times 256.
#[derive(Clone, Copy)]
pub struct Cam {
    pub x: i32,
    pub y: i32,
    pub s: i32,
}

/// The middle of what is shown of the arena, in the view.
const MID: (i32, i32) = (VIEW_W / 2, HUD_Y / 2);

impl Cam {
    pub fn tv(&self, x: i32, y: i32) -> (i32, i32) {
        let f = |v: i32, c: i32, m: i32| {
            (i64::from(m)
                + (i64::from(v) - i64::from(c)) * i64::from(self.s) / (i64::from(CELL) * 256))
                .clamp(-16000, 16000) as i32
        };
        (f(x, self.x, MID.0), f(y, self.y, MID.1))
    }

    pub fn len(&self, d: i32) -> i32 {
        (i64::from(d) * i64::from(self.s) / (i64::from(CELL) * 256)) as i32
    }

    pub fn world(&self, vx: i32, vy: i32) -> (i32, i32) {
        let f = |v: i32, c: i32, m: i32| {
            (i64::from(c)
                + (i64::from(v) - i64::from(m)) * i64::from(CELL) * 256 / i64::from(self.s.max(1)))
            .clamp(-(1 << 28), 1 << 28) as i32
        };
        (f(vx, self.x, MID.0), f(vy, self.y, MID.1))
    }
}

/// Every field is valid as zeros (see [`World`]).
pub struct Game {
    pub world: World,
    pub seats: u8,
    /// This client's seat; `NONE` when it watches.
    pub me: u8,
    pub stage: u8,
    // The lobby, as the table said it.
    pub size: u8,
    pub ready: [bool; MAX_TEAMS],
    orders: [[u8; MODELS]; MAX_TEAMS],
    rands: [[u8; 8]; MAX_TEAMS],
    // The lobby, as this player has it.
    pub my_order: [u8; MODELS],
    pub my_size: u8,
    size_sent: u8,
    pub sent_ready: bool,
    // Commands that wait for the arena to lie still.
    queue: [Cmd; QUEUE],
    queued: usize,
    mine: [u64; TURNS],
    theirs: [[u64; TURNS]; MAX_TEAMS],
    known: [[bool; TURNS]; MAX_TEAMS],
    pub stopped: u8,
    stop_turn: u16,
    finished: bool,
    // This window only; none of it is shared.
    last_now: i64,
    has_now: bool,
    pub clock: i64,
    owed: i64,
    fx_owed: i64,
    pub sel: u8,
    pub act: u8,
    pub tools_page: bool,
    pub angle: i32,
    pub power: i32,
    pub tx: i32,
    pub ty: i32,
    hold_key: i8,
    hold_btn: i8,
    walks_sent: u32,
    walks_back: u32,
    /// One more than the turn the clock was started for, an action was
    /// sent in, and the end was asked for.
    seen_turn: u16,
    act_turn: u16,
    end_turn: u16,
    pub turn_start: i64,
    pub cam: Cam,
    pub overview: bool,
    cam_set: bool,
    dragging: bool,
    pub lang: u8,
    pub shapes: Shapes,
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([
        b.get(at).copied().unwrap_or(0),
        b.get(at + 1).copied().unwrap_or(0),
    ])
}

fn i32_at(b: &[u8], at: usize) -> i32 {
    let mut w = [0u8; 4];
    for (k, slot) in w.iter_mut().enumerate() {
        *slot = b.get(at + k).copied().unwrap_or(0);
    }
    i32::from_le_bytes(w)
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    let mut w = [0u8; 8];
    for (k, slot) in w.iter_mut().enumerate() {
        *slot = b.get(at + k).copied().unwrap_or(0);
    }
    u64::from_le_bytes(w)
}

/// The most machines a team has when `seats` play.
pub fn most_size(seats: u8) -> u8 {
    (MAXF as u8 / seats.max(1)).clamp(1, 8)
}

impl Game {
    /// `seats` players, this client at seat `me` (or watching, with a
    /// negative one). The memory the game lies in is all zeros before.
    pub fn start(&mut self, seats: i32, me: i32) {
        self.seats = u8::try_from(seats).unwrap_or(0);
        self.me = u8::try_from(me)
            .ok()
            .filter(|m| *m < self.seats)
            .unwrap_or(NONE);
        if !(MIN_SEATS..=MAX_SEATS).contains(&self.seats) {
            self.stopped = STOP_SEATS;
            return;
        }
        self.size = 2.min(most_size(self.seats));
        self.my_size = self.size;
        self.size_sent = self.size;
        for (k, m) in self.my_order.iter_mut().enumerate() {
            *m = k as u8;
        }
        // A team that suits a first match: the hook and the precise shot.
        self.my_order.swap(1, 2);
        self.power = 500;
        self.angle = 8192;
        self.cam = Cam {
            x: 0,
            y: 0,
            s: 2560,
        };
    }

    pub fn t(&self, en: &'static str, de: &'static str) -> &'static str {
        if self.lang == 1 { de } else { en }
    }

    fn seated(&self) -> bool {
        self.me != NONE
    }

    fn stop(&mut self, why: u8, host: &mut dyn Host) {
        if self.stopped != 0 {
            return;
        }
        self.stopped = why;
        match why {
            STOP_DIFFER => {
                let mut text = Text::new();
                text.push("Stopped: your games differ after turn ")
                    .num(i64::from(self.stop_turn));
                host.finish(text.as_str());
            }
            STOP_OVERRUN => host.finish("Stopped: too many commands arrived at once"),
            _ => host.finish("Schrottdrift is for two to eight players"),
        }
    }

    /// Whether this client's player is the one the game waits for.
    pub fn my_turn(&self) -> bool {
        if self.stopped != 0 || !self.seated() {
            return false;
        }
        match self.stage {
            STAGE_LOBBY => !self.sent_ready,
            _ => {
                self.world.phase == PLAY
                    && self.world.team == self.me
                    && !self.world.busy()
                    && self.queued == 0
                    && self.act_turn != self.world.turn + 1
                    && self.end_turn != self.world.turn + 1
            }
        }
    }

    // ------------------------------------------------------------ messages

    /// A message from `seat`, in the table's order.
    pub fn message(&mut self, seat: i32, bytes: &[u8], host: &mut dyn Host) {
        if self.stopped != 0 {
            return;
        }
        let Ok(seat) = u8::try_from(seat) else { return };
        if seat >= self.seats {
            return;
        }
        let kind = bytes.first().copied().unwrap_or(0);
        match (self.stage, kind, bytes.len()) {
            (STAGE_LOBBY, MSG_SIZE, 2) => {
                if seat == 0 && !self.ready[0] {
                    self.size = bytes[1].clamp(1, most_size(self.seats));
                }
            }
            (STAGE_LOBBY, MSG_READY, READY_LEN) => self.ready_from(seat, bytes),
            (STAGE_PLAY, MSG_SETTLED, 11) => {
                let n = usize::from(u16_at(bytes, 1));
                if n == 0 || n >= TURNS || seat == self.me {
                    return;
                }
                self.theirs[usize::from(seat)][n] = u64_at(bytes, 3);
                self.known[usize::from(seat)][n] = true;
                self.compare(n, host);
            }
            (STAGE_PLAY, MSG_WALK, 7)
            | (STAGE_PLAY, MSG_JUMP, 5)
            | (STAGE_PLAY, MSG_ACT, 17)
            | (STAGE_PLAY, MSG_END, 3)
            | (STAGE_PLAY, MSG_GUIDE, 6) => {
                let mut c = Cmd {
                    kind,
                    seat,
                    turn: u16_at(bytes, 1),
                    ..Cmd::default()
                };
                match kind {
                    MSG_WALK => {
                        c.fighter = bytes[3];
                        c.a = if bytes[4] == 0 { -1 } else { 1 };
                        c.b = i32::from(u16_at(bytes, 5)).saturating_mul(1024);
                        if seat == self.me {
                            self.walks_back = self.walks_back.wrapping_add(1);
                        }
                    }
                    MSG_JUMP => {
                        c.fighter = bytes[3];
                        c.a = i32::from(bytes[4].min(2)) - 1;
                    }
                    MSG_ACT => {
                        c.fighter = bytes[3];
                        c.a = i32::from(bytes[4]);
                        c.b = i32::from(u16_at(bytes, 5));
                        c.power = i32::from(u16_at(bytes, 7));
                        c.tx = i32_at(bytes, 9).clamp(-(1 << 28), 1 << 28);
                        c.ty = i32_at(bytes, 13).clamp(-(1 << 28), 1 << 28);
                    }
                    MSG_GUIDE => {
                        c.a = i32::from(bytes[3]);
                        c.b = i32::from(u16_at(bytes, 4));
                    }
                    _ => c.fighter = NONE,
                }
                if self.queued >= QUEUE {
                    self.stop(STOP_OVERRUN, host);
                    return;
                }
                self.queue[self.queued] = c;
                self.queued += 1;
                self.pump(host);
            }
            _ => host.log("a message that is none of the game's was left aside"),
        }
    }

    fn ready_from(&mut self, seat: u8, b: &[u8]) {
        let s = usize::from(seat);
        if self.ready[s] {
            return;
        }
        let mut order = [0u8; MODELS];
        order.copy_from_slice(&b[2..10]);
        let mut seen = [false; MODELS];
        for m in order {
            match seen.get_mut(usize::from(m)) {
                Some(slot) if !*slot => *slot = true,
                _ => return,
            }
        }
        if seat == 0 {
            self.size = b[1].clamp(1, most_size(self.seats));
        }
        self.orders[s] = order;
        self.rands[s].copy_from_slice(&b[12..20]);
        self.ready[s] = true;
        if self.ready.iter().take(usize::from(self.seats)).all(|r| *r) {
            // What every player made up, together, is the match's seed.
            let mut seed = 0xcbf2_9ce4_8422_2325u64;
            for r in self.rands.iter().take(usize::from(self.seats)) {
                for byte in r {
                    seed = (seed ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
                }
            }
            self.world.begin(self.seats, self.size, &self.orders, seed);
            self.stage = STAGE_PLAY;
            self.mine[0] = self.world.hash();
            self.cam_set = false;
        }
    }

    fn compare(&mut self, n: usize, host: &mut dyn Host) {
        if n > usize::from(self.world.turn) || n >= TURNS {
            return;
        }
        for s in 0..usize::from(self.seats) {
            if self.known[s][n] && self.theirs[s][n] != self.mine[n] {
                self.stop_turn = n as u16;
                self.stop(STOP_DIFFER, host);
            }
        }
    }

    /// Hands the arena the commands that wait, while it lies still.
    fn pump(&mut self, host: &mut dyn Host) {
        while self.stopped == 0 && self.queued > 0 && self.world.phase == PLAY && !self.world.busy()
        {
            let c = self.queue[0];
            self.queue.copy_within(1..self.queued, 0);
            self.queued -= 1;
            let done = self.world.apply(&c);
            if c.seat == self.me
                && (c.kind == C_GUIDE
                    || (c.kind == C_ACT
                        && (!done || !self.world.act_done || c.a == i32::from(ACT_ITEM + DROHNE))))
            {
                // Tools and the drone can wait for more input during the same turn.
                self.act_turn = 0;
            }
            self.settled(host);
        }
    }

    /// A turn ended: its hash is said, and held against the others'.
    fn settled(&mut self, host: &mut dyn Host) {
        if !self.world.settled {
            return;
        }
        self.world.settled = false;
        let n = usize::from(self.world.turn);
        let h = self.world.settled_hash;
        if n >= TURNS {
            return;
        }
        self.mine[n] = h;
        if self.seated() {
            let mut b = [0u8; 11];
            b[0] = MSG_SETTLED;
            b[1..3].copy_from_slice(&(n as u16).to_le_bytes());
            b[3..11].copy_from_slice(&h.to_le_bytes());
            host.send(&b);
        }
        let mut line = Text::new();
        line.push("settled ").num(n as i64).push(" ").hex(h);
        host.log(line.as_str());
        self.compare(n, host);
    }

    // ------------------------------------------------------------ what the player does

    fn send_ready(&mut self, host: &mut dyn Host) {
        if self.sent_ready || !self.seated() {
            return;
        }
        let mut b = [0u8; READY_LEN];
        b[0] = MSG_READY;
        b[1] = self.my_size;
        b[2..10].copy_from_slice(&self.my_order);
        host.random(&mut b[12..20]);
        if host.send(&b) {
            self.sent_ready = true;
        }
    }

    fn command(&mut self, kind: u8, body: &[u8], host: &mut dyn Host) -> bool {
        let mut b = [0u8; 20];
        b[0] = kind;
        b[1..3].copy_from_slice(&self.world.turn.to_le_bytes());
        let n = 3 + body.len().min(17);
        b[3..n].copy_from_slice(&body[..n - 3]);
        host.send(&b[..n])
    }

    /// The machine this player moves: the one whose turn began, or the one picked.
    pub fn chosen(&self) -> u8 {
        if self.world.cur != NONE {
            return self.world.cur;
        }
        let ok = self
            .world
            .fighter(self.sel)
            .is_some_and(|f| f.team == self.world.team && !f.acted);
        if ok {
            self.sel
        } else {
            self.world.available(self.world.team).unwrap_or(NONE)
        }
    }

    fn jump(&mut self, dir: i8, host: &mut dyn Host) {
        if self.my_turn() && self.world.drone_waiting().is_none() {
            let fi = self.chosen();
            self.command(MSG_JUMP, &[fi, (dir + 1) as u8], host);
        }
    }

    fn select_action(&mut self, act: u8) {
        if self.world.drone_waiting().is_some() {
            return;
        }
        self.act = act;
        self.tools_page = !ends_turn(act);
    }

    fn fire(&mut self, host: &mut dyn Host) {
        if !self.my_turn() {
            return;
        }
        if let Some(drone) = self.world.drone_waiting() {
            let [lo, hi] = (self.angle as u16).to_le_bytes();
            if self.time_left() > 0 && self.command(MSG_GUIDE, &[drone.age as u8, lo, hi], host) {
                self.act_turn = self.world.turn + 1;
            }
            return;
        }
        let fi = self.chosen();
        if !self.world.can(fi, self.act) {
            return;
        }
        let mut body = [0u8; 14];
        body[0] = fi;
        body[1] = self.act;
        body[2..4].copy_from_slice(&(self.angle as u16).to_le_bytes());
        body[4..6].copy_from_slice(&(self.power as u16).to_le_bytes());
        body[6..10].copy_from_slice(&self.tx.to_le_bytes());
        body[10..14].copy_from_slice(&self.ty.to_le_bytes());
        if self.command(MSG_ACT, &body, host) {
            self.act_turn = self.world.turn + 1;
        }
    }

    fn end(&mut self, host: &mut dyn Host) {
        if self.seated() && self.end_turn != self.world.turn + 1 && self.command(MSG_END, &[], host)
        {
            self.end_turn = self.world.turn + 1;
        }
    }

    /// Aims at a point of the view: the angle and the power from the
    /// machine to it, and the point itself for what is aimed at a place.
    fn aim_at(&mut self, vx: i32, vy: i32) {
        let (x, y) = self.cam.world(vx, vy);
        self.tx = x;
        self.ty = y;
        let origin = self
            .world
            .drone_waiting()
            .map(|p| (p.x, p.y))
            .or_else(|| self.world.fighter(self.chosen()).map(World::middle));
        if let Some((sx, sy)) = origin {
            let (dx, dy) = (i64::from(x) - i64::from(sx), i64::from(y) - i64::from(sy));
            if dx != 0 || dy != 0 {
                self.angle = (angle_of(dx, -dy) >> 16) as i32;
                let d = crate::fixed::isqrt((dx * dx + dy * dy) as u64) as i64;
                self.power = (d * 1000 / i64::from(10 * U)).clamp(50, 1000) as i32;
            }
        }
    }

    fn press(&mut self, b: Btn, host: &mut dyn Host) {
        match b.id {
            B_LANG => self.lang ^= 1,
            B_ZOOM => {
                self.overview = !self.overview;
                self.cam_set = false;
            }
            B_SIZE if self.me == 0 && !self.sent_ready => {
                self.my_size =
                    (self.my_size as i8 + b.arg).clamp(1, most_size(self.seats) as i8) as u8;
            }
            B_MODEL if !self.sent_ready => {
                // To the front: the first of the list are the team.
                if let Some(at) = self.my_order.iter().position(|m| *m as i8 == b.arg) {
                    self.my_order[..=at].rotate_right(1);
                }
            }
            B_READY => self.send_ready(host),
            B_FIGHTER if self.my_turn() && self.world.cur == NONE => self.sel = b.arg as u8,
            B_ACT if self.my_turn() => self.select_action(b.arg as u8),
            B_ARSENAL => {
                self.tools_page = b.arg == 1;
                if self.my_turn() && ends_turn(self.act) == self.tools_page {
                    self.select_action(if self.tools_page {
                        ACT_ITEM + SCHAUM
                    } else {
                        ACT_SHOT
                    });
                }
            }
            B_LEFT => self.hold_btn = -1,
            B_RIGHT => self.hold_btn = 1,
            B_JUMP => self.jump(b.arg, host),
            B_END if self.my_turn() => self.end(host),
            B_FIRE => self.fire(host),
            _ => {}
        }
    }

    pub fn input(&mut self, kind: i32, x: i32, y: i32, key: i32, host: &mut dyn Host) {
        if self.stopped != 0 {
            return;
        }
        match kind {
            IN_DOWN => {
                let mut buttons = [Btn::default(); MAX_BTN];
                let n = self.layout(&mut buttons);
                if let Some(b) = buttons[..n]
                    .iter()
                    .find(|b| x >= b.x && x < b.x + b.w && y >= b.y && y < b.y + b.h)
                {
                    self.press(*b, host);
                    return;
                }
                if self.stage != STAGE_PLAY || y >= HUD_Y {
                    return;
                }
                // A machine of one's own that may still move is picked by pressing on it.
                if self.my_turn() && self.world.cur == NONE {
                    let (wx, wy) = self.cam.world(x, y);
                    for i in 0..self.world.nf {
                        if let Some(f) = self.world.fighter(i)
                            && f.team == self.me
                            && !f.acted
                            && i != self.chosen()
                            && (wx - f.x).abs() <= HW * 2
                            && wy <= f.y + CELL
                            && wy >= f.y - BH - 2 * CELL
                        {
                            self.sel = i;
                            return;
                        }
                    }
                }
                self.dragging = true;
                self.aim_at(x, y);
            }
            IN_MOVE if self.dragging => self.aim_at(x, y),
            IN_UP => {
                self.dragging = false;
                self.hold_btn = 0;
            }
            IN_LANGUAGE => self.lang = u8::from(key == 1),
            IN_WHEEL => self.power = (self.power + key.clamp(-10, 10) * 10).clamp(50, 1000),
            IN_KEY_UP => match key {
                KEY_LEFT | 97 if self.hold_key < 0 => self.hold_key = 0,
                KEY_RIGHT | 100 if self.hold_key > 0 => self.hold_key = 0,
                _ => {}
            },
            IN_KEY => match key {
                KEY_LEFT | 97 => self.hold_key = -1,
                KEY_RIGHT | 100 => self.hold_key = 1,
                KEY_UP | 119 => self.jump(self.hold_key.signum(), host),
                113 => self.jump(-1, host),
                101 => self.jump(1, host),
                KEY_SPACE | KEY_ENTER => {
                    if self.stage == STAGE_LOBBY {
                        self.send_ready(host);
                    } else {
                        self.fire(host);
                    }
                }
                // j and l turn the aim, i and k change the power.
                106 => self.angle = (self.angle + 91) & 0xffff,
                108 => self.angle = (self.angle - 91) & 0xffff,
                105 => self.power = (self.power + 10).min(1000),
                107 => self.power = (self.power - 10).max(50),
                102 if self.my_turn() => self.select_action(ACT_SHOT),
                103 if self.my_turn() => self.select_action(ACT_ITEM + BASE_ITEMS as u8 + KLINK),
                // c goes through what the team still carries.
                99 if self.my_turn() => {
                    let team = usize::from(self.world.team).min(MAX_TEAMS - 1);
                    let from = self
                        .act
                        .checked_sub(ACT_ITEM)
                        .map_or(0, |item| usize::from(item) + 1);
                    if let Some(item) = (0..ITEMS)
                        .map(|k| (from + k) % ITEMS)
                        .find(|item| self.world.inv[team][*item] > 0)
                    {
                        self.select_action(ACT_ITEM + item as u8);
                    }
                }
                112 if self.my_turn() => self.end(host),
                122 => {
                    self.overview = !self.overview;
                    self.cam_set = false;
                }
                48 => self.lang ^= 1,
                49..=56 if self.my_turn() && self.world.cur == NONE => {
                    let fi = self.world.team * self.world.size + (key - 49) as u8;
                    if self
                        .world
                        .fighter(fi)
                        .is_some_and(|f| !f.acted && f.team == self.world.team)
                    {
                        self.sel = fi;
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    // ------------------------------------------------------------ time

    /// Time passes: the arena moves with the clock, and the frame is drawn.
    pub fn frame(&mut self, now_ms: i64, host: &mut dyn Host) -> i32 {
        let elapsed = if self.has_now {
            now_ms.saturating_sub(self.last_now).clamp(0, 1000)
        } else {
            16
        };
        self.last_now = now_ms;
        self.has_now = true;
        self.clock = self.clock.saturating_add(elapsed);
        if self.stopped == 0 && self.stage == STAGE_PLAY {
            self.pump(host);
            if self.world.busy() {
                // Commands that wait mean this client is behind: it hurries.
                self.owed = if self.queued > 0 {
                    MAX_OWED
                } else {
                    (self.owed + elapsed).min(MAX_OWED)
                };
                let mut steps = (self.owed / TICK_MS).min(STEPS_PER_FRAME);
                while steps > 0 && self.world.busy() && self.stopped == 0 {
                    self.world.step();
                    self.world.age_fx();
                    self.owed -= TICK_MS;
                    steps -= 1;
                    self.settled(host);
                    self.pump(host);
                }
                if !self.world.busy() {
                    self.owed = 0;
                }
            } else {
                self.owed = 0;
                self.fx_owed += elapsed;
                while self.fx_owed >= TICK_MS {
                    self.fx_owed -= TICK_MS;
                    self.world.age_fx();
                }
            }
            for (kind, volume) in [
                (3, SND_DROP),
                (1, SND_HIT),
                (2, SND_THUD),
                (4, SND_SHOT),
                (5, SND_CASCADE),
                (6, SND_CHIME),
                (7, SND_HEAVY),
                (8, SND_MOTOR),
                (9, SND_FLYOVER),
            ] {
                let v = core::mem::take(&mut self.world.snd[volume]);
                if v > 0 {
                    host.sound(kind, v);
                }
            }
            if self.world.phase == OVER && !self.finished && self.stopped == 0 {
                self.finished = true;
                let mut text = Text::new();
                if self.world.outcome == DRAW {
                    text.push(self.t("Schrottdrift: a draw", "Schrottdrift: unentschieden"));
                } else {
                    text.push(self.t("Schrottdrift: player ", "Schrottdrift: Spieler "))
                        .num(i64::from(self.world.outcome) + 1)
                        .push(self.t(" wins", " gewinnt"));
                }
                host.finish(text.as_str());
            }
            self.turn_clock(host);
            self.walk_on(host);
            self.follow();
        } else if self.stopped == 0
            && self.me == 0
            && !self.sent_ready
            && self.size_sent != self.my_size
        {
            // The others see how large the teams will be before they choose.
            if host.send(&[MSG_SIZE, self.my_size]) {
                self.size_sent = self.my_size;
            }
        }
        if self.stopped == STOP_SEATS && !self.finished {
            self.finished = true;
            host.finish("Schrottdrift is for two to eight players");
        }
        self.draw(host);
        let mut out = 0;
        if self.stopped == 0
            && !(self.stage == STAGE_PLAY
                && self.world.phase == OVER
                && !self.world.fx.iter().any(|f| f.kind != 0))
        {
            out |= FRAME_AGAIN;
        }
        if self.world.busy() && self.owed >= TICK_MS && self.stopped == 0 {
            out |= FRAME_BEHIND;
        }
        if self.my_turn() {
            out |= FRAME_YOUR_TURN;
        }
        out
    }

    /// Milliseconds left of the turn that is on.
    pub fn time_left(&self) -> i64 {
        TURN_MS - (self.clock - self.turn_start)
    }

    fn turn_clock(&mut self, host: &mut dyn Host) {
        if self.world.phase != PLAY || self.world.busy() || self.queued > 0 {
            return;
        }
        let turn = self.world.turn + 1;
        if self.seen_turn != turn {
            self.seen_turn = turn;
            self.turn_start = self.clock;
            self.walks_sent = 0;
            self.walks_back = 0;
            // A way held from the turn before is not this turn's.
            self.hold_key = 0;
            self.hold_btn = 0;
            self.select_action(ACT_SHOT);
            self.sel = self.world.available(self.world.team).unwrap_or(NONE);
        }
        let left = self.time_left();
        let mine = self.world.team == self.me;
        if (mine && left <= 0 && self.act_turn != turn) || (!mine && left <= -GRACE_MS) {
            self.end(host);
        }
    }

    /// While a way to walk is held, the next stretch is sent as the last one ends.
    fn walk_on(&mut self, host: &mut dyn Host) {
        let dir = if self.hold_key != 0 {
            self.hold_key
        } else {
            self.hold_btn
        };
        if dir == 0
            || self.time_left() <= 0
            || self.world.phase != PLAY
            || self.world.team != self.me
            || self.act_turn == self.world.turn + 1
        {
            return;
        }
        if self.end_turn == self.world.turn + 1
            || self.walks_sent != self.walks_back
            || self.queued > 0
        {
            return;
        }
        let w = &self.world;
        if w.act_done || w.jumping {
            return;
        }
        let walking = w.walk_dir != 0;
        if (walking && w.walk_left > 4 * WALK) || (!walking && w.busy()) {
            return;
        }
        let fi = self.chosen();
        if fi == NONE {
            return;
        }
        let far = ((CHUNK / 1024) as u16).to_le_bytes();
        if self.command(MSG_WALK, &[fi, u8::from(dir > 0), far[0], far[1]], host) {
            self.walks_sent = self.walks_sent.wrapping_add(1);
        }
    }

    /// The scale at which the whole arena is seen, and the one it is played at.
    fn scales(&self) -> (i32, i32) {
        let (w, h) = (self.world.w.max(1), (self.world.h - 8).max(1));
        let fit = (VIEW_W * 256 / w).min(HUD_Y * 256 / h);
        (fit, fit.max(2560))
    }

    /// The view follows what happens: a shot in flight, or the machine whose turn it is.
    fn follow(&mut self) {
        let w = &self.world;
        let (fit, near) = self.scales();
        let s = if self.overview { fit } else { near };
        let mut to = (w.w * CELL / 2, w.h * CELL / 2);
        if let Some(p) = w.projs.iter().find(|p| p.on) {
            to = (p.x, p.y);
        } else if let Some(g) = w.segs.iter().find(|g| g.state == 2) {
            to = (
                (i32::from(g.x0) + i32::from(g.x1)) * CELL / 2,
                i32::from(g.y1) * CELL,
            );
        } else if let Some(f) = w.fighter(self.chosen()) {
            to = (f.x, f.y - BH);
        }
        // Never past the arena's edges; an arena smaller than the view lies in its middle.
        let half_w = (i64::from(VIEW_W / 2) * i64::from(CELL) * 256 / i64::from(s)) as i32;
        let half_h = (i64::from(HUD_Y / 2) * i64::from(CELL) * 256 / i64::from(s)) as i32;
        let (ww, wh) = (w.w * CELL, (w.h - 8) * CELL);
        to.0 = if ww <= 2 * half_w {
            ww / 2
        } else {
            to.0.clamp(half_w, ww - half_w)
        };
        to.1 = if wh <= 2 * half_h {
            wh / 2
        } else {
            to.1.clamp(half_h, wh - half_h)
        };
        if self.cam_set && self.cam.s == s {
            self.cam.x += (to.0 - self.cam.x) / 6;
            self.cam.y += (to.1 - self.cam.y) / 6;
        } else {
            self.cam = Cam {
                x: to.0,
                y: to.1,
                s,
            };
            self.cam_set = true;
        }
    }

    pub fn hash_of(&self, turn: u16) -> u64 {
        self.mine.get(usize::from(turn)).copied().unwrap_or(0)
    }
}
