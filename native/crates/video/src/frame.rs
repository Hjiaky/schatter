//! A picture as an encoder takes it, made from the screen in one pass:
//! brought to size and to I420 together, on a few threads, into a buffer
//! that is used again. What comes out is what [`crate::fit`] and then
//! [`crate::bgra_to_i420`] make of the same picture, byte for byte.

use crate::{MAX_DIMENSION, Picture, clamp_u8};

/// A picture in I420 (BT.601, limited range): the Y plane (`width * height`
/// bytes), then U, then V (`width/2 * height/2` each), without padding.
/// Width and height are even.
#[derive(Clone, Default, PartialEq)]
pub struct I420 {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl std::fmt::Debug for I420 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "I420({}x{})", self.width, self.height)
    }
}

impl I420 {
    /// Y, U and V. Empty planes when `data` does not match the size.
    pub fn planes(&self) -> (&[u8], &[u8], &[u8]) {
        let (w, h) = (self.width as usize, self.height as usize);
        let chroma = (w / 2) * (h / 2);
        if w % 2 != 0 || h % 2 != 0 || self.data.len() != w * h + 2 * chroma {
            return (&[], &[], &[]);
        }
        let (y, rest) = self.data.split_at(w * h);
        let (u, v) = rest.split_at(chroma);
        (y, u, v)
    }
}

/// The size [`crate::fit`] gives a picture of `width`×`height` that may be
/// at most `max_width`×`max_height`: its shape kept, both even, 2 at least.
pub fn fitted_size(width: u32, height: u32, max_width: u32, max_height: u32) -> (u32, u32) {
    let (w, h) = (width.max(1) as u64, height.max(1) as u64);
    let (max_w, max_h) = (max_width.max(2) as u64, max_height.max(2) as u64);
    let (mut tw, mut th) = (w, h);
    if w > max_w || h > max_h {
        if w * max_h > h * max_w {
            tw = max_w;
            th = h * max_w / w;
        } else {
            th = max_h;
            tw = w * max_h / h;
        }
    }
    (((tw & !1).max(2)) as u32, ((th & !1).max(2)) as u32)
}

/// The source columns or rows that make up each target column or row.
fn spans(source: usize, target: usize) -> Vec<(usize, usize)> {
    (0..target)
        .map(|i| {
            let start = (i * source / target).min(source - 1);
            let end = ((i + 1) * source / target).clamp(start + 1, source);
            (start, end)
        })
        .collect()
}

/// Threads a picture is worth: none of its own below a quarter of a
/// million pixels, four at most, and never all the machine has.
pub fn threads_for(width: u32, height: u32) -> usize {
    if u64::from(width) * u64::from(height) < 250_000 {
        return 1;
    }
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    (cores / 2).clamp(1, 4)
}

