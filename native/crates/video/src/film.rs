//! A film's pictures out of its container (MP4, Matroska, WebM): H.264,
//! VP8, VP9 or AV1, behind one [`FilmDecoder`].
//!
//! H.264 comes in the AVCC form (each NAL unit behind its length),
//! parameter sets in an `avcC` record. Everything here comes from a file
//! someone attached and is hostile: it is taken apart and checked before
//! OpenH264 sees it, as a screen's frames are (`codec.rs`). VP8 goes to
//! the decoder of the screens (`vp8.rs`), VP9 to `fabric_vp9` (`vp9.rs`),
//! AV1 to `fabric_av1` (`av1.rs`), each held to [`MAX_FILM_PIXELS`] before
//! it allocates.
//!
//! A film may have B-frames: OpenH264 gives its pictures in the order they
//! are shown, later than they went in. Each picture takes the earliest
//! time of those handed in and not yet given out. VP8, VP9 and AV1 show
//! their pictures in the order they are decoded.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use openh264::OpenH264API;
use openh264::decoder::{Decoder as H264Decoder, DecoderConfig, Flush};
use openh264::formats::YUVSource;

use crate::av1::Av1Film;
use crate::nal::{self, NAL_IDR, NAL_PARTITION_A, NAL_PARTITION_C, NAL_PPS, NAL_SLICE, NAL_SPS};
use crate::vp8::Vp8Decoder;
use crate::vp9::Vp9Film;
use crate::{Colour, MAX_DIMENSION, MAX_FRAME_BYTES, Picture, fit, i420_to_bgra_as};

/// The most pixels a film's picture may have: 4096 × 2304, a little more
/// than 4K. OpenH264 holds up to 16 pictures of that size for reference,
/// some 230 MB at worst; a larger film is not played.
pub const MAX_FILM_PIXELS: u64 = 4096 * 2304;

/// The most parameter sets of each kind an `avcC` may bring.
const MAX_SETS: usize = 8;
/// The most times kept for pictures still inside the decoder: more than
/// any honest film holds back (16 references and a little).
const MAX_PENDING: usize = 32;

/// A picture of a film: red, green, blue, alpha (255), rows from the top,
/// no padding, at most the size it was asked to fit in.
#[derive(Clone, PartialEq)]
pub struct FilmPicture {
    /// When it is shown, in the film's microseconds.
    pub at: i64,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for FilmPicture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "FilmPicture({} µs, {}x{})",
            self.at, self.width, self.height
        )
    }
}

/// The format of a film's pictures, as its container names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilmCodec {
    /// H.264, with its `avcC` record.
    H264(Vec<u8>),
    Vp8,
    Vp9,
    /// AV1, with its `av1C` record.
    Av1(Vec<u8>),
}

/// Decodes a film's picture track, whichever of [`FilmCodec`] it is.
pub struct FilmDecoder {
    inner: Inner,
}

enum Inner {
    H264(Box<H264Film>),
    Vp8 {
        decoder: Box<Vp8Decoder>,
        /// After a seek or a frame that did not decode: what comes before
        /// the next keyframe is skipped, not failed.
        need_keyframe: bool,
        fit: (u32, u32),
    },
    Vp9 {
        decoder: Box<Vp9Film>,
        fit: (u32, u32),
    },
    Av1 {
        decoder: Box<Av1Film>,
        fit: (u32, u32),
    },
}

impl FilmDecoder {
    /// A decoder for a track of `codec`; pictures larger than `fit` are made
    /// smaller (keeping their shape).
    pub fn new(codec: &FilmCodec, fit: (u32, u32)) -> Result<Self, String> {
        let fit = (fit.0.clamp(2, MAX_DIMENSION), fit.1.clamp(2, MAX_DIMENSION));
        let inner = match codec {
            FilmCodec::H264(avcc) => Inner::H264(Box::new(H264Film::new(avcc, fit)?)),
            FilmCodec::Vp8 => Inner::Vp8 {
                decoder: Box::new(Vp8Decoder::with_max_pixels(MAX_FILM_PIXELS)),
                need_keyframe: true,
                fit,
            },
            FilmCodec::Vp9 => Inner::Vp9 {
                decoder: Box::new(Vp9Film::new()),
                fit,
            },
            FilmCodec::Av1(record) => Inner::Av1 {
                decoder: Box::new(Av1Film::new(record)?),
                fit,
            },
        };
        Ok(Self { inner })
    }

