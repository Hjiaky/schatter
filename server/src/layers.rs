//! One picture in several sizes (feature `simulcast`): which of them a
//! viewer is sent, and what has to be done to the packets so that a change
//! of size looks to the receiver like one stream that goes on.
//!
//! Everything read out of a packet here was put there by a client. It is
//! looked at and never trusted: whatever the bytes are, the worst they do is
//! that a change of size happens at the wrong packet, in the picture of the
//! one who sent them.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use str0m::format::Codec;

use crate::proto::Video;

/// A size a picture is sent in: the low, the middle and the high one. What
/// they measure is the sender's to say; each is smaller than the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
pub enum Layer {
    #[serde(rename = "l")]
    Low,
    #[serde(rename = "m")]
    Mid,
    #[serde(rename = "h")]
    High,
}

impl Layer {
    pub const ALL: [Layer; 3] = [Layer::Low, Layer::Mid, Layer::High];

    /// What it is called in a session description and in frames.
    pub fn name(self) -> &'static str {
        match self {
            Layer::Low => "l",
            Layer::Mid => "m",
            Layer::High => "h",
        }
    }

    pub fn named(name: &str) -> Option<Layer> {
        Self::ALL.into_iter().find(|l| l.name() == name)
    }

    pub fn index(self) -> usize {
        self as usize
    }

    /// The share of what is passed on of a whole video that this layer may
    /// take. Together they are held to the whole of it all the same.
    pub fn share(self) -> f64 {
        match self {
            Layer::Low => 0.25,
            Layer::Mid => 0.5,
            Layer::High => 1.0,
        }
    }
}

/// Bytes a second every layer may take, however little the server passes on
/// of a video: below that no picture is worth sending.
pub const LEAST_RATE: f64 = 64_000.0;

/// Some of the layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(try_from = "Vec<Layer>")]
pub struct Layers(u8);

impl Layers {
    pub const HIGH: Layers = Layers(1 << Layer::High as u8);

    pub fn has(self, layer: Layer) -> bool {
        self.0 & (1 << layer as u8) != 0
    }

    pub fn with(self, layer: Layer) -> Self {
        Layers(self.0 | 1 << layer as u8)
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// From the lowest to the highest.
    pub fn iter(self) -> impl Iterator<Item = Layer> {
        Layer::ALL.into_iter().filter(move |l| self.has(*l))
    }

    pub fn list(self) -> Vec<Layer> {
        self.iter().collect()
    }

    /// Which of these someone gets who asks for `want`: that one, or the
    /// next larger, or where there is none the next smaller.
    pub fn nearest(self, want: Layer) -> Option<Layer> {
        let larger = self.iter().find(|l| *l >= want);
        larger.or_else(|| self.iter().filter(|l| *l < want).last())
    }
}

/// What a client says it can send: at most the three there are, each once,
/// and the high one among them, which is what everyone gets who asks for
/// nothing else.
impl TryFrom<Vec<Layer>> for Layers {
    type Error = &'static str;

    fn try_from(list: Vec<Layer>) -> Result<Self, Self::Error> {
        let mut layers = Layers::default();
        for layer in list {
            if layers.has(layer) {
                return Err("a layer twice");
            }
            layers = layers.with(layer);
        }
        if !layers.has(Layer::High) {
            return Err("no high layer");
        }
        Ok(layers)
    }
}

/// The layers a video of this kind can have. A screen has two: a third
/// would cost its sharer more than it gives anyone, since text needs the
/// high one.
pub fn possible(video: Video) -> Layers {
    match video {
        Video::Screen => Layers::HIGH.with(Layer::Low),
        Video::Camera => Layers::HIGH.with(Layer::Low).with(Layer::Mid),
    }
}

/// A layer counts as arriving until another of the same video has gone on
/// without it for this long: all of them are of one picture, so where one
/// goes on and another does not, the sender has left that one out (its line
/// carries no more, or it was told to).
pub const MISSED_AFTER: Duration = Duration::from_secs(2);

/// Of a time in which nothing came of any layer (a line that was gone for a
/// moment, a screen that stands still), this much counts at most. Else the
/// first packet after it, which is of the small layer as often as not, would
/// say of the others that they are missing, and move everyone who looks at
/// the large one.
const SILENCE_COUNTS: Duration = Duration::from_millis(500);

/// How long someone who has not been sent anything yet waits for the layer
/// they want before a smaller one will do.
pub const WAIT_FOR_WANTED: Duration = Duration::from_secs(3);

/// And before a larger one will: that lacks nothing they wanted but the
/// room it takes, and is better than no picture. About what a sender needs
/// to begin with a layer it was only now asked for.
pub const WAIT_FOR_SMALLER: Duration = Duration::from_millis(700);

/// A viewer is moved to another layer this often at most.
pub const MOVE_EVERY: Duration = Duration::from_secs(1);

/// A layer nobody looks at any more is asked for this much longer: tiles
/// change their size and come back, and each change of what is encoded
/// costs everyone who watches a whole picture.
pub const LINGER: Duration = Duration::from_secs(10);

/// Which layers of a video come.
#[derive(Debug, Clone, Copy, Default)]
pub struct Heard {
    /// When something last came, of whichever layer.
    last: Option<Instant>,
    /// For how long the others have gone on without each; `None` before its
    /// first packet.
    without: [Option<Duration>; 3],
}

impl Heard {
    pub fn hear(&mut self, layer: Layer, now: Instant) {
        let passed = self
            .last
            .map_or(Duration::ZERO, |last| now.saturating_duration_since(last))
            .min(SILENCE_COUNTS);
        for without in self.without.iter_mut().flatten() {
            *without = without.saturating_add(passed);
        }
        self.without[layer.index()] = Some(Duration::ZERO);
        self.last = Some(now);
    }

