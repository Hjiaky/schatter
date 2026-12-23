//! The little of H.264's byte stream this crate reads itself: where NAL units
//! start, what type they are, and how large a picture a sequence parameter
//! set announces. Everything here reads bytes from the network.

use crate::{Colour, MAX_DIMENSION};

/// A coded slice of a picture that is not an IDR picture.
pub(crate) const NAL_SLICE: u8 = 1;
/// Slice data partitions A to C (extended profile only).
pub(crate) const NAL_PARTITION_A: u8 = 2;
pub(crate) const NAL_PARTITION_C: u8 = 4;
/// A coded slice of an IDR picture.
pub(crate) const NAL_IDR: u8 = 5;
/// A sequence parameter set.
pub(crate) const NAL_SPS: u8 = 7;
/// A picture parameter set.
pub(crate) const NAL_PPS: u8 = 8;

/// The NAL units of an Annex B byte stream: what stands between the start
/// codes (`00 00 01`), from the header byte on, without the zero bytes that
/// trail a unit. Bytes before the first start code are skipped, empty units
/// too.
pub(crate) fn units(stream: &[u8]) -> impl Iterator<Item = &[u8]> {
    // Nothing is a unit before the first start code.
    let mut rest = match start_code(stream) {
        Some(at) => &stream[at + 3..],
        None => &stream[stream.len()..],
    };
    std::iter::from_fn(move || {
        while !rest.is_empty() {
            let unit = match start_code(rest) {
                Some(at) => {
                    let unit = &rest[..at];
                    rest = &rest[at + 3..];
                    unit
                }
                None => std::mem::take(&mut rest),
            };
            let end = unit.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
            if end > 0 {
                return Some(&unit[..end]);
            }
        }
        None
    })
}

/// Where the next `00 00 01` begins.
fn start_code(bytes: &[u8]) -> Option<usize> {
    bytes.windows(3).position(|w| w == [0, 0, 1])
}

/// The type of a NAL unit (the low five bits of its header byte).
pub(crate) fn unit_type(unit: &[u8]) -> u8 {
    unit.first().map_or(0, |b| b & 0x1f)
}

/// Whether an encoded frame contains an IDR picture (NAL type 5).
pub fn is_keyframe(annexb: &[u8]) -> bool {
    units(annexb).any(|unit| unit_type(unit) == NAL_IDR)
}

/// Bits of a NAL unit's payload, with the emulation prevention bytes
/// (`00 00 03`) taken out as they are met.
struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
    zeros: u8,
    current: u8,
    left: u8,
}

impl<'a> Bits<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            at: 0,
            zeros: 0,
            current: 0,
            left: 0,
        }
    }

    fn bit(&mut self) -> Result<u32, String> {
        if self.left == 0 {
            let mut byte = *self.bytes.get(self.at).ok_or("parameter set ends early")?;
            self.at += 1;
            if self.zeros >= 2 && byte == 3 {
                self.zeros = 0;
                byte = *self.bytes.get(self.at).ok_or("parameter set ends early")?;
                self.at += 1;
            }
            self.zeros = if byte == 0 {
                self.zeros.saturating_add(1)
            } else {
                0
            };
            self.current = byte;
            self.left = 8;
        }
        self.left -= 1;
        Ok(((self.current >> self.left) & 1) as u32)
    }

    fn bits(&mut self, count: u8) -> Result<u32, String> {
        let mut value = 0u32;
        for _ in 0..count.min(32) {
            value = (value << 1) | self.bit()?;
        }
        Ok(value)
    }

    /// An unsigned Exp-Golomb number.
    fn ue(&mut self) -> Result<u32, String> {
        let mut zeros = 0u8;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return Err("number in parameter set is too large".into());
            }
        }
        let rest = self.bits(zeros)?;
        Ok(((1u64 << zeros) - 1 + rest as u64) as u32)
    }

    /// A signed Exp-Golomb number.
    fn se(&mut self) -> Result<i64, String> {
        let k = self.ue()? as i64;
        Ok(if k % 2 == 1 { (k + 1) / 2 } else { -(k / 2) })
    }

    /// Whether what is left is `rbsp_trailing_bits()` and nothing more:
    /// a one, then zeros to the end of the unit.
    fn only_trailing(&mut self) -> bool {
        if self.bit() != Ok(1) {
            return false;
        }
        while self.left > 0 {
            if self.bit() != Ok(0) {
                return false;
            }
        }
        self.bytes[self.at.min(self.bytes.len())..]
            .iter()
            .all(|&b| b == 0)
    }
}

