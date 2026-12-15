//! Between the pixels a screen has (B G R A) and the planes H.264 takes
//! (I420): the two steps every picture goes through, so they are written
//! for speed. Each is one plain loop the compiler turns into vector code,
//! compiled a second time for AVX2 and chosen when the processor has it,
//! and a large picture is cut into bands that are converted side by side.
//! All of it is whole-number arithmetic: every path gives the same bytes.

use crate::{Colour, Picture, bgra_len};

/// The most bands a picture is cut into, and so the most threads that
/// convert one at a time.
const MAX_BANDS: usize = 4;

/// Pixels a band has at least: below that a thread costs more than it saves.
const BAND_PIXELS: usize = 320 * 1024;

/// How many bands a picture of `pixels` is cut into.
fn bands(pixels: usize) -> usize {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    (pixels / BAND_PIXELS).clamp(1, MAX_BANDS).min(cores)
}

/// Runs `convert` once compiled for AVX2 if the processor has it, and as it
/// is otherwise.
macro_rules! fastest {
    ($plain:ident, $avx2:ident, ($($arg:expr),*)) => {{
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: the processor was just asked.
            unsafe { $avx2($($arg),*) };
        } else {
            $plain($($arg),*);
        }
        #[cfg(not(target_arch = "x86_64"))]
        $plain($($arg),*);
    }};
}