    /// Those that arrive now ([`MISSED_AFTER`]).
    pub fn arriving(&self) -> Layers {
        let here = |without: &Duration| *without <= MISSED_AFTER;
        Layer::ALL
            .into_iter()
            .filter(|l| self.without[l.index()].as_ref().is_some_and(here))
            .fold(Layers::default(), Layers::with)
    }
}

/// Whether a packet is where a decoder can begin: the first one of a whole
/// picture. Decided by the payload's header alone.
pub fn begins_whole_picture(codec: Codec, payload: &[u8]) -> bool {
    match codec {
        Codec::Vp8 => vp8_begins(payload),
        Codec::H264 => h264_begins(payload),
        _ => false,
    }
}

/// RFC 7741: the first packet of the first partition (S set, partition 0)
/// of a frame whose own header says that it needs no other (its lowest bit
/// is clear).
fn vp8_begins(payload: &[u8]) -> bool {
    let Some(first) = payload.first() else {
        return false;
    };
    let starts = first & 0x10 != 0 && first & 0x07 == 0;
    starts
        && Vp8Header::read(payload)
            .and_then(|h| payload.get(h.len))
            .is_some_and(|frame| frame & 1 == 0)
}

/// RFC 6184: a packet that carries a sequence parameter set, on its own or
/// among others (STAP-A). Whole pictures come with theirs in front, and a
/// decoder that is new to a stream needs it.
fn h264_begins(payload: &[u8]) -> bool {
    const SPS: u8 = 7;
    const STAP_A: u8 = 24;
    match payload.first().map(|b| b & 0x1f) {
        Some(SPS) => true,
        Some(STAP_A) => {
            let mut rest = payload.get(1..).unwrap_or(&[]);
            while let [a, b, unit @ ..] = rest {
                let len = usize::from(u16::from_be_bytes([*a, *b]));
                if len > 0 && unit.first().is_some_and(|b| b & 0x1f == SPS) {
                    return true;
                }
                rest = unit.get(len..).unwrap_or(&[]);
            }
            false
        }
        _ => false,
    }
}

/// Where the counts of a VP8 packet lie (RFC 7741, 4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Vp8Header {
    /// The picture's number, and whether it has 15 bits (else 7).
    picture: Option<(usize, bool)>,
    tl0: Option<usize>,
    /// Bytes of the header; the picture follows.
    len: usize,
}

impl Vp8Header {
    fn read(payload: &[u8]) -> Option<Self> {
        let mut header = Self {
            picture: None,
            tl0: None,
            len: 1,
        };
        if payload.first()? & 0x80 == 0 {
            return Some(header);
        }
        let has = *payload.get(1)?;
        header.len = 2;
        if has & 0x80 != 0 {
            let long = payload.get(header.len)? & 0x80 != 0;
            header.picture = Some((header.len, long));
            header.len += if long { 2 } else { 1 };
        }
        if has & 0x40 != 0 {
            header.tl0 = Some(header.len);
            header.len += 1;
        }
        if has & 0x30 != 0 {
            header.len += 1;
        }
        // All of it is there, or the packet is none.
        (payload.len() >= header.len).then_some(header)
    }
}

