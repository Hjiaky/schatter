//! Making a captured screen smaller before it is encoded: a box filter
//! (each pixel the average of the source pixels under it), which keeps thin
//! strokes and small text visible where sampling would drop them.
//!
//! Every picture of a share that is sent smaller than the screen goes
//! through here, so it is written for speed the way `convert` is: plain
//! loops the compiler turns into vector code, compiled a second time for
//! AVX2 and chosen when the processor has it, and a large picture cut into
//! bands of rows that are scaled side by side. The source is read once, row
//! by row: the rows under a target row are added up first (whole rows, which
//! vectorises), and only then are the columns of that one sum gathered.
//! Halving, the usual case of a 4K screen sent at 1080p, has a path of its
//! own, and so does anything between halving and the full size (1440p sent
//! at 1080p), where an average is of at most four pixels. All of it is whole-number arithmetic, and every path gives the same
//! bytes as the pixel-by-pixel definition in `slow`.

use crate::Picture;

/// The most bands a picture is cut into, and so the most threads that scale
/// one at a time.
const MAX_BANDS: usize = 4;

/// Source pixels a band reads at least: below that a thread costs more
/// than it saves.
const BAND_PIXELS: usize = 320 * 1024;

/// How many bands a picture of `pixels` source pixels is cut into.
fn bands(pixels: usize) -> usize {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    (pixels / BAND_PIXELS).clamp(1, MAX_BANDS).min(cores)
}

/// The shift behind the point of the reciprocals the averages are taken
/// with. Exact for every count up to `MAX_COUNT` (see `Reciprocal`).
const SHIFT: u32 = 40;

/// The most source pixels under one target pixel for the fast path; beyond
/// it (a picture made more than 256 times smaller) `slow` does the work.
const MAX_COUNT: usize = 1 << 16;

/// The most source rows under one target row for the fast path: their sum
/// of a channel, at most 255 each, has to fit in sixteen bits.
const MAX_ROWS: usize = 257;

/// A smaller copy that fits in `max_width` × `max_height`, keeping the aspect
/// ratio (as far as whole, even numbers allow), with even width and height.
/// Never larger than the source; a picture that already fits and is even
/// comes back as a copy, one that fits but is odd loses its odd pixel by
/// being scaled. Pixels are averaged (a box filter), which keeps small text
/// legible when a screen is scaled down.
///
/// Edge cases: the result is never smaller than 2×2, so limits below 2 count
/// as 2, and a source that is one pixel wide or high comes back two pixels
/// wide or high. A picture whose `bgra` does not match its size, or that is
/// empty, comes back unchanged.
pub fn fit(picture: &Picture, max_width: u32, max_height: u32) -> Picture {
    scaled(picture, max_width, max_height).unwrap_or_else(|| picture.clone())
}

/// [`fit`] for a picture that is given away: one that already fits is
/// handed back as it is, not copied. A screen shared at its own size goes
/// through here untouched.
pub fn fit_owned(picture: Picture, max_width: u32, max_height: u32) -> Picture {
    scaled(&picture, max_width, max_height).unwrap_or(picture)
}

/// The size [`fit`] makes of a picture, or `None` where the picture is to
/// stay as it is.
fn target(picture: &Picture, max_width: u32, max_height: u32) -> Option<(usize, usize)> {
    let (w, h) = (picture.width as u64, picture.height as u64);
    if w == 0 || h == 0 || w.checked_mul(h * 4) != Some(picture.bgra.len() as u64) {
        return None;
    }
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
    let tw = (tw & !1).max(2);
    let th = (th & !1).max(2);
    if (tw, th) == (w, h) {
        return None;
    }
    Some((tw as usize, th as usize))
}

/// The smaller copy [`fit`] makes, or `None` where the picture is to stay
/// as it is.
fn scaled(picture: &Picture, max_width: u32, max_height: u32) -> Option<Picture> {
    let (tw, th) = target(picture, max_width, max_height)?;
    let (w, h) = (picture.width as usize, picture.height as usize);
    let mut bgra = vec![0u8; tw * th * 4];
    scale(&picture.bgra, w, h, &mut bgra, tw, th, Path::best(w * h));
    Some(Picture {
        width: tw as u32,
        height: th as u32,
        bgra,
    })
}

/// The source columns or rows, `start..end`, that make up each target
/// column or row. A source of one pixel makes two of the same.
fn spans(source: usize, target: usize) -> Vec<(usize, usize)> {
    (0..target)
        .map(|i| {
            let start = (i * source / target).min(source - 1);
            let end = ((i + 1) * source / target).clamp(start + 1, source);
            (start, end)
        })
        .collect()
}