/// `picture`, no larger than `max_width`×`max_height`, as I420 into `out`,
/// whose buffer is used again. `threads`: how many work on it (see
/// [`threads_for`]); 0 and 1 are this thread alone. `Err` for a picture
/// that is empty, too large or whose bytes do not match its size.
pub fn to_i420(
    picture: &Picture,
    max_width: u32,
    max_height: u32,
    threads: usize,
    out: &mut I420,
) -> Result<(), String> {
    let (w, h) = (picture.width as usize, picture.height as usize);
    if w == 0 || h == 0 {
        return Err("picture is empty".into());
    }
    if picture.width > MAX_DIMENSION || picture.height > MAX_DIMENSION {
        return Err(format!("picture of {w}x{h} is too large"));
    }
    if picture.bgra.len() != w * h * 4 {
        return Err(format!(
            "picture of {w}x{h} needs {} bytes, got {}",
            w * h * 4,
            picture.bgra.len()
        ));
    }
    let (tw, th) = fitted_size(picture.width, picture.height, max_width, max_height);
    let (tw, th) = (tw as usize, th as usize);
    let (cw, ch) = (tw / 2, th / 2);
    out.width = tw as u32;
    out.height = th as u32;
    out.data.resize(tw * th + 2 * cw * ch, 0);
    let scaled = (tw, th) != (w, h);
    let columns = if scaled { spans(w, tw) } else { Vec::new() };
    let rows = if scaled { spans(h, th) } else { Vec::new() };
    let (y_plane, chroma) = out.data.split_at_mut(tw * th);
    let (u_plane, v_plane) = chroma.split_at_mut(cw * ch);
    // Bands of whole pairs of rows, one a thread.
    let threads = threads.clamp(1, 8).min(ch);
    let band = ch.div_ceil(threads);
    let bands = y_plane
        .chunks_mut(band * 2 * tw)
        .zip(u_plane.chunks_mut(band * cw))
        .zip(v_plane.chunks_mut(band * cw))
        .enumerate();
    let work = |at: usize, y: &mut [u8], u: &mut [u8], v: &mut [u8]| {
        let first = at * band * 2;
        // Two rows of the picture at its new size, B G R.
        let mut pair = vec![0u8; if scaled { tw * 6 } else { 0 }];
        let mut sums = vec![[0u32; 3]; if scaled { tw } else { 0 }];
        let mut tall = vec![0u16; if scaled { w * 4 } else { 0 }];
        let pairs = y
            .chunks_exact_mut(tw * 2)
            .zip(u.chunks_exact_mut(cw).zip(v.chunks_exact_mut(cw)));
        for (n, (y_rows, (u_row, v_row))) in pairs.enumerate() {
            let row = first + n * 2;
            let (y_top, y_bottom) = y_rows.split_at_mut(tw);
            if scaled {
                for (half, out) in pair.chunks_exact_mut(tw * 3).enumerate() {
                    let (y0, y1) = rows[row + half];
                    let lines = &picture.bgra[y0 * w * 4..y1 * w * 4];
                    shrink(lines, w, &columns, &mut tall, &mut sums, out);
                }
                let (top, bottom) = pair.split_at(tw * 3);
                colours::<3>(top, bottom, y_top, y_bottom, u_row, v_row);
            } else {
                let top = &picture.bgra[row * w * 4..(row + 1) * w * 4];
                let bottom = &picture.bgra[(row + 1) * w * 4..(row + 2) * w * 4];
                colours::<4>(top, bottom, y_top, y_bottom, u_row, v_row);
            }
        }
    };
    if threads == 1 {
        for (at, ((y, u), v)) in bands {
            work(at, y, u, v);
        }
    } else {
        std::thread::scope(|scope| {
            let work = &work;
            for (at, ((y, u), v)) in bands {
                scope.spawn(move || work(at, y, u, v));
            }
        });
    }
    Ok(())
}

