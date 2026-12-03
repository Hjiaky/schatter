//! The arena and everything in it: ground, machines, shots, what is built
//! and what falls, and whose turn it is. All of it in integers, in fixed
//! steps, in a fixed order: the same commands give the same arena on every
//! machine.
//!
//! Lengths are in 1/16384 of a cell of ground; eight cells are one U, the
//! width of a machine. A step is 16 ms. Speeds are lengths per step.

use crate::data::*;
use crate::fixed::{ONE, cos_sin, isqrt};

pub const CELL: i32 = 1 << 14;
pub const U: i32 = 8 * CELL;
pub const TICK_MS: i64 = 16;
pub const MAXW: usize = 832;
pub const MAXH: usize = 320;

/// A speed of `tenths` of a U per second, per step.
pub const fn ups(tenths: i32) -> i32 {
    tenths * (U / 5) / 125
}

pub const GRAVITY: i32 = 671;
pub const MAX_SHOT: i32 = ups(220);
pub const WALK: i32 = ups(28);
pub const JUMP_UP: i32 = ups(75);
pub const JUMP_ALONG: i32 = ups(34);
pub const TERMINAL: i32 = 3 * CELL;
/// Half a machine's width and its height, as what meets the ground.
pub const HW: i32 = 3 * CELL;
pub const BH: i32 = 9 * CELL;
/// The most one walk command goes.
pub const WALK_MOST: i32 = U;

pub const MAXF: usize = 16;
pub const MAX_TEAMS: usize = 8;
pub const MAX_PROJ: usize = 8;
pub const MAX_STRUCT: usize = 64;
pub const MAX_SEG: usize = 8;
pub const MAX_ZONE: usize = 12;
pub const MAX_PED: usize = 4;
pub const MAX_DEPOT: usize = 8;
pub const MAX_ENV: usize = 3;
pub const MAX_FX: usize = 32;
pub const MAX_SPAWN: usize = 16;
pub const NONE: u8 = 255;

// What a cell of ground is.
pub const EMPTY: u8 = 0;
pub const SOFT: u8 = 1;
pub const STEEL: u8 = 2;
/// Marked soft ground: the first time one is broken into, it leaves a depot.
pub const VEIN: u8 = 8;
pub const VEINS: u8 = 8;
/// Part of something built or brittle, by its number.
pub const STRUCT: u8 = 16;
/// Part of a loose segment, by its number.
pub const LOOSE: u8 = 128;

pub const S_SUPPORT: u8 = 1;
pub const S_BRIDGE: u8 = 2;
pub const S_FOAM: u8 = 3;

pub const Z_RESIN: u8 = 1;
pub const Z_FOG: u8 = 2;
pub const Z_BUOY: u8 = 3;
pub const Z_MINE: u8 = 4;

pub const E_UPDRAFT: u8 = 1;
pub const E_RIGHT: u8 = 2;
pub const E_LEFT: u8 = 3;

pub const ARENA_NIET: u8 = 0;
pub const ARENA_KRAN: u8 = 1;
pub const ARENA_SCHMELZ: u8 = 2;
pub const ARENA_NAME: [&str; 3] = ["Nietgarten", "Kranfriedhof", "Schmelzring"];

pub const PLAY: u8 = 1;
pub const OVER: u8 = 2;
pub const DRAW: u8 = 254;

// Shots in flight.
pub const P_GRENADE: u8 = 1;
pub const P_WIND: u8 = 2;
pub const P_DRILL: u8 = 3;
pub const P_IMPULSE: u8 = 4;
pub const P_MAGNET: u8 = 5;
pub const P_SPLITTER: u8 = 6;
pub const P_SHARD: u8 = 7;
pub const P_RESIN: u8 = 8;
pub const P_FOG: u8 = 9;
pub const P_BUOY: u8 = 10;
pub const P_BANANA: u8 = 11;
pub const P_BANANA_CHARGE: u8 = 12;
pub const P_BANANA_SHARD: u8 = 13;
pub const P_RELIC: u8 = 14;
pub const P_ROCKET: u8 = 15;
pub const P_RIVET: u8 = 16;
pub const P_TIMER: u8 = 17;
pub const P_MINE: u8 = 18;
pub const P_DRONE: u8 = 19;
pub const P_AIR_CHARGE: u8 = 20;
const DRONE_FUSE: u16 = 92;
pub const TIMER_FUSE: u16 = 125;
pub const RELIC_FUSE: u16 = 188; // 3 seconds, rounded to the nearest 16 ms tick.

// Commands.
pub const C_WALK: u8 = 2;
pub const C_JUMP: u8 = 3;
pub const C_ACT: u8 = 4;
pub const C_END: u8 = 5;
pub const C_GUIDE: u8 = 8;

// What is shown of what happened; none of it is state.
pub const FX_BLAST: u8 = 1;
pub const FX_DAMAGE: u8 = 2;
pub const FX_LINE: u8 = 3;
pub const FX_PICK: u8 = 4;
pub const FX_HEAL: u8 = 5;
pub const FX_RING: u8 = 6;
pub const FX_OUT: u8 = 7;

pub const SND_HIT: usize = 0;
pub const SND_THUD: usize = 1;
pub const SND_DROP: usize = 2;
pub const SND_SHOT: usize = 3;
pub const SND_CASCADE: usize = 4;
pub const SND_CHIME: usize = 5;
pub const SND_HEAVY: usize = 6;
pub const SND_MOTOR: usize = 7;
pub const SND_FLYOVER: usize = 8;

#[derive(Clone, Copy)]
pub struct Fighter {
    pub alive: bool,
    pub team: u8,
    pub model: u8,
    /// The middle of its feet.
    pub x: i32,
    pub y: i32,
    pub vx: i32,
    pub vy: i32,
    pub hp: i16,
    pub ground: bool,
    /// The highest it was since it left the ground.
    pub fall_from: i32,
    pub acted: bool,
    pub brace: bool,
    pub sail: bool,
    pub brace_until: u16,
    pub shield: u8,
    pub shield_until: u16,
    pub facing: i8,
}

#[derive(Clone, Copy)]
pub struct Proj {
    pub on: bool,
    pub kind: u8,
    pub x: i32,
    pub y: i32,
    pub vx: i32,
    pub vy: i32,
    pub age: u16,
    pub owner: u8,
    pub team: u8,
    /// How far it still drills, the way it drills, and how long it has
    /// been in the open.
    pub drill: i32,
    pub dx: i32,
    pub dy: i32,
    pub air: u8,
}

impl Proj {
    pub fn waiting_for_heading(&self) -> bool {
        self.on && self.kind == P_DRONE && matches!(self.age, 24 | 52)
    }
}

/// Something of cells with a strength: a brittle support, a walkway, foam.
#[derive(Clone, Copy)]
pub struct Structure {
    pub on: bool,
    pub kind: u8,
    pub x: i16,
    pub y: i16,
    pub w: i16,
    pub h: i16,
    pub hp: i16,
    /// The last round it stands in; 0 for as long as it holds.
    pub until: u16,
    /// The segment a support holds up.
    pub seg: u8,
    /// The team that marked it (one more than its number), and until which round.
    pub mark: u8,
    pub mark_until: u16,
}

/// A loose segment: it stands while one of its supports does.
#[derive(Clone, Copy)]
pub struct Seg {
    /// 0 none, 1 standing, 2 falling, 3 down.
    pub state: u8,
    pub x0: i16,
    pub y0: i16,
    pub x1: i16,
    pub y1: i16,
    pub age: u16,
    /// 1 for one that fell because another did: it brings nothing else down.
    pub depth: u8,
}

#[derive(Clone, Copy)]
pub struct Zone {
    pub kind: u8,
    pub x: i32,
    pub y: i32,
    pub until: u16,
    pub team: u8,
}

#[derive(Clone, Copy)]
pub struct Env {
    pub kind: u8,
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

#[derive(Clone, Copy)]
pub struct Crate {
    pub on: bool,
    pub item: u8,
}

#[derive(Clone, Copy)]
pub struct Depot {
    pub on: bool,
    pub x: i32,
    pub y: i32,
    pub rest: bool,
}

#[derive(Clone, Copy)]
pub struct Fx {
    pub kind: u8,
    pub age: u8,
    pub x: i32,
    pub y: i32,
    pub a: i32,
    pub b: i32,
}

#[derive(Clone, Copy, Default)]
pub struct Cmd {
    pub kind: u8,
    pub seat: u8,
    pub turn: u16,
    pub fighter: u8,
    /// A direction (walk, jump) or an action.
    pub a: i32,
    /// How far (walk), or the angle.
    pub b: i32,
    pub power: i32,
    pub tx: i32,
    pub ty: i32,
}

struct Blast {
    area: i32,
    radius: i32,
    crater: i32,
    direct: i32,
    knock: i32,
}

const B_GRENADE: Blast = Blast {
    area: 30,
    radius: 2 * U,
    crater: 10,
    direct: 35,
    knock: ups(70),
};
const B_WIND: Blast = Blast {
    area: 25,
    radius: U,
    crater: 6,
    direct: 30,
    knock: ups(40),
};
const B_DRILL: Blast = Blast {
    area: 20,
    radius: U * 3 / 2,
    crater: 8,
    direct: 20,
    knock: ups(50),
};
const B_IMPULSE: Blast = Blast {
    area: 15,
    radius: 3 * U,
    crater: 4,
    direct: 15,
    knock: ups(105),
};
const B_SHARD: Blast = Blast {
    area: 12,
    radius: U,
    crater: 5,
    direct: 12,
    knock: ups(30),
};

const B_BANANA: Blast = Blast {
    area: 24,
    radius: 2 * U,
    crater: 10,
    direct: 28,
    knock: ups(55),
};
const B_BANANA_CHARGE: Blast = Blast {
    area: 15,
    radius: U * 3 / 2,
    crater: 7,
    direct: 16,
    knock: ups(35),
};
const B_RELIC: Blast = Blast {
    area: 75,
    radius: 4 * U,
    crater: 22,
    direct: 75,
    knock: ups(135),
};

/// Every field is valid as zeros: the arena lies in memory that starts so,
/// and is never built anywhere else.
pub struct World {
    pub w: i32,
    pub h: i32,
    /// The ground, column after column (a column is what is drawn, and
    /// what falls, in one stretch of memory).
    pub cells: [u8; MAXW * MAXH],
    /// No ground lies above this row: what is drawn begins here.
    pub top: i32,
    pub arena: u8,
    pub teams: u8,
    pub size: u8,
    pub nf: u8,
    pub fighters: [Fighter; MAXF],
    pub projs: [Proj; MAX_PROJ],
    pub structs: [Structure; MAX_STRUCT],
    pub segs: [Seg; MAX_SEG],
    pub zones: [Zone; MAX_ZONE],
    pub env: [Env; MAX_ENV],
    pub peds: [(i16, i16); MAX_PED],
    pub nped: u8,
    pub crates: [Crate; MAX_PED],
    pub depots: [Depot; MAX_DEPOT],
    pub vein_used: [bool; VEINS as usize],
    pub spawns: [(i16, i16); MAX_SPAWN],
    pub nspawn: u8,
    pub inv: [[u8; ITEMS]; MAX_TEAMS],
    pub recycled: [u8; MAX_TEAMS],
    pub round: u16,
    pub turn: u16,
    pub team: u8,
    pub opener: u8,
    /// The machine whose turn it is, once the team chose it.
    pub cur: u8,
    pub slowed: bool,
    pub picked: bool,
    pub act_done: bool,
    pub walk_dir: i8,
    pub walk_left: i32,
    pub jumping: bool,
    pub wind: i8,
    pub death_y: i32,
    pub waves: u16,
    pub limit: bool,
    pub rng: u64,
    pub loot: [u8; 3],
    pub loot_at: u8,
    pub fam_at: [u8; 3],
    pub phase: u8,
    pub outcome: u8,
    // Below: what the window shows and hears. None of it is hashed.
    pub fx: [Fx; MAX_FX],
    pub snd: [i32; 9],
    /// The turn just ended and its hash, until the game took it.
    pub settled: bool,
    pub settled_hash: u64,
}

fn dist(ax: i32, ay: i32, bx: i32, by: i32) -> i32 {
    let dx = i64::from(ax) - i64::from(bx);
    let dy = i64::from(ay) - i64::from(by);
    isqrt((dx * dx + dy * dy) as u64).min(i32::MAX as u64) as i32
}

fn carvable(c: u8) -> bool {
    c == SOFT || (VEIN..VEIN + VEINS).contains(&c) || c >= LOOSE
}

impl World {
    // ------------------------------------------------------------ ground

