// Schatter: this file is not resvg's. See SCHATTER.md, change 5.
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Shapes filled as Skia fills them, for `render_fine`: the edge by how
//! much of a pixel the shape covers (tiny-skia counts sixteen points of
//! it), a gradient worked out at every pixel without a byte in between and
//! dithered, as browsers dither theirs, and a pattern's tile laid between
//! its points.

use tiny_skia::{IntRect, Mask, Path, Pixmap, PixmapMut, Transform};

/// What a shape is filled with.
pub enum Fill<'a> {
    Colour(tiny_skia::Color),
    Gradient(&'a usvg::BaseGradient, Way, f32),
    /// A tile, the way from the user space to its points, and how strong.
    Tile(&'a Pixmap, Transform, f32),
}

/// Lays `layer` over the canvas at `at`, in the whole numbers Skia lays one
/// down with (`SkPMSrcOver`, `SkBlendARGB32`), which round down.
pub fn lay(pixmap: &mut PixmapMut, layer: &Pixmap, at: IntRect, opacity: f32) {
    let strength = (opacity * 255.0 + 0.5) as u32;
    each(pixmap, layer, at, |d, s| {
        let a = u32::from(s[3]);
        for (d, s) in d.iter_mut().zip(s) {
            let (s, under) = (u32::from(*s), u32::from(*d));
            *d = if strength == 255 {
                s + ((under * (256 - a)) >> 8)
            } else {
                let left = 0xffff - a * (strength + 1);
                (s * (strength + 1) + under * ((left + (left >> 8)) >> 8)) >> 8
            }
            .min(255) as u8;
        }
    });
}

/// Lays down what a filter made of a layer in linear colours. Skia does
/// that in floats, the way out of those colours with it, and rounds once.
pub fn lay_linear(pixmap: &mut PixmapMut, layer: &Pixmap, at: IntRect) {
    // Colours that come after one another are often the same.
    let mut last: [(u8, u8, f32); 3] = [(0, 0, 0.0); 3];
    each(pixmap, layer, at, |d, s| {
        let a = f32::from(s[3]) / 255.0;
        for k in 0..4 {
            let mut v = f32::from(s[k]) / 255.0;
            if k < 3 {
                if (last[k].0, last[k].1) != (s[k], s[3]) {
                    let lit = crate::filter::out_of_linear((v / a).min(1.0)) * a;
                    last[k] = (s[k], s[3], lit);
                }
                v = last[k].2;
            }
            d[k] = ((v + f32::from(d[k]) / 255.0 * (1.0 - a)) * 255.0 + 0.5) as u8;
        }
    });
}

/// Every pixel of `layer` at `at` that is something, with the canvas's
/// under it.
fn each(
    pixmap: &mut PixmapMut,
    layer: &Pixmap,
    at: IntRect,
    mut lay: impl FnMut(&mut [u8], &[u8]),
) {
    let (w, h) = (pixmap.width() as i32, pixmap.height() as i32);
    let (left, right) = (at.left().max(0), at.right().min(w));
    if right <= left {
        return;
    }
    let count = (right - left) as usize * 4;
    let data = pixmap.data_mut();
    for y in at.top().max(0)..at.bottom().min(h) {
        let to = (y as usize * w as usize + left as usize) * 4;
        let from =
            ((y - at.top()) as usize * layer.width() as usize + (left - at.left()) as usize) * 4;
        let over = &layer.data()[from..from + count];
        let under = &mut data[to..to + count];
        for (d, s) in under.chunks_exact_mut(4).zip(over.chunks_exact(4)) {
            if s[3] != 0 {
                lay(d, s);
            }
        }
    }
}

/// How far along a gradient a point is, in the gradient's own space.
#[derive(Clone, Copy)]
pub enum Way {
    /// From a point to another.
    Along([f32; 4]),
    /// Away from a middle, to a radius.
    Around([f32; 3]),
}

/// The most a mask is made finer each way, and the largest one it is made
/// finer for (in points): past that the edge is as tiny-skia draws it.
const FINER: u32 = 4;
const MOST: u64 = 16_000_000;

/// Fills `path`. False where that cannot be done here: nothing is drawn.
pub fn fill(
    pixmap: &mut PixmapMut,
    path: &Path,
    rule: tiny_skia::FillRule,
    transform: Transform,
    with: &Fill,
    dither: (u32, u32),
) -> bool {
    let Some(bounds) = path.bounds().transform(transform) else {
        return false;
    };
    let (w, h) = (pixmap.width() as f32, pixmap.height() as f32);
    let left = bounds.left().floor().max(0.0);
    let top = bounds.top().floor().max(0.0);
    let right = bounds.right().ceil().min(w);
    let foot = bounds.bottom().ceil().min(h);
    if !(right > left && foot > top) {
        // Nothing of it is on the canvas.
        return true;
    }
    let Some(rect) = IntRect::from_ltrb(left as i32, top as i32, right as i32, foot as i32) else {
        return false;
    };
    let Some(cover) = coverage(path, rule, transform, rect) else {
        return false;
    };
    let Some(colour) = Shade::new(with, transform, dither) else {
        return false;
    };

    let wide = pixmap.width() as usize;
    let data = pixmap.data_mut();
    for y in 0..rect.height() {
        for x in 0..rect.width() {
            let covered = cover[(y * rect.width() + x) as usize];
            if covered == 0 {
                continue;
            }
            let (px, py) = (rect.x() as u32 + x, rect.y() as u32 + y);
            let at = (py as usize * wide + px as usize) * 4;
            // One colour in Skia's whole numbers, which round down.
            if let Shade::Colour(c) = &colour {
                let c = c.map(|v| (v * 255.0 + 0.5) as u32);
                let c = c.map(|v| (v * (u32::from(covered) + 1)) >> 8);
                for (d, v) in data[at..at + 4].iter_mut().zip(c) {
                    *d = (v + ((u32::from(*d) * (256 - c[3])) >> 8)).min(255) as u8;
                }
                continue;
            }
            let mut s = colour.at(px, py);
            if covered < 255 {
                let c = f32::from(covered) / 255.0;
                s = s.map(|v| v * c);
            }
            for (d, v) in data[at..at + 4].iter_mut().zip(s) {
                let under = f32::from(*d) / 255.0;
                *d = ((v + under * (1.0 - s[3])) * 255.0 + 0.5) as u8;
            }
        }
    }
    true
}

/// The box `path` is, if it is an upright one.
fn upright(path: &Path) -> Option<tiny_skia::Rect> {
    use tiny_skia::PathSegment::{Close, LineTo, MoveTo};
    let b = path.bounds();
    let corner = |p: &tiny_skia::Point| {
        (p.x == b.left() || p.x == b.right()) && (p.y == b.top() || p.y == b.bottom())
    };
    let mut points = Vec::new();
    for (i, segment) in path.segments().enumerate() {
        match segment {
            MoveTo(p) if i == 0 => points.push(p),
            LineTo(p) if points.len() < 5 => points.push(p),
            Close => {}
            _ => return None,
        }
    }
    let turns = points
        .windows(2)
        .all(|p| (p[0].x == p[1].x) != (p[0].y == p[1].y));
    let four = points.len() == 4 || points.len() == 5 && points[0] == points[4];
    // Four corners, each a side from the last, and the first two sides not
    // the same one there and back.
    (four && turns && points.iter().all(corner) && points[0] != points[2] && points[1] != points[3])
        .then_some(b)
}

/// How much of each pixel of `rect` the path covers.
fn coverage(
    path: &Path,
    rule: tiny_skia::FillRule,
    transform: Transform,
    rect: IntRect,
) -> Option<Vec<u8>> {
    let (w, h) = (rect.width(), rect.height());
    // An upright box on whole pixels covers all it touches.
    if let Some(b) = upright(path).and_then(|b| b.transform(transform)) {
        let whole = |v: f32| v == v.round();
        let clear = |edge: f32, cut: f32, inside: bool| whole(edge) || inside && edge != cut;
        let (l, t) = (rect.left() as f32, rect.top() as f32);
        let (r, f) = (rect.right() as f32, rect.bottom() as f32);
        if transform.kx == 0.0
            && transform.ky == 0.0
            && clear(b.left(), l, b.left() < l)
            && clear(b.top(), t, b.top() < t)
            && clear(b.right(), r, b.right() > r)
            && clear(b.bottom(), f, b.bottom() > f)
        {
            return Some(vec![255; w as usize * h as usize]);
        }
    }
    let finer = if u64::from(w) * u64::from(h) * u64::from(FINER * FINER) <= MOST {
        FINER
    } else {
        1
    };
    let mut mask = Mask::new(w * finer, h * finer)?;
    let at = transform
        .post_translate(-rect.x() as f32, -rect.y() as f32)
        .post_scale(finer as f32, finer as f32);
    mask.fill_path(path, rule, true, at);
    if finer == 1 {
        return Some(mask.data().to_vec());
    }
    let (n, line) = (finer as usize, (w * finer) as usize);
    let mut out = Vec::with_capacity(w as usize * h as usize);
    for y in 0..h as usize {
        for x in 0..w as usize {
            let mut sum = 0u32;
            for row in 0..n {
                let from = (y * n + row) * line + x * n;
                sum += mask.data()[from..from + n]
                    .iter()
                    .map(|&v| u32::from(v))
                    .sum::<u32>();
            }
            let all = (n * n) as u32;
            out.push(((sum + all / 2) / all) as u8);
        }
    }
    Some(out)
}

/// The colour of a fill at a pixel, premultiplied.
enum Shade<'a> {
    Colour([f32; 4]),
    Gradient {
        back: Transform,
        way: Way,
        spread: usvg::SpreadMethod,
        /// Where each stop is, and its colour, not premultiplied.
        stops: Vec<(f32, [f32; 4])>,
        /// From the canvas's pixel to the one that says how it is dithered.
        dither: (u32, u32),
    },
    Tile {
        tile: &'a Pixmap,
        back: Transform,
        opacity: f32,
    },
}

