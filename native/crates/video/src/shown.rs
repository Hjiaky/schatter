//! A decoded picture made ready to be drawn: from the decoder's own I420
//! planes straight to the red-first RGBA a window draws, at the size it is
//! drawn at, in one pass and into a buffer that is used again. A screen of
//! 1920×1080 that is drawn at 640×360 is never converted at 1920×1080.

use crate::simd::fastest;
use crate::{Colour, MAX_DIMENSION, clamp_u8, threads_for};

/// A picture as a decoder holds it, borrowed until its next frame: three
/// planes with their strides, its size, and how its colours are read.
#[derive(Clone, Copy)]
pub struct Yuv<'a> {
    pub y: &'a [u8],
    pub u: &'a [u8],
    pub v: &'a [u8],
    /// Bytes per row of Y, U and V.
    pub strides: (usize, usize, usize),
    pub width: u32,
    pub height: u32,
    pub colour: Colour,
}

/// Fixed point, eight bits behind the point: luma scale and offset, then
/// red from V, green from U and from V, blue from U.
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
        Self {
            scale,
            offset,
            rv,
            gu,
            gv,
            bu,
        }
    }

    /// One pixel. The numbers are bytes and constants below 600, so
    /// nothing here comes near the end of an `i32`: the arithmetic is
    /// written wrapping, which the release build does not check at every
    /// step (it checks overflow) and can do several at a time.
    #[inline(always)]
    fn put(&self, luma: u8, d: i32, e: i32, p: &mut [u8; 4]) {
        let c = self
            .scale
            .wrapping_mul((luma as i32).wrapping_sub(self.offset));
        let r = c.wrapping_add(self.rv.wrapping_mul(e)).wrapping_add(128);
        let g = c
            .wrapping_add(self.gu.wrapping_mul(d))
            .wrapping_add(self.gv.wrapping_mul(e))
            .wrapping_add(128);
        let b = c.wrapping_add(self.bu.wrapping_mul(d)).wrapping_add(128);
        *p = [clamp_u8(r >> 8), clamp_u8(g >> 8), clamp_u8(b >> 8), 255];
    }

    /// A row of pixels from a row of luma and the chroma of each pixel
    /// (less 128).
    #[inline(always)]
    fn row(&self, luma: &[u8], d: &[i32], e: &[i32], out: &mut [u8]) {
        let pixels = out.as_chunks_mut::<4>().0.iter_mut();
        for (((p, &y), &d), &e) in pixels.zip(luma).zip(d).zip(e) {
            self.put(y, d, e, p);
        }
    }
}

/// Adds a row of bytes to a row of sums. A sum holds a column of at most
/// [`MAX_DIMENSION`] bytes, far below the end of a `u32`: wrapping, so that
/// the release build (which checks overflow) adds many at a time.
#[inline(always)]
fn add_row(sums: &mut [u32], row: &[u8]) {
    for (sum, &b) in sums.iter_mut().zip(row) {
        *sum = sum.wrapping_add(u32::from(b));
    }
}

/// The sum of `sums[x0..x1]` (spans are one to a few wide); 0 outside.
#[inline(always)]
fn span_sum(sums: &[u32], x0: usize, x1: usize) -> u32 {
    match sums.get(x0..x1) {
        Some([a]) => *a,
        Some([a, b]) => a.wrapping_add(*b),
        Some([a, b, c]) => a.wrapping_add(*b).wrapping_add(*c),
        Some(more) => more.iter().fold(0u32, |s, &v| s.wrapping_add(v)),
        None => 0,
    }
}

/// The source columns or rows that make up each target column or row,
/// for a target no larger than the source: they follow each other and
/// cover the source.
fn spans(source: usize, target: usize) -> Vec<(usize, usize)> {
    (0..target)
        .map(|i| {
            let start = (i * source / target).min(source - 1);
            let end = ((i + 1) * source / target).clamp(start + 1, source);
            (start, end)
        })
        .collect()
}