    pub fn cell(&self, cx: i32, cy: i32) -> u8 {
        if cx < 0 || cy < 0 || cx >= self.w || cy >= self.h {
            return EMPTY;
        }
        self.cells
            .get(cx as usize * MAXH + cy as usize)
            .copied()
            .unwrap_or(EMPTY)
    }

    pub fn set(&mut self, cx: i32, cy: i32, v: u8) {
        if cx < 0 || cy < 0 || cx >= self.w || cy >= self.h {
            return;
        }
        if let Some(c) = self.cells.get_mut(cx as usize * MAXH + cy as usize) {
            *c = v;
            if v != EMPTY && cy < self.top {
                self.top = cy;
            }
        }
    }

    /// The cells of column `cx`, from the top; none outside the arena.
    pub fn column(&self, cx: i32) -> &[u8] {
        if cx < 0 || cx >= self.w {
            return &[];
        }
        let at = cx as usize * MAXH;
        self.cells
            .get(at..at + self.h.clamp(0, MAXH as i32) as usize)
            .unwrap_or(&[])
    }

    pub fn solid_at(&self, x: i32, y: i32) -> bool {
        self.cell(x >> 14, y >> 14) != EMPTY
    }

    /// Whether a machine with its feet at (`x`, `y`) is in no ground.
    pub fn fits(&self, x: i32, y: i32) -> bool {
        let (cx0, cx1) = ((x - HW) >> 14, (x + HW - 1) >> 14);
        let (cy0, cy1) = ((y - BH) >> 14, (y - 1) >> 14);
        for cy in cy0..=cy1 {
            for cx in cx0..=cx1 {
                if self.cell(cx, cy) != EMPTY {
                    return false;
                }
            }
        }
        true
    }

    /// Whether there is ground right under feet at (`x`, `y`).
    pub fn grounded(&self, x: i32, y: i32) -> bool {
        if y & (CELL - 1) != 0 {
            return false;
        }
        let (cx0, cx1) = ((x - HW) >> 14, (x + HW - 1) >> 14);
        let cy = y >> 14;
        (cx0..=cx1).any(|cx| self.cell(cx, cy) != EMPTY)
    }

    /// Whether nothing solid lies between two points.
    pub fn los(&self, ax: i32, ay: i32, bx: i32, by: i32) -> bool {
        let d = dist(ax, ay, bx, by);
        let n = (d / (CELL / 2)).clamp(1, 4096);
        let (dx, dy) = (i64::from(bx) - i64::from(ax), i64::from(by) - i64::from(ay));
        for k in 0..=n {
            let x = i64::from(ax) + dx * i64::from(k) / i64::from(n);
            let y = i64::from(ay) + dy * i64::from(k) / i64::from(n);
            if self.solid_at(x as i32, y as i32) {
                return false;
            }
        }
        true
    }

    /// Takes soft ground out of a circle of `r` cells. A vein broken into
    /// for the first time leaves a depot at the middle.
    fn carve(&mut self, x: i32, y: i32, r: i32) {
        let (cx, cy) = (x >> 14, y >> 14);
        let mut vein = NONE;
        for dy in -r..=r {
            for dx in -r..=r {
                if dx * dx + dy * dy > r * r {
                    continue;
                }
                let c = self.cell(cx + dx, cy + dy);
                if carvable(c) {
                    if (VEIN..VEIN + VEINS).contains(&c) {
                        vein = c - VEIN;
                    }
                    self.set(cx + dx, cy + dy, EMPTY);
                }
            }
        }
        if let Some(used) = self.vein_used.get_mut(usize::from(vein))
            && !*used
        {
            *used = true;
            if let Some(d) = self.depots.iter_mut().find(|d| !d.on) {
                *d = Depot {
                    on: true,
                    x,
                    y: (y >> 14) << 14,
                    rest: false,
                };
            }
        }
    }

    // ------------------------------------------------------------ random

    pub fn random(&mut self) -> u32 {
        let mut x = self.rng | 1;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        (x >> 24) as u32
    }

    // ------------------------------------------------------------ shown

    fn show(&mut self, kind: u8, x: i32, y: i32, a: i32, b: i32) {
        let slot = match self.fx.iter().position(|f| f.kind == 0) {
            Some(free) => free,
            None => {
                let mut oldest = 0;
                for (k, f) in self.fx.iter().enumerate() {
                    if f.age > self.fx[oldest].age {
                        oldest = k;
                    }
                }
                oldest
            }
        };
        if let Some(f) = self.fx.get_mut(slot) {
            *f = Fx {
                kind,
                age: 0,
                x,
                y,
                a,
                b,
            };
        }
    }

    fn sound(&mut self, kind: usize, volume: i32) {
        if let Some(s) = self.snd.get_mut(kind) {
            *s = (*s).max(volume.clamp(1, 1000));
        }
    }

    // ------------------------------------------------------------ machines

    pub fn fighter(&self, i: u8) -> Option<&Fighter> {
        self.fighters
            .get(usize::from(i))
            .filter(|f| f.alive && i < self.nf)
    }

    pub fn middle(f: &Fighter) -> (i32, i32) {
        (f.x, f.y - BH / 2)
    }

    pub fn alive_in(&self, team: u8) -> u32 {
        self.fighters
            .iter()
            .take(usize::from(self.nf))
            .filter(|f| f.alive && f.team == team)
            .count() as u32
    }

    pub fn available(&self, team: u8) -> Option<u8> {
        (0..self.nf).find(|&i| self.fighter(i).is_some_and(|f| f.team == team && !f.acted))
    }

    /// Takes `amount` off a machine, what it braces against and what its
    /// shield takes first.
    fn hurt(&mut self, i: usize, amount: i32) {
        let round = self.round;
        let Some(f) = self.fighters.get_mut(i) else {
            return;
        };
        if !f.alive || amount <= 0 {
            return;
        }
        let mut amount = amount;
        if f.brace {
            amount = (amount + 1) / 2;
        }
        if f.shield > 0 && f.shield_until >= round {
            amount -= amount.min(i32::from(f.shield));
            f.shield = 0;
        }
        f.hp = (i32::from(f.hp) - amount).max(0) as i16;
        let (x, y) = (f.x, f.y - BH);
        let out = f.hp == 0;
        if out {
            f.alive = false;
        }
        self.show(FX_DAMAGE, x, y, amount, 0);
        if out {
            self.show(FX_OUT, x, y + BH / 2, 0, 0);
            self.sound(SND_DROP, 700);
        }
    }

    fn push(&mut self, i: usize, kx: i32, ky: i32) {
        let Some(f) = self.fighters.get_mut(i) else {
            return;
        };
        if !f.alive {
            return;
        }
        let (mut kx, mut ky) = (kx, ky);
        if f.brace {
            kx /= 2;
            ky /= 2;
        }
        if kx.abs() + ky.abs() < ups(8) {
            return;
        }
        f.vx = (f.vx + kx).clamp(-TERMINAL, TERMINAL);
        f.vy = (f.vy + ky).clamp(-TERMINAL, TERMINAL);
    }

    fn step_fighter(&mut self, i: usize) {
        let Some(&(mut f)) = self.fighters.get(i) else {
            return;
        };
        if !f.alive {
            return;
        }
        let active = usize::from(self.cur) == i;
        if f.ground {
            if f.vx != 0 {
                let nx = f.x + f.vx;
                if self.fits(nx, f.y) {
                    f.x = nx;
                } else {
                    f.vx = 0;
                }
                f.vx = f.vx * 3 / 4;
                if f.vx.abs() < 256 {
                    f.vx = 0;
                }
            }
            if f.vy < 0 || !self.grounded(f.x, f.y) {
                f.ground = false;
                f.fall_from = f.y;
            } else {
                f.vy = 0;
            }
        }
        if !f.ground {
            let fall_speed = if f.sail { ups(22) } else { TERMINAL };
            f.vy = (f.vy + GRAVITY).min(fall_speed);
            let n = f.vx.abs().max(f.vy.abs()) / (CELL / 2) + 1;
            for _ in 0..n {
                let nx = f.x + f.vx / n;
                if nx != f.x {
                    if self.fits(nx, f.y) {
                        f.x = nx;
                    } else {
                        f.vx = 0;
                    }
                }
                let ny = f.y + f.vy / n;
                if self.fits(f.x, ny) {
                    f.y = ny;
                } else if f.vy > 0 {
                    f.y = ((f.y + CELL - 1) >> 14) << 14;
                    f.ground = true;
                    break;
                } else {
                    f.vy = 0;
                }
            }
            f.fall_from = f.fall_from.min(f.y);
            if f.ground {
                let fell = f.y - f.fall_from;
                f.vy = 0;
                if (active && self.jumping) || f.vx.abs() < ups(10) {
                    f.vx = 0;
                }
                let landed_with_sail = core::mem::take(&mut f.sail);
                self.fighters[i] = f;
                if fell >= 3 * U && !landed_with_sail {
                    let dmg = (5 * ((fell - 2 * U) / U)).min(25);
                    self.hurt(i, dmg);
                    self.sound(SND_THUD, 500);
                } else if fell > U / 2 {
                    self.sound(SND_THUD, 150);
                }
                return;
            }
        }
        if f.y - BH / 2 > self.death_y || f.x < -6 * U || f.x > self.w * CELL + 6 * U {
            f.alive = false;
            f.hp = 0;
            self.show(FX_OUT, f.x, self.death_y.min(f.y), 1, 0);
            self.sound(SND_DROP, 900);
        }
        self.fighters[i] = f;
    }

