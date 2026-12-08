//! The page: at most [`LIMIT`] bytes of UTF-8 with a caret between two
//! characters, and the rows it is laid out in.
//!
//! The text is always valid UTF-8, holds no control character but `\n`, and
//! the caret is always at a character boundary: every edit and every move
//! goes by whole characters, and what comes from outside (`Page::load`) is
//! made to read so before it is kept.
//!
//! Rows: a line (up to a `\n`) is cut every [`COLS`] characters. A caret at
//! the point where a line was cut stands at the start of the next row; one
//! at the end of a line that fills its last row stands after that row's
//! last column, so that a full row never needs an empty one after it.

/// The most bytes of text.
pub const LIMIT: usize = 16_000;
/// Characters in a row. The module cannot measure text: this is chosen so
/// that rows fit the view even when every character is a whole em wide.
pub const COLS: usize = 44;

/// Why an insert was not made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The page is full.
    Full,
    /// Not a character that may be typed.
    Char,
}

/// A character the page may hold: anything but a control character. (The
/// host draws none, and typed text never has one.) `\n` is the one line
/// break and is not a character in this sense.
pub fn allowed(c: char) -> bool {
    !c.is_control()
}

/// One row of the layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// Where its text starts, and where it ends (the end of its last
    /// character, before a `\n` that ends the line).
    pub start: usize,
    pub end: usize,
    /// Where the next row starts, if there is one.
    pub next: Option<usize>,
}

impl Row {
    /// The row was cut because it was full: the next row goes on in the
    /// same line.
    pub fn wrapped(&self) -> bool {
        self.next == Some(self.end)
    }
}

pub struct Page {
    buf: [u8; LIMIT],
    len: usize,
    /// The caret, a byte offset at a character boundary.
    caret: usize,
}

