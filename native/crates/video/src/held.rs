//! What a graphics card's encoder hands back, held to the stream this
//! client sends before any of it goes out. A card's encoder is a driver:
//! what it writes is as little trusted to be what it was asked for as
//! what a server sends.
//!
//! The rule is the stream the call announces and OpenH264 makes here
//! (`core/src/voice.rs` takes H.264 only as `42e01f`, constrained
//! baseline, which is what every browser takes): H.264 in Annex B, one
//! access unit a frame, of the baseline profile with nothing in it that
//! constrained baseline lacks, frames only, the size that was asked for.
//! [`Held`] reads a card's parameter sets, the beginning of each slice
//! and nothing else, and writes the sequence parameter set again in this
//! client's words: profile and constraint flags, a level that holds the
//! size, the cropping, and the colours the pictures were converted with.
//! So what the stream says of itself does not depend on the driver; what
//! the driver decides is only what its slices are read with.
//!
//! Everything here is bounded by [`MAX_FRAME_BYTES`], reads with bounds
//! and never panics, whatever it is handed. (Taken from an earlier
//! attempt, `foreign.rs` and `headers.rs` of pull request #9.)

use crate::MAX_FRAME_BYTES;
use crate::nal::{
    self, Coding, NAL_IDR, NAL_PARTITION_A, NAL_PARTITION_C, NAL_PPS, NAL_SLICE, NAL_SPS,
    PictureSet,
};

/// The most slices a picture is taken in.
const MAX_SLICES: usize = 1024;

/// `log2_max_mv_length_horizontal` and `_vertical`, as written.
const LOG2_MAX_MV_LENGTH: u32 = 15;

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

    /// `rbsp_trailing_bits()`: a one, then zeros to the end of the byte.
    fn trailing(&mut self) {
        self.bit(true);
        self.used = 0;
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

    /// The sequence parameter set for pictures coded as `coding` says (its
    /// id, the lengths of the numbers its slices carry, its references),
    /// as a NAL unit behind a start code: what a card's stream is given
    /// in place of its own. Profile, level, size, cropping and colours
    /// are this stream's whatever `coding` says: constrained baseline,
    /// BT.601 in limited range (what `bgra_to_i420` writes), and no
    /// picture that waits for another before it is shown. Its
    /// macroblocks have to be this stream's, which who calls checks.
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
            None => w.ue(2),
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
        unit(0x67, &w.bytes)
    }
}

/// A picture of a [`Held`] stream, as it is sent.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Frame {
    /// One access unit, Annex B; empty when the encoder handed back no
    /// picture (only parameter sets, or nothing).
    pub bytes: Vec<u8>,
    /// An IDR picture, behind this crate's parameter sets.
    pub keyframe: bool,
}

/// A card's stream as it is sent: what it says of itself is what this
/// crate says ([`Stream::sps_for`]), whatever the card wrote.
///
/// Taken: a sequence parameter set of the baseline profile, of frames,
/// with this stream's macroblocks, picture order type 0 or 2 and no more
/// references than the level holds; a picture parameter set of
/// constrained baseline (CAVLC, one slice group, no weighted prediction,
/// no redundant pictures, nothing of the High profiles) that belongs to
/// it; slices that are P or I (IDR pictures I only), in the order of
/// their macroblocks, of one picture each time, whose pictures are shown
/// in the order they are coded. The parameter sets go in front of every
/// keyframe, also where the encoder wrote them only once. Delimiters,
/// supplemental information, filler and whatever other units there are
/// are left out, as [`crate::Decoder`] leaves them out: only parameter
/// sets and slices go out. Anything else is an `Err`, after which the
/// stream is not to be continued.
pub(crate) struct Held {
    stream: Stream,
    /// The encoder's coding, and the set written for it (with its start
    /// code).
    sps: Option<(Coding, Vec<u8>)>,
    /// The encoder's picture parameter set, as it wrote it (with a start
    /// code).
    pps: Option<(PictureSet, Vec<u8>)>,
    /// `PicOrderCntMsb` and `pic_order_cnt_lsb` of the last reference
    /// picture (8.2.1.1), and the order of the last picture.
    previous: (i64, u32),
    last: Option<i64>,
    /// Whether a keyframe was passed yet: nothing goes before the first.
    begun: bool,
}

