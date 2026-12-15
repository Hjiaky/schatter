//! Pictures for screen sharing: decoding other people's screens, capturing
//! and encoding this one.
//!
//! Screen shares travel as H.264 in the Annex B byte stream format (NAL units
//! behind start codes), one access unit per frame. [`Decoder`] turns such
//! frames into [`Picture`]s the GUI can draw, [`capture::Capturer`] reads the
//! X11 screen and [`Encoder`] turns pictures into frames.
//!
//! What a [`Decoder`] is fed comes from the network and is hostile: no input
//! may panic, and none may make it allocate without end (see
//! [`MAX_DIMENSION`] and [`MAX_FRAME_BYTES`]).
//!
//! Colour: everything here is BT.601, limited range (Y 16..=235, chroma
//! 16..=240), with 4:2:0 chroma sited between the pixels. The encoder says so
//! in the stream (VUI); the decoder assumes it whatever a stream says.

#[cfg(target_os = "linux")]
pub mod capture;
#[cfg(windows)]
#[path = "capture_windows.rs"]
pub mod capture;
mod codec;
mod convert;
mod encoder;
#[cfg(windows)]
mod encoder_mf;
mod nal;
mod screen_encoder;
#[cfg(target_os = "linux")]
pub mod wayland;

pub use codec::{Decoded, Decoder};
pub use convert::{Order, bgra_to_i420_into, i420_to_bgra_as, i420_to_pixels_into};
pub use encoder::{BITRATE, Content, Encoder};
#[cfg(windows)]
pub use encoder_mf::MfEncoder;
pub use nal::is_keyframe;
pub use screen_encoder::ScreenEncoder;

/// The largest width and the largest height of a picture that is decoded,
/// converted or encoded. (The encoder's own limit is lower, see
/// [`Encoder::new`].)
pub const MAX_DIMENSION: u32 = 4096;

/// The largest frame, in bytes, a [`Decoder`] looks at.
pub const MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;

/// A picture as the GUI draws it: 4 bytes per pixel, B G R A, alpha 255, rows
/// top to bottom, no padding.
#[derive(Clone, PartialEq)]
pub struct Picture {
    /// Pixels per row.
    pub width: u32,
    /// Rows.
    pub height: u32,
    /// `width * height * 4` bytes.
    pub bgra: Vec<u8>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Picture({}x{}, {} bytes)",
            self.width,
            self.height,
            self.bgra.len()
        )
    }
}

/// The number of bytes a BGRA picture of this size has, if the size is one
/// this crate works with.
fn bgra_len(width: u32, height: u32) -> Result<usize, String> {
    if width == 0 || height == 0 {
        return Err("picture is empty".into());
    }
    if width > MAX_DIMENSION || height > MAX_DIMENSION {
        return Err(format!("picture of {width}x{height} is too large"));
    }
    Ok(width as usize * height as usize * 4)
}

/// BGRA → I420 (BT.601, limited range). The result is the Y plane
/// (`width * height` bytes), then U, then V (`width/2 * height/2` bytes
/// each), without padding. Chroma is the average of each 2×2 block. Alpha is
/// ignored.
///
/// `width` and `height` must be even, at most [`MAX_DIMENSION`], and match
/// the length of `bgra`; otherwise this is an `Err`.
pub fn bgra_to_i420(bgra: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    convert::bgra_to_i420_into(bgra, width, height, &mut out)?;
    Ok(out)
}

/// I420 planes (with strides) → BGRA (BT.601, limited range): see
/// [`i420_to_bgra_as`].
pub fn i420_to_bgra(
    y: &[u8],
    u: &[u8],
    v: &[u8],
    strides: (usize, usize, usize),
    width: u32,
    height: u32,
) -> Result<Picture, String> {
    i420_to_bgra_as(y, u, v, strides, width, height, Colour::default())
}

