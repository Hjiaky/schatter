//! What an encoder outside this crate hands back, held to the stream this
//! crate sends (see [`crate::Encode`]) before anything of it goes out:
//! a graphics card's encoder is a driver, and what it writes is not
//! trusted to be what it was asked for.
//!
//! Two ways. [`checked`] is for an encoder that was handed this crate's
//! own parameter sets and slice headers (VA-API): its output passes when
//! it is that stream. [`Foreign`] is for one that writes its own (Media
//! Foundation): its parameter sets are read, held to constrained baseline,
//! and its sequence parameter set is written again in this crate's words
//! (profile, level, size, cropping, colours), keeping only what its slices
//! are read with; its slices are read as far as their type and their
//! order. Everything here is bounded by [`MAX_FRAME_BYTES`] and never
//! panics, whatever it is handed.

use crate::headers::Stream;
use crate::nal::{
    self, Coding, NAL_IDR, NAL_PARTITION_A, NAL_PARTITION_C, NAL_PPS, NAL_SLICE, NAL_SPS,
    PictureSet,
};
use crate::{Colour, MAX_FRAME_BYTES};

/// The most bytes of parameter sets an encoder may say it has before its
/// first picture (Media Foundation's `MF_MT_MPEG_SEQUENCE_HEADER`).
pub(crate) const MAX_SETS_BYTES: usize = 4096;
/// The most slices a picture is taken in.
const MAX_SLICES: usize = 1024;

/// What a driver made of a picture, as the stream this crate sends: only
/// slices and parameter sets (whatever else the driver put in, such as
/// filler to hold a rate, is left out), the parameter sets in front of a
/// keyframe, a keyframe exactly when one was asked for, no more than
/// [`MAX_FRAME_BYTES`]. Empty for a picture the driver left out.
///
/// `Err` for anything else, and for a parameter set that is not the one
/// written here and does not say the same where it matters: constrained
/// baseline, the size, and the colours.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn checked(raw: &[u8], keyframe: bool, stream: &Stream) -> Result<Vec<u8>, String> {
    if raw.len() > MAX_FRAME_BYTES {
        return Err(format!(
            "the encoded picture is too large ({} bytes)",
            raw.len()
        ));
    }
    let mut out = Vec::with_capacity(raw.len() + 16);
    let (mut sps, mut pps, mut key, mut other) = (false, false, false, false);
    for unit in nal::units(raw) {
        let header = unit.first().copied().unwrap_or(0x80);
        if header & 0x80 != 0 {
            return Err("the card made a damaged NAL unit".into());
        }
        match header & 0x1f {
            NAL_SPS => {
                same_stream(unit, stream)?;
                sps = true;
            }
            NAL_PPS => pps = true,
            NAL_IDR => {
                if !(sps && pps) {
                    return Err("the card made a keyframe without its parameter sets".into());
                }
                key = true;
            }
            NAL_SLICE => other = true,
            NAL_PARTITION_A..=NAL_PARTITION_C => {
                return Err("the card made data partitions".into());
            }
            _ => continue,
        }
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(unit);
    }
    if !key && !other {
        return Ok(Vec::new());
    }
    if key && other {
        return Err("the card mixed a keyframe with other slices".into());
    }
    if key != keyframe {
        return Err(if keyframe {
            "the card made no keyframe when asked for one".into()
        } else {
            "the card made a keyframe that was not asked for".into()
        });
    }
    if out.len() > MAX_FRAME_BYTES {
        return Err(format!(
            "the encoded picture is too large ({} bytes)",
            out.len()
        ));
    }
    Ok(out)
}

/// Whether a sequence parameter set a driver wrote is the one written
/// here, or says the same of profile, size and colours.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn same_stream(unit: &[u8], stream: &Stream) -> Result<(), String> {
    if stream.sps().get(4..) == Some(unit) {
        return Ok(());
    }
    let (across, down) = stream.macroblocks();
    let baseline = unit.get(1) == Some(&66) && unit.get(2).is_some_and(|flags| flags & 0x40 != 0);
    let size = nal::sps_size(unit).ok() == Some((across * 16, down * 16));
    let colour = nal::sps_colour(unit)
        == Colour {
            full_range: false,
            bt709: false,
        };
    if baseline && size && colour {
        return Ok(());
    }
    Err(format!(
        "the card writes its own parameter set, which is not ours (constrained baseline: \
         {baseline}, size: {size}, colours: {colour})"
    ))
}