impl Yuv<'_> {
    /// The picture at its own size, blue first (see
    /// [`crate::i420_to_bgra_as`]).
    pub(crate) fn to_bgra(self) -> Result<crate::Picture, String> {
        crate::i420_to_bgra_as(
            self.y,
            self.u,
            self.v,
            self.strides,
            self.width,
            self.height,
            self.colour,
        )
    }

    /// The picture at `width`×`height` (each brought into 1 and the
    /// picture's own: it is made smaller, never larger) as RGBA, red
    /// first, alpha 255, rows top first and without padding, into `out`,
    /// which keeps its allocation and is written over. Made smaller, each
    /// pixel is the average of those it stands for (luma and chroma alike),
    /// which keeps small text legible. Says the size it was made at.
    ///
    /// `Err` when the picture is empty or larger than [`MAX_DIMENSION`], or
    /// a stride or a plane is too short for it.
    pub fn to_rgba(
        &self,
        width: u32,
        height: u32,
        out: &mut Vec<u8>,
    ) -> Result<(u32, u32), String> {
        let (w, h) = (self.width as usize, self.height as usize);
        if w == 0 || h == 0 || self.width > MAX_DIMENSION || self.height > MAX_DIMENSION {
            return Err(format!("picture of {w}x{h} is not converted"));
        }
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        let (sy, su, sv) = self.strides;
        // The last row of a plane need not be padded to the stride.
        let long_enough = |plane: &[u8], stride: usize, row: usize, rows: usize| {
            stride >= row
                && (rows - 1)
                    .checked_mul(stride)
                    .and_then(|n| n.checked_add(row))
                    .is_some_and(|n| plane.len() >= n)
        };
        if !long_enough(self.y, sy, w, h)
            || !long_enough(self.u, su, cw, ch)
            || !long_enough(self.v, sv, cw, ch)
        {
            return Err(format!("planes are too short for {w}x{h}"));
        }
        let tw = (width as usize).clamp(1, w);
        let th = (height as usize).clamp(1, h);
        // Every byte is written below; what `resize` fills in is only for
        // a buffer that was smaller.
        out.resize(tw * th * 4, 0);
        let m = Matrix::of(self.colour);
        // Whole when it keeps its size, else the spans it is made from.
        let parts = ((tw, th) != (w, h)).then(|| Parts::new((w, h), (tw, th)));
        let parts = parts.as_ref();
        let band = th.div_ceil(threads_for(self.width, self.height).min(th));
        let one = |first: usize, out: &mut [u8]| match parts {
            None => fastest!(whole, whole_avx2, (self, m, first, out)),
            Some(parts) => fastest!(smaller, smaller_avx2, (self, m, parts, first, out)),
        };
        let mut bands = out.chunks_mut(band * tw * 4).enumerate();
        // The first band on this thread, which would only wait otherwise.
        let first = bands.next();
        if band == th {
            if let Some((_, out)) = first {
                one(0, out);
            }
        } else {
            std::thread::scope(|scope| {
                let one = &one;
                for (at, out) in bands {
                    scope.spawn(move || one(at * band, out));
                }
                if let Some((_, out)) = first {
                    one(0, out);
                }
            });
        }
        Ok((tw as u32, th as u32))
    }
}

/// What a smaller picture is made from: the source columns and rows of
/// each target one, of luma and of chroma, and which chroma column each
/// target column takes.
struct Parts {
    columns: Vec<(usize, usize)>,
    rows: Vec<(usize, usize)>,
    chroma_columns: Vec<(usize, usize)>,
    chroma_rows: Vec<(usize, usize)>,
    cx_of: Vec<usize>,
}

impl Parts {
    fn new((w, h): (usize, usize), (tw, th): (usize, usize)) -> Self {
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        // Chroma has a span of its own for each target column and row,
        // at least one sample wide (a target finer than the chroma takes
        // the sample it falls in).
        let (ctw, cth) = (tw.min(cw), th.min(ch));
        Self {
            columns: spans(w, tw),
            rows: spans(h, th),
            chroma_columns: spans(cw, ctw),
            chroma_rows: spans(ch, cth),
            cx_of: (0..tw).map(|i| i * ctw / tw).collect(),
        }
    }
}

/// Pixels a block of [`whole_row`] has: as many as the vector units take
/// in a few steps.
const BLOCK: usize = 16;