/// The counts inside VP8 packets, for one receiver. Each layer counts its
/// pictures (15 bits) and its base pictures (8 bits) from a start of its
/// own, and a decoder that sees them jump waits for pictures that never
/// were. So after a change of layer they go on from where they were.
///
/// A sender may count its pictures in 7 bits, which start over twenty times
/// a minute. Once such a count is moved it goes out in 15, one byte longer:
/// in 7 it could go on from where the last layer's ended only by chance.
#[derive(Debug, Clone, Copy, Default)]
pub struct Vp8Counts {
    /// The newest that came, in 15 bits also where it came in 7.
    picture_in: Option<u16>,
    picture_shift: u16,
    tl0_shift: u8,
    /// The newest of each that went out.
    picture_last: Option<u16>,
    tl0_last: Option<u8>,
    /// The next packet is the first of another layer.
    moved: bool,
    /// There was a change of layer.
    carried: bool,
}

const PICTURE_MASK: u16 = 0x7fff;

impl Vp8Counts {
    /// What comes next is another layer, from a whole picture on.
    pub fn move_on(&mut self) {
        self.moved = true;
    }

    /// The packet as it goes out, where that is not as it came. Nothing in
    /// it but the counts is changed, and its length by the one byte that a
    /// count of 7 bits grows by.
    pub fn rewrite(&mut self, payload: &[u8]) -> Option<Vec<u8>> {
        let header = Vp8Header::read(payload)?;
        let picture = header.picture.and_then(|(at, long)| {
            let high = u16::from(*payload.get(at)? & 0x7f);
            if long {
                return Some(high << 8 | u16::from(*payload.get(at + 1)?));
            }
            // The number with these last 7 bits that is nearest to the last.
            let near = self.picture_in.filter(|_| !self.moved).unwrap_or(high);
            let ahead = high.wrapping_sub(near) & 0x7f;
            let back = if ahead < 1 << 6 { 0 } else { 1 << 7 };
            Some(near.wrapping_add(ahead).wrapping_sub(back) & PICTURE_MASK)
        });
        let tl0 = header.tl0.and_then(|at| payload.get(at).copied());
        // The newest as a receiver counts: packets may come out of order.
        let newer = |n: u16, last: u16| n.wrapping_sub(last) & PICTURE_MASK < 1 << 14;
        if let Some(n) = picture
            && (self.moved || self.picture_in.is_none_or(|last| newer(n, last)))
        {
            self.picture_in = Some(n);
        }
        if std::mem::take(&mut self.moved) {
            self.carried = true;
            if let (Some(now), Some(last)) = (picture, self.picture_last) {
                self.picture_shift = last.wrapping_add(1).wrapping_sub(now) & PICTURE_MASK;
            }
            if let (Some(now), Some(last)) = (tl0, self.tl0_last) {
                self.tl0_shift = last.wrapping_add(1).wrapping_sub(now);
            }
        }
        let picture = picture.map(|n| n.wrapping_add(self.picture_shift) & PICTURE_MASK);
        let tl0 = tl0.map(|n| n.wrapping_add(self.tl0_shift));
        if let Some(n) = picture
            && self.picture_last.is_none_or(|last| newer(n, last))
        {
            self.picture_last = Some(n);
        }
        if let Some(n) = tl0
            && self
                .tl0_last
                .is_none_or(|last| n.wrapping_sub(last) < 1 << 7)
        {
            self.tl0_last = Some(n);
        }
        let short = header.picture.is_some_and(|(_, long)| !long);
        let as_it_came = self.picture_shift == 0 && self.tl0_shift == 0;
        if !self.carried || (as_it_came && !short) {
            return None;
        }
        let mut out = payload.to_vec();
        // What stands behind the picture's number first, which may grow.
        if let (Some(at), Some(n)) = (header.tl0, tl0) {
            *out.get_mut(at)? = n;
        }
        if let (Some((at, long)), Some(n)) = (header.picture, picture) {
            let [high, low] = n.to_be_bytes();
            *out.get_mut(at)? = high | 0x80;
            if long {
                *out.get_mut(at + 1)? = low;
            } else {
                out.insert(at + 1, low);
            }
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A VP8 packet with a 15 bit picture number, a base count and a
    /// temporal layer, as Chrome sends them.
    fn vp8(first: bool, whole: bool, picture: u16, tl0: u8) -> Vec<u8> {
        let [high, low] = picture.to_be_bytes();
        let start = if first { 0x90 } else { 0x80 };
        vec![
            start,
            0xe0,
            high | 0x80,
            low,
            tl0,
            0x20,
            u8::from(!whole),
            9,
            9,
        ]
    }

    fn counts(payload: &[u8]) -> (u16, u8) {
        let high = u16::from(payload[2] & 0x7f);
        (high << 8 | u16::from(payload[3]), payload[4])
    }

    #[test]
    fn what_a_client_can_send_is_named_once_each_and_has_the_high_one() {
        let read = |json: &str| serde_json::from_str::<Layers>(json).ok();
        assert_eq!(read(r#"["l","m","h"]"#), Some(possible(Video::Camera)));
        assert_eq!(read(r#"["h","l"]"#), Some(possible(Video::Screen)));
        assert_eq!(read(r#"["h"]"#), Some(Layers::HIGH));
        for bad in [
            r"[]",
            r#"["l"]"#,
            r#"["h","h"]"#,
            r#"["h","x"]"#,
            r#""h""#,
            "1",
            r#"[1]"#,
        ] {
            assert_eq!(read(bad), None, "{bad}");
        }
    }

    #[test]
    fn who_cannot_have_what_they_ask_for_gets_the_next() {
        let of = |list: &[Layer]| list.iter().fold(Layers::default(), |all, l| all.with(*l));
        use Layer::*;
        assert_eq!(of(&[Low, High]).nearest(Mid), Some(High));
        assert_eq!(of(&[Low, Mid]).nearest(High), Some(Mid));
        assert_eq!(of(&[High]).nearest(Low), Some(High));
        assert_eq!(of(&[Low]).nearest(High), Some(Low));
        assert_eq!(of(&[]).nearest(High), None);
    }

    #[test]
    fn a_layer_that_stops_while_another_goes_on_is_not_arriving() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut heard = Heard::default();
        assert!(heard.arriving().is_empty());
        let both = [Layer::Low, Layer::High];
        heard.hear(Layer::Low, at(0));
        heard.hear(Layer::High, at(0));
        assert_eq!(heard.arriving().list(), both);
        // One goes on and the other does not.
        let goes_on = |heard: &mut Heard, layer, from: u64, to: u64| {
            (from..=to)
                .step_by(100)
                .for_each(|ms| heard.hear(layer, at(ms)));
        };
        goes_on(&mut heard, Layer::Low, 100, 2_000);
        assert_eq!(heard.arriving().list(), both);
        goes_on(&mut heard, Layer::Low, 2_100, 2_100);
        assert_eq!(heard.arriving().list(), [Layer::Low]);
        // Neither comes, for however long: that says nothing of either,
        // whichever is the first to come again.
        goes_on(&mut heard, Layer::Low, 60_000, 60_100);
        assert_eq!(heard.arriving().list(), [Layer::Low], "still not there");
        heard.hear(Layer::High, at(60_200));
        assert_eq!(heard.arriving().list(), both);
        for (first, then) in [(Layer::Low, Layer::High), (Layer::High, Layer::Low)] {
            let mut heard = heard;
            heard.hear(first, at(3_600_000));
            assert_eq!(heard.arriving().list(), both, "{first:?} first");
            heard.hear(then, at(3_600_300));
            assert_eq!(heard.arriving().list(), both);
        }
        // One that comes only now and then goes on all the same.
        goes_on(&mut heard, Layer::Low, 70_000, 70_000);
        for n in 1..=4 {
            assert_eq!(heard.arriving().list(), both, "{n}");
            heard.hear(Layer::Low, at(70_000 + n * 10_000));
        }
        assert_eq!(heard.arriving().list(), [Layer::Low]);
    }

    #[test]
    fn a_whole_picture_is_told_by_its_first_packet() {
        let begins = |p: &[u8]| begins_whole_picture(Codec::Vp8, p);
        assert!(begins(&vp8(true, true, 1, 1)));
        assert!(!begins(&vp8(true, false, 1, 1)), "needs others");
        assert!(!begins(&vp8(false, true, 1, 1)), "not its first packet");
        // The shortest header there is.
        assert!(begins(&[0x10, 0x00]));
        assert!(!begins(&[0x10, 0x01]));
        // A later partition.
        assert!(!begins(&[0x11, 0x00]));

        let begins = |p: &[u8]| begins_whole_picture(Codec::H264, p);
        assert!(begins(&[0x67, 0x42]));
        // Chrome puts both parameter sets and the start of the picture into
        // one packet; others put an access unit delimiter first.
        assert!(begins(&[0x78, 0, 2, 0x67, 0x42, 0, 1, 0x68]));
        assert!(begins(&[0x78, 0, 1, 0x09, 0, 2, 0x67, 0x42]));
        assert!(!begins(&[0x78, 0, 1, 0x68, 0, 1, 0x65]));
        assert!(!begins(&[0x61, 0x67]));
        assert!(!begins(&[0x7c, 0x85, 0x67]), "a piece of a picture");
        assert!(!begins_whole_picture(Codec::Opus, &[0x67]));
    }

    #[test]
    fn the_counts_go_on_over_a_change_of_layer() {
        let mut out = Vp8Counts::default();
        // As it comes while there was no change.
        assert_eq!(out.rewrite(&vp8(true, true, 100, 7)), None);
        assert_eq!(out.rewrite(&vp8(true, false, 101, 8)), None);
        // One that comes late is not the newest.
        assert_eq!(out.rewrite(&vp8(true, false, 100, 7)), None);
        out.move_on();
        let sent = out.rewrite(&vp8(true, true, 32_000, 200)).unwrap();
        assert_eq!(counts(&sent), (102, 9));
        assert_eq!(sent[5..], vp8(true, true, 0, 0)[5..], "nothing else");
        // Loss stays visible as a gap.
        let sent = out.rewrite(&vp8(true, false, 32_003, 201)).unwrap();
        assert_eq!(counts(&sent), (105, 10));
        // Over the end of both counts, as they come and as they go.
        let sent = out.rewrite(&vp8(true, false, 32_767, 255)).unwrap();
        assert_eq!(counts(&sent), (869, 64));
        let sent = out.rewrite(&vp8(true, false, 0, 0)).unwrap();
        assert_eq!(counts(&sent), (870, 65));
        out.move_on();
        let sent = out.rewrite(&vp8(true, true, 5, 5)).unwrap();
        assert_eq!(counts(&sent), (871, 66));
        // Back to a layer that would need no shift by chance.
        let mut out = Vp8Counts::default();
        out.rewrite(&vp8(true, true, 4, 4));
        out.move_on();
        assert_eq!(out.rewrite(&vp8(true, true, 5, 5)), None);
    }

    #[test]
    fn a_short_count_goes_on_from_a_long_one() {
        // In 7 bits, with a base count behind it.
        let short = |n: u16, tl0: u8| vec![0x90, 0xc0, (n & 0x7f) as u8, tl0, 0x00];
        let mut out = Vp8Counts::default();
        assert_eq!(out.rewrite(&short(126, 1)), None, "as it comes");
        assert_eq!(out.rewrite(&short(127, 2)), None);
        assert_eq!(out.rewrite(&short(128, 3)), None);
        assert_eq!(out.rewrite(&vp8(true, true, 5_000, 4)), None);
        out.move_on();
        // Over the end of its 7 bits, twice, and with one that comes late.
        for n in 0..300 {
            for n in [n, n.max(1) - 1] {
                let sent = out.rewrite(&short(100 + n, 9)).unwrap();
                assert_eq!(sent.len(), 6);
                let [high, low] = (5_001 + n).to_be_bytes();
                assert_eq!(sent[..], [0x90, 0xc0, high | 0x80, low, 5, 0x00], "{n}");
            }
        }
        // One that turns to 15 bits where 7 are used up goes on.
        let mut out = Vp8Counts::default();
        assert_eq!(out.rewrite(&vp8(true, true, 40, 1)), None);
        out.move_on();
        out.rewrite(&short(126, 1)).unwrap();
        out.rewrite(&short(127, 1)).unwrap();
        let sent = out.rewrite(&vp8(true, false, 128, 1)).unwrap();
        assert_eq!(counts(&sent).0, 43);
    }

    /// Whatever is in a packet, it is read without a fault, and what goes
    /// out is as long as what came, or one byte longer.
    #[test]
    fn no_packet_breaks_what_reads_it() {
        let mut seed = 7u64;
        let mut next = move |n: usize| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((seed >> 33) as usize) % n.max(1)
        };
        let mut out = Vp8Counts::default();
        let good = [
            vp8(true, true, 32_767, 255),
            vec![0x78, 0, 2, 0x67, 0x42, 0, 1, 0x68],
            vec![0x7c, 0x85, 0x67],
        ];
        for round in 0..20_000 {
            let mut packet = good[next(good.len())].clone();
            for _ in 0..next(4) {
                let at = next(packet.len());
                packet[at] = next(256) as u8;
            }
            packet.truncate(next(packet.len() + 1));
            for codec in [Codec::Vp8, Codec::H264] {
                begins_whole_picture(codec, &packet);
            }
            if round % 3 == 0 {
                out.move_on();
            }
            if let Some(sent) = out.rewrite(&packet) {
                assert!((packet.len()..=packet.len() + 1).contains(&sent.len()));
            }
        }
    }
}
