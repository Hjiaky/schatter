//! The headers of an H.264 stream, written here: a graphics card's encoder
//! makes the pictures, and is handed the parameter sets and slice headers
//! that go around them, so that what the stream says of itself is what this
//! crate promises (see [`crate::Encode`]) whichever driver made it.
//!
//! Constrained baseline, frames only, one reference picture, no B-frames,
//! picture order as the pictures are coded (type 2), CAVLC. Nothing here
//! reads anything from outside; the sizes are checked by who calls.
//!
//! An encoder that writes its own headers (Media Foundation's) has its
//! sequence parameter set written again here ([`Stream::sps_for`]), with
//! what its slices need kept and the rest said as this crate says it.

use crate::nal::Coding;

/// `nal_unit_type`s, with the `nal_ref_idc` they are written with.
const HEADER_SPS: u8 = 0x67;
const HEADER_PPS: u8 = 0x68;
const HEADER_IDR: u8 = 0x65;
const HEADER_SLICE: u8 = 0x41;

/// `log2_max_frame_num_minus4`: `frame_num` has eight bits.
pub(crate) const LOG2_MAX_FRAME_NUM_MINUS4: u32 = 4;
/// What `frame_num` counts up to before it starts again.
pub(crate) const MAX_FRAME_NUM: u32 = 1 << (LOG2_MAX_FRAME_NUM_MINUS4 + 4);
/// `pic_order_cnt_type`: output order is coding order.
pub(crate) const PIC_ORDER_CNT_TYPE: u32 = 2;
/// `pic_init_qp_minus26 + 26`.
pub(crate) const PIC_INIT_QP: u8 = 26;
/// `log2_max_mv_length_horizontal` and `_vertical`.
pub(crate) const LOG2_MAX_MV_LENGTH: u32 = 15;

/// Bits, most significant first.
struct Writer {
    bytes: Vec<u8>,
    /// Bits of the last byte in use, 0 when it is full or there is none.
    used: u8,
}

impl Writer {
    fn new() -> Self {
        Self {
            bytes: Vec::with_capacity(64),
            used: 0,
        }
    }

    fn bit(&mut self, bit: bool) {
        if self.used == 0 {
            self.bytes.push(0);
        }
        if bit && let Some(last) = self.bytes.last_mut() {
            *last |= 0x80 >> self.used;
        }
        self.used = (self.used + 1) % 8;
    }

    /// The low `count` bits of `value` (32 at most).
    fn bits(&mut self, value: u32, count: u8) {
        for at in (0..count.min(32)).rev() {
            self.bit(value >> at & 1 == 1);
        }
    }

    /// An unsigned Exp-Golomb number (below `u32::MAX`).
    fn ue(&mut self, value: u32) {
        let code = u64::from(value) + 1;
        let len = (64 - code.leading_zeros()) as u8;
        for _ in 1..len {
            self.bit(false);
        }
        for at in (0..len).rev() {
            self.bit(code >> at & 1 == 1);
        }
    }

    /// A signed Exp-Golomb number.
    fn se(&mut self, value: i32) {
        let k = i64::from(value);
        let code = if k > 0 { 2 * k - 1 } else { -2 * k };
        self.ue(code as u32);
    }

    /// `rbsp_trailing_bits()`: a one, then zeros to the end of the byte.
    fn trailing(&mut self) {
        self.bit(true);
        self.used = 0;
    }

    /// How many bits were written.
    fn len(&self) -> usize {
        match self.used {
            0 => self.bytes.len() * 8,
            used => (self.bytes.len() - 1) * 8 + usize::from(used),
        }
    }
}

/// A NAL unit behind its start code: the header byte, then `payload` with
/// an emulation prevention byte (`03`) wherever two zero bytes would be
/// followed by a byte of 3 or less.
fn unit(header: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 8);
    out.extend_from_slice(&[0, 0, 0, 1, header]);
    let mut zeros = 0u8;
    for &byte in payload {
        if zeros >= 2 && byte <= 3 {
            out.push(3);
            zeros = 0;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        out.push(byte);
    }
    out
}

/// What a stream of pictures of one size says of itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stream {
    /// The size of the pictures, both even.
    pub width: u32,
    pub height: u32,
}

