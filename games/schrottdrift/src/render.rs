//! What a frame shows: the lobby, or the arena as the view has it with the
//! bars above and below. Nothing here changes what is shared; it only
//! reads it.

use crate::data::*;
use crate::draw::{Shapes, Text, alpha, rgb};
use crate::game::*;
use crate::world::*;

const SKY: u32 = rgb(0x17, 0x1c, 0x2a);
const PANEL: u32 = rgb(0x12, 0x15, 0x1f);
const CHIP: u32 = rgb(0x26, 0x2c, 0x3d);
const CHIP_ON: u32 = rgb(0x3a, 0x48, 0x6b);
const INK: u32 = rgb(0xe8, 0xea, 0xf0);
const DIM: u32 = rgb(0x8a, 0x90, 0xa3);
const ACCENT: u32 = rgb(0xff, 0xc8, 0x4a);
const GOOD: u32 = rgb(0x6c, 0xd9, 0x7a);
const BAD: u32 = rgb(0xf0, 0x5a, 0x4a);
const DARK: u32 = rgb(0x2a, 0x2d, 0x36);
const METAL: u32 = rgb(0x9a, 0xa4, 0xb0);

const C_SOFT: u32 = rgb(0x86, 0x58, 0x3b);
const C_SOFT_TOP: u32 = rgb(0xb8, 0x82, 0x52);
const C_STEEL: u32 = rgb(0x5f, 0x6e, 0x7c);
const C_STEEL_TOP: u32 = rgb(0x97, 0xa8, 0xb6);
const C_VEIN: u32 = rgb(0xb3, 0x8d, 0x2f);
const C_LOOSE: u32 = rgb(0xa8, 0x4f, 0x2a);
const C_SUPPORT: u32 = rgb(0xdc, 0xb4, 0x2e);
const C_BRIDGE: u32 = rgb(0xc7, 0xa0, 0x6a);
const C_FOAM: u32 = rgb(0xbd, 0xe6, 0xcf);

fn tr(lang: u8, en: &'static str, de: &'static str) -> &'static str {
    if lang == 1 { de } else { en }
}

pub fn team_colour(team: u8) -> u32 {
    0xff00_0000 | TEAM_COLOUR[usize::from(team) % TEAM_COLOUR.len()]
}

fn flush(s: &mut Shapes, host: &mut dyn Host) {
    if s.full() {
        host.draw(s.bytes());
        s.flushed();
    }
}

fn paint(w: &World, c: u8) -> (u32, u32) {
    match c {
        EMPTY => (0, 0),
        SOFT => (C_SOFT, C_SOFT_TOP),
        STEEL => (C_STEEL, C_STEEL_TOP),
        c if c >= LOOSE => (C_LOOSE, C_SOFT_TOP),
        c if c >= STRUCT => match w.structs.get(usize::from(c - STRUCT)).map_or(0, |s| s.kind) {
            S_SUPPORT => (C_SUPPORT, C_SUPPORT),
            S_FOAM => (C_FOAM, C_FOAM),
            _ => (C_BRIDGE, C_BRIDGE),
        },
        c if c >= VEIN => (C_VEIN, C_SOFT_TOP),
        _ => (C_SOFT, C_SOFT_TOP),
    }
}

/// A stretch of one kind of ground in a column: from which row to which,
/// whether the sky is above it, and whether the column beside is of the
/// same kind all along it.
#[derive(Clone, Copy, Default)]
struct Run {
    from: u16,
    to: u16,
    kind: u8,
    top: bool,
    same: bool,
}

/// The stretches of ground in the rows `from` to `to` of a column, every
/// `step`th row looked at. It looks at every cell in view and has a share
/// of a call's fuel to do it: it is kept apart, with as little in hand as
/// it needs. A column of more stretches than `out` holds is drawn as far
/// as those go.
#[inline(never)]
fn column(
    col: &[u8],
    beside: &[u8],
    kinds: &[u8; 256],
    rows: (usize, usize, usize),
    out: &mut [Run],
) -> usize {
    let (from, to, step) = rows;
    let to = to.min(col.len());
    let mut n = 0;
    let mut at = from;
    let mut open = true;
    while at < to {
        let kind = kinds[usize::from(col[at])];
        // To where the stretch that begins here goes.
        let mut end = at + step;
        while end < to && kinds[usize::from(col[end])] == kind {
            end += step;
        }
        if kind != 0 {
            let same = beside.get(at..end.min(beside.len())).is_some_and(|b| {
                b.len() + step > end - at
                    && b.iter()
                        .step_by(step)
                        .all(|c| kinds[usize::from(*c)] == kind)
            });
            match out.get_mut(n) {
                Some(slot) => {
                    *slot = Run {
                        from: at as u16,
                        to: end.min(to) as u16,
                        kind,
                        top: open,
                        same,
                    }
                }
                None => return n,
            }
            n += 1;
        }
        open = kind == 0;
        at = end;
    }
    n
}