impl Page {
    pub const fn new() -> Page {
        Page {
            buf: [0; LIMIT],
            len: 0,
            caret: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    /// True when not even a one-byte character fits.
    pub fn is_full(&self) -> bool {
        self.len >= LIMIT
    }

    /// Takes `raw`, which is anyone's bytes, as the text: invalid UTF-8
    /// is dropped byte by byte, control characters are dropped (a tab
    /// becomes a space, a `\r\n` or `\r` a line break), and what is left
    /// is cut at the limit, at a character. The caret goes to the end.
    /// Answers whether anything was changed, cut or dropped.
    ///
    /// By hand and byte by byte, with a quick way for ASCII: a blob of
    /// 64 kB has to be read within the fuel of one call, and a loop over
    /// `char`s with a call for each took 250 to 550 units a byte.
    pub fn load(&mut self, raw: &[u8]) -> bool {
        self.len = 0;
        self.caret = 0;
        let mut i = 0;
        let mut after_cr = false;
        while i < raw.len() {
            let b = raw[i];
            if b < 0x80 {
                i += 1;
                let was_cr = after_cr;
                after_cr = b == b'\r';
                let c = match b {
                    b'\n' if was_cr => continue,
                    b'\n' | b'\r' => b'\n',
                    b'\t' => b' ',
                    0x20..=0x7e => b,
                    // The other controls, and DEL.
                    _ => continue,
                };
                if self.len >= LIMIT {
                    break;
                }
                self.buf[self.len] = c;
                self.len += 1;
                continue;
            }
            after_cr = false;
            let n = match b {
                0xc2..=0xdf => 2,
                0xe0..=0xef => 3,
                0xf0..=0xf4 => 4,
                // A continuation byte with no start, or one that never
                // starts anything.
                _ => {
                    i += 1;
                    continue;
                }
            };
            let Some(chunk) = raw.get(i..i + n) else {
                // Cut off at the end of the blob.
                i += 1;
                continue;
            };
            // Whether these `n` bytes are one character is for the
            // standard library to say (overlong forms, surrogates).
            let Ok(s) = core::str::from_utf8(chunk) else {
                i += 1;
                continue;
            };
            i += n;
            if s.chars().next().is_none_or(char::is_control) {
                continue;
            }
            if self.len + n > LIMIT {
                break;
            }
            self.buf[self.len..self.len + n].copy_from_slice(chunk);
            self.len += n;
        }
        self.caret = self.len;
        // Changed when it is not the bytes that came.
        self.bytes() != raw
    }

    /// Puts `c` at the caret. A line break is `\n`.
    pub fn insert(&mut self, c: char) -> Result<(), Refused> {
        if c != '\n' && !allowed(c) {
            return Err(Refused::Char);
        }
        let mut utf8 = [0u8; 4];
        let bytes = c.encode_utf8(&mut utf8).as_bytes();
        if self.len + bytes.len() > LIMIT {
            return Err(Refused::Full);
        }
        let at = self.caret;
        self.buf.copy_within(at..self.len, at + bytes.len());
        self.buf[at..at + bytes.len()].copy_from_slice(bytes);
        self.len += bytes.len();
        self.caret += bytes.len();
        Ok(())
    }

    /// The offset of the character before `at`, or `at` at the start.
    fn before(&self, at: usize) -> usize {
        let mut k = at.min(self.len);
        while k > 0 {
            k -= 1;
            if (self.buf[k] & 0xc0) != 0x80 {
                break;
            }
        }
        k
    }

    /// The offset after the character at `at`, or `at` at the end.
    fn after(&self, at: usize) -> usize {
        let mut k = at;
        if k >= self.len {
            return self.len;
        }
        k += 1;
        while k < self.len && (self.buf[k] & 0xc0) == 0x80 {
            k += 1;
        }
        k
    }

    /// Takes out the character before the caret. False at the start.
    pub fn backspace(&mut self) -> bool {
        let from = self.before(self.caret);
        if from == self.caret {
            return false;
        }
        self.buf.copy_within(self.caret..self.len, from);
        self.len -= self.caret - from;
        self.caret = from;
        true
    }

    /// Takes out the character at the caret. False at the end.
    pub fn delete(&mut self) -> bool {
        let to = self.after(self.caret);
        if to == self.caret {
            return false;
        }
        self.buf.copy_within(to..self.len, self.caret);
        self.len -= to - self.caret;
        true
    }

    pub fn left(&mut self) -> bool {
        let to = self.before(self.caret);
        let moved = to != self.caret;
        self.caret = to;
        moved
    }

    pub fn right(&mut self) -> bool {
        let to = self.after(self.caret);
        let moved = to != self.caret;
        self.caret = to;
        moved
    }

    pub fn set_caret(&mut self, at: usize) {
        // Held to a boundary, whatever came.
        let mut at = at.min(self.len);
        while at > 0 && at < self.len && (self.buf[at] & 0xc0) == 0x80 {
            at -= 1;
        }
        self.caret = at;
    }

    /// The characters in `start..end`.
    pub fn chars_between(&self, start: usize, end: usize) -> usize {
        let end = end.min(self.len);
        let start = start.min(end);
        self.buf[start..end]
            .iter()
            .filter(|b| (**b & 0xc0) != 0x80)
            .count()
    }

    /// The offset `n` characters after `start`, at most `end`.
    pub fn advance(&self, start: usize, n: usize, end: usize) -> usize {
        let end = end.min(self.len);
        let mut at = start.min(end);
        for _ in 0..n {
            if at >= end {
                break;
            }
            at = self.after(at).min(end);
        }
        at
    }

    /// The row that starts at `start`.
    pub fn row_at(&self, start: usize) -> Row {
        let mut at = start.min(self.len);
        let mut cols = 0;
        loop {
            if at >= self.len {
                return Row {
                    start,
                    end: self.len,
                    next: None,
                };
            }
            if self.buf[at] == b'\n' {
                return Row {
                    start,
                    end: at,
                    next: Some(at + 1),
                };
            }
            if cols == COLS {
                return Row {
                    start,
                    end: at,
                    next: Some(at),
                };
            }
            at = self.after(at);
            cols += 1;
        }
    }

    /// How many rows the page has: at least one.
    pub fn rows(&self) -> usize {
        let mut row = self.row_at(0);
        let mut n = 1;
        while let Some(next) = row.next {
            row = self.row_at(next);
            n += 1;
        }
        n
    }

    /// Row number `r` (the last one when there are fewer), and its number.
    pub fn row(&self, r: usize) -> (usize, Row) {
        let mut row = self.row_at(0);
        let mut n = 0;
        while n < r {
            let Some(next) = row.next else { break };
            row = self.row_at(next);
            n += 1;
        }
        (n, row)
    }

    /// Where the caret stands: its row, that row, and the column.
    pub fn caret_row(&self) -> (usize, Row, usize) {
        let mut row = self.row_at(0);
        let mut n = 0;
        loop {
            let here = self.caret >= row.start
                && self.caret <= row.end
                && !(row.wrapped() && self.caret == row.end);
            if here || row.next.is_none() {
                let col = self.chars_between(row.start, self.caret.min(row.end));
                return (n, row, col);
            }
            // Past this row: the next one owns it.
            let next = row.next.unwrap_or(self.len);
            row = self.row_at(next);
            n += 1;
        }
    }

    /// The most columns a caret may take in `row` when it is put there by
    /// a column: not the end of a row that was cut, which is the next
    /// row's start.
    pub fn max_col(&self, row: &Row) -> usize {
        let n = self.chars_between(row.start, row.end);
        if row.wrapped() {
            n.saturating_sub(1)
        } else {
            n
        }
    }

    /// Puts the caret in row `r` (the last one when there are fewer) at
    /// column `col`, as near as the row allows.
    pub fn put_caret(&mut self, r: usize, col: usize) {
        let (_, row) = self.row(r);
        let col = col.min(self.max_col(&row));
        self.caret = self.advance(row.start, col, row.end);
    }

    /// Up one row, keeping `col`; from the first row to the start.
    pub fn up(&mut self, col: usize) -> bool {
        let (r, _, _) = self.caret_row();
        let before = self.caret;
        if r == 0 {
            self.caret = 0;
        } else {
            self.put_caret(r - 1, col);
        }
        self.caret != before
    }

    /// Down one row, keeping `col`; from the last row to the end.
    pub fn down(&mut self, col: usize) -> bool {
        let (r, row, _) = self.caret_row();
        let before = self.caret;
        if row.next.is_none() {
            self.caret = self.len;
        } else {
            self.put_caret(r + 1, col);
        }
        self.caret != before
    }
}

impl Default for Page {
    fn default() -> Self {
        Self::new()
    }
}