/// Some rows of a picture `w` wide, one under the other, as one row of the
/// picture at its new width: each pixel the mean of those it stands for,
/// B G R into `out`. `tall` (`w * 4`) and `sums` (a pixel of `out` each)
/// are room to work in.
fn shrink(
    lines: &[u8],
    w: usize,
    columns: &[(usize, usize)],
    tall: &mut [u16],
    sums: &mut [[u32; 3]],
    out: &mut [u8],
) {
    let high = lines.len() / (w * 4);
    if high <= 256 {
        // Down first, a column at a time (which a processor does many at
        // once), then across what is left.
        tall.fill(0);
        for line in lines.chunks_exact(w * 4) {
            for (sum, &byte) in tall.iter_mut().zip(line) {
                *sum += u16::from(byte);
            }
        }
        for ((&(x0, x1), sum), px) in columns
            .iter()
            .zip(sums.iter_mut())
            .zip(out.as_chunks_mut::<3>().0.iter_mut())
        {
            *sum = [0; 3];
            for part in tall[x0 * 4..x1 * 4].as_chunks::<4>().0 {
                sum[0] += u32::from(part[0]);
                sum[1] += u32::from(part[1]);
                sum[2] += u32::from(part[2]);
            }
            let count = ((x1 - x0) * high) as u32;
            *px = [
                mean(sum[0], count),
                mean(sum[1], count),
                mean(sum[2], count),
            ];
        }
        return;
    }
    // More rows than a sum of sixteen bits holds: pixel by pixel.
    sums.fill([0; 3]);
    for line in lines.chunks_exact(w * 4) {
        for (&(x0, x1), sum) in columns.iter().zip(sums.iter_mut()) {
            for px in line[x0 * 4..x1 * 4].as_chunks::<4>().0 {
                sum[0] += px[0] as u32;
                sum[1] += px[1] as u32;
                sum[2] += px[2] as u32;
            }
        }
    }
    for ((&(x0, x1), sum), px) in columns
        .iter()
        .zip(sums.iter())
        .zip(out.as_chunks_mut::<3>().0.iter_mut())
    {
        let count = ((x1 - x0) * high) as u32;
        *px = [
            mean(sum[0], count),
            mean(sum[1], count),
            mean(sum[2], count),
        ];
    }
}

/// `sum` of `count` bytes, as their rounded mean: `(sum + count / 2) /
/// count`, without dividing where few were summed (which is every size a
/// screen is brought to; the test goes through all of them).
#[inline]
fn mean(sum: u32, count: u32) -> u8 {
    match MEAN_TIMES.get(count as usize) {
        Some(&times) if count > 0 => (((sum + count / 2) * times) >> 24) as u8,
        _ => ((sum + count / 2) / count.max(1)) as u8,
    }
}

/// How many bytes [`mean`] takes the mean of without dividing, and what
/// it multiplies by for each number of them.
const MEAN_UP_TO: usize = 64;
const MEAN_TIMES: [u32; MEAN_UP_TO + 1] = {
    let mut table = [0u32; MEAN_UP_TO + 1];
    let mut n = 1;
    while n <= MEAN_UP_TO {
        table[n] = (1u32 << 24).div_ceil(n as u32);
        n += 1;
    }
    table
};