impl Held {
    pub fn new(stream: Stream) -> Self {
        Self {
            stream,
            sps: None,
            pps: None,
            previous: (0, 0),
            last: None,
            begun: false,
        }
    }

    /// Takes a sequence parameter set; whether it is another than before.
    fn take_sps(&mut self, unit: &[u8]) -> Result<bool, String> {
        let coding = nal::sps_coding(unit).map_err(|e| format!("the encoder's {e}"))?;
        let ours = self.stream.macroblocks();
        if coding.macroblocks != ours {
            return Err(format!(
                "the encoder codes {}x{} macroblocks, the picture has {}x{}",
                coding.macroblocks.0, coding.macroblocks.1, ours.0, ours.1
            ));
        }
        let most = self.stream.dpb_frames().max(1);
        if coding.references > most {
            return Err(format!(
                "the encoder keeps {} reference frames, the level {most}",
                coding.references
            ));
        }
        let changed = self.sps.as_ref().is_none_or(|(had, _)| *had != coding);
        if changed {
            let written = self.stream.sps_for(&coding);
            if self
                .pps
                .as_ref()
                .is_some_and(|(pps, _)| pps.sps != coding.id)
            {
                self.pps = None;
            }
            self.sps = Some((coding, written));
        }
        Ok(changed)
    }

    /// Takes a picture parameter set; whether it is another than before.
    fn take_pps(&mut self, unit: &[u8]) -> Result<bool, String> {
        let pps = nal::pps_constrained(unit).map_err(|e| format!("the encoder's {e}"))?;
        match &self.sps {
            Some((coding, _)) if coding.id == pps.sps => {}
            _ => return Err("the encoder's picture parameter set has no sequence set".into()),
        }
        let changed = self
            .pps
            .as_ref()
            .is_none_or(|(_, had)| had.get(4..) != Some(unit));
        if changed {
            let mut bytes = Vec::with_capacity(unit.len() + 4);
            bytes.extend_from_slice(&[0, 0, 0, 1]);
            bytes.extend_from_slice(unit);
            self.pps = Some((pps, bytes));
        }
        Ok(changed)
    }