/// A machine, a U being `u` units of the view, its feet at (`cx`, `feet`).
pub fn machine(s: &mut Shapes, model: u8, cx: i32, feet: i32, u: i32, colour: u32, facing: i32) {
    let f = if facing < 0 { -1 } else { 1 };
    let p = |dx: i32, dy: i32| (cx + f * dx * u / 16, feet - dy * u / 16);
    let l = |n: i32| (n * u / 16).max(1);
    let line = |s: &mut Shapes, a: (i32, i32), b: (i32, i32), wide: i32, col: u32| {
        let (a, b) = (p(a.0, a.1), p(b.0, b.1));
        s.line(a.0, a.1, b.0, b.1, l(wide), col);
    };
    let boxed = |s: &mut Shapes, a: (i32, i32), b: (i32, i32), col: u32, r: i32| {
        let (a, b) = (p(a.0, a.1), p(b.0, b.1));
        s.rect(
            a.0.min(b.0),
            a.1.min(b.1),
            (a.0 - b.0).abs(),
            (a.1 - b.1).abs(),
            col,
            l(r),
            0,
        );
    };
    let dot = |s: &mut Shapes, at: (i32, i32), r: i32, col: u32| {
        let at = p(at.0, at.1);
        s.circle(at.0, at.1, l(r), col, 0);
    };
    match model {
        KLINK => {
            line(s, (-5, 0), (-2, 7), 2, DARK);
            line(s, (5, 0), (2, 7), 2, DARK);
            boxed(s, (-5, 7), (5, 13), colour, 2);
            line(s, (0, 13), (0, 19), 2, METAL);
            line(s, (0, 19), (8, 17), 2, METAL);
            line(s, (8, 17), (8, 13), 1, METAL);
            dot(s, (3, 10), 1, INK);
        }
        MULL => {
            boxed(s, (-8, 2), (5, 12), colour, 4);
            let pts = [p(5, 3), p(10, 7), p(5, 11)];
            s.polygon(&pts, METAL);
            dot(s, (-5, 2), 2, DARK);
            dot(s, (2, 2), 2, DARK);
            dot(s, (1, 9), 1, INK);
        }
        LOTSE => {
            let pts = [p(-7, 11), p(7, 11), p(0, 0)];
            s.polygon(&pts, colour);
            line(s, (-9, 11), (9, 11), 2, METAL);
            dot(s, (0, 15), 4, colour);
            dot(s, (2, 15), 1, INK);
        }
        PULS => {
            line(s, (0, 0), (-3, 2), 1, METAL);
            line(s, (-3, 2), (3, 4), 1, METAL);
            line(s, (3, 4), (-3, 6), 1, METAL);
            line(s, (-3, 6), (0, 7), 1, METAL);
            dot(s, (0, 12), 6, colour);
            dot(s, (2, 13), 1, INK);
        }
        BASTION => {
            line(s, (-5, 0), (-5, 4), 3, DARK);
            line(s, (5, 0), (5, 4), 3, DARK);
            boxed(s, (-7, 3), (7, 16), colour, 1);
            for at in [(-5, 5), (5, 5), (-5, 14), (5, 14)] {
                dot(s, at, 1, DARK);
            }
            let at = p(0, 10);
            s.circle(at.0, at.1, l(3), DARK, l(1));
            dot(s, (4, 10), 1, INK);
        }
        SAMMLER => {
            boxed(s, (-8, 0), (8, 4), DARK, 2);
            let pts = [p(-6, 4), p(6, 4), p(8, 13), p(-8, 13)];
            s.polygon(&pts, colour);
            for at in [(-3, 8), (0, 10), (3, 8)] {
                dot(s, at, 1, DARK);
            }
            dot(s, (5, 11), 1, INK);
        }
        ECHO => {
            line(s, (-6, 0), (0, 5), 2, DARK);
            line(s, (6, 0), (0, 5), 2, DARK);
            line(s, (0, 5), (0, 9), 2, METAL);
            dot(s, (0, 13), 6, colour);
            dot(s, (2, 14), 3, DARK);
            dot(s, (3, 15), 1, INK);
        }
        _ => {
            line(s, (-6, 2), (6, 9), 2, METAL);
            line(s, (6, 2), (-6, 9), 2, METAL);
            boxed(s, (-8, 9), (8, 13), colour, 1);
            dot(s, (-6, 1), 2, DARK);
            dot(s, (6, 1), 2, DARK);
            dot(s, (5, 11), 1, INK);
        }
    }
}

fn button(s: &mut Shapes, b: &Btn, fill: u32, label: &str, ink: u32, size: i32) {
    s.rect(b.x, b.y, b.w, b.h, fill, 14, 0);
    s.text(b.x + 18, b.y + (b.h - size * 12 / 10) / 2, size, ink, label);
}

impl Game {
    /// What can be pressed, where: the lobby's, or the bars' above and below the arena.
    pub fn layout(&self, out: &mut [Btn; MAX_BTN]) -> usize {
        let mut n = 0;
        let mut add = |id: u8, arg: i8, x: i32, y: i32, w: i32, h: i32| {
            if let Some(slot) = out.get_mut(n) {
                *slot = Btn {
                    id,
                    arg,
                    x,
                    y,
                    w,
                    h,
                };
                n += 1;
            }
        };
        if self.stopped != 0 {
            return 0;
        }
        if self.stage == STAGE_LOBBY {
            add(B_LANG, 0, 3480, 50, 310, 110);
            if self.me == NONE || self.sent_ready {
                return n;
            }
            if self.me == 0 {
                add(B_SIZE, -1, 1500, 345, 120, 110);
                add(B_SIZE, 1, 1820, 345, 120, 110);
            }
            for m in 0..MODELS as i32 {
                add(
                    B_MODEL,
                    m as i8,
                    50 + (m % 4) * 940,
                    580 + (m / 4) * 300,
                    920,
                    280,
                );
            }
            add(B_READY, 0, 2870, 1420, 920, 170);
            return n;
        }
        let w = &self.world;
        add(B_ZOOM, 0, 3490, 14, 180, 92);
        add(B_LANG, 0, 3684, 14, 136, 92);
        for k in 0..w.size.min(8) {
            let fi = w.team * w.size + k;
            if w.fighter(fi).is_some() {
                add(B_FIGHTER, fi as i8, 20 + i32::from(k) * 300, 1655, 290, 140);
            }
        }
        if w.drone_waiting().is_some() {
            add(B_END, 0, 3110, 1655, 430, 140);
            add(B_FIRE, 0, 3540, 1655, 280, 140);
            return n;
        }
        add(B_LEFT, 0, 2450, 1655, 140, 140);
        add(B_JUMP, -1, 2598, 1655, 140, 140);
        add(B_JUMP, 0, 2746, 1655, 140, 140);
        add(B_JUMP, 1, 2894, 1655, 140, 140);
        add(B_RIGHT, 0, 3042, 1655, 140, 140);
        add(B_END, 0, 3210, 1655, 310, 140);
        add(B_FIRE, 0, 3540, 1655, 280, 140);
        add(B_ARSENAL, 0, 20, 1810, 310, 118);
        add(B_ARSENAL, 1, 338, 1810, 310, 118);
        let mut at = 2;
        let mut act = |a: u8| {
            add(
                B_ACT,
                a as i8,
                20 + (at % 12) * 318,
                1810 + (at / 12) * 128,
                310,
                118,
            );
            at += 1;
        };
        if !self.tools_page {
            act(ACT_SHOT);
        }
        for item in 0..ITEMS as u8 {
            let a = ACT_ITEM + item;
            if ends_turn(a) != self.tools_page {
                act(a);
            }
        }
        n
    }

    pub fn draw(&mut self, host: &mut dyn Host) {
        self.shapes.begin();
        self.shapes.fill(SKY);
        if self.stopped == STOP_SEATS {
            self.shapes.text(120, 200, 110, INK, "Schrottdrift");
            self.shapes.text(
                120,
                380,
                60,
                DIM,
                "For two to eight players. / Für zwei bis acht Spieler.",
            );
        } else if self.stage == STAGE_LOBBY {
            self.draw_lobby();
        } else {
            self.draw_arena(host);
            self.draw_aim();
            flush(&mut self.shapes, host);
            self.draw_bars();
        }
        host.draw(self.shapes.bytes());
        self.shapes.flushed();
    }