    /// Forgets what was decoded, for a seek: the next picture comes from
    /// the next keyframe.
    pub fn reset(&mut self) -> Result<(), String> {
        match &mut self.inner {
            Inner::H264(d) => d.reset(),
            Inner::Vp8 {
                decoder,
                need_keyframe,
                ..
            } => {
                decoder.lost();
                *need_keyframe = true;
                Ok(())
            }
            Inner::Vp9 { decoder, .. } => {
                decoder.reset();
                Ok(())
            }
            Inner::Av1 { decoder, .. } => {
                decoder.reset();
                Ok(())
            }
        }
    }

    /// One sample, shown at `at` µs; `key` where the container says it is
    /// a place to start from. `Ok(None)` while the decoder holds the picture
    /// back, for a frame that is not shown, and for a sample skipped while
    /// waiting for a keyframe. `Err`: this sample did not decode (those up
    /// to the next keyframe are then skipped). Never panics, whatever the
    /// bytes.
    pub fn decode(
        &mut self,
        sample: &[u8],
        at: i64,
        key: bool,
    ) -> Result<Option<FilmPicture>, String> {
        match &mut self.inner {
            Inner::H264(d) => d.decode(sample, at, key),
            Inner::Vp8 {
                decoder,
                need_keyframe,
                fit,
            } => {
                if sample.len() > MAX_FRAME_BYTES {
                    *need_keyframe = true;
                    decoder.lost();
                    return Err(format!("a sample of {} bytes is too large", sample.len()));
                }
                // The frame's own word: its tag's lowest bit.
                let is_key = sample.first().is_some_and(|b| b & 1 == 0);
                if *need_keyframe && !is_key {
                    return Ok(None);
                }
                let colour = Colour::default();
                let got = decoder.decode_with(sample, |yuv| {
                    i420_to_bgra_as(
                        yuv.y,
                        yuv.u,
                        yuv.v,
                        yuv.strides,
                        yuv.width,
                        yuv.height,
                        colour,
                    )
                });
                match got {
                    Ok(Some(Ok(picture))) => {
                        *need_keyframe = false;
                        Ok(Some(finish(picture, at, *fit)))
                    }
                    Ok(Some(Err(e))) | Err(e) => {
                        *need_keyframe = true;
                        decoder.lost();
                        Err(e)
                    }
                    Ok(None) => Ok(None),
                }
            }
            Inner::Vp9 { decoder, fit } => Ok(decoder.decode(sample)?.map(|p| finish(p, at, *fit))),
            Inner::Av1 { decoder, fit } => Ok(decoder.decode(sample)?.map(|p| finish(p, at, *fit))),
        }
    }

    /// The pictures still inside the decoder, at the end of the film.
    pub fn flush(&mut self) -> Vec<FilmPicture> {
        match &mut self.inner {
            Inner::H264(d) => d.flush(),
            Inner::Vp8 { .. } | Inner::Vp9 { .. } | Inner::Av1 { .. } => Vec::new(),
        }
    }
}

/// A picture made no larger than `fit_in`, its colours as RGBA.
fn finish(mut picture: Picture, at: i64, fit_in: (u32, u32)) -> FilmPicture {
    if picture.width > fit_in.0 || picture.height > fit_in.1 {
        picture = fit(&picture, fit_in.0, fit_in.1);
    }
    let Picture {
        width,
        height,
        mut bgra,
    } = picture;
    for px in bgra.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    FilmPicture {
        at,
        width,
        height,
        rgba: bgra,
    }
}