/// How the numbers of a YUV picture stand for colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Colour {
    /// Luma from 0 to 255 instead of 16 to 235. Browsers send screens
    /// like this and say so; read as limited, everything comes out darker.
    pub full_range: bool,
    /// The BT.709 matrix instead of BT.601.
    pub bt709: bool,
}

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

/// The smaller copy [`fit`] makes, or `None` where the picture is to stay
/// as it is.
fn scaled(picture: &Picture, max_width: u32, max_height: u32) -> Option<Picture> {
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

    let (w, h, tw, th) = (w as usize, h as usize, tw as usize, th as usize);
    // The source columns and rows that make up each target column and row.
    let spans = |source: usize, target: usize| -> Vec<(usize, usize)> {
        (0..target)
            .map(|i| {
                let start = (i * source / target).min(source - 1);
                let end = ((i + 1) * source / target).clamp(start + 1, source);
                (start, end)
            })
            .collect()
    };
    let columns = spans(w, tw);
    let rows = spans(h, th);
    let mut bgra = vec![255u8; tw * th * 4];
    let mut sums = vec![[0u32; 3]; tw];
    for (&(y0, y1), out) in rows.iter().zip(bgra.chunks_exact_mut(tw * 4)) {
        sums.fill([0; 3]);
        for row in picture.bgra[y0 * w * 4..y1 * w * 4].chunks_exact(w * 4) {
            for (&(x0, x1), sum) in columns.iter().zip(sums.iter_mut()) {
                for px in row[x0 * 4..x1 * 4].as_chunks::<4>().0 {
                    sum[0] += px[0] as u32;
                    sum[1] += px[1] as u32;
                    sum[2] += px[2] as u32;
                }
            }
        }
        for ((&(x0, x1), sum), px) in columns
            .iter()
            .zip(&sums)
            .zip(out.as_chunks_mut::<4>().0.iter_mut())
        {
            let count = ((x1 - x0) * (y1 - y0)) as u32;
            px[0] = ((sum[0] + count / 2) / count) as u8;
            px[1] = ((sum[1] + count / 2) / count) as u8;
            px[2] = ((sum[2] + count / 2) / count) as u8;
        }
    }
    Some(Picture {
        width: tw as u32,
        height: th as u32,
        bgra,
    })
}

#[cfg(test)]
mod colour_tests {
    use super::*;

    /// One grey and one coloured value, written the way each convention
    /// writes them, come back as what they were.
    #[test]
    fn each_convention_is_read_back() {
        // (colour, [Y, U, V] of sRGB (43, 58, 54)), computed by the
        // matrices of BT.601 and BT.709, limited and full range.
        let cases = [
            (
                Colour {
                    full_range: false,
                    bt709: false,
                },
                [62u8, 128, 122],
            ),
            (
                Colour {
                    full_range: true,
                    bt709: false,
                },
                [53, 128, 121],
            ),
            (
                Colour {
                    full_range: false,
                    bt709: true,
                },
                [63, 128, 122],
            ),
            (
                Colour {
                    full_range: true,
                    bt709: true,
                },
                [55, 128, 121],
            ),
        ];
        for (colour, [y, u, v]) in cases {
            let picture = i420_to_bgra_as(&[y; 4], &[u], &[v], (2, 1, 1), 2, 2, colour).unwrap();
            let (b, g, r) = (
                picture.bgra[0] as i32,
                picture.bgra[1] as i32,
                picture.bgra[2] as i32,
            );
            assert!(
                (r - 43).abs() <= 3 && (g - 58).abs() <= 3 && (b - 54).abs() <= 3,
                "{colour:?} gave #{r:02x}{g:02x}{b:02x}"
            );
        }
        // Read the wrong way, full range comes out darker: that is what
        // a browser's screen looked like before the stream was asked.
        let wrong = i420_to_bgra(&[55; 4], &[128], &[121], (2, 1, 1), 2, 2).unwrap();
        assert!(wrong.bgra[1] < 52, "{}", wrong.bgra[1]);
    }
}