    fn draw_lobby(&mut self) {
        let lg = self.lang;
        let mut buttons = [Btn::default(); MAX_BTN];
        let n = self.layout(&mut buttons);
        let size = if self.me == 0 && !self.sent_ready {
            self.my_size
        } else {
            self.size
        };
        let total = self.seats * size.min(most_size(self.seats));
        let arena = ARENA_NAME[match total {
            0..=4 => 0,
            5..=10 => 1,
            _ => 2,
        }];
        let ready = tr(lg, "Ready", "Bereit");
        let player = tr(lg, "Player ", "Spieler ");
        let s = &mut self.shapes;
        s.text(50, 30, 150, ACCENT, "SCHROTTDRIFT");
        s.text(
            1280,
            90,
            54,
            DIM,
            tr(
                lg,
                "Artillery, turn by turn, on islands of scrap",
                "Artillerie, Zug um Zug, auf Inseln aus Schrott",
            ),
        );
        for seat in 0..self.seats {
            let x = 50 + i32::from(seat) * 465;
            s.circle(x + 28, 268, 28, team_colour(seat), 0);
            let mut t = Text::new();
            t.push(player).num(i64::from(seat) + 1);
            if seat == self.me {
                t.push(tr(lg, " (you)", " (du)"));
            }
            s.text(x + 72, 210, 50, INK, t.as_str());
            let done = self.ready[usize::from(seat)];
            s.text(
                x + 72,
                270,
                44,
                if done { GOOD } else { DIM },
                if done { ready } else { "..." },
            );
        }
        let mut t = Text::new();
        t.push(tr(lg, "Machines per team", "Maschinen je Team"))
            .push(":");
        s.text(50, 360, 66, INK, t.as_str());
        let mut t = Text::new();
        t.num(i64::from(size));
        s.text(1690, 350, 84, ACCENT, t.as_str());
        let mut t = Text::new();
        t.push("Arena: ").push(arena);
        s.text(2050, 366, 60, DIM, t.as_str());
        for b in &buttons[..n] {
            match b.id {
                B_LANG => button(s, b, CHIP, tr(lg, "Deutsch", "English"), INK, 56),
                B_SIZE => button(s, b, CHIP_ON, if b.arg < 0 { " -" } else { " +" }, INK, 80),
                B_MODEL => {
                    let m = b.arg as u8;
                    let rank = self.my_order.iter().position(|o| *o == m).unwrap_or(7);
                    let on = rank < usize::from(size);
                    s.rect(b.x, b.y, b.w, b.h, if on { CHIP_ON } else { CHIP }, 18, 0);
                    if on {
                        s.rect(b.x, b.y, b.w, b.h, ACCENT, 18, 6);
                        let mut t = Text::new();
                        t.num(rank as i64 + 1);
                        s.text(b.x + b.w - 70, b.y + 16, 64, ACCENT, t.as_str());
                    }
                    machine(s, m, b.x + 120, b.y + 215, 170, team_colour(self.me), 1);
                    let ink = if on { INK } else { DIM };
                    s.text(b.x + 260, b.y + 50, 76, ink, MODEL_NAME[usize::from(m)]);
                }
                B_READY => button(s, b, rgb(0x2f, 0x8f, 0x4a), ready, INK, 90),
                _ => {}
            }
        }
        if self.me == NONE {
            s.text(
                50,
                600,
                70,
                DIM,
                tr(
                    lg,
                    "The players are choosing their teams ...",
                    "Die Spieler stellen ihre Teams auf ...",
                ),
            );
            return;
        }
        if self.sent_ready {
            s.text(
                50,
                600,
                70,
                DIM,
                tr(
                    lg,
                    "Waiting for the others ...",
                    "Warte auf die anderen ...",
                ),
            );
            return;
        }
        let mut t = Text::new();
        t.push(player).num(i64::from(self.me) + 1).push(tr(
            lg,
            ", choose your skins. Press one to put it first.",
            ", wähle deine Skins. Ein Klick holt den Skin nach vorn.",
        ));
        s.text(50, 500, 50, team_colour(self.me), t.as_str());
        s.text(
            50,
            1195,
            50,
            INK,
            tr(
                lg,
                "Every machine uses the same team arsenal.",
                "Jede Maschine nutzt dasselbe Teamarsenal.",
            ),
        );
        s.text(
            50,
            1790,
            48,
            DIM,
            tr(
                lg,
                "In the match: A/D or the arrows walk, W jumps, drag in the arena to aim, Space fires.",
                "Im Spiel: A/D oder Pfeiltasten laufen, W springt, in der Arena ziehen zielt, Leertaste feuert.",
            ),
        );
        s.text(
            50,
            1860,
            48,
            DIM,
            tr(
                lg,
                "Each machine moves once a round. Use tools, then attack. 30 seconds a turn.",
                "Jede Maschine ist einmal je Runde dran. Erst Werkzeuge, dann Angriff. 30 Sekunden je Zug.",
            ),
        );
    }