    fn step_walk(&mut self) {
        if self.walk_dir == 0 {
            return;
        }
        let i = usize::from(self.cur);
        let dir = i32::from(self.walk_dir);
        let Some(&(mut f)) = self.fighters.get(i).filter(|f| f.alive && f.ground) else {
            self.walk_dir = 0;
            return;
        };
        let speed = if self.slowed { WALK * 3 / 5 } else { WALK };
        let step = speed.min(self.walk_left);
        if step <= 0 {
            self.walk_dir = 0;
            return;
        }
        let nx = f.x + dir * step;
        let mut ny = f.y;
        let mut ok = self.fits(nx, ny);
        if !ok {
            for k in 1..=2 {
                let up = f.y - k * CELL;
                if self.fits(f.x, up) && self.fits(nx, up) {
                    ny = up;
                    ok = true;
                    break;
                }
            }
        }
        if !ok {
            self.walk_dir = 0;
            return;
        }
        f.facing = self.walk_dir;
        if !self.grounded(nx, ny) {
            let mut down = 0;
            for k in 1..=2 {
                if self.fits(nx, ny + k * CELL) && self.grounded(nx, ny + k * CELL) {
                    down = k;
                    break;
                }
            }
            if down > 0 {
                ny += down * CELL;
            } else {
                // An edge. Nobody walks off one that is deep: that takes a jump.
                let deep = (3..=16).all(|k| self.fits(nx, ny + k * CELL));
                self.walk_dir = 0;
                if deep {
                    self.fighters[i] = f;
                    return;
                }
                f.ground = false;
                f.fall_from = ny;
            }
        }
        f.x = nx;
        f.y = ny;
        self.walk_left -= step;
        if self.walk_left <= 0 {
            self.walk_dir = 0;
        }
        self.fighters[i] = f;
    }

    /// The machine whose turn it is takes a crate it touches: one a turn.
    fn pick_up(&mut self) {
        if self.picked {
            return;
        }
        let Some(&f) = self.fighter(self.cur) else {
            return;
        };
        for k in 0..usize::from(self.nped).min(MAX_PED) {
            if !self.crates[k].on {
                continue;
            }
            let (px, py) = self.peds[k];
            let (cx, cy) = (i32::from(px) * CELL, i32::from(py) * CELL);
            // On the pedestal, or touching its side.
            if (f.x - cx).abs() <= HW + 7 * CELL
                && f.y >= cy - 2 * CELL
                && f.y - BH <= cy + 6 * CELL
            {
                let item = self.crates[k].item;
                self.crates[k].on = false;
                self.picked = true;
                if let Some(n) = self
                    .inv
                    .get_mut(usize::from(f.team))
                    .and_then(|t| t.get_mut(usize::from(item)))
                {
                    *n = (*n + 1).min(9);
                }
                self.show(FX_PICK, cx, cy - 6 * CELL, i32::from(item), 0);
                self.sound(SND_HIT, 400);
                return;
            }
        }
    }

    // ------------------------------------------------------------ shots

    fn wind_on(&self, kind: u8) -> i32 {
        let full = i32::from(self.wind) * 17;
        match kind {
            P_WIND => full * 15 / 100,
            P_ROCKET | P_RIVET | P_DRONE | P_AIR_CHARGE => 0,
            _ => full,
        }
    }

    /// One step of a shot in flight. Changes nothing but the shot.
    fn fly(&self, p: &mut Proj) -> Flight {
        let was_rising = p.vy < 0;
        let gravity = match p.kind {
            P_ROCKET => GRAVITY / 6,
            P_RIVET | P_DRONE => 0,
            _ => GRAVITY,
        };
        p.vy = (p.vy + gravity).min(4 * CELL);
        p.vx = (p.vx + self.wind_on(p.kind)).clamp(-4 * CELL, 4 * CELL);
        for e in &self.env {
            if !matches!(p.kind, P_DRONE | P_AIR_CHARGE)
                && e.kind != 0
                && p.x >= e.x0
                && p.x < e.x1
                && p.y >= e.y0
                && p.y < e.y1
            {
                match e.kind {
                    E_UPDRAFT => p.vy -= GRAVITY * 2,
                    E_RIGHT => p.vx += 500,
                    E_LEFT => p.vx -= 500,
                    _ => {}
                }
            }
        }
        p.age = p.age.saturating_add(1);
        if p.kind == P_SPLITTER && was_rising && p.vy >= 0 {
            return Flight::Apex;
        }
        let n = p.vx.abs().max(p.vy.abs()) / (CELL / 2) + 1;
        for _ in 0..n {
            let (nx, ny) = (p.x + p.vx / n, p.y + p.vy / n);
            for (i, f) in self.fighters.iter().enumerate().take(usize::from(self.nf)) {
                if !f.alive || (i == usize::from(p.owner) && p.age < 20) {
                    continue;
                }
                if (nx - f.x).abs() <= HW + CELL && ny >= f.y - BH - CELL && ny <= f.y + CELL {
                    return Flight::Fighter(i as u8);
                }
            }
            if self.solid_at(nx, ny) {
                return Flight::Ground;
            }
            p.x = nx;
            p.y = ny;
            if nx < -8 * U || nx > self.w * CELL + 8 * U || ny > self.death_y + 2 * U {
                return Flight::Gone;
            }
        }
        if p.age > 1500 || (p.kind == P_RIVET && p.age >= 16) {
            return Flight::Gone;
        }
        Flight::On
    }

    fn launch(&mut self, fi: u8, kind: u8, angle: i32, power: i32) {
        let Some(&f) = self.fighter(fi) else { return };
        let speed = i64::from(MAX_SHOT) * i64::from(power.clamp(50, 1000)) / 1000;
        let (c, s) = cos_sin(((angle & 0xffff) as u32) << 16);
        let (x, y) = Self::middle(&f);
        let shot = Proj {
            on: true,
            kind,
            x,
            y,
            vx: (speed * c / ONE) as i32,
            vy: (-speed * s / ONE) as i32,
            age: 0,
            owner: fi,
            team: f.team,
            drill: 0,
            dx: 0,
            dy: 0,
            air: 0,
        };
        if let Some(slot) = self.projs.iter_mut().find(|p| !p.on) {
            *slot = shot;
        }
        if let Some(me) = self.fighters.get_mut(usize::from(fi)) {
            me.facing = if c < 0 { -1 } else { 1 };
        }
        // A buoy is used up by the attack it helped to aim.
        for z in &mut self.zones {
            if z.kind == Z_BUOY && z.team == f.team && dist(z.x, z.y, x, y) <= 5 * U {
                z.kind = 0;
            }
        }
        if kind == P_DRONE {
            self.sound(SND_MOTOR, 820);
        } else {
            self.sound(SND_SHOT, 300 + power.clamp(0, 1000) / 2);
        }
    }

    /// The landing columns are also the aiming guides.
    pub fn air_columns(&self, x: i32) -> [i32; 3] {
        let middle = x.clamp(2 * U + CELL, self.w * CELL - 2 * U - CELL);
        [middle - 2 * U, middle, middle + 2 * U]
    }

    fn call_airstrike(&mut self, team: u8, target_x: i32) {
        for (index, x) in self.air_columns(target_x).into_iter().enumerate() {
            if let Some(slot) = self.projs.iter_mut().find(|p| !p.on) {
                *slot = Proj {
                    on: true,
                    kind: P_AIR_CHARGE,
                    x,
                    y: -(index as i32) * 2 * U,
                    vx: 0,
                    vy: ups(115),
                    age: 0,
                    owner: NONE,
                    team,
                    drill: 0,
                    dx: 0,
                    dy: 0,
                    air: 0,
                };
            }
        }
        self.sound(SND_FLYOVER, 900);
    }

    pub fn drone_waiting(&self) -> Option<&Proj> {
        self.projs.iter().find(|p| p.waiting_for_heading())
    }

    fn guide_drone(&mut self, c: &Cmd) -> bool {
        let Some(drone) = self.projs.iter_mut().find(|p| p.waiting_for_heading()) else {
            return false;
        };
        if c.seat != self.team || c.a != i32::from(drone.age) {
            return false;
        }
        let (cos, sin) = cos_sin(((c.b & 0xffff) as u32) << 16);
        let speed = i64::from(ups(135));
        drone.vx = (cos * speed / ONE) as i32;
        drone.vy = (-sin * speed / ONE) as i32;
        drone.age += 1;
        self.sound(SND_MOTOR, 670);
        true
    }

    /// Where a shot aimed so would fly: its place after each step, until
    /// it meets something, enters a cloud or `out` is full.
    pub fn preview(
        &self,
        fi: u8,
        kind: u8,
        angle: i32,
        power: i32,
        out: &mut [(i32, i32)],
    ) -> usize {
        let Some(f) = self.fighter(fi) else { return 0 };
        let speed = i64::from(MAX_SHOT) * i64::from(power.clamp(50, 1000)) / 1000;
        let (c, s) = cos_sin(((angle & 0xffff) as u32) << 16);
        let (x, y) = Self::middle(f);
        let mut p = Proj {
            on: true,
            kind,
            x,
            y,
            vx: (speed * c / ONE) as i32,
            vy: (-speed * s / ONE) as i32,
            age: 0,
            owner: fi,
            team: f.team,
            drill: 0,
            dx: 0,
            dy: 0,
            air: 0,
        };
        let mut n = 0;
        for slot in out.iter_mut() {
            match self.fly(&mut p) {
                Flight::On | Flight::Apex => {}
                _ => break,
            }
            if self
                .zones
                .iter()
                .any(|z| z.kind == Z_FOG && dist(z.x, z.y, p.x, p.y) < 3 * U)
            {
                break;
            }
            *slot = (p.x, p.y);
            n += 1;
        }
        n
    }

    /// How many steps of a flight are shown to the machine `fi`: half a
    /// second, and more near a buoy of its team.
    pub fn preview_steps(&self, fi: u8) -> usize {
        let Some(f) = self.fighter(fi) else { return 0 };
        let (x, y) = Self::middle(f);
        let near = self
            .zones
            .iter()
            .any(|z| z.kind == Z_BUOY && z.team == f.team && dist(z.x, z.y, x, y) <= 5 * U);
        if near { 78 } else { 31 }
    }

