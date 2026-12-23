//! AV1 out of a film's container (MP4, Matroska, WebM), decoded by the
//! `fabric_av1` crate: safe Rust without dependencies, bit-exact with
//! libaom and dav1d, the main profile (8 and 10 bits, 4:2:0 and grey) and
//! the high one (4:4:4).
//!
//! What it is fed comes from a file someone attached and is hostile. The
//! decoder takes frames up to 16 384 pixels a side (or what the stream's
//! level allows), each sample kept in 16 bits, eight of them for
//! reference: far more than a film is given here. Every frame is at most
//! the largest size its sequence header names, or the size of a reference
//! frame, which was made under an earlier sequence header. So every
//! sequence header is read here first, in the `av1C` record and in every
//! temporal unit, and one that names more than [`MAX_DIMENSION`] a side or
//! [`MAX_FILM_PIXELS`] in all (half that for 4:4:4, whose samples are
//! twice as many) is refused before the decoder sees it. The decoder does
//! not panic on damage (tried here); should it all the same, that ends the
//! film, not the program.

use std::panic::{AssertUnwindSafe, catch_unwind};

use fabric_av1::{Av1Error, Decoder, Samples};

use crate::film::MAX_FILM_PIXELS;
use crate::{Colour, MAX_DIMENSION, MAX_FRAME_BYTES, Picture, i420_to_bgra_as};

const OBU_SEQUENCE_HEADER: u8 = 1;
/// The colour matrix AV1 names identity: the planes are G, B and R.
const MC_IDENTITY: u8 = 0;
const MC_BT709: u8 = 1;

/// A film's AV1 track.
pub(crate) struct Av1Film {
    inner: Decoder,
    /// The sequence header a new decoder is given before the first unit
    /// (after a seek, or one that did not decode): the record's, or the
    /// last one in the stream that was taken. Held to the bounds.
    start: Vec<u8>,
    /// Nothing decoded since the start or a reset: until a keyframe comes,
    /// what comes before it is skipped, not failed.
    need_keyframe: bool,
}

/// Why an `av1C` record is not taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Av1Refusal {
    /// What the decoder does not do, in words.
    Unsupported(String),
    TooLarge,
    Damaged(String),
}

impl std::fmt::Display for Av1Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Av1Refusal::Unsupported(what) => write!(f, "AV1 {what}"),
            Av1Refusal::TooLarge => write!(f, "the film's pictures are too large"),
            Av1Refusal::Damaged(why) => write!(f, "{why}"),
        }
    }
}

/// Reads an `av1C` record (MP4's box, Matroska's CodecPrivate) as far as
/// this program needs: that the decoder does its profile and depth, and
/// that every sequence header in it is within the bounds. Gives the OBUs a
/// decoder is to be given first. An empty record (ffmpeg writes one in
/// fragmented MP4) leaves the sequence header to the units.
pub(crate) fn check_av1_record(record: &[u8]) -> Result<&[u8], Av1Refusal> {
    if record.is_empty() {
        return Ok(record);
    }
    // marker and version, profile and level, tier, depth and chroma, delay.
    let [first, second, third, _, obus @ ..] = record else {
        return Err(Av1Refusal::Damaged(
            "the film's AV1 record ends early".into(),
        ));
    };
    if *first != 0x81 {
        return Err(Av1Refusal::Damaged(
            "the film's AV1 record is of an unknown version".into(),
        ));
    }
    let profile = second >> 5;
    let twelve = third & 0x20 != 0;
    let (sub_x, sub_y) = (third & 0x08 != 0, third & 0x04 != 0);
    if profile > 1 || twelve || (sub_x && !sub_y) {
        return Err(Av1Refusal::Unsupported(
            "of the professional profile (12 bits or 4:2:2)".into(),
        ));
    }
    check(obus).map_err(|e| match e {
        Checked::TooLarge => Av1Refusal::TooLarge,
        Checked::Damaged(why) => Av1Refusal::Damaged(why),
    })?;
    Ok(obus)
}