    fn draw_arena(&mut self, host: &mut dyn Host) {
        let lg = self.lang;
        let cam = self.cam;
        let w = &self.world;
        let s = &mut self.shapes;
        let u = cam.len(U).max(8);
        // Far scrap, for depth.
        s.circle(700, 500, 420, rgb(0x1c, 0x23, 0x35), 0);
        s.circle(2900, 900, 620, rgb(0x1b, 0x21, 0x32), 0);
        s.circle(1900, 300, 260, rgb(0x1d, 0x25, 0x38), 0);

        // The winds of the arena.
        for e in &w.env {
            if e.kind == 0 {
                continue;
            }
            let (a, b) = (cam.tv(e.x0, e.y0), cam.tv(e.x1, e.y1));
            s.rect(
                a.0,
                a.1,
                b.0 - a.0,
                b.1 - a.1,
                alpha(rgb(0x6a, 0xd0, 0xe8), 26),
                0,
                0,
            );
            let (mx, my) = ((a.0 + b.0) / 2, (a.1 + b.1) / 2);
            let drift = ((self.clock / 40) % 60) as i32;
            for k in -1..=1 {
                let col = alpha(rgb(0x9a, 0xe4, 0xf4), 90);
                match e.kind {
                    E_UPDRAFT => {
                        let y = my + k * (b.1 - a.1) / 4 - drift;
                        s.polygon(&[(mx - 40, y + 30), (mx, y - 30), (mx + 40, y + 30)], col);
                    }
                    kind => {
                        let d = if kind == E_RIGHT { 1 } else { -1 };
                        let x = mx + k * (b.0 - a.0) / 4 + d * drift;
                        s.polygon(
                            &[
                                (x - d * 30, my - 40),
                                (x + d * 30, my),
                                (x - d * 30, my + 40),
                            ],
                            col,
                        );
                    }
                }
            }
        }

        // The ground, column by column, a rectangle for each stretch of one kind.
        let (wx0, wy0) = cam.world(0, 0);
        let (wx1, wy1) = cam.world(VIEW_W, HUD_Y);
        let step: i32 = if cam.s < 1280 { 2 } else { 1 };
        let cx0 = ((wx0 >> 14) - 1).max(0) / step * step;
        let cx1 = ((wx1 >> 14) + 1).min(w.w - 1);
        let cy0 = ((wy0 >> 14) - 1).max(0) / step * step;
        let cy1 = ((wy1 >> 14) + 1).min(w.h - 1);
        // The loop below looks at every cell in view and has a call's
        // fuel to do it: it goes by a number for each kind of cell, looked
        // up once, and never looks at the rows above the highest ground.
        let mut kinds = [0u8; 256];
        let mut colours = [(0u32, 0u32); 8];
        for (c, kind) in kinds.iter_mut().enumerate() {
            let col = paint(w, c as u8);
            *kind = match colours.iter().position(|k| *k == col) {
                Some(k) => k as u8,
                None => 0,
            };
            if col.0 != 0 && *kind == 0 {
                // The first of this colour: it takes the next free place.
                if let Some(free) = colours.iter().skip(1).position(|k| k.0 == 0) {
                    colours[free + 1] = col;
                    *kind = free as u8 + 1;
                }
            }
        }
        let cy0 = cy0.max(w.top / step * step);
        let high = (cam.len(CELL) * step).max(2);
        let mut runs = [Run::default(); 40];
        let mut cx = cx0;
        while cx <= cx1 {
            // Where the next column is of the same kind all along a
            // stretch, the stretch is drawn over it too: edges that meet
            // inside a pixel would show as a line.
            let rows = (
                cy0.max(0) as usize,
                (cy1 + 1).max(0) as usize,
                step as usize,
            );
            let n = column(w.column(cx), w.column(cx + step), &kinds, rows, &mut runs);
            let x0 = cam.tv(cx * CELL, 0).0;
            let x1 = cam.tv((cx + step) * CELL, 0).0;
            let x2 = cam.tv((cx + 2 * step) * CELL, 0).0;
            for run in &runs[..n] {
                let (colour, light) = colours[usize::from(run.kind & 7)];
                let y0 = cam.tv(0, i32::from(run.from) * CELL).1;
                let y1 = cam.tv(0, i32::from(run.to) * CELL).1;
                // (Else half a cell more: at an edge that is a pixel.)
                let wide = if run.same {
                    x2 - x0
                } else {
                    x1 - x0 + (x1 - x0) / 2 + 1
                };
                s.rect(x0, y0, wide, y1 - y0, colour, 0, 0);
                if run.top && light != colour {
                    s.rect(x0, y0, wide, high, light, 0, 0);
                }
            }
            flush(s, host);
            cx += step;
        }

        // Marked supports and where what they hold would come down, for
        // the team that marked them.
        for st in &w.structs {
            if !st.on || st.kind != S_SUPPORT {
                continue;
            }
            let a = cam.tv(i32::from(st.x) * CELL, i32::from(st.y) * CELL);
            let b = cam.tv(i32::from(st.x + st.w) * CELL, i32::from(st.y + st.h) * CELL);
            // Hazard stripes say what is brittle.
            let mut y = a.1;
            while y < b.1 {
                s.rect(a.0, y, b.0 - a.0, ((b.1 - y).min(u / 6)).max(1), DARK, 0, 0);
                y += (u / 3).max(2);
            }
            if st.mark != 0
                && st.mark_until >= w.round
                && (self.me == NONE || st.mark == self.me + 1)
            {
                s.rect(
                    a.0 - 6,
                    a.1 - 6,
                    b.0 - a.0 + 12,
                    b.1 - a.1 + 12,
                    ACCENT,
                    6,
                    5,
                );
                if let Some(g) = w.segs.get(usize::from(st.seg)).filter(|g| g.state == 1) {
                    let v = LOOSE + st.seg;
                    let mut drop = w.h;
                    let mut x = i32::from(g.x0);
                    while x <= i32::from(g.x1) {
                        for d in 1..w.h {
                            let c = w.cell(x, i32::from(g.y1) + d);
                            if (c != EMPTY && c != v) || i32::from(g.y1) + d >= w.h {
                                drop = drop.min(d - 1);
                                break;
                            }
                        }
                        x += 2;
                    }
                    let a = cam.tv(i32::from(g.x0) * CELL, (i32::from(g.y0) + drop) * CELL);
                    let b = cam.tv(
                        (i32::from(g.x1) + 1) * CELL,
                        (i32::from(g.y1) + 1 + drop) * CELL,
                    );
                    s.rect(a.0, a.1, b.0 - a.0, b.1 - a.1, alpha(ACCENT, 70), 0, 0);
                    s.rect(a.0, a.1, b.0 - a.0, b.1 - a.1, ACCENT, 0, 4);
                }
            }
        }

        // The line below which a machine is out, and where it will be next round.
        let line = cam.tv(0, w.death_y).1;
        if line < HUD_Y {
            s.rect(
                0,
                line,
                VIEW_W,
                HUD_Y - line,
                alpha(rgb(0xff, 0x5a, 0x2a), 70),
                0,
                0,
            );
            s.rect(0, line, VIEW_W, 6, rgb(0xff, 0x7a, 0x3a), 0, 0);
        }
        if w.round + 1 >= w.rise_from() && w.phase == PLAY {
            let next = cam.tv(0, w.death_y - U).1;
            let mut x = 0;
            while x < VIEW_W {
                s.rect(x, next, 60, 4, alpha(rgb(0xff, 0x7a, 0x3a), 170), 0, 0);
                x += 120;
            }
            s.text(
                20,
                next - 44,
                32,
                rgb(0xff, 0x9a, 0x6a),
                tr(
                    lg,
                    "the line next round",
                    "Absturzgrenze der nächsten Runde",
                ),
            );
        }
        flush(s, host);

        // Crates on their pedestals, and where the next ones come.
        let (next_round, next_at) = w.next_wave();
        for (k, coming) in next_at.iter().enumerate().take(usize::from(w.nped)) {
            let (px, py) = w.peds[k];
            let at = cam.tv(i32::from(px) * CELL, i32::from(py) * CELL);
            if w.crates[k].on {
                let side = u * 3 / 4;
                s.rect(
                    at.0 - side / 2,
                    at.1 - side,
                    side,
                    side,
                    rgb(0xb0, 0x7a, 0x3a),
                    6,
                    0,
                );
                s.rect(
                    at.0 - side / 2,
                    at.1 - side,
                    side,
                    side,
                    rgb(0x5a, 0x3a, 0x1a),
                    6,
                    4,
                );
                s.text(
                    at.0 - side / 6,
                    at.1 - side + side / 10,
                    side * 6 / 10,
                    INK,
                    "?",
                );
            } else if *coming && w.phase == PLAY {
                let mut t = Text::new();
                t.push(tr(lg, "crate: round ", "Kiste: Runde "))
                    .num(i64::from(next_round));
                s.text(
                    at.0 - u,
                    at.1 - u * 7 / 10,
                    (u * 3 / 10).max(24),
                    DIM,
                    t.as_str(),
                );
            }
        }
        for d in &w.depots {
            if d.on {
                let at = cam.tv(d.x, d.y + CELL);
                s.polygon(
                    &[
                        (at.0 - u / 3, at.1),
                        (at.0 - u / 6, at.1 - u / 3),
                        (at.0 + u / 5, at.1 - u / 4),
                        (at.0 + u / 3, at.1),
                    ],
                    METAL,
                );
                s.circle(at.0, at.1 - u / 5, (u / 10).max(2), ACCENT, 0);
            }
        }
        for z in &w.zones {
            let at = cam.tv(z.x, z.y);
            match z.kind {
                Z_RESIN => {
                    let half = cam.len(U * 3 / 2);
                    s.rect(
                        at.0 - half,
                        at.1 - half,
                        2 * half,
                        2 * half,
                        alpha(rgb(0xe8, 0xa0, 0x20), 70),
                        20,
                        0,
                    );
                    s.rect(
                        at.0 - half,
                        at.1 - half,
                        2 * half,
                        2 * half,
                        alpha(rgb(0xe8, 0xa0, 0x20), 200),
                        20,
                        4,
                    );
                }
                Z_FOG => {
                    let r = cam.len(3 * U);
                    s.circle(at.0, at.1, r, alpha(rgb(0xb8, 0xc0, 0xd0), 90), 0);
                    s.circle(
                        at.0 - r / 3,
                        at.1 + r / 5,
                        r * 2 / 3,
                        alpha(rgb(0xb8, 0xc0, 0xd0), 70),
                        0,
                    );
                    s.circle(
                        at.0 + r / 3,
                        at.1 - r / 6,
                        r * 2 / 3,
                        alpha(rgb(0xb8, 0xc0, 0xd0), 70),
                        0,
                    );
                }
                Z_MINE => {
                    s.rect(
                        at.0 - u / 4,
                        at.1 - u / 10,
                        u / 2,
                        u / 5,
                        team_colour(z.team),
                        4,
                        0,
                    );
                    s.circle(at.0, at.1 - u / 8, (u / 12).max(3), BAD, 0);
                }
                Z_BUOY => {
                    s.line(at.0, at.1, at.0, at.1 - u / 2, (u / 12).max(2), METAL);
                    s.circle(at.0, at.1 - u / 2, (u / 6).max(3), team_colour(z.team), 0);
                    s.circle(
                        at.0,
                        at.1,
                        cam.len(5 * U),
                        alpha(team_colour(z.team), 70),
                        3,
                    );
                }
                _ => {}
            }
        }
        flush(s, host);

        // The machines.
        let chosen = if w.cur != NONE { w.cur } else { self.sel };
        for i in 0..w.nf {
            let Some(f) = w.fighter(i) else { continue };
            let at = cam.tv(f.x, f.y);
            let colour = team_colour(f.team);
            machine(
                s,
                f.model,
                at.0,
                at.1,
                u,
                if f.acted { alpha(colour, 150) } else { colour },
                i32::from(f.facing),
            );
            if f.sail {
                s.polygon(
                    &[
                        (at.0 - u / 2, at.1 - u * 3 / 2),
                        (at.0, at.1 - u * 2),
                        (at.0 + u / 2, at.1 - u * 3 / 2),
                    ],
                    colour,
                );
            }
            if f.brace {
                s.rect(
                    at.0 - u * 6 / 10,
                    at.1 - u * 12 / 10,
                    u * 12 / 10,
                    u * 12 / 10,
                    METAL,
                    8,
                    4,
                );
            }
            if f.shield > 0 {
                s.circle(
                    at.0,
                    at.1 - u * 6 / 10,
                    u * 8 / 10,
                    alpha(rgb(0x7a, 0xc8, 0xff), 200),
                    4,
                );
            }
            // Its strength, above it.
            let top = at.1 - u * 13 / 10;
            let wide = u * 9 / 10;
            s.rect(at.0 - wide / 2, top - 14, wide, 12, DARK, 3, 0);
            s.rect(
                at.0 - wide / 2,
                top - 14,
                wide * i32::from(f.hp) / 100,
                12,
                colour,
                3,
                0,
            );
            let mut t = Text::new();
            t.num(i64::from(f.hp));
            s.text(at.0 - wide / 2, top - 70, 44, INK, t.as_str());
            if i == chosen && f.team == w.team && w.phase == PLAY {
                let hop = ((self.clock / 60) % 10) as i32;
                let y = top - 70 - hop * 2;
                s.polygon(
                    &[(at.0 - 22, y - 30), (at.0 + 22, y - 30), (at.0, y)],
                    ACCENT,
                );
                s.text(
                    at.0 + 34,
                    y - 44,
                    32,
                    ACCENT,
                    MODEL_NAME[usize::from(f.model) % MODELS],
                );
            }
        }
        for p in &w.projs {
            if !p.on {
                continue;
            }
            let at = cam.tv(p.x, p.y);
            let r = if p.kind == P_RIVET {
                (u / 15).max(3)
            } else {
                (u / 6).max(4)
            };
            if p.kind == P_DRONE {
                let (x, y) = at;
                s.line(x - 3 * r, y - r, x + 3 * r, y - r, 5, METAL);
                s.rect(x - 2 * r, y - r, 4 * r, 2 * r, METAL, 6, 0);
                s.circle(x, y, (r / 2).max(3), GOOD, 0);
                if p.waiting_for_heading() {
                    s.circle(x, y, 4 * r, GOOD, 5);
                }
                continue;
            }
            let col = match p.kind {
                P_WIND => rgb(0x9a, 0xe4, 0xf4),
                P_DRILL => METAL,
                P_IMPULSE => rgb(0xc8, 0x8a, 0xff),
                P_MAGNET => rgb(0xf0, 0x5a, 0x4a),
                P_RESIN => rgb(0xe8, 0xa0, 0x20),
                P_FOG => rgb(0xb8, 0xc0, 0xd0),
                P_BUOY => GOOD,
                P_BANANA | P_BANANA_CHARGE | P_BANANA_SHARD => rgb(0xff, 0xd4, 0x45),
                P_RELIC => rgb(0xd0, 0x9b, 0xf2),
                P_ROCKET => rgb(0xff, 0x8c, 0x38),
                P_RIVET => INK,
                P_TIMER => rgb(0xff, 0x60, 0x55),
                P_MINE => rgb(0xb7, 0x76, 0x49),
                P_AIR_CHARGE => rgb(0xff, 0xb0, 0x58),
                _ => rgb(0x30, 0x34, 0x3c),
            };
            s.circle(at.0, at.1, r + 3, INK, 0);
            s.circle(at.0, at.1, r, col, 0);
            if p.kind == P_AIR_CHARGE {
                s.line(at.0, at.1 - 4 * r, at.0, at.1 - r, 6, alpha(col, 150));
            }
            if p.kind == P_BANANA {
                s.circle(at.0 - r, at.1 - r / 2, r * 2 / 3, col, 0);
                s.circle(at.0 + r, at.1 - r / 2, r * 2 / 3, col, 0);
            }
            if matches!(p.kind, P_RELIC | P_TIMER) {
                let mut count = Text::new();
                let fuse = if p.kind == P_RELIC {
                    RELIC_FUSE
                } else {
                    TIMER_FUSE
                };
                let ms = i64::from(fuse.saturating_sub(p.age)) * 16;
                count.num((ms + 999).div_euclid(1000).min(3));
                s.circle(at.0, at.1, r * 2, col, 5);
                s.text(at.0 + r * 2, at.1 - r * 2, 42, INK, count.as_str());
            }
        }
        for f in &w.fx {
            let at = cam.tv(f.x, f.y);
            let age = i32::from(f.age);
            let fade = (255 - age * 4).clamp(0, 255) as u8;
            match f.kind {
                FX_BLAST if age < 24 => {
                    let r = cam.len(f.a) * (age + 6) / 30;
                    s.circle(
                        at.0,
                        at.1,
                        r,
                        alpha(rgb(0xff, 0xd0, 0x70), (200 - age * 8).clamp(0, 255) as u8),
                        0,
                    );
                    s.circle(
                        at.0,
                        at.1,
                        r,
                        alpha(rgb(0xff, 0x8a, 0x30), (255 - age * 10).clamp(0, 255) as u8),
                        8,
                    );
                }
                FX_RING if age < 30 => {
                    let r = cam.len(f.a) * (age + 4) / 34;
                    let col = if f.b == 0 {
                        rgb(0xc8, 0x8a, 0xff)
                    } else {
                        ACCENT
                    };
                    s.circle(
                        at.0,
                        at.1,
                        r,
                        alpha(col, (255 - age * 8).clamp(0, 255) as u8),
                        8,
                    );
                }
                FX_DAMAGE | FX_HEAL => {
                    let mut t = Text::new();
                    t.push(if f.kind == FX_HEAL { "+" } else { "-" })
                        .num(i64::from(f.a));
                    let col = if f.kind == FX_HEAL { GOOD } else { BAD };
                    s.text(
                        at.0 + 30,
                        at.1 - 60 - age * 2,
                        46,
                        alpha(col, fade),
                        t.as_str(),
                    );
                }
                FX_LINE if age < 30 => {
                    let b = cam.tv(f.a, f.b);
                    s.line(
                        at.0,
                        at.1,
                        b.0,
                        b.1,
                        8,
                        alpha(rgb(0xa8, 0xe8, 0xff), (255 - age * 8).clamp(0, 255) as u8),
                    );
                }
                FX_PICK => {
                    let mut t = Text::new();
                    t.push("+ ").push(ITEM_NAME[(f.a as usize) % ITEMS]);
                    s.text(
                        at.0 - 80,
                        at.1 - 40 - age * 2,
                        42,
                        alpha(ACCENT, fade),
                        t.as_str(),
                    );
                }
                FX_OUT if age < 50 => {
                    s.line(
                        at.0 - 30,
                        at.1 - 30,
                        at.0 + 30,
                        at.1 + 30,
                        10,
                        alpha(BAD, fade),
                    );
                    s.line(
                        at.0 + 30,
                        at.1 - 30,
                        at.0 - 30,
                        at.1 + 30,
                        10,
                        alpha(BAD, fade),
                    );
                }
                _ => {}
            }
        }
        flush(s, host);
    }