    fn explode(&mut self, x: i32, y: i32, b: &Blast, direct: u8, team: u8) {
        // Cover counts as the ground was before the blast took any of it.
        let mut dmg = [0i32; MAXF];
        let mut kick = [(0i32, 0i32); MAXF];
        for (i, f) in self.fighters.iter().enumerate().take(usize::from(self.nf)) {
            if !f.alive {
                continue;
            }
            let (cx, cy) = Self::middle(f);
            let d = dist(x, y, cx, cy);
            let k;
            if i == usize::from(direct) {
                dmg[i] = b.direct;
                k = b.knock;
            } else {
                if d >= b.radius {
                    continue;
                }
                if !self.los(x, y, cx, cy) && !self.los(x, y, f.x, f.y - BH + CELL) {
                    continue;
                }
                let part = i64::from(b.radius - d);
                dmg[i] = ((i64::from(b.area) * part + i64::from(b.radius) / 2)
                    / i64::from(b.radius)) as i32;
                k = (i64::from(b.knock) * part / i64::from(b.radius)) as i32;
            }
            kick[i] = if d == 0 {
                (0, -k)
            } else {
                (
                    (i64::from(k) * i64::from(cx - x) / i64::from(d)) as i32,
                    (i64::from(k) * i64::from(cy - y) / i64::from(d)) as i32 - k / 2,
                )
            };
        }
        self.carve(x, y, b.crater);
        for s in 0..MAX_STRUCT {
            let st = self.structs[s];
            if !st.on {
                continue;
            }
            let px = x.clamp(i32::from(st.x) * CELL, i32::from(st.x + st.w) * CELL);
            let py = y.clamp(i32::from(st.y) * CELL, i32::from(st.y + st.h) * CELL);
            let d = dist(x, y, px, py);
            if d >= b.radius {
                continue;
            }
            let mut hit =
                (i64::from(b.area) * i64::from(b.radius - d) / i64::from(b.radius)) as i32;
            if st.kind == S_SUPPORT && st.mark == team + 1 && st.mark_until >= self.round {
                hit = hit * 3 / 2;
            }
            self.damage_struct(s, hit);
        }
        for i in 0..MAXF {
            if dmg[i] > 0 || kick[i] != (0, 0) {
                self.push(i, kick[i].0, kick[i].1);
                self.hurt(i, dmg[i]);
            }
        }
        self.check_segments(0);
        self.show(FX_BLAST, x, y, b.radius, 0);
        self.sound(SND_THUD, 400 + b.area * 20);
    }

    fn damage_struct(&mut self, s: usize, hit: i32) {
        let Some(st) = self.structs.get_mut(s) else {
            return;
        };
        if !st.on || hit <= 0 {
            return;
        }
        st.hp = (i32::from(st.hp) - hit).max(0) as i16;
        if st.hp == 0 {
            self.remove_struct(s);
        }
    }

    fn remove_struct(&mut self, s: usize) {
        let Some(st) = self.structs.get_mut(s) else {
            return;
        };
        if !st.on {
            return;
        }
        st.on = false;
        let st = *st;
        let v = STRUCT + s as u8;
        for cy in i32::from(st.y)..i32::from(st.y + st.h) {
            for cx in i32::from(st.x)..i32::from(st.x + st.w) {
                if self.cell(cx, cy) == v {
                    self.set(cx, cy, EMPTY);
                }
            }
        }
    }

    /// Adds something built, if its cells are free. Returns its number.
    pub fn build(&mut self, st: Structure) -> Option<usize> {
        let s = self.structs.iter().position(|s| !s.on)?;
        let v = STRUCT + s as u8;
        for cy in i32::from(st.y)..i32::from(st.y + st.h) {
            for cx in i32::from(st.x)..i32::from(st.x + st.w) {
                self.set(cx, cy, v);
            }
        }
        self.structs[s] = Structure { on: true, ..st };
        Some(s)
    }

    /// Segments none of whose supports stand begin to fall.
    fn check_segments(&mut self, depth: u8) {
        for k in 0..MAX_SEG {
            if self.segs[k].state != 1 {
                continue;
            }
            let held = self
                .structs
                .iter()
                .any(|s| s.on && s.kind == S_SUPPORT && usize::from(s.seg) == k);
            if !held {
                self.segs[k].state = 2;
                self.segs[k].age = 0;
                self.segs[k].depth = depth;
                self.sound(SND_THUD, 600);
            }
        }
    }

    fn step_segments(&mut self) {
        for k in 0..MAX_SEG {
            if self.segs[k].state != 2 {
                continue;
            }
            let v = LOOSE + k as u8;
            let moves = 1 + i32::from(self.segs[k].age / 6).min(3);
            self.segs[k].age = self.segs[k].age.saturating_add(1);
            for _ in 0..moves {
                let g = self.segs[k];
                let (x0, x1) = (i32::from(g.x0), i32::from(g.x1));
                let (y0, y1) = (i32::from(g.y0), i32::from(g.y1));
                if y0 >= self.h {
                    self.segs[k].state = 3;
                    break;
                }
                let mut any = false;
                let mut free = true;
                'look: for cy in y0..=y1 {
                    for cx in x0..=x1 {
                        if self.cell(cx, cy) == v {
                            any = true;
                            let under = self.cell(cx, cy + 1);
                            if under != EMPTY && under != v {
                                free = false;
                                break 'look;
                            }
                        }
                    }
                }
                if !any {
                    self.segs[k].state = 3;
                    break;
                }
                if free {
                    for cy in (y0..=y1).rev() {
                        for cx in x0..=x1 {
                            if self.cell(cx, cy) == v {
                                self.set(cx, cy + 1, v);
                                self.set(cx, cy, EMPTY);
                            }
                        }
                    }
                    self.segs[k].y0 = g.y0.saturating_add(1);
                    self.segs[k].y1 = g.y1.saturating_add(1);
                } else {
                    self.land_segment(k);
                    break;
                }
            }
        }
    }