    /// One picture the encoder handed back (Annex B), as it is sent.
    pub fn checked(&mut self, raw: &[u8]) -> Result<Frame, String> {
        if raw.len() > MAX_FRAME_BYTES {
            return Err(format!(
                "the encoded picture is too large ({} bytes)",
                raw.len()
            ));
        }
        if !raw.is_empty() && !raw.starts_with(&[0, 0, 1]) && !raw.starts_with(&[0, 0, 0, 1]) {
            return Err("the encoder's output is not a byte stream (Annex B)".into());
        }
        let mut slices: Vec<&[u8]> = Vec::new();
        let (mut idr, mut other, mut changed) = (false, false, false);
        let mut first: Option<nal::SliceHead> = None;
        let mut last_mb = 0u32;
        for unit in nal::units(raw) {
            let header = unit.first().copied().unwrap_or(0x80);
            if header & 0x80 != 0 {
                return Err("the encoder made a damaged NAL unit".into());
            }
            let kind = header & 0x1f;
            match kind {
                NAL_SPS | NAL_PPS if !slices.is_empty() => {
                    return Err("the encoder put a parameter set behind a picture".into());
                }
                NAL_SPS => changed |= self.take_sps(unit)?,
                NAL_PPS => changed |= self.take_pps(unit)?,
                NAL_IDR | NAL_SLICE => {
                    let (Some((coding, _)), Some((pps, _))) = (&self.sps, &self.pps) else {
                        return Err("the encoder made a picture without parameter sets".into());
                    };
                    let head = nal::slice_head(unit, coding, pps)
                        .map_err(|e| format!("the encoder made {e}"))?;
                    let (across, down) = coding.macroblocks;
                    if head.first_mb >= across * down {
                        return Err("the encoder made a slice past the picture".into());
                    }
                    match &first {
                        None if head.first_mb != 0 => {
                            return Err("the encoder's picture does not begin at its top".into());
                        }
                        None => first = Some(head),
                        Some(at) => {
                            if head.first_mb <= last_mb
                                || (head.frame_num, head.order_lsb) != (at.frame_num, at.order_lsb)
                            {
                                return Err("the encoder's slices are out of order".into());
                            }
                        }
                    }
                    last_mb = head.first_mb;
                    if slices.len() >= MAX_SLICES {
                        return Err("the encoder made too many slices".into());
                    }
                    slices.push(unit);
                    if kind == NAL_IDR {
                        idr = true;
                    } else {
                        other = true;
                    }
                }
                NAL_PARTITION_A..=NAL_PARTITION_C => {
                    return Err("the encoder made data partitions".into());
                }
                _ => {}
            }
        }
        let Some(head) = first else {
            return Ok(Frame::default());
        };
        if idr && other {
            return Err("the encoder mixed a keyframe with other slices".into());
        }
        if changed && !idr && self.begun {
            return Err("the encoder changed its parameter sets between keyframes".into());
        }
        if !idr && !self.begun {
            return Err("the encoder did not begin with a keyframe".into());
        }
        self.in_order(&head, idr)?;
        let (Some((_, sps)), Some((_, pps))) = (&self.sps, &self.pps) else {
            return Err("the encoder made a picture without parameter sets".into());
        };
        let sets = if idr { sps.len() + pps.len() } else { 0 };
        let len = sets + slices.iter().map(|s| s.len() + 4).sum::<usize>();
        if len > MAX_FRAME_BYTES {
            return Err(format!("the encoded picture is too large ({len} bytes)"));
        }
        let mut bytes = Vec::with_capacity(len);
        if idr {
            bytes.extend_from_slice(sps);
            bytes.extend_from_slice(pps);
        }
        for slice in slices {
            bytes.extend_from_slice(&[0, 0, 0, 1]);
            bytes.extend_from_slice(slice);
        }
        self.begun = true;
        Ok(Frame {
            bytes,
            keyframe: idr,
        })
    }