/// How a picture is scaled: in how many bands, and whether with AVX2. Only
/// the tests choose anything but the best.
#[derive(Clone, Copy)]
struct Path {
    bands: usize,
    avx2: bool,
}

impl Path {
    fn best(pixels: usize) -> Path {
        #[cfg(target_arch = "x86_64")]
        let avx2 = std::arch::is_x86_feature_detected!("avx2");
        #[cfg(not(target_arch = "x86_64"))]
        let avx2 = false;
        Path {
            bands: bands(pixels),
            avx2,
        }
    }
}

/// Runs a band function compiled for AVX2 where `avx2` says the processor
/// has it, and as it is otherwise.
macro_rules! fastest {
    ($avx2:expr, $plain:ident, $fast:ident, ($($arg:expr),*)) => {{
        #[cfg(target_arch = "x86_64")]
        if $avx2 {
            // SAFETY: `avx2` is only true where the processor was asked.
            unsafe { $fast($($arg),*) };
        } else {
            $plain($($arg),*);
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            let _ = $avx2;
            $plain($($arg),*);
        }
    }};
}

/// `w`×`h` pixels of `src` scaled into `tw`×`th` of `out` (all of them,
/// alpha 255).
fn scale(src: &[u8], w: usize, h: usize, out: &mut [u8], tw: usize, th: usize, path: Path) {
    let columns = spans(w, tw);
    let rows = spans(h, th);
    let widest = columns.iter().map(|&(x0, x1)| x1 - x0).max().unwrap_or(1);
    let tallest = rows.iter().map(|&(y0, y1)| y1 - y0).max().unwrap_or(1);
    if tallest > MAX_ROWS || widest * tallest > MAX_COUNT {
        slow(src, w, &columns, &rows, out);
        return;
    }
    let kind = if w == 2 * tw && h == 2 * th {
        Kind::Halve
    } else if widest <= 2 && tallest <= 2 {
        Kind::Short(columns.iter().map(|&(x0, x1)| [x0, x1 - 1]).collect())
    } else {
        let columns = columns.iter().map(|&(x0, x1)| Column {
            start: x0 * 4,
            len: x1 - x0,
        });
        Kind::General(columns.collect())
    };

    // Bands of whole target rows, the last one taking what is left over.
    let n = path.bands.clamp(1, MAX_BANDS).min(th);
    let per = th.div_ceil(n);
    let one = |first: usize, out: &mut [u8]| {
        let rows = &rows[first..(first + per).min(th)];
        match &kind {
            Kind::Halve => fastest!(path.avx2, halve, halve_avx2, (src, w, first, out)),
            Kind::Short(pairs) => {
                let mut acc = vec![0u16; w * 4];
                let (pairs, acc) = (&pairs[..], &mut acc[..]);
                fastest!(
                    path.avx2,
                    short,
                    short_avx2,
                    (src, w, rows, pairs, acc, out)
                );
            }
            Kind::General(columns) => {
                let mut acc = vec![0u16; w * 4];
                let (columns, acc) = (&columns[..], &mut acc[..]);
                fastest!(
                    path.avx2,
                    band,
                    band_avx2,
                    (src, w, rows, columns, acc, out)
                );
            }
        }
    };
    let mut work = out.chunks_mut(per * tw * 4).enumerate();
    if n == 1 {
        for (i, out) in work {
            one(i * per, out);
        }
    } else {
        // The last band is scaled on this thread, which would otherwise
        // only wait.
        let last = work.next_back();
        std::thread::scope(|scope| {
            for (i, out) in work {
                scope.spawn(move || one(i * per, out));
            }
            if let Some((i, out)) = last {
                one(i * per, out);
            }
        });
    }
}

/// Which of the ways below a picture is scaled.
enum Kind {
    /// Exactly half the size both ways.
    Halve,
    /// At least half the size both ways (no target pixel has more than two
    /// source columns or rows), but not exactly half: each target column
    /// the first and last of its source columns (the same where it has
    /// one).
    Short(Vec<[usize; 2]>),
    /// Any other size.
    General(Vec<Column>),
}