/// Two rows of pixels to two rows of luma and one of chroma. `top` and
/// `bottom` are `4 * w` bytes, `y_top` and `y_bottom` `w`, `u` and `v`
/// `w / 2`, with `w` even.
#[inline(always)]
fn rows_to_i420(
    top: &[u8],
    bottom: &[u8],
    y_top: &mut [u8],
    y_bottom: &mut [u8],
    u: &mut [u8],
    v: &mut [u8],
) {
    #[inline(always)]
    fn luma(row: &[u8], out: &mut [u8]) {
        for (px, y) in row.as_chunks::<4>().0.iter().zip(out) {
            let (b, g, r) = (px[0] as u16, px[1] as u16, px[2] as u16);
            // At most 220 * 255 + 128: within sixteen bits.
            *y = ((66 * r + 129 * g + 25 * b + 128) >> 8) as u8 + 16;
        }
    }
    luma(top, y_top);
    luma(bottom, y_bottom);
    let blocks = top.as_chunks::<8>().0.iter().zip(bottom.as_chunks::<8>().0);
    for ((t, bt), (u, v)) in blocks.zip(u.iter_mut().zip(v)) {
        let sum = |i: usize| {
            ((t[i] as u16 + t[i + 4] as u16 + bt[i] as u16 + bt[i + 4] as u16 + 2) >> 2) as i16
        };
        let (b, g, r) = (sum(0), sum(1), sum(2));
        // Between -112 and 112 after the shift: no clamp is needed.
        *u = (((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128) as u8;
        *v = (((112 * r - 94 * g - 18 * b + 128) >> 8) + 128) as u8;
    }
}

/// A band of whole row pairs: `bgra` its pixels, `y`, `u` and `v` its part
/// of each plane.
#[inline(always)]
fn band_to_i420(bgra: &[u8], w: usize, y: &mut [u8], u: &mut [u8], v: &mut [u8]) {
    let pairs = bgra.chunks_exact(w * 8).zip(y.chunks_exact_mut(w * 2));
    let chroma = u.chunks_exact_mut(w / 2).zip(v.chunks_exact_mut(w / 2));
    for ((pair, ys), (u, v)) in pairs.zip(chroma) {
        let (top, bottom) = pair.split_at(w * 4);
        let (y_top, y_bottom) = ys.split_at_mut(w);
        rows_to_i420(top, bottom, y_top, y_bottom, u, v);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn band_to_i420_avx2(bgra: &[u8], w: usize, y: &mut [u8], u: &mut [u8], v: &mut [u8]) {
    band_to_i420(bgra, w, y, u, v);
}

/// BGRA → I420 (BT.601, limited range) into `out`, which is made
/// `width * height * 3 / 2` bytes: the Y plane, then U, then V, without
/// padding. Chroma is the average of each 2×2 block. Alpha is ignored.
///
/// `width` and `height` must be even, at most [`crate::MAX_DIMENSION`], and
/// match the length of `bgra`; otherwise this is an `Err`.
pub fn bgra_to_i420_into(
    bgra: &[u8],
    width: u32,
    height: u32,
    out: &mut Vec<u8>,
) -> Result<(), String> {
    let len = bgra_len(width, height)?;
    if !width.is_multiple_of(2) || !height.is_multiple_of(2) {
        return Err(format!("picture of {width}x{height} is not even"));
    }
    if bgra.len() != len {
        return Err(format!(
            "picture of {width}x{height} needs {len} bytes, got {}",
            bgra.len()
        ));
    }
    let (w, h) = (width as usize, height as usize);
    let (cw, ch) = (w / 2, h / 2);
    out.resize(w * h + 2 * cw * ch, 0);
    let (y_plane, chroma) = out.split_at_mut(w * h);
    let (u_plane, v_plane) = chroma.split_at_mut(cw * ch);

    // Bands of whole row pairs, the last one taking what is left over.
    let n = bands(w * h).min(ch);
    let pairs = ch.div_ceil(n);
    let work = bgra
        .chunks(pairs * w * 8)
        .zip(y_plane.chunks_mut(pairs * w * 2))
        .zip(u_plane.chunks_mut(pairs * cw))
        .zip(v_plane.chunks_mut(pairs * cw));
    let one = |bgra: &[u8], y: &mut [u8], u: &mut [u8], v: &mut [u8]| {
        fastest!(band_to_i420, band_to_i420_avx2, (bgra, w, y, u, v));
    };
    if n == 1 {
        for (((bgra, y), u), v) in work {
            one(bgra, y, u, v);
        }
    } else {
        std::thread::scope(|scope| {
            for (((bgra, y), u), v) in work {
                scope.spawn(move || one(bgra, y, u, v));
            }
        });
    }
    Ok(())
}

/// The numbers one way of reading YUV comes to, eight bits behind the
/// point: luma scale and offset, then red from V, green from U and from V,
/// blue from U.
#[derive(Clone, Copy)]
struct Matrix {
    scale: i32,
    offset: i32,
    rv: i32,
    gu: i32,
    gv: i32,
    bu: i32,
}

impl Matrix {
    fn of(colour: Colour) -> Self {
        let (scale, offset, rv, gu, gv, bu) = match (colour.full_range, colour.bt709) {
            (false, false) => (298, 16, 409, -100, -208, 516),
            (true, false) => (256, 0, 359, -88, -183, 454),
            (false, true) => (298, 16, 459, -55, -136, 541),
            (true, true) => (256, 0, 403, -48, -120, 475),
        };
        Matrix {
            scale,
            offset,
            rv,
            gu,
            gv,
            bu,
        }
    }
}

/// One row of luma with its row of chroma to one row of pixels.
#[inline(always)]
fn row_to_bgra(y: &[u8], u: &[u8], v: &[u8], out: &mut [u8], m: Matrix) {
    let chroma = u.iter().zip(v);
    for ((ys, px), (&cu, &cv)) in y.chunks(2).zip(out.chunks_mut(8)).zip(chroma) {
        let d = cu as i32 - 128;
        let e = cv as i32 - 128;
        let r_add = m.rv * e + 128;
        let g_add = m.gu * d + m.gv * e + 128;
        let b_add = m.bu * d + 128;
        for (&luma, p) in ys.iter().zip(px.as_chunks_mut::<4>().0.iter_mut()) {
            let c = m.scale * (luma as i32 - m.offset);
            p[0] = ((c + b_add) >> 8).clamp(0, 255) as u8;
            p[1] = ((c + g_add) >> 8).clamp(0, 255) as u8;
            p[2] = ((c + r_add) >> 8).clamp(0, 255) as u8;
            p[3] = 255;
        }
    }
}

/// The planes as they are handed in: each with the bytes a row takes.
#[derive(Clone, Copy)]
struct Planes<'a> {
    y: &'a [u8],
    u: &'a [u8],
    v: &'a [u8],
    strides: (usize, usize, usize),
    w: usize,
}

/// The rows from `first` on that `out` has room for.
#[inline(always)]
fn band_to_bgra(p: Planes, first: usize, out: &mut [u8], m: Matrix) {
    let (sy, su, sv) = p.strides;
    let cw = p.w.div_ceil(2);
    for (i, out) in out.chunks_exact_mut(p.w * 4).enumerate() {
        let row = first + i;
        row_to_bgra(
            &p.y[row * sy..row * sy + p.w],
            &p.u[(row / 2) * su..(row / 2) * su + cw],
            &p.v[(row / 2) * sv..(row / 2) * sv + cw],
            out,
            m,
        );
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn band_to_bgra_avx2(p: Planes, first: usize, out: &mut [u8], m: Matrix) {
    band_to_bgra(p, first, out, m);
}

/// I420 planes (with strides) → BGRA, read the way `colour` says; values
/// outside the range are clamped. Chroma is not interpolated: each 2×2
/// block takes its one chroma sample.
///
/// `strides` are the bytes per row of the Y, U and V plane. The size may be
/// odd (the chroma planes then have `(width + 1) / 2` by `(height + 1) / 2`
/// samples). `Err` when the size is empty or above
/// [`crate::MAX_DIMENSION`], or when a stride or a plane is too short for
/// it.
pub fn i420_to_bgra_as(
    y: &[u8],
    u: &[u8],
    v: &[u8],
    strides: (usize, usize, usize),
    width: u32,
    height: u32,
    colour: Colour,
) -> Result<Picture, String> {
    let len = bgra_len(width, height)?;
    let (w, h) = (width as usize, height as usize);
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let (sy, su, sv) = strides;
    // The last row of a plane need not be padded to the stride.
    let long_enough = |plane: &[u8], stride: usize, row: usize, rows: usize| {
        stride >= row
            && (rows - 1)
                .checked_mul(stride)
                .and_then(|n| n.checked_add(row))
                .is_some_and(|n| plane.len() >= n)
    };
    if !long_enough(y, sy, w, h) || !long_enough(u, su, cw, ch) || !long_enough(v, sv, cw, ch) {
        return Err(format!("planes are too short for {width}x{height}"));
    }
    let m = Matrix::of(colour);
    let planes = Planes {
        y,
        u,
        v,
        strides,
        w,
    };
    let mut bgra = vec![0u8; len];
    let n = bands(w * h).min(h);
    let rows = h.div_ceil(n);
    let one = |first: usize, out: &mut [u8]| {
        fastest!(band_to_bgra, band_to_bgra_avx2, (planes, first, out, m));
    };
    if n == 1 {
        one(0, &mut bgra);
    } else {
        std::thread::scope(|scope| {
            for (i, out) in bgra.chunks_mut(rows * w * 4).enumerate() {
                scope.spawn(move || one(i * rows, out));
            }
        });
    }
    Ok(Picture {
        width,
        height,
        bgra,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the conversion was before it was written for speed, pixel by
    /// pixel: the reference every path has to agree with, byte for byte.
    fn slow_i420(bgra: &[u8], w: usize, h: usize) -> Vec<u8> {
        let mut out = vec![0u8; w * h * 3 / 2];
        let px = |x: usize, y: usize, c: usize| bgra[(y * w + x) * 4 + c] as i32;
        for y in 0..h {
            for x in 0..w {
                let (b, g, r) = (px(x, y, 0), px(x, y, 1), px(x, y, 2));
                out[y * w + x] = (((66 * r + 129 * g + 25 * b + 128) >> 8) + 16) as u8;
            }
        }
        for y in 0..h / 2 {
            for x in 0..w / 2 {
                let avg = |c: usize| {
                    (px(2 * x, 2 * y, c)
                        + px(2 * x + 1, 2 * y, c)
                        + px(2 * x, 2 * y + 1, c)
                        + px(2 * x + 1, 2 * y + 1, c)
                        + 2)
                        >> 2
                };
                let (b, g, r) = (avg(0), avg(1), avg(2));
                let at = w * h + y * (w / 2) + x;
                out[at] = ((((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128).clamp(0, 255)) as u8;
                out[at + (w / 2) * (h / 2)] =
                    ((((112 * r - 94 * g - 18 * b + 128) >> 8) + 128).clamp(0, 255)) as u8;
            }
        }
        out
    }

    fn noise(len: usize, mut seed: u32) -> Vec<u8> {
        (0..len)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed >> 24) as u8
            })
            .collect()
    }

    /// Small and large (several bands, a last band that is shorter), with
    /// every value a byte can have somewhere: the same bytes as pixel by
    /// pixel.
    #[test]
    fn every_path_gives_what_the_plain_arithmetic_gives() {
        for (w, h) in [
            (2, 2),
            (6, 4),
            (62, 34),
            (1282, 722),
            (1920, 1080),
            (1024, 962),
        ] {
            let mut bgra = noise(w * h * 4, (w * h) as u32);
            // The corners of the colour cube, which the noise may miss.
            for (i, px) in bgra.as_chunks_mut::<4>().0.iter_mut().take(8).enumerate() {
                *px = [
                    if i & 1 != 0 { 255 } else { 0 },
                    if i & 2 != 0 { 255 } else { 0 },
                    if i & 4 != 0 { 255 } else { 0 },
                    7,
                ];
            }
            let mut fast = Vec::new();
            bgra_to_i420_into(&bgra, w as u32, h as u32, &mut fast).unwrap();
            assert!(fast == slow_i420(&bgra, w, h), "{w}x{h}");
        }
    }

    /// Back to pixels: one band and several, odd sizes and strides wider
    /// than the rows, against the arithmetic done pixel by pixel.
    #[test]
    fn planes_are_read_the_same_in_one_band_and_in_several() {
        for (w, h, pad) in [
            (1usize, 1usize, 0usize),
            (7, 5, 3),
            (1281, 721, 16),
            (1920, 1080, 0),
        ] {
            let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
            let (sy, sc) = (w + pad, cw + pad);
            let (y, u, v) = (noise(sy * h, 1), noise(sc * ch, 2), noise(sc * ch, 3));
            for colour in [
                Colour::default(),
                Colour {
                    full_range: true,
                    bt709: true,
                },
            ] {
                let fast =
                    i420_to_bgra_as(&y, &u, &v, (sy, sc, sc), w as u32, h as u32, colour).unwrap();
                let m = Matrix::of(colour);
                for row in (0..h).step_by(h.div_ceil(97)) {
                    for x in 0..w {
                        let c = m.scale * (y[row * sy + x] as i32 - m.offset);
                        let d = u[(row / 2) * sc + x / 2] as i32 - 128;
                        let e = v[(row / 2) * sc + x / 2] as i32 - 128;
                        let want = [
                            ((c + m.bu * d + 128) >> 8).clamp(0, 255) as u8,
                            ((c + m.gu * d + m.gv * e + 128) >> 8).clamp(0, 255) as u8,
                            ((c + m.rv * e + 128) >> 8).clamp(0, 255) as u8,
                            255,
                        ];
                        let at = (row * w + x) * 4;
                        assert_eq!(fast.bgra[at..at + 4], want, "{w}x{h} at {x},{row}");
                    }
                }
            }
        }
    }
}
