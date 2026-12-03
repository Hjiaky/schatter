//! The three arenas, laid out in cells: floating islands of scrap around
//! steel that stays, with what is brittle, loose or marked on them. Each is
//! built for its left half and mirrored, so that neither side has the
//! better ground.

use crate::fixed::isqrt;
use crate::world::*;

fn rect(w: &mut World, x0: i32, y0: i32, x1: i32, y1: i32, v: u8) {
    let (y0, y1) = (y0.clamp(0, w.h) as usize, y1.clamp(0, w.h) as usize);
    if y1 <= y0 {
        return;
    }
    for x in x0.clamp(0, w.w)..x1.clamp(0, w.w) {
        if let Some(cells) = w
            .cells
            .get_mut(x as usize * MAXH + y0..x as usize * MAXH + y1)
        {
            cells.fill(v);
            if v != EMPTY {
                w.top = w.top.min(y0 as i32);
            }
        }
    }
}

/// A bump of -2 to 2 cells that changes slowly along `x`.
fn rough(x: i32, salt: i32) -> i32 {
    let knot = |k: i32| {
        let mut h = (k.wrapping_mul(0x9e37) ^ salt.wrapping_mul(0x85eb)) as u32;
        h ^= h >> 7;
        h = h.wrapping_mul(0x2c1b_3c6d);
        h ^= h >> 13;
        (h % 5) as i32 - 2
    };
    let (k, part) = (x.div_euclid(12), x.rem_euclid(12));
    (knot(k) * (12 - part) + knot(k + 1) * part) / 12
}

/// An island: a rough top at `top`, `half` cells either way of `cx`, and
/// a belly of `depth` cells under its middle, with a girder of steel in it.
fn island(w: &mut World, cx: i32, top: i32, half: i32, depth: i32, salt: i32) {
    for x in cx - half..=cx + half {
        let t = i64::from(x - cx) * 1024 / i64::from(half.max(1));
        let round = isqrt((1024 * 1024 - t * t).max(0) as u64) as i32;
        let y0 = top + rough(x, salt);
        let y1 = top + 3 + depth * round / 1024;
        rect(w, x, y0, x + 1, y1, SOFT);
    }
    rect(
        w,
        cx - half / 2,
        top + depth / 2,
        cx + half / 2,
        top + depth / 2 + 3,
        STEEL,
    );
}

/// A way of soft ground from one point to another, `thick` cells deep.
fn ramp(w: &mut World, x0: i32, y0: i32, x1: i32, y1: i32, thick: i32) {
    let n = (x1 - x0).abs().max(1);
    for k in 0..=n {
        let x = x0 + (x1 - x0) * k / n;
        let y = y0 + (y1 - y0) * k / n;
        for d in 0..thick {
            w.set(x, y + d, SOFT);
        }
    }
}

/// A mound of soft ground on the ground at (`cx`, `base`).
fn mound(w: &mut World, cx: i32, base: i32, half: i32, high: i32) {
    for x in cx - half..=cx + half {
        let t = i64::from(x - cx) * 1024 / i64::from(half.max(1));
        let round = isqrt((1024 * 1024 - t * t).max(0) as u64) as i32;
        for y in base - high * round / 1024..base + 2 {
            if w.cell(x, y) == EMPTY {
                w.set(x, y, SOFT);
            }
        }
    }
}

/// Copies the left half onto the right.
fn mirror(w: &mut World) {
    let wide = w.w.clamp(0, MAXW as i32) as usize;
    for x in 0..wide / 2 {
        let to = wide - 1 - x;
        w.cells.copy_within(x * MAXH..(x + 1) * MAXH, to * MAXH);
    }
}

fn pedestal(w: &mut World, cx: i32, top: i32) {
    rect(w, cx - 6, top, cx + 6, top + 4, STEEL);
    let k = usize::from(w.nped);
    if let Some(p) = w.peds.get_mut(k) {
        *p = (cx as i16, top as i16);
        w.nped += 1;
    }
}

