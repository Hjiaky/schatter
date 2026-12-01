//! The list of shapes a frame is, in the encoding the host reads: each
//! shape is a kind and then its fields, every one a little-endian 32-bit
//! word (see `native/crates/game/src/shapes.rs` for the reader). A frame
//! here has more shapes than one buffer holds: a full buffer is handed to
//! the host and begun again, and the host puts the lists together.

pub const CLEAR: u32 = 1;
pub const RECT: u32 = 2;
pub const CIRCLE: u32 = 3;
pub const LINE: u32 = 4;
pub const POLYGON: u32 = 5;
pub const TEXT: u32 = 6;

/// An opaque colour, 0xAARRGGBB.
pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    0xff00_0000 | (r as u32) << 16 | (g as u32) << 8 | b as u32
}

/// `colour` with `alpha` (0 to 255) in place of its own.
pub const fn alpha(colour: u32, alpha: u8) -> u32 {
    (colour & 0x00ff_ffff) | (alpha as u32) << 24
}

pub const CAP: usize = 48 * 1024;
/// The host takes this many shapes a frame; what is drawn after them is left out.
pub const MAX_SHAPES: u32 = 9000;

pub struct Shapes {
    buf: [u8; CAP],
    len: usize,
    /// Shapes in the frame so far, and whether a list was cut off.
    pub count: u32,
}

impl Shapes {
    pub fn begin(&mut self) {
        self.len = 0;
        self.count = 0;
    }

    pub fn bytes(&self) -> &[u8] {
        &self.buf[..self.len.min(CAP)]
    }

    /// Whether the next shape may not fit: the caller hands the list over and calls `flushed`.
    pub fn full(&self) -> bool {
        self.len + 4096 > CAP
    }

    pub fn flushed(&mut self) {
        self.len = 0;
    }

    /// Adds a whole shape or, when it would not fit, nothing.
    fn shape(&mut self, words: &[u32], tail: &[u8]) {
        let padded = tail.len().div_ceil(4) * 4;
        let need = words.len() * 4 + padded;
        if self.len + need > CAP || self.count >= MAX_SHAPES {
            return;
        }
        let Some(room) = self.buf.get_mut(self.len..self.len + need) else {
            return;
        };
        let (head, rest) = room.split_at_mut(words.len() * 4);
        for (slot, w) in head.chunks_exact_mut(4).zip(words) {
            slot.copy_from_slice(&w.to_le_bytes());
        }
        for (k, b) in rest.iter_mut().enumerate() {
            *b = tail.get(k).copied().unwrap_or(0);
        }
        self.len += need;
        self.count += 1;
    }

    pub fn fill(&mut self, colour: u32) {
        self.shape(&[CLEAR, colour], &[]);
    }

    /// `outline` 0 is filled.
    #[allow(clippy::too_many_arguments)]
    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, colour: u32, radius: i32, outline: i32) {
        if w <= 0 || h <= 0 {
            return;
        }
        self.shape(
            &[
                RECT,
                x as u32,
                y as u32,
                w as u32,
                h as u32,
                colour,
                radius.max(0) as u32,
                outline.max(0) as u32,
            ],
            &[],
        );
    }

    pub fn circle(&mut self, x: i32, y: i32, r: i32, colour: u32, outline: i32) {
        if r <= 0 {
            return;
        }
        self.shape(
            &[
                CIRCLE,
                x as u32,
                y as u32,
                r as u32,
                colour,
                outline.max(0) as u32,
            ],
            &[],
        );
    }

    pub fn line(&mut self, x1: i32, y1: i32, x2: i32, y2: i32, width: i32, colour: u32) {
        self.shape(
            &[
                LINE,
                x1 as u32,
                y1 as u32,
                x2 as u32,
                y2 as u32,
                width.max(1) as u32,
                colour,
            ],
            &[],
        );
    }

    /// A filled polygon of at most 16 points; more are left out.
    pub fn polygon(&mut self, points: &[(i32, i32)], colour: u32) {
        const MAX: usize = 16;
        let n = points.len().min(MAX);
        let mut words = [0u32; 3 + 2 * MAX];
        words[0] = POLYGON;
        words[1] = colour;
        words[2] = n as u32;
        for (k, (x, y)) in points.iter().take(n).enumerate() {
            words[3 + 2 * k] = *x as u32;
            words[4 + 2 * k] = *y as u32;
        }
        self.shape(&words[..3 + 2 * n], &[]);
    }

    pub fn text(&mut self, x: i32, y: i32, size: i32, colour: u32, text: &str) {
        let bytes = text.as_bytes();
        // Whole characters only: a text cut inside one does not read.
        let mut n = bytes.len().min(480);
        while n > 0 && !text.is_char_boundary(n) {
            n -= 1;
        }
        self.shape(
            &[
                TEXT,
                x as u32,
                y as u32,
                size.max(1) as u32,
                colour,
                n as u32,
            ],
            &bytes[..n],
        );
    }
}

/// A short line put together from words and numbers, without an allocator.
pub struct Text {
    buf: [u8; 200],
    len: usize,
}

impl Text {
    pub const fn new() -> Text {
        Text {
            buf: [0; 200],
            len: 0,
        }
    }

    pub fn push(&mut self, s: &str) -> &mut Text {
        for &b in s.as_bytes() {
            if self.len < self.buf.len() {
                self.buf[self.len] = b;
                self.len += 1;
            }
        }
        self
    }

    pub fn num(&mut self, n: i64) -> &mut Text {
        let mut digits = [0u8; 20];
        let mut k = 0;
        let mut v = n.unsigned_abs();
        loop {
            digits[k] = b'0' + (v % 10) as u8;
            v /= 10;
            k += 1;
            if v == 0 || k == digits.len() {
                break;
            }
        }
        if n < 0 {
            self.push("-");
        }
        while k > 0 {
            k -= 1;
            if self.len < self.buf.len() {
                self.buf[self.len] = digits[k];
                self.len += 1;
            }
        }
        self
    }

    pub fn hex(&mut self, n: u64) -> &mut Text {
        for k in (0..16).rev() {
            let d = ((n >> (k * 4)) & 15) as u8;
            let c = if d < 10 { b'0' + d } else { b'a' + d - 10 };
            if self.len < self.buf.len() {
                self.buf[self.len] = c;
                self.len += 1;
            }
        }
        self
    }

    pub fn as_str(&self) -> &str {
        // Only whole strings and digits were pushed; a string cut by the
        // end of the buffer is shortened to what reads.
        let mut n = self.len;
        loop {
            match core::str::from_utf8(&self.buf[..n]) {
                Ok(s) => return s,
                Err(e) => n = e.valid_up_to(),
            }
        }
    }
}

impl Default for Text {
    fn default() -> Self {
        Self::new()
    }
}
