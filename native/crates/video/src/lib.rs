//! Pictures for screen sharing: decoding other people's screens, capturing
//! and encoding this one.
//!
//! Screen shares travel as H.264 in the Annex B byte stream format (NAL units
//! behind start codes), one access unit per frame. [`Decoder`] turns such
//! frames into [`Picture`]s the GUI can draw, [`capture::Capturer`] reads the
//! X11 screen and an [`Encode`] turns pictures into frames: [`Encoder`] in
//! software, or the graphics card where it is asked for and can
//! ([`encoder`]), where everything it hands back is tried, checked and
//! decoded before it goes out (`card.rs`). For a viewer who cannot show H.264 a share goes in VP8
//! ([`Vp8Encoder`]), and a screen that comes in VP8 is shown with
//! [`Vp8Decoder`]. The loop that shares a screen with them (when it is looked
//! at, what is encoded, which encoder) is `schatter-share`
//! (`native/crates/share`), and so is the screen's sound.
//!
//! What a [`Decoder`] is fed comes from the network and is hostile: no input
//! may panic, and none may make it allocate without end (see
//! [`MAX_DIMENSION`] and [`MAX_FRAME_BYTES`]).
//!
//! Colour: everything here is BT.601, limited range (Y 16..=235, chroma
//! 16..=240), with 4:2:0 chroma sited between the pixels. The encoder says so
//! in the stream (VUI); the decoder assumes it whatever a stream says.

mod av1;
pub mod camera;
#[cfg(target_os = "linux")]
pub mod capture;
#[cfg(windows)]
#[path = "capture_windows.rs"]
pub mod capture;
mod card;
#[cfg(test)]
mod card_stand_in;
mod codec;
mod encode;
mod encoder;
mod film;
mod foreign;
mod frame;
// Media Foundation writes its own slice headers: on Windows only the
// parameter sets are written here.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod headers;
#[cfg(windows)]
mod mf;
/// The hardware encoders Media Foundation lists, for a test on Windows.
#[cfg(windows)]
#[doc(hidden)]
pub use mf::hardware_encoders as media_foundation_encoders;
#[cfg(any(target_os = "linux", windows))]
mod mft;
mod nal;
#[cfg(any(windows, test))]
mod pixels;
mod shown;
mod simd;
#[cfg(target_os = "linux")]
mod vaapi;
mod vp8;
mod vp9;
#[cfg(target_os = "linux")]
pub mod wayland;

pub use codec::Decoder;
#[doc(hidden)]
pub use encode::untried_hardware_encoder;
pub use encode::{Encode, encode_or_fall_back, encoder, hardware_encoder, hardware_left};
pub use encoder::{Content, Encoder};
pub use film::{FilmCodec, FilmDecoder, FilmPicture, MAX_FILM_PIXELS};
pub use frame::{I420, fitted_size, threads_for, to_i420};
pub use nal::is_keyframe;
pub use shown::Yuv;
pub use vp8::{Vp8Decoder, Vp8Encoder};

/// The code that drives Media Foundation's encoder, run against a stand-in
/// made of OpenH264, for the tests of a machine without Windows.
#[cfg(any(target_os = "linux", windows))]
#[doc(hidden)]
pub use mft::stand_in;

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

fn clamp_u8(value: i32) -> u8 {
    value.clamp(0, 255) as u8
}

