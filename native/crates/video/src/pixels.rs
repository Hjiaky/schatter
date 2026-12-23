//! What the Windows capture (`capture_windows.rs`) does with pixels and
//! time, apart from Windows, so that it is tested on every system: rows
//! copied out of a surface whose rows lie `pitch` bytes apart, monitors
//! laid out in one picture, the pointer drawn as DXGI hands its shape over,
//! and when a way of capturing that was lost is built again, given up for
//! the next, or tried again.
//!
//! What comes in here comes from the system's drivers, not from the
//! network; it is held to its lengths all the same: nothing here indexes
//! out of a slice or panics, whatever the numbers.

use std::time::{Duration, Instant};

use crate::{MAX_DIMENSION, Picture};

/// A rectangle on the desktop, in pixels: where, and how large.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// A picture of `width` × `height`, black, alpha 255; `Err` for a size this
/// crate does not work with.
pub fn blank(width: u32, height: u32) -> Result<Picture, String> {
    let len = crate::bgra_len(width, height)?;
    let mut bgra = vec![0u8; len];
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    Ok(Picture {
        width,
        height,
        bgra,
    })
}

/// Copies `width` × `height` pixels of BGRA, whose rows start `pitch`
/// bytes apart in `src`, into `dst` with their top left at `(x, y)`. What
/// falls outside `dst` is cut off; alpha is made 255. Says whether a pixel
/// of `dst` is another than it was. A `src` too short for what it is said
/// to hold, or a pitch shorter than a row, is an `Err`, and nothing is
/// copied.
pub fn copy_rows(
    src: &[u8],
    pitch: usize,
    width: u32,
    height: u32,
    dst: &mut Picture,
    x: i32,
    y: i32,
) -> Result<bool, String> {
    if width == 0 || height == 0 {
        return Ok(false);
    }
    let row = (width as usize).checked_mul(4).ok_or("a row too long")?;
    if pitch < row {
        return Err(format!("rows {pitch} bytes apart are shorter than {row}"));
    }
    let needed = pitch
        .checked_mul(height as usize - 1)
        .and_then(|n| n.checked_add(row))
        .ok_or("a surface too large")?;
    if src.len() < needed {
        return Err(format!("a surface of {} bytes, {needed} needed", src.len()));
    }
    if dst.bgra.len() != dst.width as usize * dst.height as usize * 4 {
        return Err("a picture that does not hold its size".into());
    }
    // The part of the source that lands inside the picture.
    let (dw, dh) = (i64::from(dst.width), i64::from(dst.height));
    let (x, y) = (i64::from(x), i64::from(y));
    let x0 = x.max(0);
    let y0 = y.max(0);
    let x1 = (x + i64::from(width)).min(dw);
    let y1 = (y + i64::from(height)).min(dh);
    if x0 >= x1 || y0 >= y1 {
        return Ok(false);
    }
    let skip_x = (x0 - x) as usize;
    let skip_y = (y0 - y) as usize;
    let cols = (x1 - x0) as usize;
    let dst_row = dst.width as usize * 4;
    let mut other = 0u32;
    for r in 0..(y1 - y0) as usize {
        let from = (skip_y + r) * pitch + skip_x * 4;
        let to = (y0 as usize + r) * dst_row + x0 as usize * 4;
        let (Some(src), Some(out)) = (
            src.get(from..from + cols * 4),
            dst.bgra.get_mut(to..to + cols * 4),
        ) else {
            return Err("a row outside its surface".into());
        };
        // Compared as it is written, without a branch, so that the compiler
        // makes vector code of it.
        for (out, src) in out
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(src.as_chunks::<4>().0)
        {
            let new = [src[0], src[1], src[2], 255];
            other |= u32::from_ne_bytes(*out) ^ u32::from_ne_bytes(new);
            *out = new;
        }
    }
    Ok(other != 0)
}