/// Decodes a film's H.264 track.
struct H264Film {
    inner: H264Decoder,
    /// The parameter sets of the `avcC`, as an Annex B stream, put in front
    /// of the first sample after a start or a seek.
    sets: Vec<u8>,
    /// How many bytes stand before each NAL unit: 1, 2 or 4.
    length: usize,
    colour: Colour,
    /// The next picture has to start from a keyframe (at the start, after a
    /// seek and after a sample that did not decode).
    need_keyframe: bool,
    /// The parameter sets were handed in since the last reset.
    sets_given: bool,
    /// The times of the samples inside the decoder, earliest first.
    pending: BinaryHeap<Reverse<i64>>,
    /// The largest picture given out; larger ones are made smaller.
    fit: (u32, u32),
    scratch: Vec<u8>,
}

/// Reads a big-endian number of `n` bytes at `at`.
fn be(bytes: &[u8], at: usize, n: usize) -> Option<usize> {
    let part = bytes.get(at..at.checked_add(n)?)?;
    Some(part.iter().fold(0usize, |v, &b| (v << 8) | b as usize))
}

/// Checks a sequence parameter set before OpenH264 sees it: readable, of a
/// size within the bounds, of frames and not fields.
fn check_sps(unit: &[u8]) -> Result<Colour, String> {
    let (w, h, frames_only) = nal::sps_frames(unit)?;
    if !frames_only {
        return Err("the film is interlaced".into());
    }
    if w > MAX_DIMENSION || h > MAX_DIMENSION || u64::from(w) * u64::from(h) > MAX_FILM_PIXELS {
        return Err(format!("a picture of {w}x{h} is too large"));
    }
    Ok(nal::sps_colour(unit))
}

fn new_inner() -> Result<H264Decoder, String> {
    H264Decoder::with_api_config(
        OpenH264API::from_source(),
        DecoderConfig::new().flush_after_decode(Flush::NoFlush),
    )
    .map_err(|e| format!("cannot start the H.264 decoder: {e}"))
}

impl H264Film {
    /// A decoder for the track whose `avcC` record is `avcc`; pictures
    /// larger than `fit` are made smaller (keeping their shape).
    fn new(avcc: &[u8], fit: (u32, u32)) -> Result<Self, String> {
        // configurationVersion, profile, compatibility, level,
        // lengthSizeMinusOne, then the sets.
        if avcc.len() < 7 || avcc[0] != 1 {
            return Err("the film's H.264 record does not read".into());
        }
        let length = (avcc[4] & 3) as usize + 1;
        if length == 3 {
            return Err("the film's H.264 record does not read".into());
        }
        let mut sets = Vec::new();
        let mut colour = None;
        let mut at = 5;
        for kind in [NAL_SPS, NAL_PPS] {
            let count = *avcc.get(at).ok_or("the film's H.264 record ends early")? as usize;
            let count = if kind == NAL_SPS { count & 0x1f } else { count };
            at += 1;
            if count > MAX_SETS {
                return Err("the film's H.264 record has too many parameter sets".into());
            }
            for _ in 0..count {
                let len = be(avcc, at, 2).ok_or("the film's H.264 record ends early")?;
                let unit = avcc
                    .get(at + 2..at + 2 + len)
                    .ok_or("the film's H.264 record ends early")?;
                at += 2 + len;
                if nal::unit_type(unit) != kind || unit.first().is_some_and(|b| b & 0x80 != 0) {
                    return Err("the film's H.264 record does not read".into());
                }
                if kind == NAL_SPS {
                    colour = Some(check_sps(unit)?);
                }
                sets.extend_from_slice(&[0, 0, 0, 1]);
                sets.extend_from_slice(unit);
            }
        }
        // The sets may also come with the samples (`avc3`); if they are
        // here, the size they name is known now.
        Ok(Self {
            inner: new_inner()?,
            sets,
            length,
            colour: colour.unwrap_or_default(),
            need_keyframe: true,
            sets_given: false,
            pending: BinaryHeap::new(),
            fit: (fit.0.clamp(2, MAX_DIMENSION), fit.1.clamp(2, MAX_DIMENSION)),
            scratch: Vec::new(),
        })
    }