/// Target rows from `first` on, as many as `out` has room for, each the
/// average of a 2×2 block of the source: the picture is exactly twice the
/// size of the target both ways.
///
/// Two pixels side by side are read as one 64-bit number and their
/// channels spread over four lanes of sixteen bits (blue and red in one
/// number, green and alpha in another), so that the sums are plain
/// additions of whole numbers, which the compiler turns into vector code;
/// written per byte, it gathers each one by itself.
#[inline(always)]
fn halve(src: &[u8], w: usize, first: usize, out: &mut [u8]) {
    const LANES: u64 = 0x00ff_00ff_00ff_00ff;
    // Blue and red, then green and alpha: the left pixel's in the lower
    // two lanes, the right one's in the upper two.
    let spread = |two: &[u8; 8]| {
        let x = u64::from_le_bytes(*two);
        (x & LANES, (x >> 8) & LANES)
    };
    let pairs = src[first * w * 8..].chunks_exact(w * 8);
    for (pair, out) in pairs.zip(out.chunks_exact_mut(w * 2)) {
        let (top, bottom) = pair.split_at(w * 4);
        let blocks = top.as_chunks::<8>().0.iter().zip(bottom.as_chunks::<8>().0);
        for ((t, b), px) in blocks.zip(out.as_chunks_mut::<4>().0) {
            let (t_br, t_ga) = spread(t);
            let (b_br, b_ga) = spread(b);
            // Each lane at most 2 · 255 here, at most 4 · 255 + 2 below.
            let (br, ga) = (t_br + b_br, t_ga + b_ga);
            let br = ((br + (br >> 32) + 0x0002_0002) >> 2) & 0x00ff_00ff;
            let g = ((ga + (ga >> 32) + 2) >> 2) & 0xff;
            *px = ((br | g << 8) as u32 | 0xff00_0000).to_le_bytes();
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn halve_avx2(src: &[u8], w: usize, first: usize, out: &mut [u8]) {
    halve(src, w, first, out);
}

/// Target rows `rows` into `out`, where no target pixel has more than two
/// source columns or rows. A target pixel with only one counts it twice, so
/// that every one is four source pixels and the average is a shift; that is
/// what the box filter gives, as (4s / c + 2) / 4 is (s + c / 2) / c for a
/// count c of 1, 2 or 4. `pairs` are the two source columns of each target
/// column, `acc` a row of sums (four to a pixel).
#[inline(always)]
fn short(
    src: &[u8],
    w: usize,
    rows: &[(usize, usize)],
    pairs: &[[usize; 2]],
    acc: &mut [u16],
    out: &mut [u8],
) {
    for (&(y0, y1), out) in rows.iter().zip(out.chunks_exact_mut(pairs.len() * 4)) {
        let top = &src[y0 * w * 4..(y0 + 1) * w * 4];
        let bottom = &src[(y1 - 1) * w * 4..y1 * w * 4];
        for ((a, &t), &b) in acc.iter_mut().zip(top).zip(bottom) {
            *a = t as u16 + b as u16;
        }
        // A pixel's four sums as the four lanes of one number, so that the
        // two are added, rounded and shifted at once.
        let sums = acc.as_chunks::<4>().0;
        let lanes = |p: [u16; 4]| {
            p[0] as u64 | (p[1] as u64) << 16 | (p[2] as u64) << 32 | (p[3] as u64) << 48
        };
        for (&[i, j], px) in pairs.iter().zip(out.as_chunks_mut::<4>().0) {
            // Each lane at most 4 · 255 + 2: within sixteen bits. After the
            // shift each is at most 255, and the mask drops what the lane
            // above shifted into it.
            let s = lanes(sums[i]) + lanes(sums[j]) + 0x0002_0002_0002_0002;
            let s = (s >> 2) & 0x00ff_00ff_00ff_00ff;
            let s = (s | s >> 8) & 0x0000_ffff_0000_ffff;
            *px = ((s | s >> 16) as u32 | 0xff00_0000).to_le_bytes();
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn short_avx2(
    src: &[u8],
    w: usize,
    rows: &[(usize, usize)],
    pairs: &[[usize; 2]],
    acc: &mut [u16],
    out: &mut [u8],
) {
    short(src, w, rows, pairs, acc, out);
}

/// The source columns of one target column: where the first one's bytes
/// start in a row, and how many there are.
#[derive(Clone, Copy)]
struct Column {
    start: usize,
    len: usize,
}

/// Division by a count of pixels, rounded to the nearest, as a
/// multiplication: `(sum + count / 2) / count` for every sum up to
/// `255 * count`. With `m` = ⌈2^40 / count⌉ = (2^40 + e) / count, e < count,
/// and n = sum + count / 2 < 256 · count, n · m / 2^40 is n / count plus
/// n · e / (count · 2^40), which is less than 1 / count as long as
/// 256 · count² ≤ 2^40: for every count up to 2^16 the floor is the same.
#[derive(Clone, Copy, Default)]
struct Reciprocal {
    half: u32,
    m: u64,
}

impl Reciprocal {
    fn of(count: usize) -> Reciprocal {
        let count = count as u64;
        Reciprocal {
            half: (count / 2) as u32,
            m: (1u64 << SHIFT).div_ceil(count),
        }
    }

    #[inline(always)]
    fn average(self, sum: u32) -> u8 {
        // Below 2^24 · 2^40 / count + 2^24: within 64 bits.
        ((sum.wrapping_add(self.half) as u64).wrapping_mul(self.m) >> SHIFT) as u8
    }
}

/// The target rows `rows` (each the source rows it averages) into `out`.
/// `acc` is a row of sums, four to a pixel, that the source rows under a
/// target row are added into, so that each is read once and as a whole.
#[inline(always)]
fn band(
    src: &[u8],
    w: usize,
    rows: &[(usize, usize)],
    columns: &[Column],
    acc: &mut [u16],
    out: &mut [u8],
) {
    let shortest = columns.iter().map(|c| c.len).min().unwrap_or(1);
    let widest = columns.iter().map(|c| c.len).max().unwrap_or(1);
    let mut reciprocals = vec![Reciprocal::default(); widest - shortest + 1];
    for (&(y0, y1), out) in rows.iter().zip(out.chunks_exact_mut(columns.len() * 4)) {
        let tall = y1 - y0;
        for (i, r) in reciprocals.iter_mut().enumerate() {
            *r = Reciprocal::of((shortest + i) * tall);
        }
        let first = &src[y0 * w * 4..(y0 + 1) * w * 4];
        if tall == 1 {
            gather(first, columns, shortest, &reciprocals, out);
            continue;
        }
        // Two rows at a time, so that the sums are read and written half as
        // often. At most `MAX_ROWS` rows of at most 255: within sixteen
        // bits. The addition is said to wrap only so that it is not
        // checked, which (release builds check) would keep it from being
        // vectorised.
        let mut rows = src[y0 * w * 4..y1 * w * 4].chunks_exact(w * 4);
        if let (Some(a), Some(b)) = (rows.next(), rows.next()) {
            for ((sum, &a), &b) in acc.iter_mut().zip(a).zip(b) {
                *sum = a as u16 + b as u16;
            }
        }
        while let Some(a) = rows.next() {
            match rows.next() {
                Some(b) => {
                    for ((sum, &a), &b) in acc.iter_mut().zip(a).zip(b) {
                        *sum = sum.wrapping_add(a as u16 + b as u16);
                    }
                }
                None => {
                    for (sum, &a) in acc.iter_mut().zip(a) {
                        *sum = sum.wrapping_add(a as u16);
                    }
                }
            }
        }
        gather(acc, columns, shortest, &reciprocals, out);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn band_avx2(
    src: &[u8],
    w: usize,
    rows: &[(usize, usize)],
    columns: &[Column],
    acc: &mut [u16],
    out: &mut [u8],
) {
    band(src, w, rows, columns, acc, out);
}

/// One target row from a row of sums (or of pixels, where a target row is
/// one source row): each target pixel the average of its columns.
/// `reciprocals[i]` divides by the count of a column `shortest + i` wide.
#[inline(always)]
fn gather<T: Copy + Into<u32>>(
    sums: &[T],
    columns: &[Column],
    shortest: usize,
    reciprocals: &[Reciprocal],
    out: &mut [u8],
) {
    for (c, px) in columns.iter().zip(out.as_chunks_mut::<4>().0) {
        // At most `MAX_COUNT` pixels of at most 255: within 32 bits, and
        // left unchecked for the reason `band` gives.
        let mut sum = [0u32; 3];
        for p in sums[c.start..c.start + c.len * 4].as_chunks::<4>().0 {
            for (s, &v) in sum.iter_mut().zip(p) {
                *s = s.wrapping_add(v.into());
            }
        }
        let r = reciprocals[c.len - shortest];
        *px = [r.average(sum[0]), r.average(sum[1]), r.average(sum[2]), 255];
    }
}

/// The box filter as it is defined, one target pixel at a time: the sum of
/// the source pixels under it, divided by their count and rounded to the
/// nearest. What every other path is held to, and what scales a picture
/// made so much smaller that their sums would not fit.
fn slow(src: &[u8], w: usize, columns: &[(usize, usize)], rows: &[(usize, usize)], out: &mut [u8]) {
    let tw = columns.len();
    for (&(y0, y1), out) in rows.iter().zip(out.chunks_exact_mut(tw * 4)) {
        for (&(x0, x1), px) in columns.iter().zip(out.as_chunks_mut::<4>().0) {
            let mut sum = [0u64; 3];
            for y in y0..y1 {
                for p in src[(y * w + x0) * 4..(y * w + x1) * 4].as_chunks::<4>().0 {
                    for (s, &v) in sum.iter_mut().zip(p) {
                        *s += v as u64;
                    }
                }
            }
            let count = ((x1 - x0) * (y1 - y0)) as u64;
            let average = |s: u64| ((s + count / 2) / count) as u8;
            *px = [average(sum[0]), average(sum[1]), average(sum[2]), 255];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bytes of no pattern, the same every run.
    fn noise(len: usize, mut seed: u32) -> Vec<u8> {
        (0..len)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                (seed >> 7) as u8
            })
            .collect()
    }

    /// Every path the processor has, in one band and in several.
    fn paths() -> Vec<Path> {
        let mut avx2 = vec![false];
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") {
            avx2.push(true);
        }
        let mut paths = Vec::new();
        for &avx2 in &avx2 {
            for bands in [1, 2, 3, MAX_BANDS] {
                paths.push(Path { bands, avx2 });
            }
        }
        paths
    }

    fn reference(src: &[u8], w: usize, h: usize, tw: usize, th: usize) -> Vec<u8> {
        let mut out = vec![0u8; tw * th * 4];
        slow(src, w, &spans(w, tw), &spans(h, th), &mut out);
        out
    }

    /// Halving, other ratios, odd sizes, a single row or column, and the
    /// sizes screens are shared at: each path gives what the definition
    /// gives, byte for byte.
    #[test]
    fn every_path_gives_what_the_plain_arithmetic_gives() {
        let sizes = [
            ((64, 48), (32, 24)),
            ((66, 50), (32, 24)),
            ((65, 49), (32, 24)),
            ((64, 48), (48, 36)),
            ((101, 77), (100, 76)),
            ((300, 7), (40, 2)),
            ((7, 300), (2, 40)),
            ((1, 9), (2, 4)),
            ((9, 1), (4, 2)),
            ((640, 480), (6, 4)),
            ((3840, 2160), (1920, 1080)),
            ((2560, 1440), (1920, 1080)),
            ((3440, 1440), (1920, 802)),
            ((1920, 1200), (1728, 1080)),
            ((1366, 768), (1280, 718)),
            ((3840, 2160), (1280, 720)),
            ((3840, 2160), (640, 360)),
        ];
        for (i, ((w, h), (tw, th))) in sizes.into_iter().enumerate() {
            let src = noise(w * h * 4, 0x2545_f491 ^ i as u32);
            let want = reference(&src, w, h, tw, th);
            for path in paths() {
                let mut out = vec![0u8; tw * th * 4];
                scale(&src, w, h, &mut out, tw, th, path);
                assert!(
                    out == want,
                    "{w}x{h} -> {tw}x{th} in {} bands, avx2 {}",
                    path.bands,
                    path.avx2
                );
            }
        }
    }

    /// The extremes the arithmetic has to hold for: every pixel white, so
    /// that every sum is as large as it gets, and black.
    #[test]
    fn the_largest_sums_are_exact() {
        for value in [0u8, 1, 254, 255] {
            for ((w, h), (tw, th)) in [((514, 514), (2, 2)), ((600, 257), (2, 2))] {
                let src = vec![value; w * h * 4];
                for path in paths() {
                    let mut out = vec![0u8; tw * th * 4];
                    scale(&src, w, h, &mut out, tw, th, path);
                    let ok = out.as_chunks::<4>().0.iter();
                    assert!(ok.clone().all(|p| p == &[value, value, value, 255]));
                }
            }
        }
    }

    /// The reciprocals divide as division does, for every count the fast
    /// path can meet and every sum it can have, checked at the ends where
    /// rounding is decided.
    #[test]
    fn reciprocals_divide_exactly() {
        for count in (1..=MAX_COUNT)
            .step_by(97)
            .chain([MAX_COUNT - 1, MAX_COUNT])
        {
            let r = Reciprocal::of(count);
            let c = count as u64;
            for q in (0..=255u64).step_by(51).chain([254, 255]) {
                let sums = [
                    q * c,
                    (q * c + c / 2).saturating_sub(1),
                    q * c + c / 2,
                    q * c + c - 1,
                ];
                for sum in sums.map(|s| s.min(255 * c)) {
                    let want = (sum + c / 2) / c;
                    assert_eq!(r.average(sum as u32) as u64, want, "{sum} / {count}");
                }
            }
        }
    }
}
