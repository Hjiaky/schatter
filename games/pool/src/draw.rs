//! The list of shapes a frame is, in the encoding the host reads: each
//! shape is a kind and then its fields, every one a little-endian 32-bit
//! word (see `native/crates/game/src/shapes.rs` for the reader).

pub const CLEAR: u32 = 1;
pub const RECT: u32 = 2;
pub const CIRCLE: u32 = 3;
pub const LINE: u32 = 4;
pub const POLYGON: u32 = 5;
pub const TEXT: u32 = 6;

/// An opaque colour, 0xAARRGGBB.
pub const fn colour(r: u8, g: u8, b: u8) -> u32 {
    0xff00_0000 | (r as u32) << 16 | (g as u32) << 8 | b as u32
}

const CAP: usize = 32 * 1024;

pub struct Shapes {
    buf: [u8; CAP],
    len: usize,
}

impl Shapes {
    pub const fn new() -> Shapes {
        Shapes {
            buf: [0; CAP],
            len: 0,
        }
    }

    pub fn clear(&mut self) {
        self.len = 0;
    }

    pub fn bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }

    /// Adds a whole shape or, when it would not fit, nothing.
    fn shape(&mut self, words: &[u32], tail: &[u8]) {
        let padded = tail.len().div_ceil(4) * 4;
        let need = words.len() * 4 + padded;
        if self.len + need > CAP {
            return;
        }
        for w in words {
            self.buf[self.len..self.len + 4].copy_from_slice(&w.to_le_bytes());
            self.len += 4;
        }
        self.buf[self.len..self.len + tail.len()].copy_from_slice(tail);
        for b in &mut self.buf[self.len + tail.len()..self.len + padded] {
            *b = 0;
        }
        self.len += padded;
    }

    pub fn fill(&mut self, colour: u32) {
        self.shape(&[CLEAR, colour], &[]);
    }

    /// `outline` 0 is filled.
    #[allow(clippy::too_many_arguments)]
    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, colour: u32, radius: i32, outline: i32) {
        self.shape(
            &[
                RECT,
                x as u32,
                y as u32,
                w as u32,
                h as u32,
                colour,
                radius as u32,
                outline as u32,
            ],
            &[],
        );
    }

    pub fn circle(&mut self, x: i32, y: i32, r: i32, colour: u32, outline: i32) {
        self.shape(
            &[CIRCLE, x as u32, y as u32, r as u32, colour, outline as u32],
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
                width as u32,
                colour,
            ],
            &[],
        );
    }

    /// A filled polygon of at most 64 points; more are left out.
    pub fn polygon(&mut self, points: &[(i32, i32)], colour: u32) {
        const MAX: usize = 64;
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
        let n = bytes.len().min(512);
        self.shape(
            &[TEXT, x as u32, y as u32, size as u32, colour, n as u32],
            &bytes[..n],
        );
    }
}

impl Default for Shapes {
    fn default() -> Self {
        Self::new()
    }
}