/// Reads a sequence parameter set up to the size of its pictures: that
/// size, the reader where it stopped, and whether the stream is frames only.
fn sps_head(unit: &[u8]) -> Result<(u32, u32, Bits<'_>, bool), String> {
    let mut bits = Bits::new(unit.get(1..).unwrap_or(&[]));
    let profile = bits.bits(8)?;
    bits.bits(16)?; // constraint flags, level
    bits.ue()?; // seq_parameter_set_id
    // Multiview, 3D and the like: never a screen, and OpenH264 reads their
    // size from other bits than these (it reads the chroma format only for
    // the profiles below), so the size checked here would not be its.
    if matches!(profile, 118 | 128 | 134 | 135 | 138 | 139) {
        return Err("parameter set of a profile not taken".into());
    }
    if matches!(profile, 100 | 110 | 122 | 244 | 44 | 83 | 86) {
        let chroma_format = bits.ue()?;
        if chroma_format > 3 {
            return Err("parameter set has an unknown chroma format".into());
        }
        if chroma_format == 3 {
            bits.bit()?; // separate_colour_plane_flag
        }
        bits.ue()?; // bit_depth_luma_minus8
        bits.ue()?; // bit_depth_chroma_minus8
        bits.bit()?; // qpprime_y_zero_transform_bypass_flag
        if bits.bit()? == 1 {
            let lists = if chroma_format == 3 { 12 } else { 8 };
            for list in 0..lists {
                if bits.bit()? == 0 {
                    continue;
                }
                let (mut last, mut next) = (8i64, 8i64);
                for _ in 0..if list < 6 { 16 } else { 64 } {
                    if next != 0 {
                        next = (last + bits.se()?).rem_euclid(256);
                    }
                    if next != 0 {
                        last = next;
                    }
                }
            }
        }
    }
    bits.ue()?; // log2_max_frame_num_minus4
    match bits.ue()? {
        0 => {
            bits.ue()?; // log2_max_pic_order_cnt_lsb_minus4
        }
        1 => {
            bits.bit()?; // delta_pic_order_always_zero_flag
            bits.se()?; // offset_for_non_ref_pic
            bits.se()?; // offset_for_top_to_bottom_field
            let cycle = bits.ue()?;
            if cycle > 255 {
                return Err("parameter set has too long a picture order cycle".into());
            }
            for _ in 0..cycle {
                bits.se()?;
            }
        }
        2 => {}
        _ => return Err("parameter set has an unknown picture order type".into()),
    }
    bits.ue()?; // max_num_ref_frames
    bits.bit()?; // gaps_in_frame_num_value_allowed_flag
    let width_mbs = bits.ue()? as u64 + 1;
    let height_units = bits.ue()? as u64 + 1;
    let frames_only = bits.bit()? as u64;
    let width = width_mbs * 16;
    let height = height_units * 16 * (2 - frames_only);
    let max = MAX_DIMENSION as u64;
    if width > max || height > max {
        return Err(format!("picture of {width}x{height} is too large"));
    }
    Ok((width as u32, height as u32, bits, frames_only == 1))
}

/// The size a sequence parameter set announces, and whether its pictures
/// are frames only (not fields).
pub(crate) fn sps_frames(unit: &[u8]) -> Result<(u32, u32, bool), String> {
    sps_head(unit).map(|(width, height, _, frames_only)| (width, height, frames_only))
}

/// The size in pixels, before cropping, of the pictures a sequence parameter
/// set (the whole NAL unit, header byte included) announces. `Err` when the
/// set cannot be read.
pub(crate) fn sps_size(unit: &[u8]) -> Result<(u32, u32), String> {
    sps_head(unit).map(|(width, height, ..)| (width, height))
}

