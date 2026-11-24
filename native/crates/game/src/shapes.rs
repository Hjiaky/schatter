//! The list of shapes a game draws a frame with, as it lies in the game's
//! memory, read as hostile.
//!
//! Each shape is a kind and then its fields, every one a little-endian
//! 32-bit word; coordinates and sizes are signed, in the game's own units
//! (the view it declares, at most 4096 × 4096), colours 0xAARRGGBB:
//!
//! | kind | fields |
//! |---|---|
//! | 1 clear | colour |
//! | 2 rectangle | x, y, w, h, colour, corner radius, outline width (0: filled) |
//! | 3 circle | x, y, r, colour, outline width (0: filled) |
//! | 4 line | x1, y1, x2, y2, width, colour |
//! | 5 polygon | colour, n (≤ 64), then n pairs x, y |
//! | 6 text | x, y, size, colour, n (bytes, ≤ 512, at most 128 characters), then n bytes of UTF-8, padded to a word |
//!
//! A list that does not read as this to its last byte is refused whole.
//! Numbers are held to a range rather than refused: a circle of radius
//! −5 is a circle of radius 0, a point a million units away is put at the
//! edge of what is drawn.

/// Coordinates are held to this far outside the view either way.
pub const REACH: i32 = 1 << 14;
/// Sizes (widths, radii, text) are held to this.
pub const MAX_SIZE: i32 = 1 << 13;
pub const MAX_POINTS: usize = 64;
pub const MAX_TEXT_BYTES: usize = 512;
pub const MAX_TEXT_CHARS: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    Clear {
        colour: u32,
    },
    Rect {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        colour: u32,
        radius: i32,
        outline: i32,
    },
    Circle {
        x: i32,
        y: i32,
        r: i32,
        colour: u32,
        outline: i32,
    },
    Line {
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        width: i32,
        colour: u32,
    },
    Polygon {
        colour: u32,
        points: Vec<(i32, i32)>,
    },
    Text {
        x: i32,
        y: i32,
        size: i32,
        colour: u32,
        text: String,
    },
}

/// Why a list of shapes was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Bad {
    Kind(u32),
    Short,
    TooManyPoints,
    TextTooLong,
    NotText,
    TooMany,
}

impl std::fmt::Display for Bad {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Bad::Kind(k) => write!(f, "a shape of no known kind ({k})"),
            Bad::Short => f.write_str("a shape cut off"),
            Bad::TooManyPoints => write!(f, "a polygon of more than {MAX_POINTS} points"),
            Bad::TextTooLong => write!(f, "a text of more than {MAX_TEXT_CHARS} characters"),
            Bad::NotText => f.write_str("a text that is not UTF-8"),
            Bad::TooMany => f.write_str("too many shapes"),
        }
    }
}

struct Words<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Words<'_> {
    fn word(&mut self) -> Result<u32, Bad> {
        let end = self.at.checked_add(4).ok_or(Bad::Short)?;
        let w = self.bytes.get(self.at..end).ok_or(Bad::Short)?;
        self.at = end;
        Ok(u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
    }
    fn coord(&mut self) -> Result<i32, Bad> {
        Ok((self.word()? as i32).clamp(-REACH, REACH))
    }
    fn size(&mut self) -> Result<i32, Bad> {
        Ok((self.word()? as i32).clamp(0, MAX_SIZE))
    }
    fn take(&mut self, n: usize) -> Result<&[u8], Bad> {
        let end = self.at.checked_add(n).ok_or(Bad::Short)?;
        let b = self.bytes.get(self.at..end).ok_or(Bad::Short)?;
        self.at = end;
        Ok(b)
    }
}