impl Shade<'_> {
    fn new<'a>(with: &'a Fill, transform: Transform, dither: (u32, u32)) -> Option<Shade<'a>> {
        Some(match with {
            Fill::Colour(c) => {
                let c = c.premultiply();
                Shade::Colour([c.red(), c.green(), c.blue(), c.alpha()])
            }
            Fill::Gradient(g, way, opacity) => Shade::Gradient {
                back: transform.pre_concat(g.transform()).invert()?,
                way: *way,
                spread: g.spread_method(),
                stops: g
                    .stops()
                    .iter()
                    .map(|s| {
                        let c = s.color();
                        let part = |v: u8| f32::from(v) / 255.0;
                        let alpha = s.opacity().get() * opacity;
                        (
                            s.offset().get(),
                            [part(c.red), part(c.green), part(c.blue), alpha],
                        )
                    })
                    .collect(),
                dither,
            },
            Fill::Tile(tile, at, opacity) => Shade::Tile {
                tile,
                back: transform.pre_concat(*at).invert()?,
                opacity: *opacity,
            },
        })
    }

    fn at(&self, x: u32, y: u32) -> [f32; 4] {
        match self {
            Shade::Colour(c) => *c,
            Shade::Gradient {
                back,
                way,
                spread,
                stops,
                dither,
            } => {
                let mut p = tiny_skia::Point::from_xy(x as f32 + 0.5, y as f32 + 0.5);
                back.map_point(&mut p);
                let t = match way {
                    Way::Along([x1, y1, x2, y2]) => {
                        let (dx, dy) = (x2 - x1, y2 - y1);
                        ((p.x - x1) * dx + (p.y - y1) * dy) / (dx * dx + dy * dy)
                    }
                    Way::Around([cx, cy, r]) => (p.x - cx).hypot(p.y - cy) / r,
                };
                let t = match spread {
                    usvg::SpreadMethod::Pad => t.clamp(0.0, 1.0),
                    usvg::SpreadMethod::Repeat => t - t.floor(),
                    usvg::SpreadMethod::Reflect => {
                        1.0 - ((t * 0.5).fract().abs() * 2.0 - 1.0).abs()
                    }
                };
                let c = along(stops, t);
                // Skia's own dither, eight by eight, half a step either way.
                let (x, y) = (x.wrapping_add(dither.0), y.wrapping_add(dither.1));
                let y = y ^ x;
                let m = (y & 1) << 5
                    | (x & 1) << 4
                    | (y & 2) << 2
                    | (x & 2) << 1
                    | (y & 4) >> 1
                    | (x & 4) >> 2;
                let step = (m as f32 * (2.0 / 128.0) - 63.0 / 128.0) / 255.0;
                let a = c[3];
                let lit = |v: f32| (v * a + step).clamp(0.0, a);
                [lit(c[0]), lit(c[1]), lit(c[2]), a]
            }
            Shade::Tile {
                tile,
                back,
                opacity,
            } => {
                let mut p = tiny_skia::Point::from_xy(x as f32 + 0.5, y as f32 + 0.5);
                back.map_point(&mut p);
                // A tile's own pixels, where they lie on the canvas's.
                let near = |v: f32| {
                    let v = v - 0.5;
                    if (v - v.round()).abs() < 1.0 / 256.0 {
                        v.round()
                    } else {
                        v
                    }
                };
                let (px, py) = (near(p.x), near(p.y));
                let (i, j) = (px.floor(), py.floor());
                let (fx, fy) = (px - i, py - j);
                let point = |i: f32, j: f32| {
                    let i = (i as i64).rem_euclid(i64::from(tile.width())) as usize;
                    let j = (j as i64).rem_euclid(i64::from(tile.height())) as usize;
                    let at = (j * tile.width() as usize + i) * 4;
                    let d = &tile.data()[at..at + 4];
                    [d[0], d[1], d[2], d[3]].map(|v| f32::from(v) / 255.0)
                };
                let (a, b) = (point(i, j), point(i + 1.0, j));
                let (c, d) = (point(i, j + 1.0), point(i + 1.0, j + 1.0));
                std::array::from_fn(|k| {
                    let above = a[k] + (b[k] - a[k]) * fx;
                    let below = c[k] + (d[k] - c[k]) * fx;
                    (above + (below - above) * fy) * opacity
                })
            }
        }
    }
}

/// The colour at `t` between the stops around it.
fn along(stops: &[(f32, [f32; 4])], t: f32) -> [f32; 4] {
    let Some(next) = stops.iter().position(|s| t < s.0) else {
        return stops.last().map_or([0.0; 4], |s| s.1);
    };
    let Some(before) = next.checked_sub(1) else {
        return stops[0].1;
    };
    let ((from, a), (to, b)) = (stops[before], stops[next]);
    let u = if to > from {
        (t - from) / (to - from)
    } else {
        1.0
    };
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * u)
}