impl Av1Film {
    /// A decoder for the track whose `av1C` record is `record`.
    pub fn new(record: &[u8]) -> Result<Self, String> {
        let obus = check_av1_record(record).map_err(|e| e.to_string())?;
        let mut film = Self {
            inner: Decoder::new(),
            start: obus.to_vec(),
            need_keyframe: true,
        };
        film.reset();
        Ok(film)
    }

    /// Forgets what was decoded: the next picture comes from a keyframe.
    pub fn reset(&mut self) {
        self.inner = Decoder::new();
        self.need_keyframe = true;
        if !self.start.is_empty() {
            // Checked when it was kept; what the decoder makes of it shows
            // with the first unit.
            let inner = &mut self.inner;
            let start = &self.start;
            let _ = catch_unwind(AssertUnwindSafe(|| inner.decode(start)));
        }
    }

    /// One temporal unit as the container holds it. `Ok(None)` for a unit
    /// that shows nothing and for one skipped while waiting for a keyframe;
    /// `Err` for one that does not decode or is too large (those up to the
    /// next keyframe are then skipped).
    pub fn decode(&mut self, unit: &[u8]) -> Result<Option<Picture>, String> {
        let result = self.decode_checked(unit);
        if result.is_err() {
            self.reset();
        }
        result
    }

    fn decode_checked(&mut self, unit: &[u8]) -> Result<Option<Picture>, String> {
        if unit.len() > MAX_FRAME_BYTES {
            return Err(format!("a sample of {} bytes is too large", unit.len()));
        }
        let sequence = check(unit).map_err(|e| match e {
            Checked::TooLarge => "a picture larger than a film is taken".to_string(),
            Checked::Damaged(why) => why,
        })?;
        let pictures = match catch_unwind(AssertUnwindSafe(|| self.inner.decode(unit))) {
            Err(_) => return Err("the AV1 decoder failed".into()),
            // What comes before the first keyframe, as the decoder sees it.
            Ok(Err(Av1Error::NoKeyFrame | Av1Error::NoSequenceHeader)) if self.need_keyframe => {
                return Ok(None);
            }
            Ok(Err(e)) => return Err(e.to_string()),
            Ok(Ok(pictures)) => pictures,
        };
        self.need_keyframe = false;
        if let Some(s) = sequence {
            s.clone_into(&mut self.start);
        }
        // A unit shows one picture, or none (frames kept for later); one
        // that shows more is shown by its last.
        match pictures.last() {
            Some(p) => convert(p).map(Some),
            None => Ok(None),
        }
    }
}

/// Why OBUs are not taken.
enum Checked {
    TooLarge,
    Damaged(String),
}

fn damaged(why: &str) -> Checked {
    Checked::Damaged(why.into())
}

/// Reads a `leb128` number at the start of `data`, as the decoder does
/// (eight bytes at most): the number and the bytes it took.
fn leb128(data: &[u8]) -> Option<(u64, usize)> {
    let mut value = 0u64;
    for (i, &byte) in data.iter().take(8).enumerate() {
        value |= u64::from(byte & 0x7f) << (i * 7);
        if byte & 0x80 == 0 {
            return Some((value, i + 1));
        }
    }
    None
}

/// Splits OBUs in the low-overhead format as the decoder splits them, and
/// holds every sequence header to the bounds. Gives the last sequence
/// header, whole (its OBU header with it), to be given again to a new
/// decoder.
fn check(mut data: &[u8]) -> Result<Option<&[u8]>, Checked> {
    let mut sequence = None;
    while let Some(&header) = data.first() {
        if header & 0x80 != 0 {
            return Err(damaged("an AV1 unit's forbidden bit is set"));
        }
        let kind = (header >> 3) & 15;
        let at = if header & 4 != 0 { 2 } else { 1 };
        let rest = data
            .get(at..)
            .ok_or_else(|| damaged("an AV1 unit ends in its header"))?;
        let (payload_at, size) = if header & 2 != 0 {
            let (size, len) =
                leb128(rest).ok_or_else(|| damaged("an AV1 unit ends in its size"))?;
            (at + len, usize::try_from(size).unwrap_or(usize::MAX))
        } else {
            (at, rest.len())
        };
        let end = payload_at
            .checked_add(size)
            .filter(|&e| e <= data.len())
            .ok_or_else(|| damaged("an AV1 unit is larger than its sample"))?;
        if kind == OBU_SEQUENCE_HEADER {
            let payload = &data[payload_at..end];
            sequence_size(payload)?;
            sequence = Some(&data[..end]);
        }
        data = &data[end..];
    }
    Ok(sequence)
}

