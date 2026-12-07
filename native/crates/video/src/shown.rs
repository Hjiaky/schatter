//! A decoded picture made ready to be drawn: from the decoder's own I420
//! planes straight to the red-first RGBA a window draws, at the size it is
//! drawn at, in one pass and into a buffer that is used again. A screen of
//! 1920×1080 that is drawn at 640×360 is never converted at 1920×1080.

use crate::{Colour, MAX_DIMENSION, clamp_u8};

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

    #[inline(always)]
    fn put(&self, luma: u8, d: i32, e: i32, p: &mut [u8; 4]) {
        let c = self.scale * (luma as i32 - self.offset);
        p[0] = clamp_u8((c + self.rv * e + 128) >> 8);
        p[1] = clamp_u8((c + self.gu * d + self.gv * e + 128) >> 8);
        p[2] = clamp_u8((c + self.bu * d + 128) >> 8);
        p[3] = 255;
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

/// `1 / n` with sixteen bits behind the point.
fn inverse(n: usize) -> u64 {
    let n = n.max(1) as u64;
    ((1 << 16) + n / 2) / n
}

impl Yuv<'_> {
    /// The picture at `width`×`height` (each brought into 1 and the
    /// picture's own: it is made smaller, never larger) as RGBA, red
    /// first, alpha 255, rows top first and without padding, into `out`,
    /// which is cleared first and keeps its allocation. Made smaller, each
    /// pixel is the average of those it stands for (luma and chroma alike),
    /// which keeps small text legible. Says the size it was made at.
    ///
    /// `Err` when the picture is empty or larger than [`MAX_DIMENSION`], or
    /// a stride or a plane is too short for it.
    pub fn to_rgba(&self, width: u32, height: u32, out: &mut Vec<u8>) -> Result<(u32, u32), String> {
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
        out.clear();
        out.resize(tw * th * 4, 0);
        let m = Matrix::of(self.colour);
        if (tw, th) == (w, h) {
            self.whole(&m, out);
        } else {
            self.smaller(&m, tw, th, out);
        }
        Ok((tw as u32, th as u32))
    }

    /// At its own size: each 2×2 block takes its one chroma sample.
    fn whole(&self, m: &Matrix, out: &mut [u8]) {
        let (w, cw) = (self.width as usize, (self.width as usize).div_ceil(2));
        let (sy, su, sv) = self.strides;
        for (row, line) in out.chunks_exact_mut(w * 4).enumerate() {
            let y_row = &self.y[row * sy..row * sy + w];
            let u_row = &self.u[(row / 2) * su..(row / 2) * su + cw];
            let v_row = &self.v[(row / 2) * sv..(row / 2) * sv + cw];
            let (pairs, last) = line.as_chunks_mut::<8>();
            let (luma_pairs, luma_last) = y_row.as_chunks::<2>();
            for (((px, ys), &cu), &cv) in pairs.iter_mut().zip(luma_pairs).zip(u_row).zip(v_row) {
                let (d, e) = (cu as i32 - 128, cv as i32 - 128);
                let (a, b) = px.split_at_mut(4);
                m.put(ys[0], d, e, a.try_into().expect("four bytes"));
                m.put(ys[1], d, e, b.try_into().expect("four bytes"));
            }
            // An odd width: its last pixel has a chroma sample of its own.
            if let (Some(&luma), Ok(p)) = (luma_last.first(), <&mut [u8; 4]>::try_from(last)) {
                let (d, e) = (u_row[cw - 1] as i32 - 128, v_row[cw - 1] as i32 - 128);
                m.put(luma, d, e, p);
            }
        }
    }

    /// Smaller: each target pixel averages the luma and the chroma of the
    /// part of the picture it stands for.
    fn smaller(&self, m: &Matrix, tw: usize, th: usize, out: &mut [u8]) {
        let (w, h) = (self.width as usize, self.height as usize);
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        let (sy, su, sv) = self.strides;
        let (columns, rows) = (spans(w, tw), spans(h, th));
        // Chroma has a span of its own for each target column and row,
        // at least one sample wide (a target finer than the chroma takes
        // the sample it falls in).
        let (chroma_columns, chroma_rows) = (spans(cw, tw.min(cw)), spans(ch, th.min(ch)));
        let chroma_of = |i: usize, target: usize, source: usize| i * source.min(target) / target;
        let x_inverse: Vec<u64> = columns.iter().map(|&(a, b)| inverse(b - a)).collect();
        let cx_of: Vec<usize> = (0..tw).map(|i| chroma_of(i, tw, cw)).collect();
        let cx_inverse: Vec<u64> = chroma_columns.iter().map(|&(a, b)| inverse(b - a)).collect();
        let mut luma = vec![0u32; tw];
        let (mut cu, mut cv) = (vec![0u32; chroma_columns.len()], vec![0u32; chroma_columns.len()]);
        for (ty, (&(y0, y1), line)) in rows.iter().zip(out.chunks_exact_mut(tw * 4)).enumerate() {
            luma.fill(0);
            for r in y0..y1 {
                let src = &self.y[r * sy..r * sy + w];
                for (sum, &(x0, x1)) in luma.iter_mut().zip(&columns) {
                    *sum += src[x0..x1].iter().map(|&b| u32::from(b)).sum::<u32>();
                }
            }
            let (c0, c1) = chroma_rows[chroma_of(ty, th, ch)];
            cu.fill(0);
            cv.fill(0);
            for r in c0..c1 {
                let (u_src, v_src) = (&self.u[r * su..r * su + cw], &self.v[r * sv..r * sv + cw]);
                for ((su, sv), &(x0, x1)) in cu.iter_mut().zip(cv.iter_mut()).zip(&chroma_columns) {
                    *su += u_src[x0..x1].iter().map(|&b| u32::from(b)).sum::<u32>();
                    *sv += v_src[x0..x1].iter().map(|&b| u32::from(b)).sum::<u32>();
                }
            }
            let y_inverse = inverse(y1 - y0);
            let c_inverse = inverse(c1 - c0);
            let mean = |sum: u32, a: u64, b: u64| -> i32 {
                let once = (u64::from(sum) * a + (1 << 15)) >> 16;
                ((once * b + (1 << 15)) >> 16).min(255) as i32
            };
            for (tx, p) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let luma = mean(luma[tx], x_inverse[tx], y_inverse) as u8;
                let cx = cx_of[tx];
                let d = mean(cu[cx], cx_inverse[cx], c_inverse) - 128;
                let e = mean(cv[cx], cx_inverse[cx], c_inverse) - 128;
                m.put(luma, d, e, p);
            }
        }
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
        for (w, h) in [(6u32, 4u32), (5, 3), (1, 1), (2, 7)] {
            let (cw, ch) = (w.div_ceil(2) as usize, h.div_ceil(2) as usize);
            let y: Vec<u8> = (0..w * h).map(|n| (n * 37 % 251) as u8).collect();
            let u: Vec<u8> = (0..cw * ch).map(|n| (n * 53 % 256) as u8).collect();
            let v: Vec<u8> = (0..cw * ch).map(|n| (200 - n * 11 % 150) as u8).collect();
            for colour in [Colour::default(), Colour { full_range: true, bt709: true }] {
                let strides = (w as usize, cw, cw);
                let blue_first = crate::i420_to_bgra_as(&y, &u, &v, strides, w, h, colour).unwrap();
                let mut out = vec![1, 2, 3];
                let made = Yuv { y: &y, u: &u, v: &v, strides, width: w, height: h, colour }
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

    #[test]
    fn made_smaller_each_pixel_is_the_average_of_its_part() {
        // Columns of 0 and 254 side by side: halved, every pixel is grey.
        let p = picture(8, 4, |x, _| if x % 2 == 0 { 0 } else { 254 });
        let mut out = Vec::new();
        assert_eq!(yuv(&p, 8, 4).to_rgba(4, 2, &mut out).unwrap(), (4, 2));
        assert!(out.as_chunks::<4>().0.iter().all(|px| px == &[127, 127, 127, 255]), "{out:?}");
        // A third, and sizes that do not divide: still within the range of
        // what was averaged, and the right size.
        let p = picture(1920, 1080, |x, y| ((x + y) % 256) as u8);
        assert_eq!(yuv(&p, 1920, 1080).to_rgba(640, 360, &mut out).unwrap(), (640, 360));
        assert_eq!(out.len(), 640 * 360 * 4);
        assert_eq!(yuv(&p, 1920, 1080).to_rgba(333, 187, &mut out).unwrap(), (333, 187));
        assert_eq!(out.len(), 333 * 187 * 4);
        // Never larger than itself, and never empty.
        assert_eq!(yuv(&p, 1920, 1080).to_rgba(4000, 0, &mut out).unwrap(), (1920, 1));
        let odd = picture(7, 5, |_, _| 100);
        assert_eq!(yuv(&odd, 7, 5).to_rgba(3, 2, &mut out).unwrap(), (3, 2));
        assert!(out.as_chunks::<4>().0.iter().all(|px| px == &[100, 100, 100, 255]));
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
}