fn spawn(w: &mut World, x: i32, from: i32) {
    let k = usize::from(w.nspawn);
    if let Some(s) = w.spawns.get_mut(k) {
        *s = (x as i16, from as i16);
        w.nspawn += 1;
    }
}

/// The places of the left half as given, and their mirrors after them in
/// reverse: the list reads the same from either end.
fn spawns(w: &mut World, left: &[(i32, i32)]) {
    for &(x, from) in left {
        spawn(w, x, from);
    }
    for &(x, from) in left.iter().rev() {
        spawn(w, w.w - 1 - x, from);
    }
}

fn support(w: &mut World, x: i32, y: i32, wide: i32, high: i32, seg: u8) {
    w.build(Structure {
        on: true,
        kind: S_SUPPORT,
        x: x as i16,
        y: y as i16,
        w: wide as i16,
        h: high as i16,
        hp: 40,
        until: 0,
        seg,
        mark: 0,
        mark_until: 0,
    });
}

fn walkway(w: &mut World, x: i32, y: i32, wide: i32) {
    w.build(Structure {
        on: true,
        kind: S_BRIDGE,
        x: x as i16,
        y: y as i16,
        w: wide as i16,
        h: 2,
        hp: 40,
        until: 0,
        seg: NONE,
        mark: 0,
        mark_until: 0,
    });
}

fn loose(w: &mut World, k: u8, x0: i32, y0: i32, x1: i32, y1: i32) {
    rect(w, x0, y0, x1, y1, LOOSE + k);
    if let Some(s) = w.segs.get_mut(usize::from(k)) {
        *s = Seg {
            state: 1,
            x0: x0 as i16,
            y0: y0 as i16,
            x1: (x1 - 1) as i16,
            y1: (y1 - 1) as i16,
            age: 0,
            depth: 0,
        };
    }
}

fn zone(w: &mut World, k: usize, kind: u8, x0: i32, y0: i32, x1: i32, y1: i32) {
    if let Some(e) = w.env.get_mut(k) {
        *e = Env {
            kind,
            x0: x0 * CELL,
            y0: y0 * CELL,
            x1: x1 * CELL,
            y1: y1 * CELL,
        };
    }
}

pub fn build(w: &mut World) {
    w.top = MAXH as i32;
    let salt = (w.rng >> 8) as i32 & 0xffff;
    match w.arena {
        ARENA_NIET => niet(w, salt),
        ARENA_KRAN => kran(w, salt),
        _ => schmelz(w, salt),
    }
}

/// Nietgarten: two low islands, one small one between them with the
/// crate, and a way to it from either side.
fn niet(w: &mut World, salt: i32) {
    w.w = 384;
    w.h = 216;
    island(w, 92, 136, 68, 34, salt);
    mound(w, 112, 136, 12, 9);
    rect(w, 62, 126, 65, 138, STEEL);
    rect(w, 44, 142, 60, 150, VEIN);
    ramp(w, 156, 136, 172, 127, 4);
    island(w, 192, 126, 22, 20, salt + 1);
    mirror(w);
    rect(w, 324, 142, 340, 150, VEIN + 1);
    pedestal(w, 192, 121);
    spawns(w, &[(40, 100), (58, 100), (84, 100), (132, 100)]);
}