    /// Forgets what was decoded, for a seek: the next picture comes from
    /// the next keyframe.
    fn reset(&mut self) -> Result<(), String> {
        self.inner = new_inner()?;
        self.need_keyframe = true;
        self.sets_given = false;
        self.pending.clear();
        Ok(())
    }

    /// One sample, shown at `at` µs; `key` where the container says it is
    /// a place to start from. `Ok(None)` while the decoder holds the picture
    /// back, and for a sample skipped while waiting for a keyframe. `Err`:
    /// this sample did not decode (those up to the next keyframe are then
    /// skipped). Never panics, whatever the bytes.
    pub fn decode(
        &mut self,
        sample: &[u8],
        at: i64,
        key: bool,
    ) -> Result<Option<FilmPicture>, String> {
        let result = self.decode_checked(sample, at, key);
        if result.is_err() {
            self.need_keyframe = true;
        }
        result
    }

    fn decode_checked(
        &mut self,
        sample: &[u8],
        at: i64,
        key: bool,
    ) -> Result<Option<FilmPicture>, String> {
        if sample.len() > MAX_FRAME_BYTES {
            return Err(format!("a sample of {} bytes is too large", sample.len()));
        }
        self.scratch.clear();
        let (mut idr, mut slices, mut rest) = (false, false, sample);
        while !rest.is_empty() {
            let len = be(rest, 0, self.length).ok_or("a sample ends early")?;
            let unit = rest
                .get(self.length..self.length + len)
                .ok_or("a sample ends early")?;
            rest = &rest[self.length + len..];
            let Some(&header) = unit.first() else {
                continue;
            };
            if header & 0x80 != 0 {
                return Err("damaged NAL unit".into());
            }
            match header & 0x1f {
                NAL_SLICE => slices = true,
                NAL_IDR => idr = true,
                NAL_SPS => self.colour = check_sps(unit)?,
                NAL_PPS => {}
                NAL_PARTITION_A..=NAL_PARTITION_C => {
                    return Err("data partitioning is not supported".into());
                }
                _ => continue,
            }
            self.scratch.extend_from_slice(&[0, 0, 0, 1]);
            self.scratch.extend_from_slice(unit);
        }
        if !idr && !slices {
            return Ok(None);
        }
        if self.need_keyframe && !(idr || key) {
            return Ok(None);
        }
        if !self.sets_given {
            let mut with = self.sets.clone();
            with.extend_from_slice(&self.scratch);
            self.scratch = with;
            self.sets_given = true;
        }
        self.need_keyframe = false;
        if self.pending.len() >= MAX_PENDING {
            // More held back than a film holds: the oldest is let go of.
            let mut kept: Vec<_> = self.pending.drain().collect();
            kept.sort();
            kept.truncate(MAX_PENDING - 1);
            self.pending.extend(kept);
        }
        self.pending.push(Reverse(at));
        let fit = self.fit;
        let colour = self.colour;
        let decoded = self
            .inner
            .decode(&self.scratch)
            .map_err(|_| "a picture of the film does not decode".to_string())?;
        let Some(yuv) = decoded else {
            return Ok(None);
        };
        let shown = self.pending.pop().map_or(at, |Reverse(t)| t);
        picture_of(&yuv, shown, colour, fit).map(Some)
    }

    /// The pictures still inside the decoder, at the end of the film.
    pub fn flush(&mut self) -> Vec<FilmPicture> {
        let (colour, fit) = (self.colour, self.fit);
        let Ok(left) = self.inner.flush_remaining() else {
            self.pending.clear();
            return Vec::new();
        };
        let mut out = Vec::new();
        for yuv in left.iter().take(MAX_PENDING) {
            let Some(Reverse(at)) = self.pending.pop() else {
                break;
            };
            if let Ok(p) = picture_of(yuv, at, colour, fit) {
                out.push(p);
            }
        }
        self.pending.clear();
        out
    }
}

