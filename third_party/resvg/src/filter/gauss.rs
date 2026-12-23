// Schatter: this file is not resvg's. See SCHATTER.md, change 6.
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A Gaussian blur as Skia works it out (`SkBlurEngine.cpp`), which is what
//! a browser shows. Below a deviation of 2 the curve itself, three
//! deviations to each side, as on a graphics card (on a processor alone
//! Skia takes boxes there too, and below 0.8 leaves the picture sharp).
//! From there three boxes one after another, summed without rounding in
//! between, as on a processor: the card's own curve is a few steps of 255
//! from that at most, and many times the work here. Across, then down, a
//! byte per channel after each.

use super::ImageRefMut;
use rgb::{ComponentSlice, RGBA8};

/// The widest it is taken here (Skia makes the picture smaller first
/// beyond that).
const WIDEST: f64 = 135.0;

enum Way {
    Leave,
    /// The weights from the middle outwards.
    Curve(Vec<f32>),
    /// The three boxes: how many pixels before and after each reaches.
    Boxes([(usize, usize); 3]),
}

fn way(sigma: f64) -> Way {
    if sigma < 0.03 {
        return Way::Leave;
    }
    if sigma < 2.0 {
        let reach = (3.0 * sigma).ceil() as usize;
        let weights: Vec<f64> = (0..=reach)
            .map(|x| (-((x * x) as f64) / (2.0 * sigma * sigma)).exp())
            .collect();
        let all = weights[0] + 2.0 * weights[1..].iter().sum::<f64>();
        return Way::Curve(weights.iter().map(|w| (w / all) as f32).collect());
    }
    let window = (sigma * 3.0 * (2.0 * std::f64::consts::PI).sqrt() / 4.0 + 0.5).floor() as usize;
    let half = window / 2;
    Way::Boxes(if window % 2 == 1 {
        [(half, half); 3]
    } else {
        // Two of an even width lean to either side, the third is one wider.
        [(half, half - 1), (half - 1, half), (half, half)]
    })
}

/// Blurs `src`, premultiplied, in place. False where it is too wide for
/// this: nothing is done.
pub fn apply(sigma_x: f64, sigma_y: f64, src: ImageRefMut) -> bool {
    if !(sigma_x < WIDEST && sigma_y < WIDEST) {
        return false;
    }
    let (w, h) = (src.width as usize, src.height as usize);
    let across = way(sigma_x);
    let down = way(sigma_y);
    let mut line = vec![RGBA8::default(); w.max(h)];
    let mut room = Room::default();
    if !matches!(across, Way::Leave) {
        for row in src.data.chunks_exact_mut(w) {
            blur(&across, row, &mut line[..w], &mut room);
            row.copy_from_slice(&line[..w]);
        }
    }
    if !matches!(down, Way::Leave) {
        let mut column = vec![RGBA8::default(); h];
        for x in 0..w {
            for (y, p) in column.iter_mut().enumerate() {
                *p = src.data[y * w + x];
            }
            blur(&down, &column, &mut line[..h], &mut room);
            for (y, p) in line[..h].iter().enumerate() {
                src.data[y * w + x] = *p;
            }
        }
    }
    true
}

#[derive(Default)]
struct Room {
    from: Vec<[u64; 4]>,
    to: Vec<[u64; 4]>,
}

fn blur(way: &Way, from: &[RGBA8], to: &mut [RGBA8], room: &mut Room) {
    let n = from.len();
    if from.iter().all(|p| *p == RGBA8::default()) {
        to.fill(RGBA8::default());
        return;
    }
    match way {
        Way::Leave => to.copy_from_slice(from),
        Way::Curve(weights) => {
            for (i, out) in to.iter_mut().enumerate() {
                let mut sum = [0.0f32; 4];
                let mut add = |p: &RGBA8, w: f32| {
                    for (s, v) in sum.iter_mut().zip(p.as_slice()) {
                        *s += f32::from(*v) * w;
                    }
                };
                add(&from[i], weights[0]);
                for (k, w) in weights.iter().enumerate().skip(1) {
                    if let Some(p) = i.checked_sub(k).map(|j| &from[j]) {
                        add(p, *w);
                    }
                    if let Some(p) = from.get(i + k) {
                        add(p, *w);
                    }
                }
                let [r, g, b, a] = sum.map(|v| (v + 0.5) as u8);
                *out = RGBA8::new(r.min(a), g.min(a), b.min(a), a);
            }
        }
        Way::Boxes(boxes) => {
            // Each box reaches past the ends, so the sums do too.
            let past: usize = boxes.iter().map(|b| b.0.max(b.1)).sum();
            room.from.clear();
            room.from.resize(n + 2 * past, [0; 4]);
            for (sum, p) in room.from[past..].iter_mut().zip(from) {
                *sum = [p.r, p.g, p.b, p.a].map(u64::from);
            }
            let mut all = 1u64;
            for &(before, after) in boxes {
                all *= (before + after + 1) as u64;
                room.to.clear();
                room.to.resize(n + 2 * past, [0; 4]);
                let mut sum = [0u64; 4];
                let count = room.from.len();
                for v in &room.from[..after] {
                    for k in 0..4 {
                        sum[k] += v[k];
                    }
                }
                for i in 0..count {
                    if let Some(v) = room.from.get(i + after) {
                        for k in 0..4 {
                            sum[k] += v[k];
                        }
                    }
                    room.to[i] = sum;
                    if let Some(j) = i.checked_sub(before) {
                        let v = room.from[j];
                        for k in 0..4 {
                            sum[k] -= v[k];
                        }
                    }
                }
                std::mem::swap(&mut room.from, &mut room.to);
            }
            for (out, sum) in to.iter_mut().zip(&room.from[past..]) {
                let [r, g, b, a] = sum.map(|v| ((v + all / 2) / all) as u8);
                *out = RGBA8::new(r, g, b, a);
            }
        }
    }
}