/// The rectangle around `parts` (monitors, in desktop coordinates), and
/// where each part's top left lies in a picture of it. `Err` when there is
/// nothing, or the whole would be larger than [`MAX_DIMENSION`] either
/// way.
pub fn layout(parts: &[Rect]) -> Result<(Rect, Vec<(i32, i32)>), String> {
    let mut parts_iter = parts.iter().filter(|r| r.width > 0 && r.height > 0);
    let first = parts_iter.next().ok_or("no screen to capture")?;
    let (mut left, mut top) = (i64::from(first.x), i64::from(first.y));
    let mut right = left + i64::from(first.width);
    let mut bottom = top + i64::from(first.height);
    for r in parts_iter {
        left = left.min(i64::from(r.x));
        top = top.min(i64::from(r.y));
        right = right.max(i64::from(r.x) + i64::from(r.width));
        bottom = bottom.max(i64::from(r.y) + i64::from(r.height));
    }
    let (w, h) = (right - left, bottom - top);
    if w < 2 || h < 2 || w > i64::from(MAX_DIMENSION) || h > i64::from(MAX_DIMENSION) {
        return Err(format!("a screen of {w}x{h} cannot be captured"));
    }
    let at = parts
        .iter()
        .map(|r| {
            (
                (i64::from(r.x) - left) as i32,
                (i64::from(r.y) - top) as i32,
            )
        })
        .collect();
    Ok((
        Rect {
            x: left as i32,
            y: top as i32,
            width: w as i32,
            height: h as i32,
        },
        at,
    ))
}

/// How DXGI hands over the pointer's shape
/// (`DXGI_OUTDUPL_POINTER_SHAPE_TYPE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// 1 bit a pixel: an AND mask over an XOR mask, each `height / 2` rows.
    Monochrome,
    /// BGRA, blended by its alpha.
    Color,
    /// BGRA whose alpha says: 0 put the colour there, 255 XOR it in.
    MaskedColor,
}

impl Shape {
    /// From DXGI's number for it.
    pub fn from_dxgi(kind: u32) -> Option<Self> {
        match kind {
            1 => Some(Shape::Monochrome),
            2 => Some(Shape::Color),
            4 => Some(Shape::MaskedColor),
            _ => None,
        }
    }
}

/// The largest pointer drawn, either way, in pixels.
pub const MAX_POINTER: u32 = 512;

/// Draws a pointer of `kind` (`width` × `height` as DXGI says them, rows
/// `pitch` bytes apart in `shape`) into `dst` with its top left at
/// `(x, y)`. What falls outside is cut off. A shape that does not hold
/// what it says, or is larger than [`MAX_POINTER`], is not drawn.
#[allow(clippy::too_many_arguments)]
pub fn draw_pointer(
    dst: &mut Picture,
    kind: Shape,
    shape: &[u8],
    pitch: usize,
    width: u32,
    height: u32,
    x: i32,
    y: i32,
) {
    let rows = match kind {
        Shape::Monochrome => height / 2,
        _ => height,
    };
    if width == 0 || rows == 0 || width > MAX_POINTER || rows > MAX_POINTER {
        return;
    }
    let row_bytes = match kind {
        Shape::Monochrome => (width as usize).div_ceil(8),
        _ => width as usize * 4,
    };
    let held_rows = match kind {
        Shape::Monochrome => rows as usize * 2,
        _ => rows as usize,
    };
    if pitch < row_bytes || shape.len() < pitch * (held_rows - 1) + row_bytes {
        return;
    }
    if dst.bgra.len() != dst.width as usize * dst.height as usize * 4 {
        return;
    }
    let (dw, dh) = (i64::from(dst.width), i64::from(dst.height));
    for r in 0..rows as usize {
        let py = i64::from(y) + r as i64;
        if !(0..dh).contains(&py) {
            continue;
        }
        for c in 0..width as usize {
            let px = i64::from(x) + c as i64;
            if !(0..dw).contains(&px) {
                continue;
            }
            let at = (py * dw + px) as usize * 4;
            let Some(pixel) = dst.bgra.get_mut(at..at + 3) else {
                continue;
            };
            match kind {
                Shape::Monochrome => {
                    let bit = |row: usize| shape[row * pitch + c / 8] & (0x80 >> (c % 8)) != 0;
                    let and = bit(r);
                    let xor = bit(r + rows as usize);
                    for channel in pixel.iter_mut() {
                        if !and {
                            *channel = 0;
                        }
                        if xor {
                            *channel ^= 0xff;
                        }
                    }
                }
                Shape::Color => {
                    let s = &shape[r * pitch + c * 4..r * pitch + c * 4 + 4];
                    let a = u32::from(s[3]);
                    for (d, s) in pixel.iter_mut().zip(&s[..3]) {
                        let v = (u32::from(*s) * a + u32::from(*d) * (255 - a) + 127) / 255;
                        *d = v.min(255) as u8;
                    }
                }
                Shape::MaskedColor => {
                    let s = &shape[r * pitch + c * 4..r * pitch + c * 4 + 4];
                    let xor = s[3] == 0xff;
                    for (d, s) in pixel.iter_mut().zip(&s[..3]) {
                        *d = if xor { *d ^ *s } else { *s };
                    }
                }
            }
        }
    }
}