/// Two rows of pixels of `N` bytes each (B G R first) to two rows of Y and
/// one of U and V, as [`crate::bgra_to_i420`] does it.
#[inline]
fn colours<const N: usize>(
    top: &[u8],
    bottom: &[u8],
    y_top: &mut [u8],
    y_bottom: &mut [u8],
    u_row: &mut [u8],
    v_row: &mut [u8],
) {
    let luma = |px: &[u8; N]| {
        let (b, g, r) = (px[0] as i32, px[1] as i32, px[2] as i32);
        (((66 * r + 129 * g + 25 * b + 128) >> 8) + 16) as u8
    };
    for (px, y) in top.as_chunks::<N>().0.iter().zip(y_top.iter_mut()) {
        *y = luma(px);
    }
    for (px, y) in bottom.as_chunks::<N>().0.iter().zip(y_bottom.iter_mut()) {
        *y = luma(px);
    }
    let blocks = top
        .as_chunks::<N>()
        .0
        .as_chunks::<2>()
        .0
        .iter()
        .zip(bottom.as_chunks::<N>().0.as_chunks::<2>().0.iter());
    for (([a, b], [c, d]), (u, v)) in blocks.zip(u_row.iter_mut().zip(v_row.iter_mut())) {
        let mean = |i: usize| (a[i] as i32 + b[i] as i32 + c[i] as i32 + d[i] as i32 + 2) >> 2;
        let (b, g, r) = (mean(0), mean(1), mean(2));
        *u = clamp_u8(((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128);
        *v = clamp_u8(((112 * r - 94 * g - 18 * b + 128) >> 8) + 128);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bgra_to_i420, fit};

    fn noise(width: u32, height: u32, mut seed: u32) -> Picture {
        let mut bgra = vec![0u8; width as usize * height as usize * 4];
        for px in bgra.as_chunks_mut::<4>().0 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            *px = [
                (seed >> 8) as u8,
                (seed >> 16) as u8,
                (seed >> 24) as u8,
                255,
            ];
        }
        Picture {
            width,
            height,
            bgra,
        }
    }

    /// In one pass, on any number of threads, what the two steps make.
    #[test]
    fn one_pass_is_the_two_steps() {
        for (w, h, max_w, max_h) in [
            (640, 360, 1920, 1080),
            (641, 359, 1920, 1080),
            (1280, 720, 640, 360),
            (1000, 562, 853, 480),
            (333, 777, 200, 200),
            (3, 5, 1920, 1080),
            (1, 1, 2, 2),
            (2, 2, 2, 2),
            (1602, 1002, 1067, 667),
            (3840, 216, 1920, 108),
            (3840, 216, 1280, 72),
            (3840, 216, 960, 54),
            (3840, 216, 768, 44),
            (2560, 144, 1920, 108),
            (1920, 108, 1280, 72),
            (700, 500, 333, 333),
            // More than 256 rows into one, and as many columns.
            (8, 4000, 8, 4),
            (4000, 8, 4, 8),
        ] {
            let picture = noise(w, h, w * 31 + h);
            let fitted = fit(&picture, max_w, max_h);
            // An odd size that is not made smaller stays odd in `fit`, and
            // is no picture for an encoder; here it is brought to even.
            let (tw, th) = fitted_size(w, h, max_w, max_h);
            let want = if (fitted.width, fitted.height) == (tw, th) {
                bgra_to_i420(&fitted.bgra, tw, th).unwrap()
            } else {
                continue;
            };
            for threads in [0, 1, 2, 3, 4, 8, 99] {
                let mut out = I420::default();
                to_i420(&picture, max_w, max_h, threads, &mut out).unwrap();
                assert_eq!((out.width, out.height), (tw, th));
                assert!(out.data == want, "{w}x{h} to {tw}x{th} on {threads}");
            }
        }
    }

    #[test]
    fn the_mean_without_dividing_is_the_mean() {
        for count in 1..=200u32 {
            for sum in 0..=255 * count {
                assert_eq!(
                    u32::from(mean(sum, count)),
                    (sum + count / 2) / count,
                    "{sum} of {count}"
                );
            }
        }
    }

    #[test]
    fn the_buffer_is_used_again_and_fits_each_picture() {
        let mut out = I420::default();
        to_i420(&noise(640, 360, 1), 1920, 1080, 2, &mut out).unwrap();
        let big = out.data.capacity();
        to_i420(&noise(64, 36, 2), 1920, 1080, 2, &mut out).unwrap();
        assert_eq!(out.data.len(), 64 * 36 * 3 / 2);
        assert_eq!(out.data.capacity(), big);
        let (y, u, v) = out.planes();
        assert_eq!((y.len(), u.len(), v.len()), (64 * 36, 32 * 18, 32 * 18));
    }

    #[test]
    fn what_is_no_picture_is_refused() {
        let mut out = I420::default();
        let mut wrong = noise(64, 36, 3);
        wrong.bgra.pop();
        assert!(to_i420(&wrong, 64, 36, 1, &mut out).is_err());
        let empty = Picture {
            width: 0,
            height: 4,
            bgra: Vec::new(),
        };
        assert!(to_i420(&empty, 64, 36, 1, &mut out).is_err());
        let huge = Picture {
            width: MAX_DIMENSION + 1,
            height: 1,
            bgra: Vec::new(),
        };
        assert!(to_i420(&huge, 64, 36, 1, &mut out).is_err());
        // Planes of a frame whose bytes do not match are empty, not a panic.
        let odd = I420 {
            width: 4,
            height: 4,
            data: vec![0; 5],
        };
        assert_eq!(odd.planes().0.len(), 0);
    }
}