/// BGRA → I420 (BT.601, limited range). The result is the Y plane
/// (`width * height` bytes), then U, then V (`width/2 * height/2` bytes
/// each), without padding. Chroma is the average of each 2×2 block. Alpha is
/// ignored.
///
/// `width` and `height` must be even, at most [`MAX_DIMENSION`], and match
/// the length of `bgra`; otherwise this is an `Err`.
pub fn bgra_to_i420(bgra: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let len = bgra_len(width, height)?;
    if !width.is_multiple_of(2) || !height.is_multiple_of(2) {
        return Err(format!("picture of {width}x{height} is not even"));
    }
    if bgra.len() != len {
        return Err(format!(
            "picture of {width}x{height} needs {len} bytes, got {}",
            bgra.len()
        ));
    }
    let (w, h) = (width as usize, height as usize);
    let (cw, ch) = (w / 2, h / 2);
    let mut out = vec![0u8; w * h + 2 * cw * ch];
    let (y_plane, chroma) = out.split_at_mut(w * h);
    let (u_plane, v_plane) = chroma.split_at_mut(cw * ch);

    for (src, dst) in bgra.as_chunks::<4>().0.iter().zip(y_plane.iter_mut()) {
        let (b, g, r) = (src[0] as i32, src[1] as i32, src[2] as i32);
        *dst = (((66 * r + 129 * g + 25 * b + 128) >> 8) + 16) as u8;
    }
    let rows = bgra.chunks_exact(w * 8);
    let out_rows = u_plane
        .chunks_exact_mut(cw)
        .zip(v_plane.chunks_exact_mut(cw));
    for (pair, (u_row, v_row)) in rows.zip(out_rows) {
        let (top, bottom) = pair.split_at(w * 4);
        let blocks = top
            .as_chunks::<8>()
            .0
            .iter()
            .zip(bottom.as_chunks::<8>().0.iter());
        for ((t, bt), (u, v)) in blocks.zip(u_row.iter_mut().zip(v_row.iter_mut())) {
            let b = (t[0] as i32 + t[4] as i32 + bt[0] as i32 + bt[4] as i32 + 2) >> 2;
            let g = (t[1] as i32 + t[5] as i32 + bt[1] as i32 + bt[5] as i32 + 2) >> 2;
            let r = (t[2] as i32 + t[6] as i32 + bt[2] as i32 + bt[6] as i32 + 2) >> 2;
            *u = clamp_u8(((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128);
            *v = clamp_u8(((112 * r - 94 * g - 18 * b + 128) >> 8) + 128);
        }
    }
    Ok(out)
}

/// I420 planes (with strides) → BGRA (BT.601, limited range; values outside
/// the range are clamped). Chroma is not interpolated: each 2×2 block takes
/// its one chroma sample.
///
/// `strides` are the bytes per row of the Y, U and V plane. The size may be
/// odd (the chroma planes then have `(width + 1) / 2` by `(height + 1) / 2`
/// samples). `Err` when the size is empty or above [`MAX_DIMENSION`], or when
/// a stride or a plane is too short for it.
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

/// [`i420_to_bgra`] for a stream that says how its colours are to be read.
pub fn i420_to_bgra_as(
    y: &[u8],
    u: &[u8],
    v: &[u8],
    strides: (usize, usize, usize),
    width: u32,
    height: u32,
    colour: Colour,
) -> Result<Picture, String> {
    // Fixed point, eight bits behind the point: luma scale and offset, then
    // red from V, green from U and from V, blue from U.
    let (scale, offset, rv, gu, gv, bu) = match (colour.full_range, colour.bt709) {
        (false, false) => (298, 16, 409, -100, -208, 516),
        (true, false) => (256, 0, 359, -88, -183, 454),
        (false, true) => (298, 16, 459, -55, -136, 541),
        (true, true) => (256, 0, 403, -48, -120, 475),
    };
    let len = bgra_len(width, height)?;
    let (w, h) = (width as usize, height as usize);
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let (sy, su, sv) = strides;
    // The last row of a plane need not be padded to the stride.
    let long_enough = |plane: &[u8], stride: usize, row: usize, rows: usize| {
        stride >= row
            && (rows - 1)
                .checked_mul(stride)
                .and_then(|n| n.checked_add(row))
                .is_some_and(|n| plane.len() >= n)
    };
    if !long_enough(y, sy, w, h) || !long_enough(u, su, cw, ch) || !long_enough(v, sv, cw, ch) {
        return Err(format!("planes are too short for {width}x{height}"));
    }

    let mut bgra = vec![0u8; len];
    for (row, out) in bgra.chunks_exact_mut(w * 4).enumerate() {
        let y_row = &y[row * sy..row * sy + w];
        let u_row = &u[(row / 2) * su..(row / 2) * su + cw];
        let v_row = &v[(row / 2) * sv..(row / 2) * sv + cw];
        let chroma = u_row.iter().zip(v_row);
        for ((ys, px), (&cu, &cv)) in y_row.chunks(2).zip(out.chunks_mut(8)).zip(chroma) {
            let d = cu as i32 - 128;
            let e = cv as i32 - 128;
            let r_add = rv * e + 128;
            let g_add = gu * d + gv * e + 128;
            let b_add = bu * d + 128;
            for (&luma, p) in ys.iter().zip(px.as_chunks_mut::<4>().0.iter_mut()) {
                let c = scale * (luma as i32 - offset);
                p[0] = clamp_u8((c + b_add) >> 8);
                p[1] = clamp_u8((c + g_add) >> 8);
                p[2] = clamp_u8((c + r_add) >> 8);
                p[3] = 255;
            }
        }
    }
    Ok(Picture {
        width,
        height,
        bgra,
    })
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
    let (w, h) = (picture.width as u64, picture.height as u64);
    if w == 0 || h == 0 || w.checked_mul(h * 4) != Some(picture.bgra.len() as u64) {
        return picture.clone();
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
        return picture.clone();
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
    Picture {
        width: tw as u32,
        height: th as u32,
        bgra,
    }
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
