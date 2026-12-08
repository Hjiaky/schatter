//! The list of shapes a frame is, in the encoding the host reads: each
//! shape is a kind and then its fields, every one a little-endian 32-bit
//! word (see `native/crates/game/src/shapes.rs` for the reader). Only the
//! three kinds a page of text needs.

pub const CLEAR: u32 = 1;
pub const RECT: u32 = 2;
pub const TEXT: u32 = 6;

/// A text of at most this many bytes is one shape (the host's end).
pub const MAX_TEXT_BYTES: usize = 512;

/// An opaque colour, 0xAARRGGBB.
pub const fn colour(r: u8, g: u8, b: u8) -> u32 {
    0xff00_0000 | (r as u32) << 16 | (g as u32) << 8 | b as u32
}

const CAP: usize = 16 * 1024;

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

    /// A filled rectangle.
    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, colour: u32, radius: i32) {
        self.shape(
            &[
                RECT,
                x as u32,
                y as u32,
                w as u32,
                h as u32,
                colour,
                radius as u32,
                0,
            ],
            &[],
        );
    }

    /// `text` as one shape; one that does not fit the host's end (512
    /// bytes) is cut at a character.
    pub fn text(&mut self, x: i32, y: i32, size: i32, colour: u32, text: &[u8]) {
        let mut n = text.len().min(MAX_TEXT_BYTES);
        // Never cut inside a character: the host refuses the whole list.
        while n > 0 && n < text.len() && (text[n] & 0xc0) == 0x80 {
            n -= 1;
        }
        self.shape(
            &[TEXT, x as u32, y as u32, size as u32, colour, n as u32],
            &text[..n],
        );
    }
}

impl Default for Shapes {
    fn default() -> Self {
        Self::new()
    }
}