/// Reads `bytes` into `into`, adding at most `room` shapes; on any fault
/// nothing of `bytes` is added.
pub fn read(bytes: &[u8], into: &mut Vec<Shape>, room: usize) -> Result<(), Bad> {
    let mut words = Words { bytes, at: 0 };
    let mut read = Vec::new();
    while words.at < bytes.len() {
        if read.len() >= room {
            return Err(Bad::TooMany);
        }
        let shape = match words.word()? {
            1 => Shape::Clear {
                colour: words.word()?,
            },
            2 => Shape::Rect {
                x: words.coord()?,
                y: words.coord()?,
                w: words.size()?,
                h: words.size()?,
                colour: words.word()?,
                radius: words.size()?,
                outline: words.size()?,
            },
            3 => Shape::Circle {
                x: words.coord()?,
                y: words.coord()?,
                r: words.size()?,
                colour: words.word()?,
                outline: words.size()?,
            },
            4 => Shape::Line {
                x1: words.coord()?,
                y1: words.coord()?,
                x2: words.coord()?,
                y2: words.coord()?,
                width: words.size()?,
                colour: words.word()?,
            },
            5 => {
                let colour = words.word()?;
                let n = words.word()? as usize;
                if n > MAX_POINTS {
                    return Err(Bad::TooManyPoints);
                }
                let mut points = Vec::with_capacity(n);
                for _ in 0..n {
                    points.push((words.coord()?, words.coord()?));
                }
                Shape::Polygon { colour, points }
            }
            6 => {
                let x = words.coord()?;
                let y = words.coord()?;
                let size = words.size()?;
                let colour = words.word()?;
                let n = words.word()? as usize;
                if n > MAX_TEXT_BYTES {
                    return Err(Bad::TextTooLong);
                }
                let raw = words.take(n)?;
                let text = std::str::from_utf8(raw).map_err(|_| Bad::NotText)?;
                if text.chars().count() > MAX_TEXT_CHARS {
                    return Err(Bad::TextTooLong);
                }
                // Control characters are drawn as nothing.
                let text = text.chars().filter(|c| !c.is_control()).collect();
                words.take(n.div_ceil(4) * 4 - n)?;
                Shape::Text {
                    x,
                    y,
                    size,
                    colour,
                    text,
                }
            }
            other => return Err(Bad::Kind(other)),
        };
        read.push(shape);
    }
    into.append(&mut read);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(w: &[u32]) -> Vec<u8> {
        w.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    #[test]
    fn shapes_are_read_and_numbers_held_to_a_range() {
        let mut bytes = words(&[1, 0xff00_0000, 3, 10, 20, (-5i32) as u32, 0xffff_ffff, 0]);
        bytes.extend(words(&[2, 0x7fff_ffff, 0x8000_0000, 5, 5, 1, 0, 0]));
        bytes.extend(words(&[6, 1, 2, 12, 7, 2]));
        bytes.extend(b"hi\0\0");
        let mut out = Vec::new();
        read(&bytes, &mut out, 100).unwrap();
        assert_eq!(out.len(), 4);
        assert_eq!(
            out[1],
            Shape::Circle {
                x: 10,
                y: 20,
                r: 0,
                colour: 0xffff_ffff,
                outline: 0
            }
        );
        assert!(matches!(out[2], Shape::Rect { x: REACH, y, .. } if y == -REACH));
        assert!(matches!(&out[3], Shape::Text { text, .. } if text == "hi"));
    }

    #[test]
    fn a_list_that_does_not_read_is_refused_whole() {
        let mut out = Vec::new();
        let good = words(&[1, 0]);
        for (bad, why) in [
            (words(&[9]), Bad::Kind(9)),
            (words(&[3, 1, 2]), Bad::Short),
            (vec![1, 0, 0], Bad::Short),
            (words(&[5, 0, 65]), Bad::TooManyPoints),
            (words(&[5, 0, u32::MAX]), Bad::TooManyPoints),
            (words(&[6, 0, 0, 0, 0, 513]), Bad::TextTooLong),
            (words(&[6, 0, 0, 0, 0, u32::MAX]), Bad::TextTooLong),
            (words(&[6, 0, 0, 0, 0, 8]), Bad::Short),
            (
                [words(&[6, 0, 0, 0, 0, 2]), vec![0xff, 0xfe, 0, 0]].concat(),
                Bad::NotText,
            ),
            (
                [words(&[6, 0, 0, 0, 0, 3]), b"abc".to_vec()].concat(),
                Bad::Short,
            ),
        ] {
            let bytes = [good.clone(), bad].concat();
            assert_eq!(read(&bytes, &mut out, 100), Err(why));
            assert!(out.is_empty());
        }
        let many = words(&[1, 0]).repeat(11);
        assert_eq!(read(&many, &mut out, 10), Err(Bad::TooMany));
        assert!(out.is_empty());
    }
}
