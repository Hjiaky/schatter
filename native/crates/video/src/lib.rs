//! Pictures for screen sharing: decoding other people's screens, capturing
//! and encoding this one.
//!
//! Screen shares travel as H.264 in the Annex B byte stream format (NAL units
//! behind start codes), one access unit per frame. [`Decoder`] turns such
//! frames into [`Picture`]s the GUI can draw, [`capture::Capturer`] reads the
//! X11 screen and [`Encoder`] turns pictures into frames.
//! The loop that shares a screen with them (when it is looked at, what is
//! encoded, which encoder) is `schatter-share` (`native/crates/share`), and
//! so is the screen's sound.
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
mod card;
mod codec;
mod convert;
mod encoder;
#[cfg(windows)]
mod encoder_mf;
mod held;
mod nal;
mod scale;
mod screen_encoder;
#[cfg(test)]
mod stand_in;
#[cfg(target_os = "linux")]
pub mod wayland;

pub use codec::{Decoded, Decoder};
pub use convert::{Order, bgra_to_i420_into, i420_to_bgra_as, i420_to_pixels_into};
pub use encoder::{BITRATE, Content, Encoder};
#[cfg(windows)]
pub use encoder_mf::MfEncoder;
pub use nal::is_keyframe;
pub use scale::{fit, fit_owned};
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