impl Stream {
    /// Macroblocks across and down: the pictures are coded at 16 times
    /// these and cropped to their size.
    pub fn macroblocks(&self) -> (u32, u32) {
        (self.width.div_ceil(16), self.height.div_ceil(16))
    }

    /// What is cut off at the right and at the bottom, in the units the
    /// parameter set counts in (two pixels, for 4:2:0 frames).
    pub fn crop(&self) -> (u32, u32) {
        let (across, down) = self.macroblocks();
        (
            (across * 16).saturating_sub(self.width) / 2,
            (down * 16).saturating_sub(self.height) / 2,
        )
    }

    /// `level_idc`: the lowest level, from 3.1 on, that takes pictures of
    /// this size sixty times a second (table A-1: the macroblocks of a
    /// frame, and those of a second); 5.2 for what goes beyond every one.
    pub fn level(&self) -> u8 {
        let (across, down) = self.macroblocks();
        let frame = u64::from(across) * u64::from(down);
        let second = frame * 60;
        const LEVELS: [(u8, u64, u64); 7] = [
            (31, 3_600, 108_000),
            (32, 5_120, 216_000),
            (40, 8_192, 245_760),
            (42, 8_704, 522_240),
            (50, 22_080, 589_824),
            (51, 36_864, 983_040),
            (52, 36_864, 2_073_600),
        ];
        LEVELS
            .iter()
            .find(|(_, max_frame, max_second)| frame <= *max_frame && second <= *max_second)
            .map_or(52, |(level, ..)| *level)
    }

    /// How the pictures of this crate's own stream are coded.
    pub fn coding(&self) -> Coding {
        Coding {
            id: 0,
            frame_num_bits: LOG2_MAX_FRAME_NUM_MINUS4 + 4,
            order_bits: None,
            references: 1,
            gaps: false,
            macroblocks: self.macroblocks(),
            direct_8x8: true,
        }
    }

    /// How many frames the decoder of a stream at [`Stream::level`] keeps
    /// (table A-1, `MaxDpbMbs`), sixteen at most.
    pub fn dpb_frames(&self) -> u32 {
        let (across, down) = self.macroblocks();
        let frame = (u64::from(across) * u64::from(down)).max(1);
        let dpb: u64 = match self.level() {
            31 => 18_000,
            32 => 20_480,
            40 => 32_768,
            42 => 34_816,
            50 => 110_400,
            _ => 184_320,
        };
        (dpb / frame).min(16) as u32
    }

    /// The sequence parameter set, as a NAL unit behind a start code.
    /// The colours are said to be BT.601, limited range, and that no
    /// picture waits for another before it is shown.
    pub fn sps(&self) -> Vec<u8> {
        self.sps_for(&self.coding())
    }