    /// Holds a picture's order (8.2.1.1, frames) against the last one's:
    /// it has to come later, since the stream says that no picture waits
    /// for another before it is shown.
    fn in_order(&mut self, head: &nal::SliceHead, idr: bool) -> Result<(), String> {
        let Some(bits) = self.sps.as_ref().and_then(|(c, _)| c.order_bits) else {
            return Ok(()); // type 2: the order is the order of coding
        };
        let lsb = head.order_lsb.unwrap_or(0);
        if idr {
            self.previous = (0, 0);
            self.last = None;
        }
        let max = 1i64 << bits;
        let (msb_before, lsb_before) = self.previous;
        let (now, before) = (i64::from(lsb), i64::from(lsb_before));
        let msb = if now < before && before - now >= max / 2 {
            msb_before.saturating_add(max)
        } else if now > before && now - before > max / 2 {
            msb_before.saturating_sub(max)
        } else {
            msb_before
        };
        let order = msb.saturating_add(now);
        if self.last.is_some_and(|last| order <= last) {
            return Err("the encoder's pictures are shown in another order than coded".into());
        }
        self.last = Some(order);
        if head.reference {
            self.previous = (msb, lsb);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Colour;

    /// Bits, most significant first, made into a NAL unit (header byte,
    /// escaped payload, trailing bits) behind a start code.
    #[derive(Default)]
    struct Bits(Vec<bool>);

    impl Bits {
        fn bit(mut self, bit: bool) -> Self {
            self.0.push(bit);
            self
        }
        fn bits(mut self, value: u32, count: u32) -> Self {
            for at in (0..count).rev() {
                self.0.push(value >> at & 1 == 1);
            }
            self
        }
        fn ue(self, value: u32) -> Self {
            let code = u64::from(value) + 1;
            let len = 64 - code.leading_zeros();
            let mut me = self;
            for _ in 1..len {
                me.0.push(false);
            }
            for at in (0..len).rev() {
                me.0.push(code >> at & 1 == 1);
            }
            me
        }
        fn se(self, value: i32) -> Self {
            let k = i64::from(value);
            self.ue(if k > 0 { 2 * k - 1 } else { -2 * k } as u32)
        }
        fn unit(mut self, header: u8) -> Vec<u8> {
            self.0.push(true);
            while !self.0.len().is_multiple_of(8) {
                self.0.push(false);
            }
            let mut out = vec![0, 0, 0, 1, header];
            let mut zeros = 0;
            for chunk in self.0.chunks(8) {
                let byte = chunk.iter().fold(0u8, |b, &bit| b << 1 | u8::from(bit));
                if zeros >= 2 && byte <= 3 {
                    out.push(3);
                    zeros = 0;
                }
                zeros = if byte == 0 { zeros + 1 } else { 0 };
                out.push(byte);
            }
            out
        }
    }

    /// A baseline sequence parameter set of `stream`'s macroblocks:
    /// `order`: the bits of `pic_order_cnt_lsb`, or type 2.
    fn their_sps(stream: &Stream, id: u32, order: Option<u32>, references: u32) -> Vec<u8> {
        let (across, down) = stream.macroblocks();
        let b = Bits::default()
            .bits(66, 8)
            .bits(0, 8)
            .bits(40, 8)
            .ue(id)
            .ue(2);
        let b = match order {
            Some(lsb) => b.ue(0).ue(lsb - 4),
            None => b.ue(2),
        };
        b.ue(references)
            .bit(false)
            .ue(across - 1)
            .ue(down - 1)
            .bit(true) // frames only
            .bit(true)
            .bit(false) // no cropping
            .bit(false) // no VUI
            .unit(0x67)
    }

    /// A picture parameter set; `wrong` names what is not baseline in it.
    fn their_pps(id: u32, sps: u32, wrong: &str) -> Vec<u8> {
        let b = Bits::default()
            .ue(id)
            .ue(sps)
            .bit(wrong == "cabac")
            .bit(false)
            .ue(u32::from(wrong == "groups"));
        let b = if wrong == "groups" { b.ue(0).ue(0) } else { b };
        let b = b.ue(0).ue(0).bit(wrong == "weighted").bits(0, 2);
        let b = b.se(0).se(0).se(0).bit(true).bit(false);
        let b = b.bit(wrong == "redundant");
        let b = if wrong == "high" {
            b.bit(true).bit(false).se(0) // transform_8x8_mode_flag, ...
        } else {
            b
        };
        b.unit(0x68)
    }

    /// A slice of type `kind` (as written: 5 P, 7 I, 6 B) of the sets
    /// above, with some made-up macroblocks behind its header.
    fn their_slice(
        idr: bool,
        kind: u32,
        first_mb: u32,
        frame_num: u32,
        order: Option<(u32, u32)>,
    ) -> Vec<u8> {
        let b = Bits::default()
            .ue(first_mb)
            .ue(kind)
            .ue(0)
            .bits(frame_num, 6);
        let b = if idr { b.ue(3) } else { b };
        let b = match order {
            Some((lsb, bits)) => b.bits(lsb, bits),
            None => b,
        };
        let b = b.se(0).bits(0x5a5a, 16);
        b.unit(if idr { 0x65 } else { 0x41 })
    }

    const SMALL: Stream = Stream {
        width: 322,
        height: 182,
    };

    fn started(order: Option<u32>) -> Held {
        let mut held = Held::new(SMALL);
        let raw = [
            their_sps(&SMALL, 0, order, 1),
            their_pps(0, 0, ""),
            their_slice(true, 7, 0, 0, order.map(|b| (0, b))),
        ]
        .concat();
        let frame = held.checked(&raw).unwrap();
        assert!(frame.keyframe);
        held
    }

    #[test]
    fn a_held_stream_is_said_in_our_words() {
        let mut held = Held::new(SMALL);
        let sps = their_sps(&SMALL, 3, Some(6), 1);
        let pps = their_pps(0, 3, "");
        let idr = their_slice(true, 7, 0, 0, Some((0, 6)));
        // Behind a delimiter and supplemental information, which are left
        // out.
        let raw = [
            &[0, 0, 0, 1, 0x09, 0xf0][..],
            &sps,
            &[0, 0, 1, 0x06, 0x05, 0x80][..],
            &pps,
            &idr,
        ]
        .concat();
        let frame = held.checked(&raw).unwrap();
        assert!(frame.keyframe);
        let units: Vec<&[u8]> = nal::units(&frame.bytes).collect();
        assert_eq!(units.len(), 3);
        // Our profile, level, cropping and colours; their id and numbers.
        let ours = units[0];
        assert_eq!(&ours[..4], &[0x67, 66, 0xc0, SMALL.level()]);
        assert_eq!(nal::sps_size(ours), Ok((336, 192)));
        assert_eq!(nal::sps_colour(ours), Colour::default());
        let coding = nal::sps_coding(ours).unwrap();
        assert_eq!(
            (coding.id, coding.order_bits, coding.frame_num_bits),
            (3, Some(6), 6)
        );
        assert_eq!(units[1], &pps[4..]);
        assert_eq!(units[2], &idr[4..]);
        // A picture that follows: only its slice.
        let p = their_slice(false, 5, 0, 1, Some((2, 6)));
        let frame = held.checked(&p).unwrap();
        assert!(!frame.keyframe);
        assert_eq!(frame.bytes, p);
        // Nothing, or only a delimiter: no picture.
        assert_eq!(held.checked(&[]).unwrap(), Frame::default());
        assert_eq!(
            held.checked(&[0, 0, 1, 0x09, 0xf0]).unwrap(),
            Frame::default()
        );
    }

    #[test]
    fn sets_said_once_go_in_front_of_every_keyframe() {
        let mut held = Held::new(SMALL);
        let sets = [their_sps(&SMALL, 0, None, 1), their_pps(0, 0, "")].concat();
        let idr = their_slice(true, 7, 0, 0, None);
        // A whole picture before any sets were said.
        assert!(Held::new(SMALL).checked(&idr).is_err());
        let first = held.checked(&[&sets[..], &idr[..]].concat()).unwrap();
        // Said once: the next whole picture comes without, and goes out
        // with them.
        let second = held.checked(&idr).unwrap();
        for frame in [first, second] {
            assert!(frame.keyframe);
            let kinds: Vec<u8> = nal::units(&frame.bytes).map(nal::unit_type).collect();
            assert_eq!(kinds, [NAL_SPS, NAL_PPS, NAL_IDR]);
        }
        // A picture set of no sequence set.
        assert!(Held::new(SMALL).checked(&their_pps(0, 0, "")).is_err());
    }

    #[test]
    fn what_is_not_constrained_baseline_is_refused() {
        let idr = their_slice(true, 7, 0, 0, None);
        let with = |sps: Vec<u8>, pps: Vec<u8>| {
            Held::new(SMALL).checked(&[sps, pps, idr.clone()].concat())
        };
        assert!(with(their_sps(&SMALL, 0, None, 1), their_pps(0, 0, "")).is_ok());
        for wrong in ["cabac", "groups", "weighted", "redundant", "high"] {
            let why = with(their_sps(&SMALL, 0, None, 1), their_pps(0, 0, wrong)).unwrap_err();
            assert!(why.contains("picture parameter set"), "{wrong}: {why}");
        }
        // Main profile.
        let mut main = their_sps(&SMALL, 0, None, 1);
        main[5] = 77;
        assert!(with(main, their_pps(0, 0, "")).is_err());
        // Other macroblocks than the picture's.
        let other = Stream {
            width: 640,
            height: 360,
        };
        assert!(with(their_sps(&other, 0, None, 1), their_pps(0, 0, "")).is_err());
        // More references than the level keeps.
        let most = SMALL.dpb_frames();
        assert!(with(their_sps(&SMALL, 0, None, most), their_pps(0, 0, "")).is_ok());
        assert!(with(their_sps(&SMALL, 0, None, most + 1), their_pps(0, 0, "")).is_err());
        // Fields, and the picture order of type 1.
        let fields = Bits::default()
            .bits(66, 8)
            .bits(0, 16)
            .ue(0)
            .ue(0)
            .ue(2)
            .ue(1)
            .bit(false)
            .ue(20)
            .ue(5)
            .bit(false)
            .bit(false)
            .bit(true)
            .unit(0x67);
        assert!(with(fields, their_pps(0, 0, "")).is_err());
        let type1 = Bits::default()
            .bits(66, 8)
            .bits(0, 16)
            .ue(0)
            .ue(0)
            .ue(1)
            .bit(false)
            .se(0)
            .se(0)
            .ue(0)
            .ue(1)
            .bit(false)
            .ue(20)
            .ue(11)
            .bit(true)
            .bit(true)
            .unit(0x67);
        assert!(with(type1, their_pps(0, 0, "")).is_err());
    }

    #[test]
    fn slices_are_held_to_their_type_and_order() {
        let sets = [their_sps(&SMALL, 0, None, 1), their_pps(0, 0, "")].concat();
        let idr = |first_mb| their_slice(true, 7, first_mb, 0, None);
        let p = |first_mb| their_slice(false, 5, first_mb, 1, None);
        let fails = |raw: Vec<u8>| {
            let mut held = started(None);
            held.checked(&raw).err().unwrap_or_default()
        };
        // Two slices of one picture, in order: taken.
        assert!(started(None).checked(&[p(0), p(100)].concat()).is_ok());
        assert!(
            started(None)
                .checked(&[&sets[..], &idr(0), &idr(9)].concat())
                .is_ok()
        );
        // Out of order, not from the top, past the picture, of two
        // pictures.
        assert!(fails([p(0), p(100), p(50)].concat()).contains("order"));
        assert!(fails([p(0), p(0)].concat()).contains("order"));
        assert!(fails(p(5)).contains("top"));
        let (across, down) = SMALL.macroblocks();
        assert!(fails([p(0), p(across * down)].concat()).contains("past"));
        let next = their_slice(false, 5, 30, 2, None);
        assert!(fails([p(0), next].concat()).contains("order"));
        // B, SP, SI; an IDR picture that is not intra; a keyframe whose
        // frame number is not 0.
        assert!(fails(their_slice(false, 6, 0, 1, None)).contains("B slice"));
        assert!(fails(their_slice(false, 1, 0, 1, None)).contains("B slice"));
        assert!(fails(their_slice(false, 8, 0, 1, None)).contains("switching"));
        assert!(fails(their_slice(false, 4, 0, 1, None)).contains("switching"));
        assert!(fails(their_slice(false, 10, 0, 1, None)).contains("unknown"));
        assert!(fails(their_slice(true, 5, 0, 0, None)).contains("intra"));
        assert!(fails(their_slice(true, 7, 0, 3, None)).contains("frame number"));
        // A keyframe with other slices; parameter sets behind a picture;
        // a sequence set that changes without a keyframe.
        let same = their_slice(false, 5, 10, 0, None);
        assert!(fails([idr(0), same].concat()).contains("mixed"));
        assert!(fails([&p(0)[..], &sets[..]].concat()).contains("behind"));
        let changed = their_sps(&SMALL, 0, Some(8), 1);
        assert!(fails([changed, p(0)].concat()).contains("changed"));
        // The same sets again in front of a picture are no change.
        assert!(started(None).checked(&[&sets[..], &p(0)].concat()).is_ok());
        // A slice of a picture set that is not there.
        let other = Bits::default()
            .ue(0)
            .ue(5)
            .ue(1)
            .bits(1, 6)
            .se(0)
            .unit(0x41);
        assert!(fails(other).contains("another picture parameter set"));
        // Partitions, a forbidden bit, what is not a byte stream.
        assert!(fails(vec![0, 0, 1, 0x42, 0x80]).contains("partitions"));
        assert!(fails(vec![0, 0, 1, 0xc1, 0x80]).contains("damaged"));
        assert!(fails(vec![0, 0, 0, 9, 0x41, 0x80]).contains("byte stream"));
        // Too much.
        let mut large = p(0);
        large.resize(MAX_FRAME_BYTES + 1, 0x55);
        assert!(fails(large).contains("too large"));
        // Nothing before the sets, nothing before the first keyframe.
        let mut fresh = Held::new(SMALL);
        assert!(fresh.checked(&p(0)).is_err());
        assert!(
            fresh
                .checked(&[&sets[..], &p(0)].concat())
                .unwrap_err()
                .contains("begin")
        );
    }

    #[test]
    fn pictures_shown_in_another_order_than_coded_are_refused() {
        let at = |lsb: u32, reference: bool| {
            let mut slice = their_slice(false, 5, 0, 1, Some((lsb, 4)));
            if !reference {
                slice[4] &= 0x9f;
            }
            slice
        };
        let mut held = started(Some(4));
        // Counting up and around (the bits hold 0..16).
        for lsb in [2, 4, 8, 12, 14, 0, 2, 6, 10, 14, 2] {
            held.checked(&at(lsb, true)).unwrap();
        }
        // A picture that would be shown before the last.
        assert!(held.checked(&at(0, true)).is_err());
        let mut held = started(Some(4));
        held.checked(&at(6, true)).unwrap();
        assert!(held.checked(&at(6, true)).is_err());
        // One that is not kept counts for the order, not for the count.
        let mut held = started(Some(4));
        held.checked(&at(4, false)).unwrap();
        held.checked(&at(6, true)).unwrap();
        assert!(held.checked(&at(5, false)).is_err());
        // A keyframe starts the count again.
        let mut held = started(Some(4));
        held.checked(&at(8, true)).unwrap();
        let idr = their_slice(true, 7, 0, 0, Some((0, 4)));
        held.checked(&idr).unwrap();
        held.checked(&at(2, true)).unwrap();
    }

    /// What this client's own encoder makes passes, in both kinds of
    /// content and in slices: the rule is no stricter than the stream
    /// this client sends anyway.
    #[test]
    fn what_openh264_writes_comes_out_as_our_stream() {
        for content in [crate::Content::Sharp, crate::Content::Motion] {
            for (width, height) in [(322u32, 182u32), (1280, 720), (1920, 1080)] {
                let stream = Stream { width, height };
                let mut encoder =
                    crate::Encoder::with(width, height, 30.0, 4_000_000, content).unwrap();
                let mut decoder = crate::Decoder::new().unwrap();
                let mut held = Held::new(stream);
                for step in 0..8u32 {
                    let picture = crate::card::pattern(width, height, step / 2);
                    let raw = encoder.encode(&picture, step == 6).unwrap();
                    if raw.is_empty() {
                        continue;
                    }
                    let out = held
                        .checked(&raw)
                        .unwrap_or_else(|e| panic!("{content:?} {width}x{height} {step}: {e}"));
                    assert_eq!(out.keyframe, nal::is_keyframe(&raw));
                    if out.keyframe {
                        let sps = nal::units(&out.bytes).next().unwrap();
                        assert_eq!(sps[..4], [0x67, 66, 0xc0, stream.level()]);
                        assert_eq!(nal::sps_colour(sps), crate::Colour::default());
                    }
                    let shown = decoder.decode(&out.bytes).unwrap().unwrap();
                    assert_eq!((shown.width, shown.height), (width, height));
                    let (block, all) = crate::card::apart(&picture, &shown).unwrap();
                    assert!(block <= 20 && all <= 8, "{width}x{height}: {block}, {all}");
                }
            }
        }
    }

    #[test]
    fn nothing_it_is_handed_makes_it_panic() {
        let sets = [their_sps(&SMALL, 0, Some(5), 1), their_pps(0, 0, "")].concat();
        let idr = their_slice(true, 7, 0, 0, Some((0, 5)));
        let whole = [&sets[..], &idr[..]].concat();
        for cut in 0..whole.len() {
            let _ = Held::new(SMALL).checked(&whole[..cut]);
        }
        let mut seed = 0x2545_f491u32;
        for _ in 0..2000 {
            let mut bytes = whole.clone();
            for _ in 0..4 {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let at = seed as usize % bytes.len();
                bytes[at] = (seed >> 24) as u8;
            }
            let mut held = Held::new(SMALL);
            let _ = held.checked(&bytes);
            let _ = held.checked(&bytes);
        }
    }

    /// A real stream (OpenH264's, as the stand-in for a card hands it
    /// back), damaged the ways a driver or its memory might: bytes
    /// changed, cut off, put in, frames out of their order. Nothing
    /// panics, nothing that comes out is larger than a frame may be, and
    /// what comes out is handed to this client's decoder, which a share
    /// does too. More rounds for a longer search:
    /// `SCHATTER_VIDEO_ROUNDS=200000 cargo test -p schatter-video --lib damaged`.
    #[test]
    fn a_real_stream_damaged_makes_nothing_panic() {
        let (width, height) = (322u32, 182u32);
        let stream = Stream { width, height };
        let mut frames = Vec::new();
        for content in [crate::Content::Sharp, crate::Content::Motion] {
            let mut encoder = crate::Encoder::with(width, height, 30.0, 800_000, content).unwrap();
            for step in 0..8 {
                let picture = crate::card::pattern(width, height, step / 2);
                let frame = encoder.encode(&picture, step == 5).unwrap();
                if !frame.is_empty() {
                    frames.push(frame);
                }
            }
        }
        let rounds = std::env::var("SCHATTER_VIDEO_ROUNDS")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(3000);
        let mut seed = 0x9e37_79b9u32;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as usize
        };
        let mut held = Held::new(stream);
        let mut decoder = crate::Decoder::new().unwrap();
        let mut passed = 0;
        for round in 0..rounds {
            let mut bytes = frames[next() % frames.len()].clone();
            match next() % 6 {
                0 => {
                    for _ in 0..1 + next() % 4 {
                        let at = next() % bytes.len();
                        bytes[at] = next() as u8;
                    }
                }
                1 => bytes.truncate(next() % bytes.len()),
                2 => {
                    let at = next() % bytes.len();
                    let put: Vec<u8> = (0..next() % 40).map(|_| next() as u8).collect();
                    bytes.splice(at..at, put);
                }
                3 => {
                    // A start code and a header of any kind, anywhere.
                    let at = next() % bytes.len();
                    bytes.splice(at..at, [0, 0, 1, next() as u8]);
                }
                4 => {
                    // Two frames as one.
                    let other = &frames[next() % frames.len()];
                    bytes.extend_from_slice(other);
                }
                _ => {}
            }
            if round % 97 == 0 {
                held = Held::new(stream);
            }
            if let Ok(frame) = held.checked(&bytes) {
                assert!(frame.bytes.len() <= MAX_FRAME_BYTES);
                assert_eq!(frame.keyframe, nal::is_keyframe(&frame.bytes));
                if let Ok(Some(shown)) = decoder.decode(&frame.bytes) {
                    assert_eq!((shown.width, shown.height), (width, height));
                    passed += 1;
                }
            }
        }
        // The search reaches past the check: some of it is a stream.
        assert!(passed > rounds / 20, "{passed} of {rounds} were pictures");
    }
}