    /// What the player whose turn it is sees of the action picked: where
    /// a shot would fly, where something would land or lie.
    fn draw_aim(&mut self) {
        if !self.my_turn() {
            return;
        }
        let fi = self.chosen();
        let cam = self.cam;
        let w = &self.world;
        if let Some(p) = w.drone_waiting() {
            let from = cam.tv(p.x, p.y);
            let (cos, sin) = crate::fixed::cos_sin((self.angle as u32) << 16);
            let reach = i64::from(cam.len(3 * U));
            let x = from.0 + (reach * cos / crate::fixed::ONE) as i32;
            let y = from.1 - (reach * sin / crate::fixed::ONE) as i32;
            self.shapes.line(from.0, from.1, x, y, 7, GOOD);
            self.shapes.circle(x, y, 16, GOOD, 4);
            return;
        }
        let Some(f) = w.fighter(fi) else { return };
        if !w.can(fi, self.act) {
            return;
        }
        let s = &mut self.shapes;
        let u = cam.len(U).max(8);
        let (sx, sy) = World::middle(f);
        let from = cam.tv(sx, sy);
        if self.act == ACT_ITEM + SCHROTTREGEN {
            for x in w.air_columns(self.tx) {
                let x = cam.tv(x, 0).0;
                for y in (16..HUD_Y - 36).step_by(56) {
                    s.line(x, y, x, y + 24, 5, alpha(ACCENT, 150));
                }
            }
            return;
        }
        let target = cam.tv(self.tx, self.ty);
        let ghost = |s: &mut Shapes, x: i32, y: i32, col: u32| {
            let a = cam.tv(x - HW, y - BH);
            let b = cam.tv(x + HW, y);
            s.rect(a.0, a.1, b.0 - a.0, b.1 - a.1, alpha(col, 90), 8, 0);
            s.rect(a.0, a.1, b.0 - a.0, b.1 - a.1, col, 8, 4);
        };
        let cross = |s: &mut Shapes, at: (i32, i32)| {
            s.line(at.0 - 24, at.1 - 24, at.0 + 24, at.1 + 24, 8, BAD);
            s.line(at.0 + 24, at.1 - 24, at.0 - 24, at.1 + 24, 8, BAD);
        };
        let cells = |s: &mut Shapes, x0: i32, y0: i32, wide: i32, high: i32| {
            let a = cam.tv(x0 * CELL, y0 * CELL);
            let b = cam.tv((x0 + wide) * CELL, (y0 + high) * CELL);
            s.rect(a.0, a.1, b.0 - a.0, b.1 - a.1, alpha(GOOD, 90), 4, 0);
            s.rect(a.0, a.1, b.0 - a.0, b.1 - a.1, GOOD, 4, 4);
        };
        let ring = |s: &mut Shapes, i: u8, col: u32| {
            if let Some(o) = w.fighter(i) {
                let at = cam.tv(o.x, o.y - BH / 2);
                s.circle(at.0, at.1, u * 8 / 10, col, 6);
            }
        };
        let kind = match self.act {
            ACT_SHOT => P_GRENADE,
            a if skill_of(a) == Some(LOTSE) => P_WIND,
            a if a >= ACT_ITEM => match a - ACT_ITEM {
                BOHR => P_DRILL,
                IMPULS => P_IMPULSE,
                MAGNET => P_MAGNET,
                SPLITTER => P_SPLITTER,
                BANANA => P_BANANA,
                RELIC => P_RELIC,
                RAKETE => P_ROCKET,
                NIETENSCHROT => P_RIVET,
                ZEITZUENDER => P_TIMER,
                ROSTMINE => P_MINE,
                DROHNE => P_DRONE,
                HARZ => P_RESIN,
                NEBEL => P_FOG,
                BOJE => P_BUOY,
                _ => 0,
            },
            _ => 0,
        };
        match aim_of(self.act) {
            AIM_BALLISTIC => {
                let mut path = [(0i32, 0i32); 78];
                let steps = w.preview_steps(fi).min(path.len());
                let power = if kind == P_DRONE {
                    self.power.max(400)
                } else {
                    self.power
                };
                let steps = if kind == P_DRONE {
                    steps.min(24)
                } else {
                    steps
                };
                let n = w.preview(fi, kind, self.angle, power, &mut path[..steps]);
                for (k, at) in path[..n].iter().enumerate() {
                    if k % 2 == 1 {
                        let at = cam.tv(at.0, at.1);
                        s.circle(at.0, at.1, (u / 12).max(4), alpha(INK, 220), 0);
                    }
                }
                // How hard: a bar along the way it is aimed.
                let (c, sn) = crate::fixed::cos_sin((self.angle as u32) << 16);
                let reach = i64::from(u) * i64::from(self.power) / 400;
                let to = (
                    from.0 + (reach * c / crate::fixed::ONE) as i32,
                    from.1 - (reach * sn / crate::fixed::ONE) as i32,
                );
                s.line(from.0, from.1, to.0, to.1, 5, alpha(ACCENT, 150));
            }
            AIM_LINE => {
                if skill_of(self.act) == Some(MULL) {
                    match w.tunnel(fi, self.angle) {
                        Some((x, y)) => {
                            let to = cam.tv(x, y - BH / 2);
                            s.line(
                                from.0,
                                from.1,
                                to.0,
                                to.1,
                                cam.len(BH).max(4),
                                alpha(GOOD, 60),
                            );
                            ghost(s, x, y, GOOD);
                        }
                        None => cross(s, target),
                    }
                } else {
                    let (x, y, hit) = w.arc(fi, self.angle);
                    let to = cam.tv(x, y);
                    s.line(from.0, from.1, to.0, to.1, 6, rgb(0xa8, 0xe8, 0xff));
                    ring(s, hit, BAD);
                }
            }
            AIM_PLACE => {
                let ok = if let Some(skill) = skill_of(self.act) {
                    match skill {
                        KLINK => w.hook(fi, self.tx, self.ty).map(|(hx, hy, x, y)| {
                            let to = cam.tv(hx, hy);
                            s.line(from.0, from.1, to.0, to.1, 5, GOOD);
                            ghost(s, x, y, GOOD);
                        }),
                        _ => w
                            .bridge(fi, self.tx, self.ty)
                            .map(|(x0, cy, len)| cells(s, x0, cy, len, 2)),
                    }
                } else {
                    match self.act - ACT_ITEM {
                        SCHAUM => w
                            .foam(fi, self.tx, self.ty)
                            .map(|(x0, y0)| cells(s, x0, y0, 24, 16)),
                        REPARATUR => w
                            .ally(fi, self.tx, self.ty, 6 * U, true)
                            .filter(|o| w.fighter(*o).is_some_and(|o| o.hp < 100))
                            .map(|o| ring(s, o, GOOD)),
                        WINDE => w.ally(fi, self.tx, self.ty, 0, false).and_then(|o| {
                            w.winch(fi, o).map(|(x, y)| {
                                ring(s, o, GOOD);
                                ghost(s, x, y, GOOD);
                            })
                        }),
                        _ => w
                            .ally(fi, self.tx, self.ty, 0, true)
                            .map(|o| ring(s, o, GOOD)),
                    }
                };
                if ok.is_none() {
                    cross(s, target);
                }
            }
            _ => match skill_of(self.act) {
                Some(PULS) => s.circle(
                    from.0,
                    from.1,
                    cam.len(3 * U),
                    alpha(rgb(0xc8, 0x8a, 0xff), 200),
                    5,
                ),
                Some(SAMMLER) => {
                    if let Some(d) = w.depot_near(fi).and_then(|k| w.depots.get(k)) {
                        let at = cam.tv(d.x, d.y);
                        s.circle(at.0, at.1, u / 2, GOOD, 6);
                    }
                }
                Some(ECHO) => {
                    for k in w.listen(fi) {
                        if let Some(st) = w.structs.get(usize::from(k)) {
                            let a = cam.tv(i32::from(st.x) * CELL, i32::from(st.y) * CELL);
                            let b = cam
                                .tv(i32::from(st.x + st.w) * CELL, i32::from(st.y + st.h) * CELL);
                            s.rect(a.0 - 8, a.1 - 8, b.0 - a.0 + 16, b.1 - a.1 + 16, GOOD, 6, 5);
                        }
                    }
                }
                _ => {}
            },
        }
    }