    /// The sequence parameter set of [`Stream::sps`] for pictures coded as
    /// `coding` says (its id, the lengths of the numbers its slices carry,
    /// its references): what a stream another encoder made is given in
    /// place of its own. Profile, level, size, cropping and colours are
    /// this stream's whatever `coding` says; its macroblocks have to be
    /// this stream's, which who calls checks.
    pub fn sps_for(&self, coding: &Coding) -> Vec<u8> {
        let (across, down) = self.macroblocks();
        let (crop_right, crop_bottom) = self.crop();
        let mut w = Writer::new();
        w.bits(66, 8); // profile_idc: baseline
        // constraint_set0_flag and constraint_set1_flag: what a main
        // profile decoder reads too, which is what "constrained" means.
        w.bits(0xc0, 8);
        w.bits(u32::from(self.level()), 8);
        w.ue(coding.id); // seq_parameter_set_id
        w.ue(coding.frame_num_bits.saturating_sub(4)); // log2_max_frame_num_minus4
        match coding.order_bits {
            Some(bits) => {
                w.ue(0); // pic_order_cnt_type
                w.ue(bits.saturating_sub(4)); // log2_max_pic_order_cnt_lsb_minus4
            }
            None => w.ue(PIC_ORDER_CNT_TYPE),
        }
        w.ue(coding.references); // max_num_ref_frames
        w.bit(coding.gaps); // gaps_in_frame_num_value_allowed_flag
        w.ue(across.saturating_sub(1)); // pic_width_in_mbs_minus1
        w.ue(down.saturating_sub(1)); // pic_height_in_map_units_minus1
        w.bit(true); // frame_mbs_only_flag
        w.bit(coding.direct_8x8); // direct_8x8_inference_flag
        let cropped = crop_right > 0 || crop_bottom > 0;
        w.bit(cropped); // frame_cropping_flag
        if cropped {
            w.ue(0); // frame_crop_left_offset
            w.ue(crop_right);
            w.ue(0); // frame_crop_top_offset
            w.ue(crop_bottom);
        }
        w.bit(true); // vui_parameters_present_flag
        w.bit(false); // aspect_ratio_info_present_flag
        w.bit(false); // overscan_info_present_flag
        w.bit(true); // video_signal_type_present_flag
        w.bits(5, 3); // video_format: unspecified
        w.bit(false); // video_full_range_flag
        w.bit(true); // colour_description_present_flag
        w.bits(6, 8); // colour_primaries: SMPTE 170M
        w.bits(6, 8); // transfer_characteristics: SMPTE 170M
        w.bits(6, 8); // matrix_coefficients: SMPTE 170M (BT.601)
        w.bit(false); // chroma_loc_info_present_flag
        w.bit(false); // timing_info_present_flag
        w.bit(false); // nal_hrd_parameters_present_flag
        w.bit(false); // vcl_hrd_parameters_present_flag
        w.bit(false); // pic_struct_present_flag
        w.bit(true); // bitstream_restriction_flag
        w.bit(true); // motion_vectors_over_pic_boundaries_flag
        w.ue(0); // max_bytes_per_pic_denom
        w.ue(0); // max_bits_per_mb_denom
        w.ue(LOG2_MAX_MV_LENGTH); // log2_max_mv_length_horizontal
        w.ue(LOG2_MAX_MV_LENGTH); // log2_max_mv_length_vertical
        w.ue(0); // max_num_reorder_frames
        w.ue(coding.references.max(1)); // max_dec_frame_buffering
        w.trailing();
        unit(HEADER_SPS, &w.bytes)
    }

    /// The picture parameter set, as a NAL unit behind a start code.
    pub fn pps(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.ue(0); // pic_parameter_set_id
        w.ue(0); // seq_parameter_set_id
        w.bit(false); // entropy_coding_mode_flag: CAVLC
        w.bit(false); // bottom_field_pic_order_in_frame_present_flag
        w.ue(0); // num_slice_groups_minus1
        w.ue(0); // num_ref_idx_l0_default_active_minus1
        w.ue(0); // num_ref_idx_l1_default_active_minus1
        w.bit(false); // weighted_pred_flag
        w.bits(0, 2); // weighted_bipred_idc
        w.se(i32::from(PIC_INIT_QP) - 26); // pic_init_qp_minus26
        w.se(0); // pic_init_qs_minus26
        w.se(0); // chroma_qp_index_offset
        w.bit(false); // deblocking_filter_control_present_flag
        w.bit(false); // constrained_intra_pred_flag
        w.bit(false); // redundant_pic_cnt_present_flag
        w.trailing();
        unit(HEADER_PPS, &w.bytes)
    }
}

/// The header of the one slice a picture is, behind its start code and
/// NAL header and up to where the macroblocks begin: the bytes, and how
/// many of their bits count. `frame_num` is taken modulo
/// [`MAX_FRAME_NUM`]; `idr`: the `idr_pic_id` of a keyframe, `None` for a
/// picture that follows another.
///
/// `Err` if the header would hold what could be read as a start code,
/// which its bytes cannot (the test goes through all of them): a driver
/// is told that it need not look for that.
pub(crate) fn slice_header(frame_num: u32, idr: Option<u16>) -> Result<(Vec<u8>, usize), String> {
    let mut w = Writer::new();
    write_slice_header(&mut w, frame_num, idr);
    let bytes = unit(slice_unit(idr), &w.bytes);
    if bytes.len() != w.bytes.len() + 5 {
        return Err("the slice header would need an escape".into());
    }
    Ok((bytes, 40 + w.len()))
}

/// The header byte of a slice's NAL unit.
fn slice_unit(idr: Option<u16>) -> u8 {
    if idr.is_some() {
        HEADER_IDR
    } else {
        HEADER_SLICE
    }
}

