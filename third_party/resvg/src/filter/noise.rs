// Schatter: this file is not resvg's. See SCHATTER.md, change 4.
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Noise that is given its colours: a filter of `feTurbulence`,
//! `feColorMatrix` and `feComponentTransfer`, one after another, as one
//! step, the way Skia (and Chromium with it) draws it. The noise is a
//! picture of its own, upright in the filter's user space at the canvas's
//! scale and in bytes; it is laid down turned as the shape is, between the
//! four points nearest, and only then given its colours, without a byte in
//! between. So the edges of `discrete` colours are hard however the shape
//! is turned, and a turned picture is a little softer than its noise.

use usvg::filter::{ColorInterpolation, ColorMatrixKind, ComponentTransfer, Filter, Input, Kind};
use usvg::filter::{Turbulence, TurbulenceKind};

use super::{component_transfer, f32_bound, turbulence};

/// The three steps of `filter`, if that is what it is.
fn parts(filter: &Filter) -> Option<(&Turbulence, &[f32], &ComponentTransfer)> {
    let [noise, matrix, colours] = filter.primitives() else {
        return None;
    };
    let rgb = |p: &usvg::filter::Primitive| p.color_interpolation() == ColorInterpolation::SRGB;
    if !(rgb(noise) && rgb(matrix) && rgb(colours)) {
        return None;
    }
    let after = |input: &Input, p: &usvg::filter::Primitive| matches!(input, Input::Reference(name) if name == p.result());
    let Kind::Turbulence(fe) = noise.kind() else {
        return None;
    };
    let Kind::ColorMatrix(m) = matrix.kind() else {
        return None;
    };
    let Kind::ComponentTransfer(t) = colours.kind() else {
        return None;
    };
    let ColorMatrixKind::Matrix(values) = m.kind() else {
        return None;
    };
    (after(m.input(), noise)
        && after(t.input(), matrix)
        && values.len() == 20
        && fe.kind() == TurbulenceKind::FractalNoise
        && !fe.stitch_tiles())
    .then_some((fe, values.as_slice(), t))
}

/// Whether `filter` is noise given its colours: then each pixel of it
/// stands for itself, and none outside the canvas is needed.
pub fn is(filter: &Filter) -> bool {
    parts(filter).is_some()
}