/// Bits, the most significant first.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn f(&mut self, n: u32) -> Result<u32, Checked> {
        let mut v = 0u32;
        for _ in 0..n {
            let byte = self
                .data
                .get(self.at / 8)
                .ok_or_else(|| damaged("an AV1 sequence header ends early"))?;
            v = (v << 1) | u32::from((byte >> (7 - self.at % 8)) & 1);
            self.at += 1;
        }
        Ok(v)
    }

    /// `uvlc()`, as far as it reaches: its value is not needed.
    fn skip_uvlc(&mut self) -> Result<(), Checked> {
        let mut zeros = 0;
        while self.f(1)? == 0 {
            zeros += 1;
        }
        if zeros < 32 {
            self.f(zeros)?;
        }
        Ok(())
    }
}

/// Reads a sequence header as far as the largest frame it allows (section
/// 5.5 of the specification, bit for bit as the decoder reads it), and
/// refuses one beyond the bounds.
fn sequence_size(payload: &[u8]) -> Result<(), Checked> {
    let mut r = Bits {
        data: payload,
        at: 0,
    };
    let profile = r.f(3)?;
    r.f(1)?; // still_picture
    let reduced = r.f(1)? == 1;
    if reduced {
        r.f(5)?; // level
    } else {
        let mut model = false;
        let mut delay_length = 0;
        if r.f(1)? == 1 {
            // timing_info: two numbers, then perhaps the picture interval.
            r.f(32)?;
            r.f(32)?;
            if r.f(1)? == 1 {
                r.skip_uvlc()?;
            }
            model = r.f(1)? == 1;
            if model {
                delay_length = r.f(5)? + 1;
                r.f(32)?;
                r.f(5)?;
                r.f(5)?;
            }
        }
        let initial_delay = r.f(1)? == 1;
        let points = r.f(5)? + 1;
        for _ in 0..points {
            r.f(12)?; // idc
            if r.f(5)? > 7 {
                r.f(1)?; // tier
            }
            if model && r.f(1)? == 1 {
                r.f(delay_length)?;
                r.f(delay_length)?;
                r.f(1)?;
            }
            if initial_delay && r.f(1)? == 1 {
                r.f(4)?;
            }
        }
    }
    let width_bits = r.f(4)? + 1;
    let height_bits = r.f(4)? + 1;
    let width = r.f(width_bits)? + 1;
    let height = r.f(height_bits)? + 1;
    // The high profile is 4:4:4: twice the samples of 4:2:0 a pixel.
    let most = if profile == 1 {
        MAX_FILM_PIXELS / 2
    } else {
        MAX_FILM_PIXELS
    };
    if width > MAX_DIMENSION
        || height > MAX_DIMENSION
        || u64::from(width) * u64::from(height) > most
    {
        return Err(Checked::TooLarge);
    }
    Ok(())
}

/// A sample of a plane, or 0 where the plane is short (it never is).
fn sample(s: &Samples, i: usize) -> u16 {
    match s {
        Samples::Eight(v) => v.get(i).map_or(0, |&b| u16::from(b)),
        Samples::High(v) => v.get(i).copied().unwrap_or(0),
    }
}