/// How the colours of a stream are to be read, as its sequence parameter
/// set says. What it does not say, or says in a way that cannot be read,
/// is taken as the usual: limited range, and BT.709 for pictures of 720
/// lines and more, BT.601 below.
pub(crate) fn sps_colour(unit: &[u8]) -> Colour {
    let Ok((_, height, mut bits, frames_only)) = sps_head(unit) else {
        return Colour::default();
    };
    let usual = Colour {
        full_range: false,
        bt709: height >= 720,
    };
    vui_colour(&mut bits, frames_only, usual).unwrap_or(usual)
}

fn vui_colour(bits: &mut Bits<'_>, frames_only: bool, usual: Colour) -> Result<Colour, String> {
    if !frames_only {
        bits.bit()?; // mb_adaptive_frame_field_flag
    }
    bits.bit()?; // direct_8x8_inference_flag
    if bits.bit()? == 1 {
        // frame cropping
        for _ in 0..4 {
            bits.ue()?;
        }
    }
    if bits.bit()? == 0 {
        return Ok(usual); // no VUI
    }
    if bits.bit()? == 1 && bits.bits(8)? == 255 {
        bits.bits(32)?; // an aspect ratio spelled out
    }
    if bits.bit()? == 1 {
        bits.bit()?; // overscan_appropriate_flag
    }
    if bits.bit()? == 0 {
        return Ok(usual); // no video signal type
    }
    bits.bits(3)?; // video_format
    let full_range = bits.bit()? == 1;
    let mut bt709 = usual.bt709;
    if bits.bit()? == 1 {
        bits.bits(16)?; // colour_primaries, transfer_characteristics
        match bits.bits(8)? {
            1 => bt709 = true,
            5 | 6 => bt709 = false,
            _ => {}
        }
    }
    Ok(Colour { full_range, bt709 })
}

/// How a baseline stream's pictures are coded, as its sequence parameter
/// set says: what its slice headers are read with, and what a set written
/// in its place has to keep for them to stay readable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Coding {
    /// `seq_parameter_set_id`, at most 31.
    pub id: u32,
    /// The bits of `frame_num`: `log2_max_frame_num_minus4 + 4`, 4..=16.
    pub frame_num_bits: u32,
    /// `pic_order_cnt_type` 0: the bits of `pic_order_cnt_lsb` (4..=16);
    /// `None` for type 2, where the order is the order of coding. Type 1
    /// is not taken.
    pub order_bits: Option<u32>,
    /// `max_num_ref_frames`, at most 16.
    pub references: u32,
    /// `gaps_in_frame_num_value_allowed_flag`.
    pub gaps: bool,
    /// Macroblocks across and down (frames only: a map unit is one).
    pub macroblocks: (u32, u32),
    /// `direct_8x8_inference_flag`.
    pub direct_8x8: bool,
}

/// What a picture parameter set of a constrained baseline stream says
/// that its slices are read with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PictureSet {
    /// `pic_parameter_set_id`, at most 255.
    pub id: u32,
    /// The sequence parameter set it belongs to.
    pub sps: u32,
}

/// The beginning of a slice header, as far as it is read here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SliceHead {
    pub first_mb: u32,
    /// 0 P, 2 I (the type modulo 5; B, SP and SI are refused).
    pub kind: u32,
    pub frame_num: u32,
    /// `pic_order_cnt_lsb`, where the order is coded.
    pub order_lsb: Option<u32>,
    /// `nal_ref_idc` is not 0: the picture is kept for others.
    pub reference: bool,
}