/// Calls `look` every `step` until it gives something or `within` has
/// passed (it is called at least once). For the first picture of a
/// capture, which the system hands over a little after it was asked.
pub fn poll_until<T>(
    within: Duration,
    step: Duration,
    mut look: impl FnMut() -> Option<T>,
) -> Option<T> {
    let until = Instant::now() + within;
    loop {
        if let Some(found) = look() {
            return Some(found);
        }
        let now = Instant::now();
        if now >= until {
            return None;
        }
        std::thread::sleep(step.min(until - now));
    }
}

/// The ways of capturing, best first (for Windows: Windows.Graphics.Capture,
/// DXGI desktop duplication, GDI), and which of them is used now. A way
/// that is lost (a display changed, the machine slept, the GPU was reset)
/// is built again; one that was lost too often in a short while, or cannot
/// be built, is given up for the next; from below, the best is tried again
/// now and then, each time later, so that a lock screen or a passing
/// prompt does not keep a share on the slow way for good.
#[derive(Debug)]
pub struct Ladder {
    rungs: usize,
    at: usize,
    /// When the way used now was lost, the last few times.
    lost: Vec<Instant>,
    /// When the best is tried again next, while below it.
    climb_at: Option<Instant>,
    climb_wait: Duration,
}

/// Lost this often within [`LOST_WITHIN`], a way is given up for the next.
pub const LOST_TIMES: usize = 3;
pub const LOST_WITHIN: Duration = Duration::from_secs(10);
/// The first wait before the best way is tried again, and the longest.
pub const CLIMB_FIRST: Duration = Duration::from_secs(5);
pub const CLIMB_MOST: Duration = Duration::from_secs(60);

impl Ladder {
    /// `rungs` ways, at least one; starts at the best.
    pub fn new(rungs: usize) -> Self {
        Ladder {
            rungs: rungs.max(1),
            at: 0,
            lost: Vec::new(),
            climb_at: None,
            climb_wait: CLIMB_FIRST,
        }
    }

    /// The way to use now: 0 is the best.
    pub fn at(&self) -> usize {
        self.at
    }

    /// The way now could not be built: the next one, or `None` when it was
    /// the last.
    pub fn failed(&mut self, now: Instant) -> Option<usize> {
        if self.at + 1 >= self.rungs {
            return None;
        }
        self.at += 1;
        self.lost.clear();
        if self.climb_at.is_none() {
            self.climb_at = Some(now + self.climb_wait);
        }
        Some(self.at)
    }

    /// The way now was lost while it ran: build it again (the same number),
    /// or, lost [`LOST_TIMES`] times within [`LOST_WITHIN`], the next.
    /// `None` when there is no next.
    pub fn lost(&mut self, now: Instant) -> Option<usize> {
        self.lost
            .retain(|at| now.saturating_duration_since(*at) < LOST_WITHIN);
        self.lost.push(now);
        if self.lost.len() >= LOST_TIMES {
            return self.failed(now);
        }
        Some(self.at)
    }

    /// Whether to try the best way again now. Each try that is due moves
    /// the next one further away, up to [`CLIMB_MOST`].
    pub fn climb_due(&mut self, now: Instant) -> bool {
        match self.climb_at {
            Some(at) if self.at > 0 && now >= at => {
                self.climb_wait = (self.climb_wait * 2).min(CLIMB_MOST);
                self.climb_at = Some(now + self.climb_wait);
                true
            }
            _ => false,
        }
    }