    /// A segment came down: it is ground from now on, breaks what is
    /// brittle under it (one that fell first only), and whoever is in it
    /// is put beside it.
    fn land_segment(&mut self, k: usize) {
        let g = self.segs[k];
        let v = LOOSE + k as u8;
        let mut under = [false; MAX_STRUCT];
        for cy in i32::from(g.y0)..=i32::from(g.y1) {
            for cx in i32::from(g.x0)..=i32::from(g.x1) {
                if self.cell(cx, cy) == v {
                    self.set(cx, cy, SOFT);
                    let below = self.cell(cx, cy + 1);
                    if (STRUCT..STRUCT + MAX_STRUCT as u8).contains(&below) {
                        under[usize::from(below - STRUCT)] = true;
                    }
                }
            }
        }
        self.segs[k].state = 3;
        self.sound(SND_THUD, 900);
        if g.depth == 0 {
            for (s, hit) in under.iter().enumerate() {
                if *hit {
                    self.damage_struct(s, 40);
                }
            }
            self.check_segments(1);
        }
        for i in 0..usize::from(self.nf).min(MAXF) {
            let f = self.fighters[i];
            if !f.alive || self.fits(f.x, f.y) {
                continue;
            }
            let mut to = None;
            'find: for d in 1..=32 {
                for (dx, dy) in [(0, -d), (-d, 0), (d, 0), (-d, -d), (d, -d)] {
                    let (x, y) = (f.x + dx * CELL, f.y + dy * CELL);
                    if self.fits(x, y) {
                        to = Some((x, y));
                        break 'find;
                    }
                }
            }
            match to {
                Some((x, y)) => {
                    let f = &mut self.fighters[i];
                    f.x = x;
                    f.y = y;
                    f.ground = false;
                    f.fall_from = y;
                    f.vx = 0;
                    f.vy = 0;
                }
                None => self.hurt(i, 1000),
            }
        }
    }

    fn step_depots(&mut self) {
        for k in 0..MAX_DEPOT {
            let d = self.depots[k];
            if !d.on || d.rest {
                continue;
            }
            if d.y > self.death_y {
                self.depots[k].on = false;
            } else if self.solid_at(d.x, d.y + CELL) {
                self.depots[k].rest = true;
            } else {
                self.depots[k].y = d.y + CELL;
            }
        }
    }

    fn add_zone(&mut self, kind: u8, x: i32, y: i32, team: u8) {
        let slot = self
            .zones
            .iter()
            .position(|z| z.kind == 0)
            .unwrap_or(usize::from(self.turn) % MAX_ZONE);
        if let Some(z) = self.zones.get_mut(slot) {
            *z = Zone {
                kind,
                x,
                y,
                until: self.round + 1,
                team,
            };
        }
    }

    fn step_mines(&mut self) {
        let Some(&f) = self.fighter(self.cur) else {
            return;
        };
        let (x, y) = Self::middle(&f);
        for k in 0..MAX_ZONE {
            let mine = self.zones[k];
            if mine.kind == Z_MINE
                && mine.team != f.team
                && dist(mine.x, mine.y, x, y) <= U
                && self.los(mine.x, mine.y, x, y)
            {
                self.zones[k].kind = 0;
                self.explode(mine.x, mine.y, &B_DRILL, NONE, mine.team);
                self.sound(SND_CASCADE, 520);
            }
        }
    }

    fn burst(&mut self, p: Proj, hit: u8) {
        match p.kind {
            P_GRENADE | P_ROCKET => self.explode(p.x, p.y, &B_GRENADE, hit, p.team),
            P_DRONE => {
                self.explode(p.x, p.y, &B_GRENADE, hit, p.team);
                self.sound(SND_HEAVY, 560);
            }
            P_AIR_CHARGE => {
                self.explode(p.x, p.y, &B_DRILL, hit, p.team);
                self.sound(SND_CASCADE, 520);
            }
            P_TIMER => {
                self.explode(p.x, p.y, &B_BANANA, NONE, p.team);
                self.sound(SND_HEAVY, 460);
            }
            P_RIVET if hit != NONE => {
                self.hurt(usize::from(hit), 7);
                self.sound(SND_HIT, 430);
            }
            P_MINE => {
                self.add_zone(Z_MINE, p.x, p.y, p.team);
                self.sound(SND_HIT, 520);
            }
            P_WIND => self.explode(p.x, p.y, &B_WIND, hit, p.team),
            P_DRILL => self.explode(p.x, p.y, &B_DRILL, hit, p.team),
            P_IMPULSE => self.explode(p.x, p.y, &B_IMPULSE, hit, p.team),
            P_SPLITTER | P_SHARD => self.explode(p.x, p.y, &B_SHARD, hit, p.team),
            P_BANANA | P_BANANA_CHARGE => {
                let (blast, kind, spreads): (&Blast, u8, &[i32]) = if p.kind == P_BANANA {
                    (&B_BANANA, P_BANANA_CHARGE, &[-58, 0, 58])
                } else {
                    (&B_BANANA_CHARGE, P_BANANA_SHARD, &[-30, 30])
                };
                self.explode(p.x, p.y, blast, hit, p.team);
                for &spread in spreads {
                    if let Some(slot) = self.projs.iter_mut().find(|q| !q.on) {
                        *slot = Proj {
                            kind,
                            vx: p.vx / 3 + ups(spread.abs()) * spread.signum(),
                            vy: -ups(if spread == 0 { 105 } else { 77 }),
                            age: 0,
                            ..p
                        };
                    }
                }
                self.sound(SND_CASCADE, if p.kind == P_BANANA { 900 } else { 650 });
            }
            P_BANANA_SHARD => {
                self.explode(p.x, p.y, &B_SHARD, hit, p.team);
                self.sound(SND_CASCADE, 340);
            }
            P_RELIC => {
                self.explode(p.x, p.y, &B_RELIC, hit, p.team);
                self.sound(SND_HEAVY, 1000);
            }
            P_MAGNET => {
                for i in 0..usize::from(self.nf).min(MAXF) {
                    let f = self.fighters[i];
                    if !f.alive {
                        continue;
                    }
                    let (cx, cy) = Self::middle(&f);
                    let d = dist(p.x, p.y, cx, cy);
                    if !(CELL..2 * U).contains(&d) || !self.los(p.x, p.y, cx, cy) {
                        continue;
                    }
                    let k = i64::from(ups(60));
                    self.push(
                        i,
                        (k * i64::from(p.x - cx) / i64::from(d)) as i32,
                        (k * i64::from(p.y - cy) / i64::from(d)) as i32 - ups(25),
                    );
                }
                self.show(FX_RING, p.x, p.y, 2 * U, 1);
                self.sound(SND_HIT, 600);
            }
            P_RESIN => {
                self.add_zone(Z_RESIN, p.x, p.y, p.team);
                self.sound(SND_DROP, 300);
            }
            P_FOG => {
                self.add_zone(Z_FOG, p.x, p.y, p.team);
                self.sound(SND_DROP, 300);
            }
            P_BUOY => {
                self.add_zone(Z_BUOY, p.x, p.y, p.team);
                self.sound(SND_HIT, 300);
            }
            _ => {}
        }
    }

    fn step_projs(&mut self) {
        for k in 0..MAX_PROJ {
            let mut p = self.projs[k];
            if !p.on || p.waiting_for_heading() {
                continue;
            }
            if p.drill > 0 {
                self.step_drill(k);
                continue;
            }
            let flight = self.fly(&mut p);
            let fuse = match p.kind {
                P_RELIC => RELIC_FUSE,
                P_TIMER => TIMER_FUSE,
                _ => 0,
            };
            if fuse > 0 && !matches!(flight, Flight::Gone) {
                if p.age >= fuse {
                    self.projs[k].on = false;
                    self.burst(p, NONE);
                    continue;
                }
                if p.kind == P_RELIC && matches!(p.age, 1 | 63 | 125) {
                    self.sound(SND_CHIME, 550 + i32::from(p.age) * 2);
                }
                if matches!(flight, Flight::Ground | Flight::Fighter(_)) {
                    p.vx = -p.vx / 3;
                    p.vy = -(p.vy.abs() / 2);
                    self.projs[k] = p;
                    continue;
                }
            }
            match flight {
                Flight::On if p.kind == P_DRONE && p.age == DRONE_FUSE => {
                    self.projs[k].on = false;
                    self.burst(p, NONE);
                }
                Flight::On => self.projs[k] = p,
                Flight::Gone => self.projs[k].on = false,
                Flight::Fighter(i) => {
                    self.projs[k].on = false;
                    self.burst(p, i);
                }
                Flight::Ground if p.kind == P_DRILL => {
                    let speed = i64::from(dist(0, 0, p.vx, p.vy).max(1));
                    p.dx = (i64::from(p.vx) * i64::from(CELL / 2) / speed) as i32;
                    p.dy = (i64::from(p.vy) * i64::from(CELL / 2) / speed) as i32;
                    p.drill = 4 * U;
                    p.air = 0;
                    self.projs[k] = p;
                }
                Flight::Ground => {
                    self.projs[k].on = false;
                    self.burst(p, NONE);
                }
                Flight::Apex => {
                    self.projs[k].on = false;
                    for spread in [-ups(35), 0, ups(35)] {
                        if let Some(slot) = self.projs.iter_mut().find(|q| !q.on) {
                            *slot = Proj {
                                kind: P_SHARD,
                                vx: p.vx + spread,
                                vy: 0,
                                ..p
                            };
                        }
                    }
                    self.sound(SND_HIT, 500);
                }
            }
        }
    }

    /// A drill goes a cell a step through what is soft; steel, something
    /// built, a machine, the open or the end of its way stops it.
    fn step_drill(&mut self, k: usize) {
        for _ in 0..2 {
            let p = self.projs[k];
            let (nx, ny) = (p.x + p.dx, p.y + p.dy);
            let c = self.cell(nx >> 14, ny >> 14);
            let hit = (0..self.nf).find(|&i| {
                self.fighter(i).is_some_and(|f| {
                    (nx - f.x).abs() <= HW + CELL && ny >= f.y - BH - CELL && ny <= f.y + CELL
                })
            });
            let open = if c == EMPTY {
                p.air.saturating_add(1)
            } else {
                0
            };
            let stop = hit.is_some()
                || c == STEEL
                || (STRUCT..STRUCT + MAX_STRUCT as u8).contains(&c)
                || open >= 5
                || p.drill <= 0
                || (p.dx == 0 && p.dy == 0);
            if stop {
                self.projs[k].on = false;
                self.burst(p, hit.unwrap_or(NONE));
                return;
            }
            self.carve(nx, ny, 3);
            let p = &mut self.projs[k];
            p.x = nx;
            p.y = ny;
            p.air = open;
            p.drill -= CELL / 2;
        }
    }

    // ------------------------------------------------------------ aimed at a place

    /// Where Klink's hook would take the machine `fi`: the ground it meets
    /// on the way to (`tx`, `ty`), and where it would stand there.
    pub fn hook(&self, fi: u8, tx: i32, ty: i32) -> Option<(i32, i32, i32, i32)> {
        let f = self.fighter(fi)?;
        let (sx, sy) = Self::middle(f);
        let d = dist(sx, sy, tx, ty).max(1);
        let reach = d.min(8 * U);
        let n = reach / (CELL / 2);
        let (dx, dy) = (i64::from(tx) - i64::from(sx), i64::from(ty) - i64::from(sy));
        let mut at = None;
        for k in 1..=n {
            let x = (i64::from(sx) + dx * i64::from(k) * i64::from(CELL / 2) / i64::from(d)) as i32;
            let y = (i64::from(sy) + dy * i64::from(k) * i64::from(CELL / 2) / i64::from(d)) as i32;
            if self.solid_at(x, y) {
                at = Some((x, y));
                break;
            }
        }
        let (hx, hy) = at?;
        // The nearest place to stand by what the hook holds.
        let side = if hx >= sx { -1 } else { 1 };
        let base = ((hx >> 14) << 14) + CELL / 2;
        for across in 0..=6 {
            for sign in [side, -side] {
                let x = base + sign * across * CELL;
                for up in -2..=12 {
                    let y = (((hy >> 14) - up) << 14).max(BH);
                    if self.fits(x, y)
                        && self.grounded(x, y)
                        && dist(sx, sy, x, y - BH / 2) <= 9 * U
                    {
                        return Some((hx, hy, x, y));
                    }
                }
                if across == 0 {
                    break;
                }
            }
        }
        None
    }

    /// Where Mull's tunnel along `angle` would end, and whether it is one.
    pub fn tunnel(&self, fi: u8, angle: i32) -> Option<(i32, i32)> {
        let f = self.fighter(fi)?;
        let (c, s) = cos_sin(((angle & 0xffff) as u32) << 16);
        let step = i64::from(CELL / 2);
        let (dx, dy) = ((step * c / ONE) as i32, (-step * s / ONE) as i32);
        let (mut x, mut y) = (f.x, f.y);
        let mut soft = false;
        let mut open = 0;
        let mut end = None;
        for _ in 0..(5 * U / (CELL / 2)) {
            let (nx, ny) = (x + dx, y + dy);
            let mut clear = true;
            let (cx0, cx1) = ((nx - HW) >> 14, (nx + HW - 1) >> 14);
            let (cy0, cy1) = ((ny - BH) >> 14, (ny - 1) >> 14);
            for cy in cy0..=cy1 {
                for cx in cx0..=cx1 {
                    let c = self.cell(cx, cy);
                    if c == EMPTY {
                        continue;
                    }
                    if !carvable(c) {
                        return end.filter(|_| soft);
                    }
                    clear = false;
                    soft = true;
                }
            }
            x = nx;
            y = ny;
            end = Some((x, y));
            if clear && soft {
                open += 1;
                if open >= 4 {
                    break;
                }
            } else {
                open = 0;
            }
        }
        end.filter(|_| soft)
    }

    /// Where Baukerl's walkway named by (`tx`, `ty`) would lie: its left
    /// cell, its row and its length in cells.
    pub fn bridge(&self, fi: u8, tx: i32, ty: i32) -> Option<(i32, i32, i32)> {
        let f = self.fighter(fi)?;
        let (sx, sy) = Self::middle(f);
        if dist(sx, sy, tx, ty) > 4 * U {
            return None;
        }
        let (cx, cy) = (tx >> 14, ty >> 14);
        if self.cell(cx, cy) != EMPTY || self.cell(cx, cy + 1) != EMPTY {
            return None;
        }
        // The nearer solid edge in this row is where it is fixed; it goes
        // on from there past the pointer, up to 5 U or the next ground.
        let fixed = |c: u8| c == SOFT || c == STEEL || (VEIN..VEIN + VEINS).contains(&c);
        let mut left = None;
        let mut right = None;
        for d in 1..=40 {
            if left.is_none() && self.cell(cx - d, cy) != EMPTY {
                left = Some(d);
            }
            if right.is_none() && self.cell(cx + d, cy) != EMPTY {
                right = Some(d);
            }
        }
        let from_left = match (left, right) {
            (Some(l), Some(r)) => l <= r,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => return None,
        };
        let (x0, len) = if from_left {
            let l = left?;
            if !fixed(self.cell(cx - l, cy)) {
                return None;
            }
            let start = cx - l + 1;
            let mut len = 0;
            while len < 40
                && self.cell(start + len, cy) == EMPTY
                && self.cell(start + len, cy + 1) == EMPTY
            {
                len += 1;
            }
            (start, len)
        } else {
            let r = right?;
            if !fixed(self.cell(cx + r, cy)) {
                return None;
            }
            let end = cx + r - 1;
            let mut len = 0;
            while len < 40
                && self.cell(end - len, cy) == EMPTY
                && self.cell(end - len, cy + 1) == EMPTY
            {
                len += 1;
            }
            (end - len + 1, len)
        };
        if len < 8 || x0 < 0 || x0 + len > self.w || cy < 1 || cy + 2 > self.h {
            return None;
        }
        self.free_of_machines(x0, cy, len, 2)
            .then_some((x0, cy, len))
    }

    /// Where a foam block named by (`tx`, `ty`) would lie: its left cell and top row.
    pub fn foam(&self, fi: u8, tx: i32, ty: i32) -> Option<(i32, i32)> {
        let f = self.fighter(fi)?;
        let (sx, sy) = Self::middle(f);
        if dist(sx, sy, tx, ty) > 5 * U {
            return None;
        }
        let (x0, y0) = ((tx >> 14) - 12, (ty >> 14) - 8);
        if x0 < 0 || y0 < 0 || x0 + 24 > self.w || y0 + 16 > self.h {
            return None;
        }
        for cy in y0..y0 + 16 {
            for cx in x0..x0 + 24 {
                if self.cell(cx, cy) != EMPTY {
                    return None;
                }
            }
        }
        self.free_of_machines(x0, y0, 24, 16).then_some((x0, y0))
    }

    fn free_of_machines(&self, x0: i32, y0: i32, w: i32, h: i32) -> bool {
        let (l, r) = (x0 * CELL, (x0 + w) * CELL);
        let (t, b) = (y0 * CELL, (y0 + h) * CELL);
        !self
            .fighters
            .iter()
            .take(usize::from(self.nf))
            .any(|f| f.alive && f.x + HW > l && f.x - HW < r && f.y > t && f.y - BH < b)
    }

    /// The machine of `fi`'s team nearest to (`tx`, `ty`) that an item can
    /// be used on: within `reach` of `fi` (0: anywhere), itself or not.
    pub fn ally(&self, fi: u8, tx: i32, ty: i32, reach: i32, own: bool) -> Option<u8> {
        let me = self.fighter(fi)?;
        let (sx, sy) = Self::middle(me);
        let mut best: Option<(i32, u8)> = None;
        for i in 0..self.nf {
            let Some(f) = self.fighter(i) else { continue };
            if f.team != me.team || (!own && i == fi) {
                continue;
            }
            let (cx, cy) = Self::middle(f);
            if reach > 0 && dist(sx, sy, cx, cy) > reach {
                continue;
            }
            let d = dist(tx, ty, cx, cy);
            if best.is_none_or(|(b, _)| d < b) {
                best = Some((d, i));
            }
        }
        best.map(|(_, i)| i)
    }

    /// Where the winch would bring the machine `other` towards `fi`.
    pub fn winch(&self, fi: u8, other: u8) -> Option<(i32, i32)> {
        let me = self.fighter(fi)?;
        let o = self.fighter(other)?;
        let (sx, sy) = Self::middle(me);
        let (ox, oy) = Self::middle(o);
        let d = dist(sx, sy, ox, oy);
        if other == fi || d < U || !self.los(sx, sy, ox, oy) {
            return None;
        }
        let way = (3 * U).min(d - U / 2);
        let n = way / (CELL / 2);
        let (mut x, mut y) = (o.x, o.y);
        for k in 1..=n {
            let nx = o.x
                + (i64::from(sx - ox) * i64::from(k) * i64::from(CELL / 2) / i64::from(d)) as i32;
            let ny = o.y
                + (i64::from(sy - oy) * i64::from(k) * i64::from(CELL / 2) / i64::from(d)) as i32;
            if !self.fits(nx, ny) {
                break;
            }
            x = nx;
            y = ny;
        }
        ((x, y) != (o.x, o.y)).then_some((x, y))
    }

    /// The arc of the coil along `angle`: where it ends and whom it meets.
    pub fn arc(&self, fi: u8, angle: i32) -> (i32, i32, u8) {
        let Some(f) = self.fighter(fi) else {
            return (0, 0, NONE);
        };
        let (c, s) = cos_sin(((angle & 0xffff) as u32) << 16);
        let step = i64::from(CELL / 2);
        let (dx, dy) = ((step * c / ONE) as i32, (-step * s / ONE) as i32);
        let (mut x, mut y) = Self::middle(f);
        for _ in 0..(5 * U / (CELL / 2)) {
            let (nx, ny) = (x + dx, y + dy);
            if self.solid_at(nx, ny) {
                break;
            }
            x = nx;
            y = ny;
            for i in 0..self.nf {
                if let Some(o) = self.fighter(i)
                    && o.team != f.team
                    && (x - o.x).abs() <= HW
                    && y >= o.y - BH
                    && y <= o.y
                {
                    return (x, y, i);
                }
            }
        }
        (x, y, NONE)
    }

    /// The supports Echo would mark from where the machine `fi` stands.
    pub fn listen(&self, fi: u8) -> [u8; 2] {
        let mut out = [NONE; 2];
        let Some(f) = self.fighter(fi) else {
            return out;
        };
        let (sx, sy) = Self::middle(f);
        let away = |s: &Structure| {
            let px = sx.clamp(i32::from(s.x) * CELL, i32::from(s.x + s.w) * CELL);
            let py = sy.clamp(i32::from(s.y) * CELL, i32::from(s.y + s.h) * CELL);
            dist(sx, sy, px, py)
        };
        let mut best = i32::MAX;
        for (k, s) in self.structs.iter().enumerate() {
            if s.on && s.kind == S_SUPPORT {
                let d = away(s);
                if d <= 8 * U && d < best {
                    best = d;
                    out[0] = k as u8;
                }
            }
        }
        let Some(first) = self.structs.get(usize::from(out[0])) else {
            return out;
        };
        best = i32::MAX;
        for (k, s) in self.structs.iter().enumerate() {
            if s.on && s.kind == S_SUPPORT && k != usize::from(out[0]) && s.seg == first.seg {
                let d = away(s);
                if d <= 8 * U && d < best {
                    best = d;
                    out[1] = k as u8;
                }
            }
        }
        out
    }

    /// The depot Sammler would take from where the machine `fi` stands.
    pub fn depot_near(&self, fi: u8) -> Option<usize> {
        let f = self.fighter(fi)?;
        let (sx, sy) = Self::middle(f);
        if self.recycled.get(usize::from(f.team)).copied().unwrap_or(2) >= 2 {
            return None;
        }
        let mut best: Option<(i32, usize)> = None;
        for (k, d) in self.depots.iter().enumerate() {
            if d.on {
                let away = dist(sx, sy, d.x, d.y);
                if away <= 3 * U && best.is_none_or(|(b, _)| away < b) {
                    best = Some((away, k));
                }
            }
        }
        best.map(|(_, k)| k)
    }

    // ------------------------------------------------------------ actions

    /// Whether the machine `fi` could do `act` at all now: its ability
    /// rested, the item there.
    pub fn can(&self, fi: u8, act: u8) -> bool {
        let Some(f) = self.fighter(fi) else {
            return false;
        };
        match act {
            ACT_SHOT => true,
            _ => act
                .checked_sub(ACT_ITEM)
                .and_then(|item| self.inv[usize::from(f.team)].get(usize::from(item)))
                .is_some_and(|n| *n > 0),
        }
    }

    /// Does `act`. False, and nothing changed, when it cannot be done so.
    fn act(&mut self, fi: u8, act: u8, angle: i32, power: i32, tx: i32, ty: i32) -> bool {
        if !self.can(fi, act) {
            return false;
        }
        let Some(&f) = self.fighter(fi) else {
            return false;
        };
        let (sx, sy) = Self::middle(&f);
        let i = usize::from(fi);
        let team = f.team;
        let done = match act {
            ACT_SHOT => {
                self.launch(fi, P_GRENADE, angle, power);
                true
            }
            a if skill_of(a).is_some() => match a - ACT_ITEM - BASE_ITEMS as u8 {
                KLINK => match self.hook(fi, tx, ty) {
                    Some((hx, hy, x, y)) => {
                        let me = &mut self.fighters[i];
                        me.x = x;
                        me.y = y;
                        me.vx = 0;
                        me.vy = 0;
                        self.show(FX_LINE, sx, sy, hx, hy);
                        self.sound(SND_SHOT, 500);
                        true
                    }
                    None => false,
                },
                MULL => match self.tunnel(fi, angle) {
                    Some((ex, ey)) => {
                        let n = dist(f.x, f.y, ex, ey) / (CELL / 2);
                        for k in 0..=n.max(1) {
                            let x = f.x
                                + (i64::from(ex - f.x) * i64::from(k) / i64::from(n.max(1))) as i32;
                            let y = f.y
                                + (i64::from(ey - f.y) * i64::from(k) / i64::from(n.max(1))) as i32;
                            self.carve(x, y - BH / 2, 6);
                        }
                        let me = &mut self.fighters[i];
                        me.x = ex;
                        me.y = ey;
                        me.ground = false;
                        me.fall_from = ey;
                        me.vx = 0;
                        me.vy = 0;
                        self.check_segments(0);
                        self.show(FX_LINE, sx, sy, ex, ey - BH / 2);
                        self.sound(SND_THUD, 500);
                        true
                    }
                    None => false,
                },
                LOTSE => {
                    self.launch(fi, P_WIND, angle, power);
                    true
                }
                PULS => {
                    for k in 0..usize::from(self.nf).min(MAXF) {
                        let o = self.fighters[k];
                        if !o.alive || o.team == team {
                            continue;
                        }
                        let (cx, cy) = Self::middle(&o);
                        let d = dist(sx, sy, cx, cy);
                        if d >= 3 * U || !self.los(sx, sy, cx, cy) {
                            continue;
                        }
                        let kx = if d == 0 {
                            0
                        } else {
                            i64::from(ups(80)) * i64::from(cx - sx) / i64::from(d)
                        };
                        let ky = if d == 0 {
                            0
                        } else {
                            i64::from(ups(80)) * i64::from(cy - sy) / i64::from(d)
                        };
                        self.push(k, kx as i32, ky as i32 - ups(40));
                        self.hurt(k, 10);
                    }
                    self.show(FX_RING, sx, sy, 3 * U, 0);
                    self.sound(SND_THUD, 700);
                    true
                }
                BASTION => {
                    let round = self.round;
                    let me = &mut self.fighters[i];
                    me.brace = true;
                    me.brace_until = round + 1;
                    self.sound(SND_HIT, 500);
                    true
                }
                SAMMLER => match self.depot_near(fi) {
                    Some(k) => {
                        self.depots[k].on = false;
                        let item = (self.random() % BASE_ITEMS as u32) as u8;
                        if let Some(t) = self.inv.get_mut(usize::from(team)) {
                            t[usize::from(item)] = (t[usize::from(item)] + 1).min(9);
                        }
                        if let Some(n) = self.recycled.get_mut(usize::from(team)) {
                            *n += 1;
                        }
                        self.show(FX_PICK, sx, sy - BH, i32::from(item), 0);
                        self.sound(SND_HIT, 500);
                        true
                    }
                    None => false,
                },
                ECHO => {
                    let marked = self.listen(fi);
                    let round = self.round;
                    let mut any = false;
                    for s in marked {
                        if let Some(st) = self.structs.get_mut(usize::from(s)) {
                            st.mark = team + 1;
                            st.mark_until = round + 1;
                            any = true;
                        }
                    }
                    if any {
                        self.show(FX_RING, sx, sy, 8 * U, 1);
                        self.sound(SND_HIT, 400);
                    }
                    any
                }
                BAUKERL => match self.bridge(fi, tx, ty) {
                    Some((x0, cy, len)) => {
                        let built = self.build(Structure {
                            on: true,
                            kind: S_BRIDGE,
                            x: x0 as i16,
                            y: cy as i16,
                            w: len as i16,
                            h: 2,
                            hp: 40,
                            until: self.round + 1,
                            seg: NONE,
                            mark: 0,
                            mark_until: 0,
                        });
                        self.sound(SND_HIT, 500);
                        built.is_some()
                    }
                    None => false,
                },
                _ => false,
            },
            _ => {
                let item = act - ACT_ITEM;
                match item {
                    BOHR => {
                        self.launch(fi, P_DRILL, angle, power);
                        true
                    }
                    IMPULS => {
                        self.launch(fi, P_IMPULSE, angle, power);
                        true
                    }
                    MAGNET => {
                        self.launch(fi, P_MAGNET, angle, power);
                        true
                    }
                    SPLITTER => {
                        self.launch(fi, P_SPLITTER, angle, power);
                        true
                    }
                    BANANA => {
                        self.launch(fi, P_BANANA, angle, power);
                        true
                    }
                    RELIC => {
                        self.launch(fi, P_RELIC, angle, power);
                        true
                    }
                    RAKETE => {
                        self.launch(fi, P_ROCKET, angle, power);
                        true
                    }
                    NIETENSCHROT => {
                        for spread in [-1800, -900, 0, 900, 1800] {
                            self.launch(fi, P_RIVET, angle + spread, power);
                        }
                        self.sound(SND_CASCADE, 380);
                        true
                    }
                    ZEITZUENDER => {
                        self.launch(fi, P_TIMER, angle, power);
                        true
                    }
                    ROSTMINE => {
                        self.launch(fi, P_MINE, angle, power);
                        true
                    }
                    DROHNE => {
                        self.launch(fi, P_DRONE, angle, power.max(400));
                        true
                    }
                    SCHROTTREGEN => {
                        self.call_airstrike(team, tx);
                        true
                    }
                    FALLSEGEL if !f.sail => {
                        self.fighters[i].sail = true;
                        self.sound(SND_DROP, 260);
                        true
                    }
                    HARZ => {
                        self.launch(fi, P_RESIN, angle, power);
                        true
                    }
                    NEBEL => {
                        self.launch(fi, P_FOG, angle, power);
                        true
                    }
                    BOJE => {
                        self.launch(fi, P_BUOY, angle, power);
                        true
                    }
                    SCHAUM => match self.foam(fi, tx, ty) {
                        Some((x0, y0)) => self
                            .build(Structure {
                                on: true,
                                kind: S_FOAM,
                                x: x0 as i16,
                                y: y0 as i16,
                                w: 24,
                                h: 16,
                                hp: 40,
                                until: self.round + 1,
                                seg: NONE,
                                mark: 0,
                                mark_until: 0,
                            })
                            .is_some(),
                        None => false,
                    },
                    REPARATUR => match self.ally(fi, tx, ty, 6 * U, true) {
                        Some(o) if self.fighters[usize::from(o)].hp < 100 => {
                            let t = &mut self.fighters[usize::from(o)];
                            let gain = (100 - t.hp).min(25);
                            t.hp += gain;
                            let (x, y) = (t.x, t.y - BH);
                            self.show(FX_HEAL, x, y, i32::from(gain), 0);
                            self.sound(SND_HIT, 400);
                            true
                        }
                        _ => false,
                    },
                    WINDE => match self
                        .ally(fi, tx, ty, 0, false)
                        .and_then(|o| self.winch(fi, o).map(|to| (o, to)))
                    {
                        Some((o, (x, y))) => {
                            let t = &mut self.fighters[usize::from(o)];
                            let from = (t.x, t.y - BH / 2);
                            t.x = x;
                            t.y = y;
                            t.ground = false;
                            t.fall_from = y;
                            t.vx = 0;
                            t.vy = 0;
                            self.show(FX_LINE, sx, sy, from.0, from.1);
                            self.sound(SND_SHOT, 400);
                            true
                        }
                        None => false,
                    },
                    SCHIRM => match self.ally(fi, tx, ty, 0, true) {
                        Some(o) => {
                            let round = self.round;
                            let t = &mut self.fighters[usize::from(o)];
                            t.shield = 30;
                            t.shield_until = round + 1;
                            let (x, y) = (t.x, t.y - BH / 2);
                            self.show(FX_RING, x, y, U, 1);
                            self.sound(SND_HIT, 400);
                            true
                        }
                        None => false,
                    },
                    SPULE => {
                        let (x, y, first) = self.arc(fi, angle);
                        self.show(FX_LINE, sx, sy, x, y);
                        if let Some(&o) = self.fighter(first) {
                            let (ox, oy) = Self::middle(&o);
                            let mut next: Option<(i32, usize)> = None;
                            for k in 0..usize::from(self.nf).min(MAXF) {
                                let n = self.fighters[k];
                                if !n.alive || n.team == team || k == usize::from(first) {
                                    continue;
                                }
                                let (nx, ny) = Self::middle(&n);
                                let d = dist(ox, oy, nx, ny);
                                if d <= 2 * U && next.is_none_or(|(b, _)| d < b) {
                                    next = Some((d, k));
                                }
                            }
                            self.hurt(usize::from(first), 25);
                            if let Some((_, k)) = next {
                                let n = self.fighters[k];
                                self.show(FX_LINE, ox, oy, n.x, n.y - BH / 2);
                                self.hurt(k, 10);
                            }
                        }
                        self.sound(SND_SHOT, 700);
                        true
                    }
                    _ => false,
                }
            }
        };
        if done
            && let Some(n) = act.checked_sub(ACT_ITEM).and_then(|item| {
                self.inv
                    .get_mut(usize::from(team))
                    .and_then(|t| t.get_mut(usize::from(item)))
            })
        {
            *n = n.saturating_sub(1);
        }
        done
    }

    // ------------------------------------------------------------ turns

    /// Whether nothing moves.
    fn still(&self) -> bool {
        self.walk_dir == 0
            && !self.projs.iter().any(|p| p.on && !p.waiting_for_heading())
            && !self.segs.iter().any(|s| s.state == 2)
            && !self.depots.iter().any(|d| d.on && !d.rest)
            && !self.fighters.iter().take(usize::from(self.nf)).any(|f| {
                f.alive && (!f.ground || f.vx != 0 || f.vy != 0 || !self.grounded(f.x, f.y))
            })
    }

    /// Whether the arena has steps to do before the next command.
    pub fn busy(&self) -> bool {
        self.phase == PLAY && (!self.still() || (self.act_done && self.drone_waiting().is_none()))
    }

    /// One step of 16 ms.
    pub fn step(&mut self) {
        if self.phase != PLAY {
            return;
        }
        self.step_walk();
        for i in 0..usize::from(self.nf).min(MAXF) {
            self.step_fighter(i);
        }
        self.step_mines();
        self.pick_up();
        self.step_projs();
        self.step_segments();
        self.step_depots();
        if self.still() {
            self.jumping = false;
            if self.drone_waiting().is_some() {
                return;
            }
            if self.act_done {
                self.end_turn();
            } else {
                self.review();
            }
        }
    }

    pub fn age_fx(&mut self) {
        for f in &mut self.fx {
            if f.kind != 0 {
                f.age = f.age.saturating_add(1);
                if f.age > 70 {
                    f.kind = 0;
                }
            }
        }
    }

    /// The first step of a machine's turn.
    fn activate(&mut self, fi: u8) {
        self.cur = fi;
        self.picked = false;
        let Some(&f) = self.fighter(fi) else { return };
        self.slowed = self.zones.iter().any(|z| {
            z.kind == Z_RESIN
                && (f.x - z.x).abs() <= U * 3 / 2 + HW
                && (f.y - BH / 2 - z.y).abs() <= U * 3 / 2
        });
        self.fighters[usize::from(fi)].brace = false;
    }

    /// Takes a command, when nothing moves. False when it changed nothing.
    pub fn apply(&mut self, c: &Cmd) -> bool {
        if self.phase != PLAY || self.busy() || c.turn != self.turn {
            return false;
        }
        if c.kind == C_END {
            // Whoever's turn it is may end it; so may the others, who do
            // when the one whose turn it is has been silent too long.
            if c.seat >= self.teams {
                return false;
            }
            if let Some(slot) = self.projs.iter().position(|p| p.waiting_for_heading()) {
                let drone = self.projs[slot];
                self.projs[slot].on = false;
                self.burst(drone, NONE);
            }
            self.act_done = true;
            return true;
        }
        if self.drone_waiting().is_some() {
            return c.kind == C_GUIDE && self.guide_drone(c);
        }
        if c.seat != self.team {
            return false;
        }
        let fi = c.fighter;
        let fresh = self.cur == NONE;
        if fresh {
            if !self
                .fighter(fi)
                .is_some_and(|f| f.team == self.team && !f.acted)
            {
                return false;
            }
        } else if fi != self.cur {
            return false;
        }
        match c.kind {
            C_WALK | C_JUMP => {
                let dir = c.a.signum();
                if (c.kind == C_WALK && dir == 0) || !self.fighter(fi).is_some_and(|f| f.ground) {
                    return false;
                }
                if fresh {
                    self.activate(fi);
                }
                if c.kind == C_WALK {
                    self.walk_dir = dir as i8;
                    self.walk_left = c.b.clamp(1, WALK_MOST);
                } else {
                    let f = &mut self.fighters[usize::from(fi)];
                    f.vy = -JUMP_UP;
                    f.vx = dir
                        * if self.slowed {
                            JUMP_ALONG * 3 / 5
                        } else {
                            JUMP_ALONG
                        };
                    if dir != 0 {
                        f.facing = dir as i8;
                    }
                    self.jumping = true;
                    self.sound(SND_HIT, 200);
                }
                true
            }
            C_ACT => {
                let Ok(act) = u8::try_from(c.a) else {
                    return false;
                };
                if act >= ACT_ITEM + ITEMS as u8 {
                    return false;
                }
                // What a turn begins with (a brace let go of, resin) does
                // not count for an action that is then not done.
                let before = (self.cur, self.picked, self.slowed);
                let braced = self.fighters.get(usize::from(fi)).is_some_and(|f| f.brace);
                if fresh {
                    self.activate(fi);
                }
                let done = self.act(fi, act, c.b, c.power, c.tx, c.ty);
                if done {
                    self.act_done = ends_turn(act);
                } else if fresh {
                    (self.cur, self.picked, self.slowed) = before;
                    if let Some(f) = self.fighters.get_mut(usize::from(fi)) {
                        f.brace = braced;
                    }
                }
                done
            }
            _ => false,
        }
    }

    fn end_turn(&mut self) {
        let acted = if self.cur == NONE {
            self.available(self.team)
        } else {
            Some(self.cur)
        };
        if let Some(f) = acted.and_then(|i| self.fighters.get_mut(usize::from(i))) {
            f.acted = true;
        }
        self.cur = NONE;
        self.act_done = false;
        self.picked = false;
        self.walk_dir = 0;
        self.turn = self.turn.saturating_add(1);
        self.settled = true;
        self.settled_hash = self.hash();
        self.next(false);
    }

    /// Nothing moves and nobody acted: someone may be out, a team without anyone left to move.
    fn review(&mut self) {
        if self.decide() {
            return;
        }
        if self.cur != NONE && self.fighter(self.cur).is_none() {
            self.end_turn();
        } else if self.cur == NONE && self.available(self.team).is_none() {
            self.next(true);
        }
    }

    /// Whose turn is next: the next team that has a machine that did not
    /// move this round, and a new round when none has.
    fn next(&mut self, from_this: bool) {
        let mut first = if from_this { 0 } else { 1 };
        for _ in 0..64 {
            if self.decide() {
                return;
            }
            let teams = self.teams.max(1);
            for k in first..=teams {
                let t = (self.team + k) % teams;
                if self.available(t).is_some() {
                    self.team = t;
                    return;
                }
            }
            self.new_round();
            first = 0;
            if !self.still() {
                // Something fell with the round: who is next is seen once it lies.
                return;
            }
        }
    }

    fn new_round(&mut self) {
        self.round = self.round.saturating_add(1);
        let round = self.round;
        let teams = self.teams.max(1);
        self.opener = (self.opener + 1) % teams;
        self.team = self.opener;
        for f in &mut self.fighters {
            f.acted = false;
            if f.brace && f.brace_until < round {
                f.brace = false;
            }
            if f.shield_until < round {
                f.shield = 0;
            }
        }
        self.roll_wind();
        if round >= self.rise_from() {
            self.death_y = (self.death_y - U).max(4 * U);
        }
        for s in 0..MAX_STRUCT {
            let st = self.structs[s];
            if st.on && st.until != 0 && st.until < round {
                self.remove_struct(s);
            }
            if st.mark_until < round {
                self.structs[s].mark = 0;
            }
        }
        for z in &mut self.zones {
            if z.until < round {
                z.kind = 0;
            }
        }
        if let Some(count) = self.wave_at(round) {
            let n = usize::from(self.nped).clamp(1, MAX_PED);
            for c in &mut self.crates {
                c.on = false;
            }
            for k in 0..count {
                let at = (usize::from(self.waves) * count + k) % n;
                let item = self.draw_loot();
                self.crates[at] = Crate { on: true, item };
            }
            self.waves += 1;
        }
        if round > 40 || (self.arena != ARENA_NIET && round > 9) {
            self.limit = true;
        }
    }

    /// 0 for teams of one or two, 1 for up to five, 2 for more.
    pub fn class(&self) -> u8 {
        match self.size {
            0..=2 => 0,
            3..=5 => 1,
            _ => 2,
        }
    }

    /// The round from which the line below which a machine is out rises.
    pub fn rise_from(&self) -> u16 {
        if self.class() == 0 { 6 } else { 5 }
    }

    /// How many crates come with `round`, if any.
    pub fn wave_at(&self, round: u16) -> Option<usize> {
        if round < 2 {
            return None;
        }
        match self.class() {
            0 => round.is_multiple_of(2).then_some(1),
            1 => round.is_multiple_of(2).then_some(2),
            _ => Some(2),
        }
    }

    /// The round of the next crates and the pedestals they come to.
    pub fn next_wave(&self) -> (u16, [bool; MAX_PED]) {
        let mut at = [false; MAX_PED];
        let mut round = self.round + 1;
        while self.wave_at(round).is_none() && round < self.round + 4 {
            round += 1;
        }
        let n = usize::from(self.nped).clamp(1, MAX_PED);
        if let Some(count) = self.wave_at(round) {
            for k in 0..count {
                at[(usize::from(self.waves) * count + k) % n] = true;
            }
        }
        (round, at)
    }

    fn roll_wind(&mut self) {
        let most = if self.arena == ARENA_NIET { 3 } else { 8 };
        self.wind = (self.random() % (2 * most + 1)) as i8 - most as i8;
    }

    /// The next crate's item: of each three one of each family, the
    /// families in an order of chance, the items of a family in turn.
    fn draw_loot(&mut self) -> u8 {
        if self.loot_at >= 3 {
            let mut order = [0u8, 1, 2];
            for k in (1..3).rev() {
                let j = (self.random() % (k as u32 + 1)) as usize;
                order.swap(k, j);
            }
            for (slot, fam) in self.loot.iter_mut().zip(order) {
                let at = &mut self.fam_at[usize::from(fam)];
                let family = FAMILY[usize::from(fam)];
                *slot = family[usize::from(*at) % family.len()];
                *at = at.wrapping_add(1);
            }
            self.loot_at = 0;
        }
        let item = self.loot[usize::from(self.loot_at)];
        self.loot_at += 1;
        item
    }

    /// Ends the match when it is decided. True when it is over.
    fn decide(&mut self) -> bool {
        if self.phase != PLAY {
            return true;
        }
        let mut alive = 0;
        let mut last = DRAW;
        for t in 0..self.teams {
            if self.alive_in(t) > 0 {
                alive += 1;
                last = t;
            }
        }
        if alive <= 1 {
            self.outcome = last;
            self.phase = OVER;
            return true;
        }
        if self.limit {
            // The time is up: the most machines win, then the most strength.
            let mut best = (0u32, 0i32);
            let mut winner = DRAW;
            for t in 0..self.teams {
                let score = (self.alive_in(t), self.strength(t));
                if score > best {
                    best = score;
                    winner = t;
                } else if score == best {
                    winner = DRAW;
                }
            }
            self.outcome = winner;
            self.phase = OVER;
            return true;
        }
        false
    }

    pub fn strength(&self, team: u8) -> i32 {
        self.fighters
            .iter()
            .take(usize::from(self.nf))
            .filter(|f| f.alive && f.team == team)
            .map(|f| i32::from(f.hp))
            .sum()
    }

    // ------------------------------------------------------------ the start

    /// Lays out the arena and the teams using each player's skin order.
    pub fn begin(&mut self, teams: u8, size: u8, orders: &[[u8; MODELS]; MAX_TEAMS], seed: u64) {
        let teams = teams.clamp(2, MAX_TEAMS as u8);
        let size = size.clamp(1, (MAXF as u8 / teams).min(8));
        self.teams = teams;
        self.size = size;
        self.nf = teams * size;
        self.rng = seed | 1;
        self.arena = match self.nf {
            0..=4 => ARENA_NIET,
            5..=10 => ARENA_KRAN,
            _ => ARENA_SCHMELZ,
        };
        crate::arena::build(self);
        self.death_y = (self.h - 14) * CELL;
        // Give each team one place per group of adjacent slots. The seed
        // decides the team order without consuming wind or loot randomness.
        let mut order = [0u8, 1, 2, 3, 4, 5, 6, 7];
        let saved_rng = self.rng;
        for i in (1..usize::from(teams)).rev() {
            order.swap(i, self.random() as usize % (i + 1));
        }
        self.rng = saved_rng;
        let n = i32::from(self.nspawn).max(1);
        let total = i32::from(self.nf);
        for k in 0..total {
            let pick = |k: i32| ((2 * k + 1) * n / (2 * total)).clamp(0, n - 1);
            let slot = if k < (total + 1) / 2 {
                pick(k)
            } else {
                n - 1 - pick(total - 1 - k)
            };
            let (sx, sy) = self.spawns[slot.clamp(0, MAX_SPAWN as i32 - 1) as usize];
            let team = order[(k % i32::from(teams)) as usize];
            let member = (k / i32::from(teams)) as usize;
            let index = usize::from(team) * usize::from(size) + member;
            let x = i32::from(sx) * CELL + CELL / 2;
            let mut y = i32::from(sy) * CELL;
            for _ in 0..self.h {
                if self.fits(x, y) && self.grounded(x, y) {
                    break;
                }
                y += CELL;
            }
            self.fighters[index] = Fighter {
                alive: true,
                team,
                model: orders[usize::from(team)][member] % MODELS as u8,
                x,
                y,
                vx: 0,
                vy: 0,
                hp: 100,
                ground: true,
                fall_from: y,
                acted: false,
                brace: false,
                sail: false,
                brace_until: 0,
                shield: 0,
                shield_until: 0,
                facing: if x < self.w * CELL / 2 { 1 } else { -1 },
            };
        }
        let charges = self.class() + 1;
        for team in self.inv.iter_mut().take(usize::from(teams)) {
            team.fill(charges);
            team[usize::from(BANANA)] = 1;
            team[usize::from(RELIC)] = 1;
            team[usize::from(DROHNE)] = 1;
            team[usize::from(SCHROTTREGEN)] = 1;
        }
        for at in &mut self.fam_at {
            *at = 0;
        }
        let shift = self.random();
        self.fam_at = [
            shift as u8 & 3,
            (shift >> 2) as u8 & 3,
            (shift >> 4) as u8 & 3,
        ];
        self.loot_at = 3;
        self.round = 1;
        self.turn = 0;
        self.cur = NONE;
        self.opener = (self.random() % u32::from(teams)) as u8;
        self.team = self.opener;
        self.roll_wind();
        self.phase = PLAY;
        self.outcome = DRAW;
    }

    /// FNV-1a over everything the game goes by.
    pub fn hash(&self) -> u64 {
        let mut h = Fnv(0xcbf2_9ce4_8422_2325);
        for cx in 0..self.w.max(0) {
            for chunk in self.column(cx).chunks(8) {
                let mut word = [0u8; 8];
                word[..chunk.len()].copy_from_slice(chunk);
                h.word(u64::from_le_bytes(word));
            }
        }
        for f in self.fighters.iter().take(usize::from(self.nf)) {
            h.int(
                i32::from(f.alive)
                    | i32::from(f.acted) << 1
                    | i32::from(f.brace) << 2
                    | i32::from(f.ground) << 3
                    | i32::from(f.sail) << 4,
            );
            h.int(f.x);
            h.int(f.y);
            h.int(i32::from(f.hp));
            h.int(i32::from(f.shield));
        }
        for s in &self.structs {
            h.int(if s.on {
                i32::from(s.hp) | i32::from(s.mark) << 16
            } else {
                -1
            });
        }
        for z in &self.zones {
            h.int(i32::from(z.kind));
            h.int(z.x);
            h.int(z.y);
        }
        for (c, d) in self.crates.iter().zip(&self.depots) {
            h.int(i32::from(c.on) | i32::from(c.item) << 1 | i32::from(d.on) << 8);
        }
        for t in &self.inv {
            for n in t {
                h.int(i32::from(*n));
            }
        }
        h.int(i32::from(self.round) | i32::from(self.turn) << 16);
        h.int(
            i32::from(self.team)
                | i32::from(self.opener) << 8
                | i32::from(self.wind as u8) << 16
                | i32::from(self.phase) << 24,
        );
        h.int(i32::from(self.outcome));
        h.int(self.death_y);
        h.word(self.rng);
        h.0
    }
}

enum Flight {
    On,
    Ground,
    Fighter(u8),
    Gone,
    Apex,
}

struct Fnv(u64);

impl Fnv {
    fn word(&mut self, w: u64) {
        self.0 = (self.0 ^ w).wrapping_mul(0x0100_0000_01b3);
    }
    fn int(&mut self, v: i32) {
        self.word(v as u32 as u64);
    }
}