/// The [`Coding`] of a sequence parameter set (the whole NAL unit, header
/// byte included), if it is one of the baseline profile (66) whose
/// pictures are frames: anything else is an `Err`. (Its constraint flags
/// are not read: whether it is constrained shows in its picture parameter
/// set and its slices.)
pub(crate) fn sps_coding(unit: &[u8]) -> Result<Coding, String> {
    if unit_type(unit) != NAL_SPS {
        return Err("not a sequence parameter set".into());
    }
    let mut bits = Bits::new(unit.get(1..).unwrap_or(&[]));
    if bits.bits(8)? != 66 {
        return Err("parameter set is not of the baseline profile".into());
    }
    bits.bits(16)?; // constraint flags, level_idc
    let id = bits.ue()?;
    if id > 31 {
        return Err("parameter set has too large an id".into());
    }
    let frame_num_bits = bits.ue()?.saturating_add(4);
    if frame_num_bits > 16 {
        return Err("parameter set has too long a frame number".into());
    }
    let order_bits = match bits.ue()? {
        0 => {
            let lsb = bits.ue()?.saturating_add(4);
            if lsb > 16 {
                return Err("parameter set has too long a picture order".into());
            }
            Some(lsb)
        }
        2 => None,
        _ => return Err("parameter set has a picture order type not taken".into()),
    };
    let references = bits.ue()?;
    if references > 16 {
        return Err("parameter set has too many reference frames".into());
    }
    let gaps = bits.bit()? == 1;
    let across = bits.ue()?.saturating_add(1);
    let down = bits.ue()?.saturating_add(1);
    if across > MAX_DIMENSION / 16 || down > MAX_DIMENSION / 16 {
        return Err("parameter set has too large a picture".into());
    }
    if bits.bit()? != 1 {
        return Err("parameter set allows fields".into());
    }
    let direct_8x8 = bits.bit()? == 1;
    Ok(Coding {
        id,
        frame_num_bits,
        order_bits,
        references,
        gaps,
        macroblocks: (across, down),
        direct_8x8,
    })
}

/// A picture parameter set (the whole NAL unit), if what it says is what
/// constrained baseline allows: CAVLC, one slice group, no weighted
/// prediction, no redundant pictures, nothing of the High profiles after.
pub(crate) fn pps_constrained(unit: &[u8]) -> Result<PictureSet, String> {
    if unit_type(unit) != NAL_PPS {
        return Err("not a picture parameter set".into());
    }
    let mut bits = Bits::new(unit.get(1..).unwrap_or(&[]));
    let id = bits.ue()?;
    let sps = bits.ue()?;
    if id > 255 || sps > 31 {
        return Err("picture parameter set has too large an id".into());
    }
    if bits.bit()? != 0 {
        return Err("picture parameter set asks for CABAC".into());
    }
    bits.bit()?; // bottom_field_pic_order_in_frame_present_flag
    if bits.ue()? != 0 {
        return Err("picture parameter set has slice groups".into());
    }
    for _ in 0..2 {
        if bits.ue()? > 31 {
            return Err("picture parameter set has too many references".into());
        }
    }
    if bits.bit()? != 0 || bits.bits(2)? != 0 {
        return Err("picture parameter set asks for weighted prediction".into());
    }
    for _ in 0..3 {
        if !(-26..=25).contains(&bits.se()?) {
            return Err("picture parameter set has a quantiser out of range".into());
        }
    }
    bits.bit()?; // deblocking_filter_control_present_flag
    bits.bit()?; // constrained_intra_pred_flag
    if bits.bit()? != 0 {
        return Err("picture parameter set has redundant pictures".into());
    }
    if !bits.only_trailing() {
        return Err("picture parameter set goes on past baseline".into());
    }
    Ok(PictureSet { id, sps })
}