    /// The best way was built again and is used from now on.
    pub fn climbed(&mut self) {
        self.at = 0;
        self.lost.clear();
        self.climb_at = None;
        self.climb_wait = CLIMB_FIRST;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn surface(width: u32, height: u32, pitch: usize, seed: u8) -> Vec<u8> {
        let mut out = vec![0xeeu8; pitch * height as usize];
        for y in 0..height as usize {
            for x in 0..width as usize {
                let at = y * pitch + x * 4;
                out[at] = seed.wrapping_add(x as u8);
                out[at + 1] = y as u8;
                out[at + 2] = seed;
                out[at + 3] = 0;
            }
        }
        out
    }

    #[test]
    fn rows_are_copied_without_their_padding() {
        let (w, h, pitch) = (5u32, 3u32, 32usize);
        let src = surface(w, h, pitch, 10);
        let mut dst = blank(w, h).unwrap();
        copy_rows(&src, pitch, w, h, &mut dst, 0, 0).unwrap();
        for y in 0..h as usize {
            for x in 0..w as usize {
                let at = (y * w as usize + x) * 4;
                assert_eq!(&dst.bgra[at..at + 4], &[10 + x as u8, y as u8, 10, 255]);
            }
        }
        // Without padding, too: the pitch is the row.
        let src = surface(w, h, 20, 3);
        copy_rows(&src, 20, w, h, &mut dst, 0, 0).unwrap();
        assert_eq!(&dst.bgra[..4], &[3, 0, 3, 255]);
    }

    #[test]
    fn rows_say_whether_they_changed_a_pixel() {
        let mut dst = blank(6, 6).unwrap();
        let mut src = surface(4, 4, 32, 50);
        assert!(copy_rows(&src, 32, 4, 4, &mut dst, 1, 1).unwrap());
        // The same again, whatever its alpha and its padding hold.
        assert!(!copy_rows(&src, 32, 4, 4, &mut dst, 1, 1).unwrap());
        src[3] = 77;
        src[16] ^= 0xff;
        assert!(!copy_rows(&src, 32, 4, 4, &mut dst, 1, 1).unwrap());
        // One step of one colour of the last pixel.
        src[3 * 32 + 3 * 4 + 2] ^= 1;
        assert!(copy_rows(&src, 32, 4, 4, &mut dst, 1, 1).unwrap());
        assert!(!copy_rows(&src, 32, 4, 4, &mut dst, 1, 1).unwrap());
        // What is cut off changes nothing.
        src[0] ^= 0xff;
        assert!(!copy_rows(&src, 32, 4, 4, &mut dst, 6, 6).unwrap());
    }

    #[test]
    fn what_falls_outside_is_cut_off() {
        let src = surface(4, 4, 16, 50);
        let mut dst = blank(6, 6).unwrap();
        copy_rows(&src, 16, 4, 4, &mut dst, -2, 4).unwrap();
        // Two columns and two rows land, at the bottom left.
        let px = |dst: &Picture, x: usize, y: usize| dst.bgra[(y * 6 + x) * 4..][..4].to_vec();
        assert_eq!(px(&dst, 0, 4), vec![52, 0, 50, 255]);
        assert_eq!(px(&dst, 1, 5), vec![53, 1, 50, 255]);
        assert_eq!(px(&dst, 2, 4), vec![0, 0, 0, 255]);
        assert_eq!(px(&dst, 0, 3), vec![0, 0, 0, 255]);
        // Wholly outside, either way: nothing, and no error.
        for (x, y) in [(6, 0), (-4, 0), (0, 6), (0, -4), (i32::MAX, i32::MIN)] {
            let before = dst.clone();
            copy_rows(&src, 16, 4, 4, &mut dst, x, y).unwrap();
            assert_eq!(dst, before);
        }
    }

    #[test]
    fn a_surface_that_does_not_hold_its_rows_is_refused() {
        let mut dst = blank(4, 4).unwrap();
        let src = surface(4, 4, 16, 0);
        // A pitch shorter than a row.
        assert!(copy_rows(&src, 15, 4, 4, &mut dst, 0, 0).is_err());
        // Too few bytes for the last row.
        assert!(copy_rows(&src[..src.len() - 1], 16, 4, 4, &mut dst, 0, 0).is_err());
        // Sizes that overflow.
        assert!(copy_rows(&src, usize::MAX, 4, 4, &mut dst, 0, 0).is_err());
        assert!(copy_rows(&src, 16, u32::MAX, 4, &mut dst, 0, 0).is_err());
        // The last row needs no padding after it.
        let short = &src[..16 * 3 + 16];
        assert!(copy_rows(short, 16, 4, 4, &mut dst, 0, 0).is_ok());
        // A picture that lies about its size is left alone.
        let mut liar = Picture {
            width: 100,
            height: 100,
            bgra: vec![0; 16],
        };
        assert!(copy_rows(&src, 16, 4, 4, &mut liar, 0, 0).is_err());
    }

    #[test]
    fn monitors_are_laid_out_in_one_picture() {
        // A monitor to the left of the primary one, a little higher.
        let parts = [
            Rect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
            Rect {
                x: -1280,
                y: -200,
                width: 1280,
                height: 1024,
            },
        ];
        let (whole, at) = layout(&parts).unwrap();
        assert_eq!(
            whole,
            Rect {
                x: -1280,
                y: -200,
                width: 3200,
                height: 1280
            }
        );
        assert_eq!(at, vec![(1280, 200), (0, 0)]);
        assert!(layout(&[]).is_err());
        assert!(
            layout(&[Rect {
                x: 0,
                y: 0,
                width: 0,
                height: 9
            }])
            .is_err()
        );
        // Two 4K monitors side by side are more than a picture may be.
        let wide = [
            Rect {
                x: 0,
                y: 0,
                width: 3840,
                height: 2160,
            },
            Rect {
                x: 3840,
                y: 0,
                width: 3840,
                height: 2160,
            },
        ];
        assert!(layout(&wide).is_err());
        // Far apart, at the ends of what an i32 holds: an error, no overflow.
        let far = [
            Rect {
                x: i32::MIN,
                y: 0,
                width: i32::MAX,
                height: 10,
            },
            Rect {
                x: i32::MAX,
                y: 0,
                width: i32::MAX,
                height: 10,
            },
        ];
        assert!(layout(&far).is_err());
    }

    #[test]
    fn the_pointer_is_drawn_as_dxgi_hands_it_over() {
        // Color: a 2×1 pointer, one opaque red pixel, one half-transparent white.
        let mut dst = blank(4, 4).unwrap();
        let shape = [0, 0, 255, 255, 255, 255, 255, 128];
        draw_pointer(&mut dst, Shape::Color, &shape, 8, 2, 1, 1, 1);
        assert_eq!(&dst.bgra[(4 + 1) * 4..][..4], &[0, 0, 255, 255]);
        assert_eq!(&dst.bgra[(4 + 2) * 4..][..4], &[128, 128, 128, 255]);
        // Masked colour: alpha 0 puts the colour, 255 XORs it in.
        let mut dst = blank(2, 1).unwrap();
        dst.bgra[4..7].copy_from_slice(&[0x0f, 0x0f, 0x0f]);
        let shape = [1, 2, 3, 0, 0xff, 0xff, 0xff, 0xff];
        draw_pointer(&mut dst, Shape::MaskedColor, &shape, 8, 2, 1, 0, 0);
        assert_eq!(&dst.bgra[..8], &[1, 2, 3, 255, 0xf0, 0xf0, 0xf0, 255]);
        // Monochrome, 2×1: AND row then XOR row. Pixel 0: AND 0, XOR 0 →
        // black; pixel 1: AND 1, XOR 1 → inverted.
        let mut dst = blank(2, 1).unwrap();
        dst.bgra
            .copy_from_slice(&[9, 9, 9, 255, 0x0f, 0x0f, 0x0f, 255]);
        let shape = [0b0100_0000, 0b0100_0000];
        draw_pointer(&mut dst, Shape::Monochrome, &shape, 1, 2, 2, 0, 0);
        assert_eq!(&dst.bgra, &[0, 0, 0, 255, 0xf0, 0xf0, 0xf0, 255]);
    }

    #[test]
    fn a_pointer_that_does_not_hold_its_shape_is_not_drawn() {
        let before = blank(8, 8).unwrap();
        let shape = vec![0xffu8; 64];
        for (kind, pitch, w, h) in [
            (Shape::Color, 8, 4, 4),       // pitch shorter than a row
            (Shape::Color, 16, 4, 5),      // more rows than bytes
            (Shape::Monochrome, 1, 9, 2),  // 9 pixels need 2 bytes a row
            (Shape::MaskedColor, 4, 1, 0), // nothing
            (Shape::Color, 4, MAX_POINTER + 1, 1),
            (Shape::Monochrome, 1, 8, 129), // 64 rows of each mask, plus one
        ] {
            let mut dst = before.clone();
            draw_pointer(&mut dst, kind, &shape, pitch, w, h, 0, 0);
            assert_eq!(dst, before, "{kind:?} {pitch} {w} {h}");
        }
        // Wholly or partly outside: cut, never out of bounds.
        let mut dst = before.clone();
        draw_pointer(&mut dst, Shape::Color, &shape, 16, 4, 4, 6, -2);
        draw_pointer(&mut dst, Shape::Color, &shape, 16, 4, 4, i32::MIN, i32::MAX);
        assert_eq!(&dst.bgra[(6) * 4..][..4], &[255, 255, 255, 255]);
        assert_eq!(&dst.bgra[(2 * 8 + 6) * 4..][..4], &[0, 0, 0, 255]);
        assert_eq!(Shape::from_dxgi(3), None);
    }

    #[test]
    fn waiting_for_a_picture_ends() {
        let started = Instant::now();
        let none: Option<()> =
            poll_until(Duration::from_millis(50), Duration::from_millis(10), || {
                None
            });
        assert!(none.is_none());
        assert!(started.elapsed() >= Duration::from_millis(50));
        assert!(started.elapsed() < Duration::from_secs(2));
        let mut n = 0;
        let found = poll_until(Duration::from_secs(5), Duration::from_millis(1), || {
            n += 1;
            (n == 3).then_some(n)
        });
        assert_eq!(found, Some(3));
        // Looked at once even with no time at all.
        assert_eq!(
            poll_until(Duration::ZERO, Duration::ZERO, || Some(1)),
            Some(1)
        );
    }

    #[test]
    fn a_lost_way_is_built_again_then_given_up() {
        let t0 = Instant::now();
        let mut ladder = Ladder::new(3);
        assert_eq!(ladder.at(), 0);
        // Lost twice: built again each time.
        assert_eq!(ladder.lost(t0), Some(0));
        assert_eq!(ladder.lost(t0 + Duration::from_secs(1)), Some(0));
        // The third time within ten seconds: the next way.
        assert_eq!(ladder.lost(t0 + Duration::from_secs(2)), Some(1));
        // Lost now and then, far apart, it stays.
        for s in [20, 40, 60, 80] {
            assert_eq!(ladder.lost(t0 + Duration::from_secs(s)), Some(1));
        }
        // A way that cannot be built: the next; after the last, none.
        assert_eq!(ladder.failed(t0), Some(2));
        assert_eq!(ladder.failed(t0), None);
        assert_eq!(ladder.at(), 2);
        let mut one = Ladder::new(0);
        assert_eq!(one.failed(t0), None);
        assert_eq!(one.lost(t0), Some(0));
    }

    #[test]
    fn the_best_way_is_tried_again_later_and_later() {
        let t0 = Instant::now();
        let mut ladder = Ladder::new(3);
        assert!(
            !ladder.climb_due(t0 + Duration::from_secs(100)),
            "at the top already"
        );
        ladder.failed(t0);
        assert!(!ladder.climb_due(t0 + Duration::from_secs(4)));
        assert!(ladder.climb_due(t0 + Duration::from_secs(5)));
        // Not again at once; then after 10 s, 20, 40, 60, 60.
        let mut now = t0 + Duration::from_secs(5);
        assert!(!ladder.climb_due(now));
        for wait in [10, 20, 40, 60, 60] {
            assert!(!ladder.climb_due(now + Duration::from_secs(wait - 1)));
            now += Duration::from_secs(wait);
            assert!(ladder.climb_due(now), "{wait}");
        }
        ladder.climbed();
        assert_eq!(ladder.at(), 0);
        assert!(!ladder.climb_due(now + Duration::from_secs(1000)));
        // Down again, the first wait is short again.
        ladder.failed(now);
        assert!(ladder.climb_due(now + CLIMB_FIRST));
    }
}