/// Draws `filter` over the whole of `dest`, a layer whose pixels `ts`
/// leads to. False where it is another filter: nothing is done.
pub fn apply(filter: &Filter, ts: usvg::Transform, dest: &mut tiny_skia::Pixmap) -> bool {
    let Some((fe, matrix, colours)) = parts(filter) else {
        return false;
    };
    let scale = ts.sx.hypot(ts.ky);
    let upright = ts.kx == 0.0 && ts.ky == 0.0;
    let (sx, sy) = if upright {
        (ts.sx, ts.sy)
    } else {
        (scale, ts.kx.hypot(ts.sy))
    };
    let Some(back) = ts.invert() else {
        return false;
    };
    if !(sx > 0.0 && sy > 0.0) {
        return false;
    }
    // The noise's own picture starts at a whole pixel of its space, but
    // where nothing is turned it is the canvas's pixels themselves.
    let (ox, oy) = if upright { (ts.tx, ts.ty) } else { (0.0, 0.0) };
    let (w, h) = (dest.width(), dest.height());
    let rect = filter.rect();
    let to_noise = |x: f32, y: f32| {
        let (x, y) = (f64::from(x), f64::from(y));
        let u = f64::from(back.sx) * x + f64::from(back.kx) * y + f64::from(back.tx);
        let v = f64::from(back.ky) * x + f64::from(back.sy) * y + f64::from(back.ty);
        (u, v)
    };

    // The part of the noise's picture that is laid down, each point worked
    // out when it is first asked for: 0 is none (its alpha is never 0 and
    // its red more than its alpha; see `NONE`).
    const NONE: u32 = 0xffff_ff00;
    let corners = [(0, 0), (w, 0), (0, h), (w, h)].map(|(x, y)| {
        let (u, v) = to_noise(x as f32, y as f32);
        (
            u * f64::from(sx) + f64::from(ox),
            v * f64::from(sy) + f64::from(oy),
        )
    });
    let least = |of: fn(&(f64, f64)) -> f64| corners.iter().map(of).fold(f64::MAX, f64::min);
    let most = |of: fn(&(f64, f64)) -> f64| corners.iter().map(of).fold(f64::MIN, f64::max);
    let (left, top) = (least(|c| c.0).floor() - 1.0, least(|c| c.1).floor() - 1.0);
    let (right, foot) = (most(|c| c.0).ceil() + 2.0, most(|c| c.1).ceil() + 2.0);
    let (nw, nh) = ((right - left) as usize, (foot - top) as usize);
    // A layer turned is at most as long as its diagonal each way.
    let side = 2 * (w as usize + h as usize) + 8;
    if nw == 0 || nh == 0 || nw > side || nh > side {
        return false;
    }
    let mut kept = vec![NONE; nw * nh];
    let field = turbulence::Field::new(fe);
    // A channel the matrix does not read is not worked out.
    let read = [0, 1, 2].map(|c| (0..4).any(|row| matrix[row * 5 + c] != 0.0));
    let mut point = |i: usize, j: usize| -> [f32; 4] {
        let kept = &mut kept[j * nw + i];
        if *kept == NONE {
            let u = (left + i as f64 + 0.5 - f64::from(ox)) / f64::from(sx);
            let v = (top + j as f64 + 0.5 - f64::from(oy)) / f64::from(sy);
            *kept = u32::from_le_bytes(field.at(u, v, read));
        }
        kept.to_le_bytes().map(f32::from)
    };

    let tables = component_transfer::tables(colours);
    let bound = |v: f32| f32_bound(0.0, v, 1.0);
    // Which byte of a table a colour takes hangs on the last bit wherever
    // the alpha divides evenly, one point in two hundred: so the steps are
    // Skia's one by one, in its precision, and halves go to the even.
    let index = |v: f32| (bound(v) * 255.0).round_ties_even() as usize;
    let fused = |a: f32, b: f32, c: f32| (f64::from(a) * f64::from(b) + f64::from(c)) as f32;
    for (at, out) in dest.data_mut().chunks_exact_mut(4).enumerate() {
        let (x, y) = ((at as u32 % w) as f32 + 0.5, (at as u32 / w) as f32 + 0.5);
        let (u, v) = to_noise(x, y);
        if u < f64::from(rect.left())
            || u >= f64::from(rect.right())
            || v < f64::from(rect.top())
            || v >= f64::from(rect.bottom())
        {
            out.fill(0);
            continue;
        }
        let nx = u * f64::from(sx) + f64::from(ox) - left - 0.5;
        let ny = v * f64::from(sy) + f64::from(oy) - top - 0.5;
        let noise = if upright {
            point(nx.round() as usize, ny.round() as usize)
        } else {
            let (i, j) = (nx.floor(), ny.floor());
            let (fx, fy) = ((nx - i) as f32, (ny - j) as f32);
            let (i, j) = (i as usize, j as usize);
            let (a, b) = (point(i, j), point(i + 1, j));
            let (c, d) = (point(i, j + 1), point(i + 1, j + 1));
            [0, 1, 2, 3].map(|k| {
                let above = a[k] + (b[k] - a[k]) * fx;
                let below = c[k] + (d[k] - c[k]) * fx;
                above + (below - above) * fy
            })
        };
        let [r, g, b, a] = noise.map(|v| v * (1.0 / 255.0));
        let over = if a > 0.0 { 1.0 / a } else { 0.0 };
        let [r, g, b] = [r * over, g * over, b * over];
        let row = |i: usize| {
            let m = &matrix[i * 5..i * 5 + 5];
            bound(fused(
                r,
                m[0],
                fused(g, m[1], fused(b, m[2], fused(a, m[3], m[4]))),
            ))
        };
        let alpha = row(3);
        let lit = |i: usize| if alpha > 0.0 { row(i) } else { 0.0 };
        let colour = [0, 1, 2].map(|i| tables[i][index(lit(i))]);
        let alpha = tables[3][index(alpha)];
        for i in 0..3 {
            out[i] = if alpha == 255 {
                colour[i]
            } else {
                (f32::from(colour[i]) * f32::from(alpha) / 255.0 + 0.5) as u8
            };
        }
        out[3] = alpha;
    }
    true
}