/// A picture of a [`Foreign`] stream, as it is sent.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Frame {
    /// One access unit, Annex B; empty when the encoder handed back no
    /// picture (only parameter sets, or nothing).
    pub bytes: Vec<u8>,
    /// An IDR picture, behind this crate's parameter sets.
    pub keyframe: bool,
}

/// The stream of an encoder that writes its own parameter sets, as it is
/// sent: what it says of itself is what this crate says ([`Stream::sps`]),
/// whatever the encoder wrote.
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
/// supplemental information, filler and the like are left out. Anything
/// else is an `Err`, after which the stream is not to be continued.
pub(crate) struct Foreign {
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

impl Foreign {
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

    /// Takes the parameter sets an encoder says it has before it hands
    /// back a picture (Annex B; what else is there is left out).
    pub fn learn(&mut self, sets: &[u8]) -> Result<(), String> {
        if sets.len() > MAX_SETS_BYTES {
            return Err(format!(
                "the encoder says it has {} bytes of parameter sets",
                sets.len()
            ));
        }
        for unit in nal::units(sets) {
            match nal::unit_type(unit) {
                NAL_SPS => {
                    self.take_sps(unit)?;
                }
                NAL_PPS => {
                    self.take_pps(unit)?;
                }
                _ => {}
            }
        }
        Ok(())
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
    use crate::I420;

    const STREAM: Stream = Stream {
        width: 1280,
        height: 720,
    };

    fn sets() -> Vec<u8> {
        [STREAM.sps(), STREAM.pps()].concat()
    }

    #[test]
    fn what_a_driver_made_is_brought_to_the_stream() {
        let slice = [0, 0, 1, 0x41, 0x9a, 0x02, 0x33];
        let idr = [0, 0, 0, 1, 0x65, 0x88, 0x80, 0x40];
        // A picture that follows another, with filler behind it and a
        // delimiter in front: only the slice is kept.
        let raw = [
            &[0, 0, 0, 1, 0x09, 0x30][..],
            &slice[..],
            &[0, 0, 0, 1, 0x0c, 0xff, 0xff, 0x80][..],
        ]
        .concat();
        assert_eq!(
            checked(&raw, false, &STREAM).unwrap(),
            [0, 0, 0, 1, 0x41, 0x9a, 0x02, 0x33]
        );
        // A keyframe behind its parameter sets, and a note in between.
        let raw = [&sets()[..], &[0, 0, 1, 0x06, 0x05, 0x80][..], &idr[..]].concat();
        assert_eq!(
            checked(&raw, true, &STREAM).unwrap(),
            [&sets()[..], &idr[..]].concat()
        );
        // Nothing, or nothing but a delimiter: the picture was left out.
        assert_eq!(checked(&[], false, &STREAM).unwrap(), Vec::<u8>::new());
        assert!(
            checked(&[0, 0, 0, 1, 0x09, 0x30], true, &STREAM)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn what_is_not_the_stream_is_an_error() {
        let slice = [0, 0, 0, 1, 0x41, 0x9a, 0x02, 0x33];
        let idr = [0, 0, 0, 1, 0x65, 0x88, 0x80, 0x40];
        // A keyframe without its parameter sets, or with one of them.
        assert!(checked(&idr, true, &STREAM).is_err());
        assert!(checked(&[&STREAM.sps()[..], &idr[..]].concat(), true, &STREAM).is_err());
        assert!(checked(&[&STREAM.pps()[..], &idr[..]].concat(), true, &STREAM).is_err());
        // The parameter sets behind the picture.
        assert!(checked(&[&idr[..], &sets()].concat(), true, &STREAM).is_err());
        // A keyframe that was not asked for, none that was.
        assert!(checked(&[&sets()[..], &idr[..]].concat(), false, &STREAM).is_err());
        assert!(checked(&slice, true, &STREAM).is_err());
        // Both in one.
        assert!(checked(&[&sets()[..], &idr[..], &slice[..]].concat(), true, &STREAM).is_err());
        // Data partitions, a forbidden bit.
        assert!(checked(&[0, 0, 1, 0x42, 0x80], false, &STREAM).is_err());
        assert!(checked(&[0, 0, 1, 0xc1, 0x80], false, &STREAM).is_err());
        // Too much.
        let mut large = slice.to_vec();
        large.resize(MAX_FRAME_BYTES + 1, 0x55);
        assert!(checked(&large, false, &STREAM).is_err());
        large.truncate(MAX_FRAME_BYTES);
        assert_eq!(
            checked(&large, false, &STREAM).unwrap().len(),
            MAX_FRAME_BYTES
        );
    }

    #[test]
    fn a_drivers_own_parameter_set_has_to_say_the_same() {
        let idr = [0, 0, 0, 1, 0x65, 0x88, 0x80, 0x40];
        let with = |sps: &[u8]| [sps, &STREAM.pps()[..], &idr[..]].concat();
        // Another size.
        let other = Stream {
            width: 1920,
            height: 1080,
        };
        assert!(checked(&with(&other.sps()), true, &STREAM).is_err());
        // Main profile.
        let mut main = STREAM.sps();
        main[5] = 77;
        assert!(checked(&with(&main), true, &STREAM).is_err());
        // Baseline that is not constrained.
        let mut plain = STREAM.sps();
        plain[6] = 0x80;
        assert!(checked(&with(&plain), true, &STREAM).is_err());
        // Another level changes nothing that matters.
        let mut level = STREAM.sps();
        level[7] = 51;
        assert!(checked(&with(&level), true, &STREAM).is_ok());
        // The software encoder's own set for this size says the same,
        // in its own words.
        let mut encoder = crate::Encoder::new(1280, 720, 30.0, 2_000_000).unwrap();
        let frame = I420 {
            width: 1280,
            height: 720,
            data: vec![128; 1280 * 720 * 3 / 2],
        };
        let key = encoder.encode_i420(&frame, true).unwrap();
        let theirs = nal::units(&key)
            .find(|unit| nal::unit_type(unit) == NAL_SPS)
            .unwrap();
        assert_ne!(Some(theirs), STREAM.sps().get(4..));
        match same_stream(theirs, &STREAM) {
            Ok(()) => {}
            // OpenH264 does not set the flag that says "constrained".
            Err(why) => assert!(why.contains("constrained baseline: false"), "{why}"),
        }
        // A set that says nothing of its colours is read as BT.709 at
        // this size, which the pictures are not: cut off before the VUI
        // it cannot be read at all.
        assert!(same_stream(&theirs[..theirs.len() / 2], &STREAM).is_err());
    }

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

    fn started(order: Option<u32>) -> Foreign {
        let mut foreign = Foreign::new(SMALL);
        let raw = [
            their_sps(&SMALL, 0, order, 1),
            their_pps(0, 0, ""),
            their_slice(true, 7, 0, 0, order.map(|b| (0, b))),
        ]
        .concat();
        let frame = foreign.checked(&raw).unwrap();
        assert!(frame.keyframe);
        foreign
    }

    #[test]
    fn a_foreign_stream_is_said_in_our_words() {
        let mut foreign = Foreign::new(SMALL);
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
        let frame = foreign.checked(&raw).unwrap();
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
        let frame = foreign.checked(&p).unwrap();
        assert!(!frame.keyframe);
        assert_eq!(frame.bytes, p);
        // Nothing, or only a delimiter: no picture.
        assert_eq!(foreign.checked(&[]).unwrap(), Frame::default());
        assert_eq!(
            foreign.checked(&[0, 0, 1, 0x09, 0xf0]).unwrap(),
            Frame::default()
        );
    }

    #[test]
    fn sets_said_once_go_in_front_of_every_keyframe() {
        let mut foreign = Foreign::new(SMALL);
        let sets = [their_sps(&SMALL, 0, None, 1), their_pps(0, 0, "")].concat();
        foreign.learn(&sets).unwrap();
        for _ in 0..2 {
            let frame = foreign.checked(&their_slice(true, 7, 0, 0, None)).unwrap();
            assert!(frame.keyframe);
            let kinds: Vec<u8> = nal::units(&frame.bytes).map(nal::unit_type).collect();
            assert_eq!(kinds, [NAL_SPS, NAL_PPS, NAL_IDR]);
        }
        // Too much to be parameter sets.
        assert!(foreign.learn(&vec![0; MAX_SETS_BYTES + 1]).is_err());
        // A picture set of no sequence set.
        assert!(Foreign::new(SMALL).learn(&their_pps(0, 0, "")).is_err());
    }

    #[test]
    fn what_is_not_constrained_baseline_is_refused() {
        let idr = their_slice(true, 7, 0, 0, None);
        let with = |sps: Vec<u8>, pps: Vec<u8>| {
            Foreign::new(SMALL).checked(&[sps, pps, idr.clone()].concat())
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
            let mut foreign = started(None);
            foreign.checked(&raw).err().unwrap_or_default()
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
        let mut fresh = Foreign::new(SMALL);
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
        let mut foreign = started(Some(4));
        // Counting up and around (the bits hold 0..16).
        for lsb in [2, 4, 8, 12, 14, 0, 2, 6, 10, 14, 2] {
            foreign.checked(&at(lsb, true)).unwrap();
        }
        // A picture that would be shown before the last.
        assert!(foreign.checked(&at(0, true)).is_err());
        let mut foreign = started(Some(4));
        foreign.checked(&at(6, true)).unwrap();
        assert!(foreign.checked(&at(6, true)).is_err());
        // One that is not kept counts for the order, not for the count.
        let mut foreign = started(Some(4));
        foreign.checked(&at(4, false)).unwrap();
        foreign.checked(&at(6, true)).unwrap();
        assert!(foreign.checked(&at(5, false)).is_err());
        // A keyframe starts the count again.
        let mut foreign = started(Some(4));
        foreign.checked(&at(8, true)).unwrap();
        let idr = their_slice(true, 7, 0, 0, Some((0, 4)));
        foreign.checked(&idr).unwrap();
        foreign.checked(&at(2, true)).unwrap();
    }

    #[test]
    fn what_openh264_writes_comes_out_as_our_stream() {
        // 322×182, coded at whole macroblocks as Media Foundation is
        // handed it.
        let mut encoder = crate::Encoder::new(336, 192, 30.0, 1_000_000).unwrap();
        let mut decoder = crate::Decoder::new().unwrap();
        let mut foreign = Foreign::new(SMALL);
        for step in 0..12u32 {
            let mut data = vec![128u8; 336 * 192 * 3 / 2];
            for (i, px) in data[..336 * 192].iter_mut().enumerate() {
                *px = ((i as u32 % 336 + step * 5) % 200) as u8 + 16;
            }
            let frame = I420 {
                width: 336,
                height: 192,
                data,
            };
            let raw = encoder.encode_i420(&frame, step == 6).unwrap();
            let out = foreign.checked(&raw).unwrap();
            // It adds one of its own where most of the picture changed.
            assert_eq!(out.keyframe, crate::is_keyframe(&raw), "picture {step}");
            assert!(out.keyframe || (step != 0 && step != 6), "picture {step}");
            let picture = decoder.decode(&out.bytes).unwrap().unwrap();
            assert_eq!((picture.width, picture.height), (322, 182));
        }
    }

    #[test]
    fn nothing_it_is_handed_makes_it_panic() {
        let sets = [their_sps(&SMALL, 0, Some(5), 1), their_pps(0, 0, "")].concat();
        let idr = their_slice(true, 7, 0, 0, Some((0, 5)));
        let whole = [&sets[..], &idr[..]].concat();
        for cut in 0..whole.len() {
            let _ = Foreign::new(SMALL).checked(&whole[..cut]);
            let _ = Foreign::new(SMALL).learn(&whole[..cut]);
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
            let mut foreign = Foreign::new(SMALL);
            let _ = foreign.learn(&bytes);
            let _ = foreign.checked(&bytes);
            let _ = foreign.checked(&bytes);
        }
    }
}