    fn draw_bars(&mut self) {
        let lg = self.lang;
        let mut buttons = [Btn::default(); MAX_BTN];
        let n = self.layout(&mut buttons);
        let mine = self.my_turn();
        let fi = self.chosen();
        let left = self.time_left();
        let grenade = tr(lg, "Grenade", "Granate");
        let hint = self.act_hint();
        let w = &self.world;
        let s = &mut self.shapes;
        let outcome = |t: &mut Text| {
            if w.outcome == DRAW {
                t.push(tr(lg, "A draw", "Unentschieden"));
            } else {
                t.push(tr(lg, "Player ", "Spieler "))
                    .num(i64::from(w.outcome) + 1)
                    .push(tr(lg, " wins", " gewinnt"));
            }
        };

        // Along the top: the round, whose turn, the wind, the teams.
        s.rect(0, 0, VIEW_W, 120, alpha(PANEL, 220), 0, 0);
        let mut t = Text::new();
        t.push(tr(lg, "Round ", "Runde ")).num(i64::from(w.round));
        s.text(30, 26, 56, INK, t.as_str());
        s.text(330, 34, 44, DIM, ARENA_NAME[usize::from(w.arena) % 3]);
        if w.phase == PLAY {
            let mut t = Text::new();
            t.push(tr(lg, "Player ", "Spieler "))
                .num(i64::from(w.team) + 1);
            if w.team == self.me {
                t.push(tr(lg, " (you)", " (du)"));
            }
            s.circle(720, 60, 26, team_colour(w.team), 0);
            s.text(762, 26, 56, team_colour(w.team), t.as_str());
            if !w.busy() {
                let mut t = Text::new();
                t.num((left.max(0) + 999) / 1000).push(" s");
                s.text(
                    1250,
                    26,
                    56,
                    if left < 5000 { BAD } else { INK },
                    t.as_str(),
                );
            }
        }
        let mut t = Text::new();
        t.push("Wind ").num(i64::from(w.wind.unsigned_abs()));
        s.text(1440, 26, 56, INK, t.as_str());
        if w.wind != 0 {
            let d = i32::from(w.wind.signum());
            let long = 20 + i32::from(w.wind.unsigned_abs()) * 12;
            let x = if d > 0 { 1690 } else { 1690 + long + 40 };
            s.rect(
                if d > 0 { x } else { x - long },
                50,
                long,
                20,
                rgb(0x9a, 0xe4, 0xf4),
                0,
                0,
            );
            let tip = x + d * long;
            s.polygon(
                &[(tip, 26), (tip + d * 40, 60), (tip, 94)],
                rgb(0x9a, 0xe4, 0xf4),
            );
        }
        let wide = (1500 / i32::from(w.teams.max(1))).min(260);
        for team in 0..w.teams {
            let x = 3470 - i32::from(w.teams - team) * wide;
            let col = if w.alive_in(team) > 0 {
                team_colour(team)
            } else {
                DIM
            };
            s.circle(x + 22, 60, 20, col, 0);
            let mut t = Text::new();
            t.num(i64::from(w.alive_in(team)))
                .push("/")
                .num(i64::from(w.strength(team)));
            s.text(
                x + 52,
                34,
                44,
                if team == w.team { INK } else { DIM },
                t.as_str(),
            );
        }

        // Along the bottom: the team, what it can do, and the keys as buttons.
        s.rect(0, HUD_Y, VIEW_W, VIEW_H - HUD_Y, PANEL, 0, 0);
        for b in &buttons[..n] {
            match b.id {
                B_FIGHTER => {
                    let i = b.arg as u8;
                    let Some(f) = w.fighter(i) else { continue };
                    let on = i == fi;
                    s.rect(b.x, b.y, b.w, b.h, if on { CHIP_ON } else { CHIP }, 14, 0);
                    if on {
                        s.rect(b.x, b.y, b.w, b.h, ACCENT, 14, 5);
                    }
                    let ink = if f.acted { DIM } else { INK };
                    let mut t = Text::new();
                    t.num(i64::from(i % w.size.max(1)) + 1)
                        .push(" ")
                        .push(MODEL_NAME[usize::from(f.model) % MODELS]);
                    s.text(b.x + 16, b.y + 8, 52, ink, t.as_str());
                    let mut t = Text::new();
                    t.num(i64::from(f.hp));
                    s.text(b.x + 16, b.y + 76, 44, team_colour(f.team), t.as_str());
                    s.rect(
                        b.x + 110,
                        b.y + 96,
                        (b.w - 130) * i32::from(f.hp) / 100,
                        16,
                        team_colour(f.team),
                        5,
                        0,
                    );
                }
                B_ARSENAL => {
                    let tools = b.arg == 1;
                    let label = if tools {
                        tr(lg, "Tools", "Werkzeuge")
                    } else {
                        tr(lg, "Weapons", "Waffen")
                    };
                    let selected = self.tools_page == tools;
                    button(
                        s,
                        b,
                        if selected { CHIP_ON } else { CHIP },
                        label,
                        if selected { ACCENT } else { INK },
                        44,
                    );
                }
                B_ACT => {
                    let a = b.arg as u8;
                    let can = w.can(fi, a);
                    let on = a == self.act && mine;
                    s.rect(b.x, b.y, b.w, b.h, if on { CHIP_ON } else { CHIP }, 14, 0);
                    if on {
                        s.rect(b.x, b.y, b.w, b.h, ACCENT, 14, 5);
                    }
                    let mut t = Text::new();
                    match a {
                        ACT_SHOT => {
                            t.push(grenade);
                        }
                        _ => {
                            let item = usize::from(a - ACT_ITEM) % ITEMS;
                            let count = w.inv.get(usize::from(w.team)).map_or(0, |t| t[item]);
                            t.push(ITEM_NAME[item]).push(" ").num(i64::from(count));
                        }
                    }
                    let font = (500 / t.as_str().chars().count().max(1) as i32).clamp(23, 40);
                    s.text(
                        b.x + 10,
                        b.y + 26,
                        font,
                        if can { INK } else { DIM },
                        t.as_str(),
                    );
                }
                B_LEFT => button(s, b, CHIP, " <", INK, 76),
                B_RIGHT => button(s, b, CHIP, " >", INK, 76),
                B_JUMP => button(
                    s,
                    b,
                    CHIP,
                    ["<^", " ^", "^>"][(b.arg + 1).clamp(0, 2) as usize],
                    INK,
                    70,
                ),
                B_ZOOM => button(
                    s,
                    b,
                    if self.overview { CHIP_ON } else { CHIP },
                    "Zoom",
                    INK,
                    50,
                ),
                B_LANG => button(s, b, CHIP, tr(lg, "DE", "EN"), INK, 50),
                B_END => button(
                    s,
                    b,
                    CHIP,
                    if w.drone_waiting().is_some() {
                        tr(lg, "Detonate", "Sprengen")
                    } else {
                        tr(lg, "End turn", "Zug Ende")
                    },
                    if mine { INK } else { DIM },
                    54,
                ),
                B_FIRE => button(
                    s,
                    b,
                    if mine { rgb(0xb8, 0x3a, 0x2a) } else { CHIP },
                    if w.drone_waiting().is_some() {
                        tr(lg, "Steer", "Lenken")
                    } else {
                        tr(lg, "Fire", "Feuer")
                    },
                    if mine { INK } else { DIM },
                    72,
                ),
                _ => {}
            }
        }
        // The line at the very bottom: what the picked action does, or how it ended.
        let mut t = Text::new();
        let mut ink = DIM;
        if self.stopped != 0 {
            t.push(tr(lg, "The game was stopped", "Das Spiel wurde angehalten"));
            ink = BAD;
        } else if w.phase == OVER {
            ink = ACCENT;
            outcome(&mut t);
        } else if mine {
            if w.drone_waiting().is_some() {
                ink = INK;
                t.push(tr(
                    lg,
                    "Aim from the drone. Space steers, P detonates.",
                    "Von der Drohne aus zielen. Leertaste lenkt, P sprengt.",
                ));
            } else if w.fighter(fi).is_some() {
                ink = INK;
                if w.slowed {
                    t.push(tr(lg, "Slowed  |  ", "Gebremst  |  "));
                }
                t.push(hint);
            }
        } else if w.phase == PLAY {
            t.push(tr(lg, "Waiting for player ", "Warte auf Spieler "))
                .num(i64::from(w.team) + 1);
        }
        s.text(24, 2082, 46, ink, t.as_str());
        if w.phase == OVER {
            let mut t = Text::new();
            outcome(&mut t);
            s.rect(1020, 640, 1800, 320, alpha(PANEL, 235), 30, 0);
            s.text(
                1140,
                720,
                130,
                if w.outcome == DRAW {
                    INK
                } else {
                    team_colour(w.outcome)
                },
                t.as_str(),
            );
        }
    }

    /// A line about the action picked.
    fn act_hint(&self) -> &'static str {
        let lg = self.lang;
        match self.act {
            ACT_SHOT => tr(
                lg,
                "Grenade: 30 damage within 2 U, 35 on a direct hit. Drag to aim, Space fires.",
                "Granate: 30 Schaden im Umkreis von 2 U, 35 bei direktem Treffer. Ziehen zielt, Leertaste feuert.",
            ),
            a => {
                let help = ITEM_HELP[usize::from(a - ACT_ITEM) % ITEMS];
                tr(lg, help.0, help.1)
            }
        }
    }
}