/// Kranfriedhof: an island either side with a plateau and a crane's deck
/// above it, a higher island in the middle under an updraft, and two
/// booms that stand on brittle supports.
fn kran(w: &mut World, salt: i32) {
    w.w = 576;
    w.h = 272;
    island(w, 96, 200, 80, 36, salt);
    // The plateau, and the stairs down from it to the island.
    rect(w, 16, 152, 80, 204, SOFT);
    for k in 0..5 {
        rect(w, 80 + 8 * k, 160 + 8 * k, 88 + 8 * k, 204, SOFT);
    }
    // The stairs up from it to the deck, at the outer edge.
    for k in 0..5 {
        rect(w, 16 + 8 * k, 112 + 8 * k, 24 + 8 * k, 152, SOFT);
    }
    rect(w, 24, 104, 100, 108, STEEL);
    rect(w, 96, 108, 100, 152, STEEL);
    rect(w, 30, 168, 46, 176, VEIN);
    // A stepping stone to the middle.
    island(w, 196, 197, 9, 10, salt + 2);
    island(w, 288, 184, 72, 40, salt + 1);
    mound(w, 288, 184, 16, 14);
    rect(w, 236, 196, 252, 204, VEIN + 2);
    mirror(w);
    rect(w, w.w - 46, 168, w.w - 30, 176, VEIN + 1);
    rect(w, 286, 160, 290, 186, STEEL);
    pedestal(w, 252, 179);
    pedestal(w, 323, 179);
    // The booms: each held by the joint at the deck and a strut down to
    // the stepping stone.
    for (k, side) in [(0u8, false), (1u8, true)] {
        let width = w.w;
        let m = |x: i32| if side { width - x } else { x };
        let (a, b) = (m(104), m(192));
        loose(w, k, a.min(b), 104, a.max(b), 110);
        let (a, b) = (m(100), m(104));
        support(w, a.min(b), 104, 4, 6, k);
        let (a, b) = (m(188), m(192));
        support(w, a.min(b), 110, 4, 83, k);
    }
    zone(w, 0, E_UPDRAFT, 256, 30, 320, 180);
    spawns(
        w,
        &[
            (28, 96),
            (64, 120),
            (48, 80),
            (88, 80),
            (136, 170),
            (160, 170),
            (226, 150),
            (270, 150),
        ],
    );
}

/// Schmelzring: eight islands in a ring, ways between neighbours, a core
/// in the middle, and a side wind either side of it.
fn schmelz(w: &mut World, salt: i32) {
    w.w = 832;
    w.h = 320;
    island(w, 96, 150, 52, 28, salt);
    island(w, 250, 90, 56, 24, salt + 1);
    island(w, 250, 215, 56, 26, salt + 2);
    // Half of the islands at the top and the bottom: the mirror makes them whole.
    island(w, 416, 60, 60, 24, salt + 3);
    island(w, 416, 245, 60, 26, salt + 4);
    ramp(w, 140, 150, 198, 92, 4);
    ramp(w, 144, 152, 198, 215, 4);
    ramp(w, 300, 90, 360, 62, 4);
    ramp(w, 300, 215, 360, 246, 4);
    mound(w, 236, 90, 12, 9);
    mound(w, 236, 215, 12, 9);
    rect(w, 70, 158, 86, 166, VEIN);
    rect(w, 262, 98, 278, 106, VEIN + 2);
    rect(w, 262, 223, 278, 231, VEIN + 4);
    // The core.
    island(w, 416, 150, 26, 18, salt + 5);
    mirror(w);
    rect(w, w.w - 86, 158, w.w - 70, 166, VEIN + 1);
    rect(w, w.w - 278, 98, w.w - 262, 106, VEIN + 3);
    rect(w, w.w - 278, 223, w.w - 262, 231, VEIN + 5);
    rect(w, 414, 44, 418, 62, STEEL);
    pedestal(w, 390, 55);
    pedestal(w, 442, 55);
    pedestal(w, 390, 240);
    pedestal(w, 442, 240);
    // A spine of walkways through the ring, from the far islands to the core.
    for x in [148, 229, 310] {
        walkway(w, x, 152, if x == 310 { 80 } else { 81 });
        walkway(
            w,
            w.w - x - if x == 310 { 80 } else { 81 },
            152,
            if x == 310 { 80 } else { 81 },
        );
    }
    zone(w, 0, E_RIGHT, 190, 100, 360, 205);
    zone(w, 1, E_LEFT, 472, 100, 642, 205);
    spawns(
        w,
        &[
            (372, 220),
            (280, 190),
            (226, 190),
            (112, 120),
            (76, 120),
            (226, 60),
            (280, 60),
            (372, 30),
        ],
    );
}