/// A row at its own size: whole blocks of [`BLOCK`] pixels first, each with
/// its chroma spread to every pixel before anything is computed (which is
/// what lets the compiler use vectors), then what is left, pixel by pixel.
#[inline(always)]
fn whole_row(m: Matrix, y: &[u8], u: &[u8], v: &[u8], out: &mut [u8]) {
    let blocks = y
        .as_chunks::<BLOCK>()
        .0
        .iter()
        .zip(u.as_chunks::<{ BLOCK / 2 }>().0)
        .zip(v.as_chunks::<{ BLOCK / 2 }>().0)
        .zip(out.as_chunks_mut::<{ BLOCK * 4 }>().0);
    let mut done = 0;
    for (((ys, us), vs), px) in blocks {
        let (mut d, mut e) = ([0i32; BLOCK], [0i32; BLOCK]);
        for i in 0..BLOCK {
            d[i] = i32::from(us[i / 2]).wrapping_sub(128);
            e[i] = i32::from(vs[i / 2]).wrapping_sub(128);
        }
        m.row(ys, &d, &e, px);
        done += BLOCK;
    }
    let rest = y.iter().zip(out.as_chunks_mut::<4>().0).enumerate();
    for (x, (&luma, px)) in rest.skip(done) {
        if let (Some(&cu), Some(&cv)) = (u.get(x / 2), v.get(x / 2)) {
            m.put(luma, i32::from(cu) - 128, i32::from(cv) - 128, px);
        }
    }
}