/// A picture of the decoder's as one of this crate's: BGRA, at 8 bits, its
/// colours as the stream names them.
fn convert(p: &fabric_av1::Picture) -> Result<Picture, String> {
    let (width, height) = (p.width, p.height);
    if width == 0
        || height == 0
        || width > MAX_DIMENSION as usize
        || height > MAX_DIMENSION as usize
        || (width as u64) * (height as u64) > MAX_FILM_PIXELS
    {
        return Err(format!("a picture of {width}x{height} is not accepted"));
    }
    let (sx, sy) = (usize::from(p.subsampling_x), usize::from(p.subsampling_y));
    // Ten bits made eight, rounded as the decoder rounds them.
    let shift = u32::from(p.bit_depth.saturating_sub(8));
    let eight = |v: u16| -> u8 {
        if shift == 0 {
            v.min(255) as u8
        } else {
            ((u32::from(v) + (1 << (shift - 1))) >> shift).min(255) as u8
        }
    };
    if p.matrix_coefficients == MC_IDENTITY && !p.monochrome && sx == 0 && sy == 0 {
        // G, B and R as they are.
        let mut bgra = Vec::with_capacity(width * height * 4);
        for row in 0..height {
            let (yr, cr) = (row * p.y_stride, row * p.uv_stride);
            for x in 0..width {
                bgra.extend_from_slice(&[
                    eight(sample(&p.u, cr + x)),
                    eight(sample(&p.y, yr + x)),
                    eight(sample(&p.v, cr + x)),
                    255,
                ]);
            }
        }
        return Ok(Picture {
            width: width as u32,
            height: height as u32,
            bgra,
        });
    }
    let colour = Colour {
        full_range: p.full_range,
        bt709: p.matrix_coefficients == MC_BT709,
    };
    if let (Samples::Eight(ys), Samples::Eight(us), Samples::Eight(vs), false, 1, 1) =
        (&p.y, &p.u, &p.v, p.monochrome, sx, sy)
    {
        return i420_to_bgra_as(
            ys,
            us,
            vs,
            (p.y_stride, p.uv_stride, p.uv_stride),
            width as u32,
            height as u32,
            colour,
        );
    }
    // Deeper samples, fuller chroma or none: made 4:2:0 at 8 bits first.
    let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
    let mut ys = Vec::with_capacity(width * height);
    for row in 0..height {
        ys.extend((0..width).map(|x| eight(sample(&p.y, row * p.y_stride + x))));
    }
    let chroma = |plane: &Samples| {
        if p.monochrome {
            return vec![128u8; cw * ch];
        }
        let mut out = Vec::with_capacity(cw * ch);
        for row in 0..ch {
            let at = ((2 * row) >> sy) * p.uv_stride;
            out.extend((0..cw).map(|x| eight(sample(plane, at + ((2 * x) >> sx)))));
        }
        out
    };
    let (us, vs) = (chroma(&p.u), chroma(&p.v));
    i420_to_bgra_as(
        &ys,
        &us,
        &vs,
        (width, cw, cw),
        width as u32,
        height as u32,
        colour,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bits, most significant first, made bytes.
    struct Writer(Vec<u8>);

    impl Writer {
        fn put(&mut self, v: u32, n: u32) {
            for i in (0..n).rev() {
                self.0.push(((v >> i) & 1) as u8);
            }
        }

        fn bytes(mut self) -> Vec<u8> {
            self.0.resize(self.0.len().div_ceil(8) * 8, 0);
            self.0
                .chunks(8)
                .map(|b| b.iter().fold(0u8, |v, &bit| (v << 1) | bit))
                .collect()
        }
    }

    /// A whole sequence header OBU of `profile` (0 or 1), 8 bits, of one
    /// operating point at level 31 (no limit of its own), allowing frames
    /// of `width` × `height`.
    pub(crate) fn sequence(profile: u32, width: u32, height: u32) -> Vec<u8> {
        let mut w = Writer(Vec::new());
        w.put(profile, 3);
        w.put(0, 1); // still_picture
        w.put(0, 1); // reduced_still_picture_header
        w.put(0, 1); // timing_info_present
        w.put(0, 1); // initial_display_delay_present
        w.put(0, 5); // one operating point
        w.put(0, 12); // idc
        w.put(31, 5); // level
        w.put(1, 1); // tier
        w.put(15, 4); // frame_width_bits - 1
        w.put(15, 4);
        w.put(width - 1, 16);
        w.put(height - 1, 16);
        w.put(0, 1); // frame_id_numbers_present
        w.put(0, 1); // 64 × 64 superblocks
        w.put(0, 1); // filter intra
        w.put(0, 1); // intra edge filter
        w.put(0, 4); // interintra, masked, warped, dual filter
        w.put(0, 1); // order hint
        w.put(1, 1); // seq_choose_screen_content_tools
        w.put(1, 1); // seq_choose_integer_mv
        w.put(0, 3); // superres, cdef, restoration
        w.put(0, 1); // high_bitdepth
        if profile == 0 {
            w.put(0, 1); // mono_chrome
        }
        w.put(0, 1); // color_description_present
        w.put(0, 1); // color_range
        if profile == 0 {
            w.put(0, 2); // chroma_sample_position
        }
        w.put(0, 1); // separate_uv_delta_q
        w.put(0, 1); // film_grain_params_present
        w.put(1, 1); // trailing bit
        let payload = w.bytes();
        let mut obu = vec![OBU_SEQUENCE_HEADER << 3 | 2, payload.len() as u8];
        obu.extend_from_slice(&payload);
        obu
    }

    pub(crate) fn record(profile: u32, obus: &[u8]) -> Vec<u8> {
        let mut r = vec![0x81, (profile as u8) << 5 | 31, 0x0c, 0];
        if profile == 1 {
            r[2] = 0;
        }
        r.extend_from_slice(obus);
        r
    }

    #[test]
    fn a_sequence_header_is_read_as_the_decoder_reads_it() {
        // The decoder takes this header, and the size it names.
        let small = sequence(0, 640, 360);
        let mut d = Decoder::new();
        assert_eq!(d.decode(&small), Ok(Vec::new()));
        assert!(matches!(check(&small), Ok(Some(s)) if s == small));
        assert!(Av1Film::new(&record(0, &small)).is_ok());
        assert!(Av1Film::new(&record(1, &sequence(1, 1920, 1080))).is_ok());
        assert!(Av1Film::new(&record(0, &[])).is_ok());
    }

    #[test]
    fn a_sequence_larger_than_a_film_is_refused_before_the_decoder_sees_it() {
        assert!(check(&sequence(0, 4096, 2304)).is_ok());
        for (profile, w, h) in [
            (0, 4096, 4096),
            (0, 16_384, 16),
            (0, 4097, 64),
            (1, 4096, 2304),
            (1, 3840, 2160),
        ] {
            let s = sequence(profile, w, h);
            assert!(matches!(check(&s), Err(Checked::TooLarge)), "{w}x{h}");
            assert_eq!(
                check_av1_record(&record(profile, &s)),
                Err(Av1Refusal::TooLarge)
            );
            // In a unit, after a good one: the unit is refused.
            let mut d = Av1Film::new(&record(0, &sequence(0, 64, 64))).unwrap();
            let mut unit = sequence(0, 64, 64);
            unit.extend_from_slice(&s);
            assert!(d.decode(&unit).is_err());
            // And the decoder was not left with it.
            assert!(d.start.len() < unit.len());
        }
    }

    #[test]
    fn what_the_decoder_does_not_do_is_named() {
        let s = sequence(0, 64, 64);
        let mut twelve = record(0, &s);
        twelve[2] |= 0x60;
        for bad in [record(2, &s), twelve] {
            assert!(matches!(
                check_av1_record(&bad),
                Err(Av1Refusal::Unsupported(_))
            ));
        }
        assert_eq!(check_av1_record(&[]), Ok(&[][..]));
        for bad in [&[0][..], &[0x81, 0, 0][..], &[0x01, 0, 0, 0][..]] {
            assert!(matches!(check_av1_record(bad), Err(Av1Refusal::Damaged(_))));
        }
    }

    #[test]
    fn whatever_the_bytes_nothing_panics() {
        let mut d = Av1Film::new(&record(0, &sequence(0, 64, 64))).unwrap();
        let s = sequence(0, 64, 64);
        for bad in [
            &[][..],
            &[0][..],
            &[0x80][..],
            &[0xff; 3][..],
            &[0x0a][..],
            &[0x0a, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff][..],
            &[0x0a, 0x7f][..],
            &[0x0e][..],
            &[0x32, 0x10, 0x00][..],
            &s[..s.len() - 3],
            &s[..3],
        ] {
            let _ = d.decode(bad);
        }
        assert!(d.decode(&vec![0; MAX_FRAME_BYTES + 1]).is_err());
        // Frames before any keyframe are skipped, not failed.
        let mut d = Av1Film::new(&record(0, &s)).unwrap();
        assert_eq!(d.decode(&[0x12, 0x00, 0x32, 0x01, 0x20]), Ok(None));
    }
}