/// `slice_header()`, for the parameter sets of [`Stream`].
fn write_slice_header(w: &mut Writer, frame_num: u32, idr: Option<u16>) {
    w.ue(0); // first_mb_in_slice
    // slice_type: 7 and 5 are I and P where every slice of the picture
    // is of that type.
    w.ue(if idr.is_some() { 7 } else { 5 });
    w.ue(0); // pic_parameter_set_id
    w.bits(
        frame_num % MAX_FRAME_NUM,
        (LOG2_MAX_FRAME_NUM_MINUS4 + 4) as u8,
    );
    match idr {
        Some(id) => {
            w.ue(u32::from(id)); // idr_pic_id
            w.bit(false); // no_output_of_prior_pics_flag
            w.bit(false); // long_term_reference_flag
        }
        None => {
            w.bit(false); // num_ref_idx_active_override_flag
            w.bit(false); // ref_pic_list_modification_flag_l0
            w.bit(false); // adaptive_ref_pic_marking_mode_flag
        }
    }
    w.se(0); // slice_qp_delta
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nal;
    use crate::{Colour, Decoder, Encoder, I420, Picture, bgra_to_i420};

    /// Reads back what [`Writer`] wrote.
    struct Reader<'a> {
        bytes: &'a [u8],
        at: usize,
    }

    impl Reader<'_> {
        fn bit(&mut self) -> u32 {
            let bit = self.bytes[self.at / 8] >> (7 - self.at % 8) & 1;
            self.at += 1;
            u32::from(bit)
        }
        fn bits(&mut self, count: u8) -> u32 {
            (0..count).fold(0, |value, _| value << 1 | self.bit())
        }
        fn ue(&mut self) -> u32 {
            let mut zeros = 0;
            while self.bit() == 0 {
                zeros += 1;
            }
            (1u32 << zeros) - 1 + self.bits(zeros)
        }
        fn se(&mut self) -> i32 {
            let k = self.ue() as i32;
            if k % 2 == 1 { (k + 1) / 2 } else { -(k / 2) }
        }
    }

    #[test]
    fn numbers_are_written_as_the_standard_spells_them() {
        // Table 9-2: 0 is `1`, 1 `010`, 2 `011`, 3 `00100`, 7 `0001000`.
        let mut w = Writer::new();
        for n in [0, 1, 2, 3, 7] {
            w.ue(n);
        }
        // 1 010 011 00100 0001000 = 1010 0110 0100 0001 000
        assert_eq!(w.bytes, [0xa6, 0x41, 0x00]);
        assert_eq!(w.len(), 19);
        // Table 9-3: 0, 1, -1, 2, -2 are the codes of 0, 1, 2, 3, 4.
        let mut w = Writer::new();
        for n in [0, 1, -1, 2, -2] {
            w.se(n);
        }
        let mut r = Reader {
            bytes: &w.bytes,
            at: 0,
        };
        assert_eq!([r.ue(), r.ue(), r.ue(), r.ue(), r.ue()], [0, 1, 2, 3, 4]);
        // And back, for many.
        let mut w = Writer::new();
        for n in (0..70_000).step_by(7) {
            w.ue(n);
            w.se(n as i32 - 35_000);
        }
        w.ue(u32::MAX - 1);
        let mut r = Reader {
            bytes: &w.bytes,
            at: 0,
        };
        for n in (0..70_000).step_by(7) {
            assert_eq!(r.ue(), n);
            assert_eq!(r.se(), n as i32 - 35_000);
        }
        // The largest: 31 zeros, a one, 31 bits.
        assert_eq!(r.bits(32), 1);
        assert_eq!(r.bits(31), 0x7fff_ffff);
    }

    #[test]
    fn what_looks_like_a_start_code_is_escaped() {
        assert_eq!(
            unit(0x67, &[0, 0, 0, 0, 1, 0, 0, 3, 0, 0, 4]),
            [0, 0, 0, 1, 0x67, 0, 0, 3, 0, 0, 3, 1, 0, 0, 3, 3, 0, 0, 4]
        );
        // What the crate's reader takes out again.
        let escaped = unit(0x67, &[0, 0, 0, 0, 1]);
        let units: Vec<&[u8]> = nal::units(&escaped).collect();
        assert_eq!(units, [&[0x67, 0, 0, 3, 0, 0, 3, 1][..]]);
    }

    /// The sizes a share has, and some it does not.
    const SIZES: [(u32, u32); 9] = [
        (16, 16),
        (2, 2),
        (640, 360),
        (1280, 720),
        (1366, 768),
        (1920, 1080),
        (2560, 1440),
        (3840, 2160),
        (4096, 2160),
    ];

    #[test]
    fn the_parameter_set_is_read_back() {
        for (width, height) in SIZES {
            let stream = Stream { width, height };
            let sps = stream.sps();
            let units: Vec<&[u8]> = nal::units(&sps).collect();
            assert_eq!(units.len(), 1, "{width}x{height}");
            let unit = units[0];
            assert_eq!(nal::unit_type(unit), nal::NAL_SPS);
            // Constrained baseline.
            assert_eq!(&unit[1..3], [66, 0xc0]);
            assert_eq!(unit[3], stream.level());
            // The crate's own reader: the size before cropping, and the
            // colours, which above 720 lines are only BT.601 when said.
            assert_eq!(
                nal::sps_size(unit).unwrap(),
                (width.div_ceil(16) * 16, height.div_ceil(16) * 16)
            );
            assert_eq!(
                nal::sps_colour(unit),
                Colour {
                    full_range: false,
                    bt709: false
                }
            );
        }
    }

    /// Every field of a parameter set, bit by bit, for a size that is
    /// cropped both ways. No escape is in it, so the bytes are the bits.
    #[test]
    fn every_field_of_the_parameter_sets() {
        let stream = Stream {
            width: 1366,
            height: 1080,
        };
        let sps = stream.sps();
        assert_eq!(sps[..5], [0, 0, 0, 1, 0x67]);
        assert!(!sps[5..].windows(3).any(|w| w == [0, 0, 3]));
        let mut r = Reader {
            bytes: &sps[5..],
            at: 0,
        };
        assert_eq!(r.bits(8), 66);
        assert_eq!(r.bits(8), 0xc0);
        assert_eq!(r.bits(8), 42); // 86 × 68 macroblocks at 60
        assert_eq!(r.ue(), 0); // seq_parameter_set_id
        assert_eq!(r.ue(), 4); // log2_max_frame_num_minus4
        assert_eq!(r.ue(), 2); // pic_order_cnt_type
        assert_eq!(r.ue(), 1); // max_num_ref_frames
        assert_eq!(r.bit(), 0); // gaps
        assert_eq!(r.ue(), 85); // 1376 / 16 - 1
        assert_eq!(r.ue(), 67); // 1088 / 16 - 1
        assert_eq!(r.bit(), 1); // frame_mbs_only_flag
        assert_eq!(r.bit(), 1); // direct_8x8_inference_flag
        assert_eq!(r.bit(), 1); // frame_cropping_flag
        assert_eq!([r.ue(), r.ue(), r.ue(), r.ue()], [0, 5, 0, 4]);
        assert_eq!(r.bit(), 1); // vui_parameters_present_flag
        assert_eq!(r.bit(), 0); // aspect ratio
        assert_eq!(r.bit(), 0); // overscan
        assert_eq!(r.bit(), 1); // video_signal_type_present_flag
        assert_eq!(r.bits(3), 5);
        assert_eq!(r.bit(), 0); // limited range
        assert_eq!(r.bit(), 1); // colour_description_present_flag
        assert_eq!([r.bits(8), r.bits(8), r.bits(8)], [6, 6, 6]);
        assert_eq!(r.bits(5), 0); // chroma place, timing, both HRDs, pic_struct
        assert_eq!(r.bit(), 1); // bitstream_restriction_flag
        assert_eq!(r.bit(), 1); // motion vectors over the edge
        assert_eq!([r.ue(), r.ue()], [0, 0]);
        assert_eq!([r.ue(), r.ue()], [15, 15]);
        assert_eq!(r.ue(), 0); // max_num_reorder_frames
        assert_eq!(r.ue(), 1); // max_dec_frame_buffering
        assert_eq!(r.bit(), 1); // the stop bit
        assert!(r.at.div_ceil(8) == sps.len() - 5);
        while !r.at.is_multiple_of(8) {
            assert_eq!(r.bit(), 0);
        }

        let pps = stream.pps();
        assert_eq!(pps[..5], [0, 0, 0, 1, 0x68]);
        let mut r = Reader {
            bytes: &pps[5..],
            at: 0,
        };
        assert_eq!([r.ue(), r.ue()], [0, 0]); // ids
        assert_eq!(r.bit(), 0); // CAVLC
        assert_eq!(r.bit(), 0); // no picture order in the slices
        assert_eq!(r.ue(), 0); // one slice group
        assert_eq!([r.ue(), r.ue()], [0, 0]); // one reference
        assert_eq!(r.bit(), 0); // weighted_pred_flag
        assert_eq!(r.bits(2), 0); // weighted_bipred_idc
        assert_eq!([r.se(), r.se(), r.se()], [0, 0, 0]); // qp, qs, chroma
        assert_eq!(r.bit(), 0); // deblocking_filter_control_present_flag
        assert_eq!(r.bit(), 0); // constrained_intra_pred_flag
        assert_eq!(r.bit(), 0); // redundant_pic_cnt_present_flag
        assert_eq!(r.bit(), 1); // the stop bit
        assert_eq!(r.at.div_ceil(8), pps.len() - 5);
    }

    #[test]
    fn levels_follow_the_size() {
        let level = |width, height| Stream { width, height }.level();
        assert_eq!(level(640, 360), 31);
        assert_eq!(level(1280, 720), 32);
        assert_eq!(level(1920, 1080), 42);
        assert_eq!(level(2560, 1440), 51);
        assert_eq!(level(3840, 2160), 52);
        assert_eq!(level(4096, 4096), 52);
    }

    #[test]
    fn every_slice_header_is_read_back_and_needs_no_escape() {
        for frame_num in 0..600u32 {
            for idr in [None, Some(0u16), Some(1), Some(255), Some(u16::MAX)] {
                let (bytes, bit_len) = slice_header(frame_num, idr).unwrap();
                assert_eq!(bytes[..4], [0, 0, 0, 1]);
                assert_eq!(bytes[4], if idr.is_some() { 0x65 } else { 0x41 });
                assert!(bit_len > 40 && bit_len.div_ceil(8) == bytes.len());
                // Nothing in it is or becomes a start code, whatever
                // bits follow the last of its own.
                assert!(
                    !bytes[4..].windows(2).any(|w| w == [0, 0]) || idr.is_some_and(|id| id > 255),
                    "{bytes:02x?}"
                );
                let mut r = Reader {
                    bytes: &bytes[5..],
                    at: 0,
                };
                assert_eq!(r.ue(), 0); // first_mb_in_slice
                assert_eq!(r.ue(), if idr.is_some() { 7 } else { 5 });
                assert_eq!(r.ue(), 0); // pic_parameter_set_id
                assert_eq!(r.bits(8), frame_num % 256);
                match idr {
                    Some(id) => {
                        assert_eq!(r.ue(), u32::from(id));
                        assert_eq!(r.bits(2), 0);
                    }
                    None => assert_eq!(r.bits(3), 0),
                }
                assert_eq!(r.se(), 0); // slice_qp_delta
                assert_eq!(r.at + 40, bit_len);
            }
        }
    }

    #[test]
    fn a_keyframe_of_any_number_needs_no_escape() {
        for id in 0..=u16::MAX {
            let (bytes, bits) = slice_header(0, Some(id)).unwrap();
            assert_eq!(bits.div_ceil(8), bytes.len());
        }
    }

    /// A picture as one slice under the headers written here, with the
    /// simplest macroblocks there are: each one its samples as they are
    /// (I_PCM) in a keyframe, each one skipped in a picture that follows.
    fn coded(stream: Stream, frame_num: u32, idr: Option<u16>, samples: Option<&I420>) -> Vec<u8> {
        let (across, down) = stream.macroblocks();
        let mut w = Writer::new();
        write_slice_header(&mut w, frame_num, idr);
        match samples {
            Some(frame) => {
                let (y, u, v) = frame.planes();
                let (fw, fh) = (frame.width as usize, frame.height as usize);
                // Past the picture's edge its last row and column go on.
                let at = |plane: &[u8], pw: usize, ph: usize, x: usize, y: usize| {
                    plane[y.min(ph - 1) * pw + x.min(pw - 1)]
                };
                for mb in 0..(across * down) as usize {
                    let (mx, my) = (mb % across as usize, mb / across as usize);
                    w.ue(25); // mb_type: I_PCM
                    w.used = 0; // pcm_alignment_zero_bit
                    for row in 0..16 {
                        for col in 0..16 {
                            w.bytes.push(at(y, fw, fh, mx * 16 + col, my * 16 + row));
                        }
                    }
                    for plane in [u, v] {
                        for row in 0..8 {
                            for col in 0..8 {
                                let (x, y) = (mx * 8 + col, my * 8 + row);
                                w.bytes.push(at(plane, fw / 2, fh / 2, x, y));
                            }
                        }
                    }
                }
            }
            // mb_skip_run: all of them.
            None => w.ue(across * down),
        }
        w.trailing();
        unit(slice_unit(idr), &w.bytes)
    }

    /// The headers against a decoder: pictures whose samples stand in the
    /// stream as they are come out of it as they went in, cropped to
    /// their size and in the colours the parameter set names, through
    /// more pictures than `frame_num` counts and across a second
    /// keyframe. The same picture through the software encoder is the
    /// control: it comes out the same but for what encoding loses.
    #[test]
    fn a_decoder_takes_the_headers() {
        // 3 × 2 macroblocks, cropped at the right and at the bottom.
        let (width, height) = (40u32, 24u32);
        let stream = Stream { width, height };
        let picture = |n: u32| Picture {
            width,
            height,
            bgra: (0..width * height)
                .flat_map(|i| {
                    let (x, y) = (i % width, i / width);
                    [
                        (x * 6 + n * 40) as u8,
                        (y * 10) as u8,
                        (x + y) as u8 * 4,
                        255,
                    ]
                })
                .collect(),
        };
        let i420 = |picture: &Picture| I420 {
            width,
            height,
            data: bgra_to_i420(&picture.bgra, width, height).unwrap(),
        };
        let shown = |frame: &I420| {
            let (y, u, v) = frame.planes();
            let (w, c) = (width as usize, width as usize / 2);
            let colour = Colour {
                full_range: false,
                bt709: false,
            };
            crate::i420_to_bgra_as(y, u, v, (w, c, c), width, height, colour).unwrap()
        };
        let sets = [stream.sps(), stream.pps()].concat();

        let mut decoder = Decoder::new().unwrap();
        let first = i420(&picture(0));
        let key = [sets.clone(), coded(stream, 0, Some(0), Some(&first))].concat();
        assert_eq!(decoder.decode(&key).unwrap().unwrap(), shown(&first));
        // 300 pictures that change nothing: `frame_num` starts again at
        // 256, and the decoder takes that for the picture after 255.
        for n in 1..=300 {
            let frame = coded(stream, n, None, None);
            let got = decoder
                .decode(&frame)
                .unwrap_or_else(|e| panic!("picture {n}: {e}"));
            assert_eq!(got.unwrap(), shown(&first), "picture {n}");
        }
        let second = i420(&picture(1));
        let key = [sets, coded(stream, 0, Some(1), Some(&second))].concat();
        assert_eq!(decoder.decode(&key).unwrap().unwrap(), shown(&second));
        let after = coded(stream, 1, None, None);
        assert_eq!(decoder.decode(&after).unwrap().unwrap(), shown(&second));

        // The control: the software encoder's stream of the same picture.
        let mut encoder = Encoder::new(width, height, 30.0, 4_000_000).unwrap();
        let mut control = Decoder::new().unwrap();
        let theirs = control
            .decode(&encoder.encode(&picture(1), true).unwrap())
            .unwrap()
            .unwrap();
        let ours = shown(&second);
        assert_eq!((theirs.width, theirs.height), (ours.width, ours.height));
        let off: u64 = theirs
            .bgra
            .iter()
            .zip(&ours.bgra)
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum();
        let mean = off as f64 / ours.bgra.len() as f64;
        assert!(mean < 6.0, "the control is {mean} away a byte");
    }
}