/// The beginning of the header of a slice (the whole NAL unit, of type 1
/// or 5) of the stream `coding` and `pps` describe. Slices of B, SP or SI
/// type, or of another picture parameter set, are an `Err`, and so is an
/// IDR picture that is not intra.
pub(crate) fn slice_head(
    unit: &[u8],
    coding: &Coding,
    pps: &PictureSet,
) -> Result<SliceHead, String> {
    let header = unit.first().copied().ok_or("an empty slice")?;
    let idr = header & 0x1f == NAL_IDR;
    let mut bits = Bits::new(unit.get(1..).unwrap_or(&[]));
    let first_mb = bits.ue()?;
    let kind = match bits.ue()? {
        kind @ (0 | 2 | 5 | 7) => kind % 5,
        1 | 6 => return Err("a B slice".into()),
        3 | 4 | 8 | 9 => return Err("a switching slice".into()),
        _ => return Err("a slice of an unknown type".into()),
    };
    if idr && kind != 2 {
        return Err("a keyframe with a slice that is not intra".into());
    }
    if bits.ue()? != pps.id {
        return Err("a slice of another picture parameter set".into());
    }
    let frame_num = bits.bits(coding.frame_num_bits as u8)?;
    if idr {
        if frame_num != 0 {
            return Err("a keyframe whose frame number is not 0".into());
        }
        bits.ue()?; // idr_pic_id
    }
    let order_lsb = match coding.order_bits {
        Some(count) => Some(bits.bits(count as u8)?),
        None => None,
    };
    Ok(SliceHead {
        first_mb,
        kind,
        frame_num,
        order_lsb,
        reference: header & 0x60 != 0,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn units_are_split_at_start_codes() {
        let stream = [
            9, 9, 0, 0, 1, 0x67, 1, 2, 0, 0, 0, 1, 0x68, 0, 0, 1, 0, 0, 1, 0x65, 7, 0, 0,
        ];
        let found: Vec<&[u8]> = units(&stream).collect();
        assert_eq!(found, [&[0x67, 1, 2][..], &[0x68][..], &[0x65, 7][..]]);
        assert!(is_keyframe(&stream));
        assert!(!is_keyframe(&stream[..14]));
        assert_eq!(units(&[]).count(), 0);
        assert_eq!(units(&[1, 2, 3, 4]).count(), 0);
        assert_eq!(units(&[0, 0, 1]).count(), 0);
        assert_eq!(units(&[0, 0, 1, 0, 0, 1, 0, 0, 0]).count(), 0);
    }

    /// Writes the fields of a baseline sequence parameter set.
    fn sps(width_mbs: u32, height_mbs: u32) -> Vec<u8> {
        sps_with(width_mbs, height_mbs, &[true])
    }

    /// The same, with these bits after "frames only".
    pub(crate) fn sps_with(width_mbs: u32, height_mbs: u32, tail: &[bool]) -> Vec<u8> {
        let mut bits: Vec<bool> = Vec::new();
        let ue = |bits: &mut Vec<bool>, value: u32| {
            let v = value as u64 + 1;
            let len = 64 - v.leading_zeros();
            bits.extend(std::iter::repeat_n(false, len as usize - 1));
            bits.extend((0..len).rev().map(|i| (v >> i) & 1 == 1));
        };
        ue(&mut bits, 0); // id
        ue(&mut bits, 0); // log2_max_frame_num
        ue(&mut bits, 2); // picture order type
        ue(&mut bits, 1); // reference frames
        bits.push(false);
        ue(&mut bits, width_mbs - 1);
        ue(&mut bits, height_mbs - 1);
        bits.push(true); // frames only
        bits.extend_from_slice(tail);
        let mut out = vec![0x67, 66, 0xc0, 31];
        for chunk in bits.chunks(8) {
            let mut byte = 0u8;
            for (i, &bit) in chunk.iter().enumerate() {
                byte |= (bit as u8) << (7 - i);
            }
            out.push(byte);
        }
        out
    }

    /// The bits after "frames only" of a set with a VUI that names its
    /// range and, if `matrix` is given, its colour description.
    fn vui(full_range: bool, matrix: Option<u8>) -> Vec<bool> {
        let mut bits = vec![
            true,  // direct_8x8_inference
            false, // no cropping
            true,  // VUI present
            false, // no aspect ratio
            false, // no overscan
            true,  // video signal type present
            true,
            false,
            true, // video_format 5
            full_range,
            matrix.is_some(),
        ];
        if let Some(matrix) = matrix {
            for byte in [1u8, 13, matrix] {
                bits.extend((0..8).rev().map(|i| (byte >> i) & 1 == 1));
            }
        }
        bits.push(true);
        bits
    }

    #[test]
    fn colours_are_read_as_the_stream_says() {
        let colour = |full_range, bt709| Colour { full_range, bt709 };
        // What a browser sends for a screen: full range, BT.709.
        assert_eq!(
            sps_colour(&sps_with(40, 23, &vui(true, Some(1)))),
            colour(true, true)
        );
        assert_eq!(
            sps_colour(&sps_with(40, 23, &vui(false, Some(6)))),
            colour(false, false)
        );
        assert_eq!(
            sps_colour(&sps_with(80, 45, &vui(true, Some(5)))),
            colour(true, false)
        );
        // A matrix it does not name, or names as "unspecified": by size.
        assert_eq!(
            sps_colour(&sps_with(40, 23, &vui(true, None))),
            colour(true, false)
        );
        assert_eq!(
            sps_colour(&sps_with(80, 45, &vui(false, Some(2)))),
            colour(false, true)
        );
        // No VUI, or a set that ends in the middle of one: the usual.
        assert_eq!(sps_colour(&sps(40, 23)), colour(false, false));
        assert_eq!(sps_colour(&sps(80, 45)), colour(false, true));
        let whole = sps_with(40, 23, &vui(true, Some(1)));
        for cut in 0..whole.len() {
            let _ = sps_colour(&whole[..cut]);
        }
        assert_eq!(sps_colour(&[]), Colour::default());
    }

    #[test]
    fn sps_sizes_are_read_and_limited() {
        assert_eq!(sps_size(&sps(80, 45)), Ok((1280, 720)));
        assert_eq!(sps_size(&sps(256, 256)), Ok((4096, 4096)));
        assert!(sps_size(&sps(257, 16)).is_err());
        assert!(sps_size(&sps(16, 257)).is_err());
        assert!(sps_size(&sps(1 << 20, 1 << 20)).is_err());
        assert!(sps_size(&[0x67]).is_err());
        assert!(sps_size(&[]).is_err());
        assert!(sps_size(&[0x67, 66, 0, 31, 0, 0, 0, 0, 0, 0, 0, 0]).is_err());
        let whole = sps(80, 45);
        for cut in 0..whole.len() - 1 {
            assert!(sps_size(&whole[..cut]).is_err(), "cut at {cut}");
        }
    }

    // fix-09: R13-10, the profiles OpenH264 reads otherwise are refused.
    /// A set of `profile` laid out as the High profiles are: with the
    /// chroma format, bit depths and no scaling lists after its id.
    fn sps_high(profile: u8, width_mbs: u32, height_mbs: u32) -> Vec<u8> {
        let mut bits: Vec<bool> = Vec::new();
        let ue = |bits: &mut Vec<bool>, value: u32| {
            let v = value as u64 + 1;
            let len = 64 - v.leading_zeros();
            bits.extend(std::iter::repeat_n(false, len as usize - 1));
            bits.extend((0..len).rev().map(|i| (v >> i) & 1 == 1));
        };
        ue(&mut bits, 0); // id
        ue(&mut bits, 1); // chroma_format_idc 4:2:0
        ue(&mut bits, 0); // bit depth luma
        ue(&mut bits, 0); // bit depth chroma
        bits.push(false); // qpprime_y_zero_transform_bypass
        bits.push(false); // no scaling matrix
        ue(&mut bits, 0); // log2_max_frame_num
        ue(&mut bits, 2); // picture order type
        ue(&mut bits, 1); // reference frames
        bits.push(false);
        ue(&mut bits, width_mbs - 1);
        ue(&mut bits, height_mbs - 1);
        bits.push(true); // frames only
        bits.push(true);
        let mut out = vec![0x67, profile, 0, 31];
        for chunk in bits.chunks(8) {
            let mut byte = 0u8;
            for (i, &bit) in chunk.iter().enumerate() {
                byte |= (bit as u8) << (7 - i);
            }
            out.push(byte);
        }
        out
    }

    #[test]
    fn sps_of_profiles_openh264_reads_otherwise_are_refused() {
        assert_eq!(sps_size(&sps_high(100, 80, 45)), Ok((1280, 720)));
        for profile in [118u8, 128, 134, 135, 138, 139] {
            let unit = sps_high(profile, 80, 45);
            assert!(sps_size(&unit).is_err(), "profile {profile}");
        }
        // The profiles a screen is sent in still pass.
        let mut high = sps(80, 45);
        high[1] = 66;
        assert_eq!(sps_size(&high), Ok((1280, 720)));
    }
}