fn picture_of(
    yuv: &impl YUVSource,
    at: i64,
    colour: Colour,
    fit_in: (u32, u32),
) -> Result<FilmPicture, String> {
    let (width, height) = yuv.dimensions();
    if width == 0
        || height == 0
        || width > MAX_DIMENSION as usize
        || height > MAX_DIMENSION as usize
        || (width as u64) * (height as u64) > MAX_FILM_PIXELS
    {
        return Err(format!("a picture of {width}x{height} is not accepted"));
    }
    let picture = i420_to_bgra_as(
        yuv.y(),
        yuv.u(),
        yuv.v(),
        yuv.strides(),
        width as u32,
        height as u32,
        colour,
    )?;
    Ok(finish(picture, at, fit_in))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_that_does_not_read_is_refused() {
        for bad in [
            &[][..],
            &[0, 66, 0, 30, 0xff, 0xe1, 0][..],
            &[1, 66, 0, 30, 0xfe, 0xe1, 0, 9][..],
            &[1, 66, 0, 30, 0xff, 0xe1, 0, 4, 0x67, 66][..],
            &[1, 66, 0, 30, 0xff, 0xff][..],
        ] {
            assert!(H264Film::new(bad, (640, 480)).is_err(), "{bad:?}");
        }
    }

    /// An `avcC` with one sequence parameter set and no picture set.
    fn avcc(sps: &[u8]) -> Vec<u8> {
        let mut out = vec![1, 66, 0, 30, 0xff, 0xe1];
        out.extend_from_slice(&(sps.len() as u16).to_be_bytes());
        out.extend_from_slice(sps);
        out.push(0);
        out
    }

    #[test]
    fn a_huge_or_interlaced_picture_is_refused_before_the_decoder_sees_it() {
        use crate::nal::tests::sps_with;
        // 1920 × 1088: taken.
        assert!(H264Film::new(&avcc(&sps_with(120, 68, &[true])), (640, 480)).is_ok());
        // 4096 × 4096: each side is within, the whole is not.
        let huge = avcc(&sps_with(256, 256, &[true]));
        assert!(H264Film::new(&huge, (640, 480)).is_err());
        // 8192 wide.
        assert!(H264Film::new(&avcc(&sps_with(512, 16, &[true])), (640, 480)).is_err());
        // A set that is cut short.
        let cut = sps_with(20, 15, &[true]);
        assert!(H264Film::new(&avcc(&cut[..5]), (640, 480)).is_err());
        // The same huge set, arriving with a sample, fails that sample.
        let mut d = H264Film::new(&avcc(&sps_with(20, 15, &[true])), (640, 480)).unwrap();
        let sps = sps_with(256, 256, &[true]);
        let mut sample = (sps.len() as u32).to_be_bytes().to_vec();
        sample.extend_from_slice(&sps);
        assert!(d.decode(&sample, 0, true).is_err());
    }

    #[test]
    fn a_sample_that_lies_about_its_lengths_is_an_error_not_a_panic() {
        // An avcC without sets: the sets come with the samples.
        let mut d = H264Film::new(&[1, 66, 0, 30, 0xff, 0xe0, 0], (640, 480)).unwrap();
        assert!(d.decode(&[0, 0, 0, 200, 0x65, 1, 2], 0, true).is_err());
        assert!(d.decode(&[0, 0, 0], 0, true).is_err());
        assert_eq!(d.decode(&[0, 0, 0, 0], 0, true), Ok(None));
        assert!(d.decode(&[0, 0, 0, 1, 0x80], 0, true).is_err());
        assert!(d.decode(&vec![0; MAX_FRAME_BYTES + 1], 0, true).is_err());
        assert!(d.flush().is_empty());
    }
}