/// At its own size, the rows from `first` on that `out` has room for: each
/// 2×2 block takes its one chroma sample.
#[inline(always)]
fn whole(p: &Yuv, m: Matrix, first: usize, out: &mut [u8]) {
    let (w, cw) = (p.width as usize, (p.width as usize).div_ceil(2));
    let (sy, su, sv) = p.strides;
    for (i, line) in out.chunks_exact_mut(w * 4).enumerate() {
        let row = first + i;
        whole_row(
            m,
            &p.y[row * sy..row * sy + w],
            &p.u[(row / 2) * su..(row / 2) * su + cw],
            &p.v[(row / 2) * sv..(row / 2) * sv + cw],
            line,
        );
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn whole_avx2(p: &Yuv, m: Matrix, first: usize, out: &mut [u8]) {
    whole(p, m, first, out);
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn smaller_avx2(p: &Yuv, m: Matrix, parts: &Parts, first: usize, out: &mut [u8]) {
    smaller(p, m, parts, first, out);
}

/// Smaller, the target rows from `first` on that `out` has room for: each
/// target pixel averages the luma and the chroma of the part of the picture
/// it stands for. The rows of a target row are added first, whole (which
/// the compiler does many at a time), then the columns of each target
/// pixel, once a target row.
#[inline(always)]
fn smaller(p: &Yuv, m: Matrix, parts: &Parts, first: usize, out: &mut [u8]) {
    let Parts {
        columns,
        rows,
        chroma_columns,
        chroma_rows,
        cx_of,
    } = parts;
    let (w, cw) = (p.width as usize, (p.width as usize).div_ceil(2));
    let (sy, su, sv) = p.strides;
    let (tw, th) = (columns.len(), rows.len());
    let (ctw, cth) = (chroma_columns.len(), chroma_rows.len());
    // The sums of a row's columns, and of its chroma.
    let mut luma = vec![0u32; w];
    let (mut u_sum, mut v_sum) = (vec![0u32; cw], vec![0u32; cw]);
    let (mut u_row, mut v_row) = (vec![0i32; ctw], vec![0i32; ctw]);
    // A target row: its luma, and the chroma of each of its pixels.
    let mut y_line = vec![0u8; tw];
    let (mut d_line, mut e_line) = (vec![0i32; tw], vec![0i32; tw]);
    // 1 / (columns × rows) with 24 bits behind the point, by the
    // height of a row (there are two at most) and the column.
    let mut inverses: Vec<(usize, Vec<u64>)> = Vec::with_capacity(2);
    let inverses_for = |spans: &[(usize, usize)], height: usize| -> Vec<u64> {
        spans
            .iter()
            .map(|&(a, b)| {
                let n = ((b - a) * height).max(1) as u64;
                ((1 << 24) + n / 2) / n
            })
            .collect()
    };
    let mut chroma_inverses: Vec<(usize, Vec<u64>)> = Vec::with_capacity(2);
    let mean =
        |sum: u32, inverse: u64| ((u64::from(sum) * inverse + (1 << 23)) >> 24).min(255) as i32;
    let mut chroma_at = usize::MAX;
    for ((ty, &(y0, y1)), line) in rows
        .iter()
        .enumerate()
        .skip(first)
        .zip(out.chunks_exact_mut(tw * 4))
    {
        luma.fill(0);
        for r in y0..y1 {
            let src = &p.y[r * sy..r * sy + w];
            add_row(&mut luma, src);
        }
        let height = y1 - y0;
        if !inverses.iter().any(|(n, _)| *n == height) {
            inverses.push((height, inverses_for(columns, height)));
        }
        let inverse = &inverses
            .iter()
            .find(|(n, _)| *n == height)
            .expect("made above")
            .1;
        // Chroma rows change at most every target row; summed once.
        let crow = ty * cth / th;
        let crow_changed = crow != chroma_at;
        if crow_changed {
            chroma_at = crow;
            let (c0, c1) = chroma_rows[crow];
            u_sum.fill(0);
            v_sum.fill(0);
            for r in c0..c1 {
                let (us, vs) = (&p.u[r * su..r * su + cw], &p.v[r * sv..r * sv + cw]);
                add_row(&mut u_sum, us);
                add_row(&mut v_sum, vs);
            }
            let cheight = c1 - c0;
            if !chroma_inverses.iter().any(|(n, _)| *n == cheight) {
                chroma_inverses.push((cheight, inverses_for(chroma_columns, cheight)));
            }
            let cinverse = &chroma_inverses
                .iter()
                .find(|(n, _)| *n == cheight)
                .expect("made above")
                .1;
            for (k, &(x0, x1)) in chroma_columns.iter().enumerate() {
                u_row[k] = mean(span_sum(&u_sum, x0, x1), cinverse[k]) - 128;
                v_row[k] = mean(span_sum(&v_sum, x0, x1), cinverse[k]) - 128;
            }
        }
        for ((y, &(x0, x1)), &inverse) in y_line.iter_mut().zip(columns).zip(inverse) {
            *y = mean(span_sum(&luma, x0, x1), inverse) as u8;
        }
        if crow_changed {
            for ((d, e), &cx) in d_line.iter_mut().zip(e_line.iter_mut()).zip(cx_of) {
                (*d, *e) = (
                    u_row.get(cx).copied().unwrap_or(0),
                    v_row.get(cx).copied().unwrap_or(0),
                );
            }
        }
        m.row(&y_line, &d_line, &e_line, line);
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: usize, h: usize, at: impl Fn(usize, usize) -> u8) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        let y = (0..w * h).map(|n| at(n % w, n / w)).collect();
        (y, vec![128; cw * ch], vec![128; cw * ch])
    }

    fn yuv<'a>(p: &'a (Vec<u8>, Vec<u8>, Vec<u8>), w: u32, h: u32) -> Yuv<'a> {
        Yuv {
            y: &p.0,
            u: &p.1,
            v: &p.2,
            strides: (w as usize, w.div_ceil(2) as usize, w.div_ceil(2) as usize),
            width: w,
            height: h,
            colour: Colour {
                full_range: true,
                bt709: false,
            },
        }
    }

    #[test]
    fn at_its_own_size_it_is_what_the_blue_first_picture_was() {
        for (w, h) in [(6u32, 4u32), (5, 3), (1, 1), (2, 7), (37, 5), (64, 4)] {
            let (cw, ch) = (w.div_ceil(2) as usize, h.div_ceil(2) as usize);
            let y: Vec<u8> = (0..w * h).map(|n| (n * 37 % 251) as u8).collect();
            let u: Vec<u8> = (0..cw * ch).map(|n| (n * 53 % 256) as u8).collect();
            let v: Vec<u8> = (0..cw * ch).map(|n| (200 - n * 11 % 150) as u8).collect();
            for colour in [
                Colour::default(),
                Colour {
                    full_range: true,
                    bt709: true,
                },
            ] {
                let strides = (w as usize, cw, cw);
                let blue_first = crate::i420_to_bgra_as(&y, &u, &v, strides, w, h, colour).unwrap();
                let mut out = vec![1, 2, 3];
                let made = Yuv {
                    y: &y,
                    u: &u,
                    v: &v,
                    strides,
                    width: w,
                    height: h,
                    colour,
                }
                .to_rgba(w, h, &mut out)
                .unwrap();
                assert_eq!(made, (w, h));
                let swapped: Vec<u8> = blue_first
                    .bgra
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|p| [p[2], p[1], p[0], p[3]])
                    .collect();
                assert_eq!(out, swapped, "{w}x{h} {colour:?}");
            }
        }
    }

    /// Cut into bands, on several threads and in vector code where the
    /// processor has it, a picture is what one pass of the plain loops
    /// makes of it, also in a buffer that held another.
    #[test]
    fn bands_and_vector_code_give_the_same_bytes() {
        let mut seed = 0x2545_f491u32;
        let mut noise = |len: usize| -> Vec<u8> {
            (0..len)
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    (seed >> 24) as u8
                })
                .collect()
        };
        for (w, h, tw, th) in [
            (37usize, 21usize, 37, 21),
            (1001, 603, 1001, 603),
            (1280, 720, 1280, 720),
            (1280, 720, 853, 480),
            (1280, 720, 640, 360),
            (1001, 603, 333, 7),
            (1280, 720, 1279, 1),
        ] {
            let half = w.div_ceil(2) * h.div_ceil(2);
            let planes = (noise(w * h), noise(half), noise(half));
            let yuv = yuv(&planes, w as u32, h as u32);
            let mut out = noise(1280 * 720 * 4 + 5);
            yuv.to_rgba(tw as u32, th as u32, &mut out).unwrap();
            let mut want = vec![0; tw * th * 4];
            let m = Matrix::of(yuv.colour);
            if (tw, th) == (w, h) {
                whole(&yuv, m, 0, &mut want);
            } else {
                smaller(&yuv, m, &Parts::new((w, h), (tw, th)), 0, &mut want);
            }
            assert!(out == want, "{w}x{h} to {tw}x{th}");
        }
    }

    #[test]
    fn made_smaller_each_pixel_is_the_average_of_its_part() {
        // Columns of 0 and 254 side by side: halved, every pixel is grey.
        let p = picture(8, 4, |x, _| if x % 2 == 0 { 0 } else { 254 });
        let mut out = Vec::new();
        assert_eq!(yuv(&p, 8, 4).to_rgba(4, 2, &mut out).unwrap(), (4, 2));
        assert!(
            out.as_chunks::<4>()
                .0
                .iter()
                .all(|px| px == &[127, 127, 127, 255]),
            "{out:?}"
        );
        // A third, and sizes that do not divide: still within the range of
        // what was averaged, and the right size.
        let p = picture(1920, 1080, |x, y| ((x + y) % 256) as u8);
        assert_eq!(
            yuv(&p, 1920, 1080).to_rgba(640, 360, &mut out).unwrap(),
            (640, 360)
        );
        assert_eq!(out.len(), 640 * 360 * 4);
        assert_eq!(
            yuv(&p, 1920, 1080).to_rgba(333, 187, &mut out).unwrap(),
            (333, 187)
        );
        assert_eq!(out.len(), 333 * 187 * 4);
        // Never larger than itself, and never empty.
        assert_eq!(
            yuv(&p, 1920, 1080).to_rgba(4000, 0, &mut out).unwrap(),
            (1920, 1)
        );
        let odd = picture(7, 5, |_, _| 100);
        assert_eq!(yuv(&odd, 7, 5).to_rgba(3, 2, &mut out).unwrap(), (3, 2));
        assert!(
            out.as_chunks::<4>()
                .0
                .iter()
                .all(|px| px == &[100, 100, 100, 255])
        );
    }

    #[test]
    fn planes_that_do_not_hold_the_picture_are_refused() {
        let p = picture(4, 4, |_, _| 0);
        let mut out = Vec::new();
        let mut short = yuv(&p, 4, 4);
        short.y = &p.0[..15];
        assert!(short.to_rgba(4, 4, &mut out).is_err());
        let mut narrow = yuv(&p, 4, 4);
        narrow.strides.1 = 1;
        assert!(narrow.to_rgba(2, 2, &mut out).is_err());
        assert!(yuv(&p, 0, 4).to_rgba(2, 2, &mut out).is_err());
        let mut huge = yuv(&p, 4, 4);
        huge.width = MAX_DIMENSION + 1;
        assert!(huge.to_rgba(2, 2, &mut out).is_err());
    }

    /// How long a picture takes, in a release build:
    /// `cargo test --release -p schatter-video -- --ignored --nocapture how_long`.
    #[test]
    #[ignore]
    fn how_long_a_picture_takes() {
        for ((w, h), (tw, th)) in [
            ((1280, 720), (1280, 720)),
            ((1280, 720), (800, 450)),
            ((1920, 1080), (1920, 1080)),
            ((1920, 1080), (1280, 720)),
            ((1920, 1080), (800, 450)),
            ((1280, 720), (420, 236)),
        ] {
            let p = picture(w as usize, h as usize, |x, y| ((x * 7 + y * 3) % 256) as u8);
            let mut out = Vec::new();
            let began = std::time::Instant::now();
            for _ in 0..50 {
                yuv(&p, w, h).to_rgba(tw, th, &mut out).unwrap();
            }
            println!(
                "{w}x{h} to {tw}x{th}: {:.2} ms",
                began.elapsed().as_secs_f64() * 1000.0 / 50.0
            );
        }
    }
}
