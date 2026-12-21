//! Just enough about uploaded files to accept them: which of the allowed
//! formats a picture or a sound is, and how large a picture claims to be.
//!
//! Nothing is decoded here. Every member's browser decodes an avatar, so a
//! small file that unpacks into a huge picture must not get in.

/// Media type of a sound file a browser can play; `None` for anything else.
pub fn audio(data: &[u8]) -> Option<&'static str> {
    match data {
        [b'O', b'g', b'g', b'S', ..] => Some("audio/ogg"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'A',
            b'V',
            b'E',
            ..,
        ] => Some("audio/wav"),
        [b'f', b'L', b'a', b'C', ..] => Some("audio/flac"),
        [0x1a, 0x45, 0xdf, 0xa3, ..] => Some("audio/webm"),
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => Some("audio/mp4"),
        // MP3: an ID3 tag, or a frame straight away (eleven set bits).
        [b'I', b'D', b'3', ..] => Some("audio/mpeg"),
        [0xff, second, ..] if second & 0xe0 == 0xe0 => Some("audio/mpeg"),
        _ => None,
    }
}

/// The most frames one packet of an MP4 sound may claim. A decoder makes
/// room for a whole packet before it reads one: symphonia, in the native
/// client, takes an `lpcm` entry's frames per packet as given, and 2^32 - 1
/// of them is 64 GiB, which ends the program. No honest file comes near
/// this (FLAC blocks are at most 65 535 frames, AAC packets 1024 or 2048);
/// 2^18 frames of 26 channels of 64-bit samples is 52 MiB.
pub const MAX_FRAMES_PER_PACKET: u32 = 1 << 18;

/// Whether an MP4 (or M4A) sound may be handed to the clients: its boxes
/// fit inside each other and the file, and no sample entry of a track asks
/// a decoder for more than [`MAX_FRAMES_PER_PACKET`] frames at once. A
/// file whose boxes do not fit is not one any client could play either.
pub fn mp4_sound_fits(data: &[u8]) -> bool {
    mp4_sound_check(data).is_some()
}

/// Whether a WAV sound may be handed to the clients: every chunk before
/// the samples is inside the file, and every tag of a `LIST` chunk inside
/// that chunk. A reader makes room for a tag by the length it states
/// before it reads it (symphonia, in the native client: four gigabytes
/// for a file of a hundred bytes, R2-18-1). The samples themselves may be
/// cut short; what comes after them no reader looks at before it plays.
pub fn wav_sound_fits(data: &[u8]) -> bool {
    wav_sound_check(data).is_some()
}

/// A chunk at `at`: its name, its body, and where the next one starts.
fn riff_chunk(data: &[u8], at: usize) -> Option<(&[u8], &[u8], usize)> {
    let head = data.get(at..at.checked_add(8)?)?;
    let size = u32::from_le_bytes(head.get(4..8)?.try_into().ok()?) as usize;
    let body = at.checked_add(8)?;
    let end = body.checked_add(size)?;
    // Chunks start on even bytes.
    Some((
        head.get(..4)?,
        data.get(body..end)?,
        end.checked_add(size & 1)?,
    ))
}

fn wav_sound_check(data: &[u8]) -> Option<()> {
    let mut at = 12;
    // As many chunks as fit in the file, which is an end.
    while at < data.len() {
        if data.get(at..at.checked_add(4)?)? == b"data" {
            return Some(());
        }
        let (id, body, next) = riff_chunk(data, at)?;
        if id == b"LIST" {
            // What kind of list, then its tags.
            let mut inner = 4;
            body.get(..inner)?;
            while inner < body.len() {
                inner = riff_chunk(body, inner)?.2;
            }
        }
        at = next;
    }
    // No samples: not a sound.
    None
}

/// The elements of a WebM (Matroska) file that hold other elements, as
/// symphonia's reader knows them: that reader is what this check stands
/// before.
const EBML_MASTERS: [u32; 30] = [
    0x1a45_dfa3,
    0x1853_8067,
    0x114d_9b74,
    0x4dbb,
    0x1549_a966,
    0x1f43_b675,
    0xa0,
    0x75a1,
    0xa6,
    0x1654_ae6b,
    0xae,
    0xe0,
    0xe1,
    0x6d80,
    0x6240,
    0x5035,
    0x47e7,
    0x55b0,
    0x55d0,
    0x1c53_bb6b,
    0xbb,
    0xb7,
    0x1043_a770,
    0x45b9,
    0xb6,
    0x80,
    0x1254_c367,
    0x7373,
    0x63c0,
    0x67c8,
];
const EBML_SEGMENT: u32 = 0x1853_8067;
const EBML_CLUSTER: u32 = 0x1f43_b675;
/// What stands next to a cluster in a segment: where one of these starts, a
/// cluster that states no length is over. (Clusters, the index of
/// positions, the list of tracks, cues, chapters, tags, attachments and what
/// is said about the segment.)
const EBML_BESIDE_CLUSTERS: [u32; 8] = [
    EBML_CLUSTER,
    0x114d_9b74,
    0x1654_ae6b,
    0x1c53_bb6b,
    0x1043_a770,
    0x1254_c367,
    0x1941_a469,
    0x1549_a966,
];
const EBML_SEEK_POSITION: u32 = 0x53ac;
/// Elements looked at in one sound. A sound is at most 256 kB; one a
/// second of Opus has a few thousand.
const MAX_EBML_ELEMENTS: usize = 1 << 16;

/// Whether a WebM sound may be handed to the clients: the whole file is
/// elements that fit, each inside the one it is in, with a stated length
/// (only the segment and its clusters may leave theirs open, as a
/// recording does), and what its index of positions points at is the
/// start of one of them. A reader makes room for an element by the length
/// it states before it reads it (symphonia, in the native client: a file
/// of 4 kB that claims a terabyte ends the program, R2-18-1), and it
/// follows the index. A file that is not such a tree is not one a browser
/// plays either.
pub fn webm_sound_fits(data: &[u8]) -> bool {
    let mut walk = EbmlWalk {
        data,
        starts: Vec::new(),
        seeks: Vec::new(),
        segment: None,
    };
    walk.elements(0, data.len(), 0, false).is_some()
        && walk.segment.is_some_and(|segment| {
            walk.seeks.iter().all(|to| {
                usize::try_from(*to)
                    .ok()
                    .and_then(|to| to.checked_add(segment))
                    .is_some_and(|at| walk.starts.binary_search(&at).is_ok())
            })
        })
}

struct EbmlWalk<'a> {
    data: &'a [u8],
    /// Where each element starts, in rising order.
    starts: Vec<usize>,
    /// The positions the file's index names, counted from where the
    /// segment's elements start.
    seeks: Vec<u64>,
    segment: Option<usize>,
}

impl EbmlWalk<'_> {
    /// A number of one to `most` bytes at `at`, its length said by the
    /// zero bits it starts with. `keep`: whether those bits and the one
    /// after them are part of it (an id) or not (a length).
    fn vint(&self, at: usize, most: usize, keep: bool) -> Option<(u64, usize)> {
        let first = *self.data.get(at)?;
        let more = first.leading_zeros() as usize;
        if more >= most {
            return None;
        }
        let mask = match keep {
            true => 0xff,
            // Eight bytes: none of the first is part of the number.
            false => 0xffu8.checked_shr(more as u32 + 1).unwrap_or(0),
        };
        let mut value = u64::from(first & mask);
        for byte in self.data.get(at + 1..at + 1 + more)? {
            value = value << 8 | u64::from(*byte);
        }
        Some((value, more + 1))
    }

    /// Walks the elements from `at` to `end`, which have to fill it, and
    /// returns where they ended: at `end`, or before it where they are in a
    /// cluster of no stated length (`in_open_cluster`) and what follows is
    /// not part of it.
    fn elements(
        &mut self,
        mut at: usize,
        end: usize,
        depth: usize,
        in_open_cluster: bool,
    ) -> Option<usize> {
        if depth > 8 {
            return None;
        }
        while at < end {
            if self.starts.len() >= MAX_EBML_ELEMENTS {
                return None;
            }
            let (id, n) = self.vint(at, 4, true)?;
            let id = id as u32;
            if in_open_cluster && EBML_BESIDE_CLUSTERS.contains(&id) {
                return Some(at);
            }
            self.starts.push(at);
            let (size, m) = self.vint(at + n, 8, false)?;
            let body = at + n + m;
            let open = size == (1u64 << (7 * m)) - 1;
            let master = EBML_MASTERS.contains(&id);
            let body_end = if open {
                // Only what a recording leaves open: to the end of what it
                // is in, a cluster also to where the next one starts.
                if id != EBML_SEGMENT && id != EBML_CLUSTER {
                    return None;
                }
                end
            } else {
                body.checked_add(usize::try_from(size).ok()?)
                    .filter(|e| *e <= end)?
            };
            if id == EBML_SEGMENT && self.segment.is_none() {
                self.segment = Some(body);
            }
            if master {
                let in_open_cluster = open && id == EBML_CLUSTER;
                at = self.elements(body, body_end, depth + 1, in_open_cluster)?;
                continue;
            }
            if id == EBML_SEEK_POSITION {
                let bytes = self.data.get(body..body_end).filter(|b| b.len() <= 8)?;
                self.seeks
                    .push(bytes.iter().fold(0, |n, b| n << 8 | u64::from(*b)));
            }
            at = body_end;
        }
        (at == end).then_some(at)
    }
}

fn mp4_sound_check(data: &[u8]) -> Option<()> {
    for (kind, moov) in mp4_boxes(data)? {
        if &kind != b"moov" {
            continue;
        }
        // Every track, every way down to its sample descriptions.
        let mut level = vec![moov];
        for step in [b"trak", b"mdia", b"minf", b"stbl", b"stsd"] {
            let mut next = Vec::new();
            for body in level {
                for (kind, child) in mp4_boxes(body)? {
                    if &kind == step {
                        next.push(child);
                    }
                }
            }
            level = next;
        }
        for stsd in level {
            // Version and flags, the number of entries, then the entries.
            for (_, entry) in mp4_boxes(stsd.get(8..)?)? {
                // An audio sample entry: six reserved bytes, the data
                // reference, then its version. Version 2 (QuickTime) says
                // how many frames a packet holds, 60 bytes in.
                let version = entry
                    .get(8..10)
                    .and_then(|v| v.try_into().ok())
                    .map(u16::from_be_bytes);
                if version == Some(2) {
                    let frames = be32(entry, 60)?;
                    if frames > MAX_FRAMES_PER_PACKET {
                        return None;
                    }
                }
            }
        }
    }
    Some(())
}

/// The boxes `data` is made of, as (kind, contents); `None` if one does
/// not fit in what is left.
fn mp4_boxes(data: &[u8]) -> Option<Vec<([u8; 4], &[u8])>> {
    let mut out = Vec::new();
    let mut rest = data;
    while !rest.is_empty() {
        let size = be32(rest, 0)?;
        let kind: [u8; 4] = rest.get(4..8)?.try_into().ok()?;
        let (head, size) = match size {
            // Up to the end of what holds it.
            0 => (8, rest.len()),
            // A 64-bit size follows the kind.
            1 => {
                let large = u64::from_be_bytes(rest.get(8..16)?.try_into().ok()?);
                (16, usize::try_from(large).ok()?)
            }
            n => (8, usize::try_from(n).ok()?),
        };
        if size < head {
            return None;
        }
        out.push((kind, rest.get(head..size)?));
        rest = rest.get(size..)?;
    }
    Some(out)
}

/// Media type, width and height of a PNG, JPEG or GIF; `None` for anything else.
pub fn probe(data: &[u8]) -> Option<(&'static str, u32, u32)> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        // The IHDR chunk comes first: length, "IHDR", width, height.
        if data.get(12..16)? != b"IHDR" {
            return None;
        }
        return Some(("image/png", be32(data, 16)?, be32(data, 20)?));
    }
    if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        let w = u16::from_le_bytes(data.get(6..8)?.try_into().ok()?);
        let h = u16::from_le_bytes(data.get(8..10)?.try_into().ok()?);
        // The header says how large the screen is; each picture in the
        // file says for itself how large it is and where it lies.
        if !gif_within(data, w, h) {
            return None;
        }
        return Some(("image/gif", w.into(), h.into()));
    }
    if data.starts_with(&[0xff, 0xd8, 0xff]) {
        return jpeg_size(data).map(|(w, h)| ("image/jpeg", w, h));
    }
    None
}

/// Pictures one GIF may hold: each is drawn in turn by everyone who shows
/// it.
const MAX_GIF_FRAMES: usize = 1000;

/// Whether every picture in a GIF lies within the screen its header
/// declares, and there are at most [`MAX_GIF_FRAMES`] of them. A browser
/// makes room for what a picture says of itself, so a file whose header
/// names a small screen and whose first picture names a huge one would
/// unpack into the huge one. Where the data ends or stops making sense,
/// the file ends for a decoder as well, and what came before stands.
fn gif_within(data: &[u8], width: u16, height: u16) -> bool {
    // A colour table has 3 bytes for each of 2^(n+1) colours.
    let table = |flags: u8| {
        if flags & 0x80 == 0 {
            0
        } else {
            3usize << ((flags & 7) + 1)
        }
    };
    // Data comes in blocks of up to 255 bytes, each after its length; an
    // empty one ends them. `None` where the file ends first.
    let skip_blocks = |mut at: usize| loop {
        let len = usize::from(*data.get(at)?);
        at = at.saturating_add(1).saturating_add(len);
        if len == 0 {
            return Some(at);
        }
    };
    let Some(&flags) = data.get(10) else {
        return true;
    };
    let mut at = 13usize.saturating_add(table(flags));
    let mut frames = 0usize;
    loop {
        let Some(&kind) = data.get(at) else {
            return true;
        };
        let next = match kind {
            // A picture: where it lies, how large it is, its colours, the
            // size of its codes, its data.
            0x2c => {
                let Some(d) = data.get(at.saturating_add(1)..at.saturating_add(10)) else {
                    return true;
                };
                let byte = |i: usize| d.get(i).copied().unwrap_or(0);
                let word = |i: usize| u32::from(u16::from_le_bytes([byte(i), byte(i + 1)]));
                frames += 1;
                if frames > MAX_GIF_FRAMES
                    || word(0) + word(4) > u32::from(width)
                    || word(2) + word(6) > u32::from(height)
                {
                    return false;
                }
                skip_blocks(at.saturating_add(11).saturating_add(table(byte(8))))
            }
            // An extension: its kind, then data.
            0x21 => skip_blocks(at.saturating_add(2)),
            // The end, or nothing a decoder goes on from.
            _ => return true,
        };
        match next {
            Some(next) => at = next,
            None => return true,
        }
    }
}

/// Media type, width and height of a picture whose size can be read: what
/// [`probe`] reads, and WebP. `None` for anything else.
pub fn picture(data: &[u8]) -> Option<(&'static str, u32, u32)> {
    probe(data).or_else(|| webp_size(data).map(|(w, h)| ("image/webp", w, h)))
}

/// The size a WebP file states, in each of its three forms.
fn webp_size(data: &[u8]) -> Option<(u32, u32)> {
    if data.get(..4)? != b"RIFF" || data.get(8..12)? != b"WEBP" {
        return None;
    }
    let le = |at: usize, len: usize| {
        let bytes = data.get(at..at.checked_add(len)?)?;
        Some(
            bytes
                .iter()
                .rev()
                .fold(0u32, |n, b| (n << 8) | u32::from(*b)),
        )
    };
    match data.get(12..16)? {
        // Lossy: a frame header, its start code, then 14 bits a side.
        b"VP8 " => {
            if data.get(23..26)? != [0x9d, 0x01, 0x2a] {
                return None;
            }
            Some((le(26, 2)? & 0x3fff, le(28, 2)? & 0x3fff))
        }
        // Lossless: a signature byte, then 14 bits a side, each less one.
        b"VP8L" => {
            if *data.get(20)? != 0x2f {
                return None;
            }
            let bits = le(21, 4)?;
            Some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
        }
        // Extended: the canvas, 24 bits a side, each less one.
        b"VP8X" => Some((le(24, 3)? + 1, le(27, 3)? + 1)),
        _ => None,
    }
}

/// Media type of an upload from its first bytes, and whether a browser may
/// show it from our address. Anything not on the list is an opaque download.
pub fn kind(head: &[u8]) -> (&'static str, bool) {
    if let Some((mime, _, _)) = probe(head) {
        return (mime, true);
    }
    let mime = match head {
        // The size comes later than the head reaches in most JPEGs, and
        // nothing here needs it.
        [0xff, 0xd8, 0xff, ..] => "image/jpeg",
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => "image/webp",
        [
            _,
            _,
            _,
            _,
            b'f',
            b't',
            b'y',
            b'p',
            b'a',
            b'v',
            b'i',
            b'f' | b's',
            ..,
        ] => "image/avif",
        // EBML: WebM, which a video element plays with or without pictures.
        [0x1a, 0x45, 0xdf, 0xa3, ..] => "video/webm",
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => match audio(head) {
            // An iTunes sound file ("M4A ") is sound, any other brand video.
            Some(sound) if head.get(8..11) == Some(b"M4A") => sound,
            _ => "video/mp4",
        },
        _ => match audio(head) {
            Some(sound) => sound,
            None => return ("application/octet-stream", false),
        },
    };
    (mime, true)
}

/// Whether a stored media type may be shown from our address (see `kind`).
pub fn inline(mime: &str) -> bool {
    mime != "application/octet-stream"
}

fn be32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// Walks the segments up to the first frame header, which carries the size.
fn jpeg_size(data: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    loop {
        if *data.get(at)? != 0xff {
            return None;
        }
        let marker = *data.get(at + 1)?;
        match marker {
            // Padding, and markers that stand alone.
            0xff => at += 1,
            0x01 | 0xd0..=0xd8 => at += 2,
            // No marker of a JPEG. A decoder steps over these two bytes as
            // strays and reads on behind them; taken for a segment with a
            // length, they would hide the real size behind another.
            0x00 | 0x02..=0xbf => return None,
            // Start of frame (all kinds; C4, C8 and CC are other things).
            0xc0..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => {
                let h = u16::from_be_bytes(data.get(at + 5..at + 7)?.try_into().ok()?);
                let w = u16::from_be_bytes(data.get(at + 7..at + 9)?.try_into().ok()?);
                return Some((w.into(), h.into()));
            }
            // The picture data starts, or the file ends, without a frame header.
            0xda | 0xd9 => return None,
            _ => {
                let len = u16::from_be_bytes(data.get(at + 2..at + 4)?.try_into().ok()?);
                at += 2 + usize::from(len.max(2));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_GIF_FRAMES, audio, kind, picture, probe, wav_sound_fits, webm_sound_fits};

    /// A GIF of 64 by 48 pixels with three pictures, as a library writes it.
    const GIF: &str = "4749463839614000300081000000000000000000000000000021f904000a0000002c000000004000300000085a0001081c48b0a0c18308132a5cc8b0a1c38710234a9c48b1a2c58b18336adcc8b1a3c78f20438a1c49b2a4c9932853aa5cc9b2a5cb973063ca9c49b3a6cd9b3873eadcc9b3a7cf9f40830a1d4ab4a8d1a348932a5dcab469d1800021f904010a0001002c000000004000300081280000000000000000000000085a0001081c48b0a0c18308132a5cc8b0a1c38710234a9c48b1a2c58b18336adcc8b1a3c78f20438a1c49b2a4c9932853aa5cc9b2a5cb973063ca9c49b3a6cd9b3873eadcc9b3a7cf9f40830a1d4ab4a8d1a348932a5dcab469d1800021f904010a0001002c000000004000300081500000000000000000000000085a0001081c48b0a0c18308132a5cc8b0a1c38710234a9c48b1a2c58b18336adcc8b1a3c78f20438a1c49b2a4c9932853aa5cc9b2a5cb973063ca9c49b3a6cd9b3873eadcc9b3a7cf9f40830a1d4ab4a8d1a348932a5dcab469d180003b";

    /// Every picture in a GIF says for itself how large it is, and a
    /// browser makes room for it: only the header was read before.
    #[test]
    fn a_gif_is_as_large_as_its_largest_picture() {
        let gif = hex::decode(GIF).unwrap();
        assert_eq!(probe(&gif), Some(("image/gif", 64, 48)));
        // Cut off anywhere, it is what it was up to there.
        for end in 10..gif.len() {
            assert_eq!(probe(&gif[..end]), Some(("image/gif", 64, 48)), "{end}");
        }
        // The first picture starts after the header, the colours and one
        // extension: at byte 33. Its width and height follow its place.
        assert_eq!(gif[33], 0x2c);
        for (at, value) in [
            (38, [0x80, 0x3e]),
            (40, [0x80, 0x3e]),
            (34, [1, 0]),
            (36, [1, 0]),
        ] {
            let mut huge = gif.clone();
            huge[at..at + 2].copy_from_slice(&value);
            assert_eq!(probe(&huge), None, "byte {at}");
        }
        // The same in a later picture.
        let second = gif.iter().rposition(|b| *b == 0x2c).unwrap();
        let mut huge = gif.clone();
        huge[second + 5..second + 7].copy_from_slice(&[0xff, 0xff]);
        assert_eq!(probe(&huge), None);
        // And only so many of them.
        let picture = &gif[33..gif[34..].iter().position(|b| *b == 0x21).unwrap() + 34];
        let mut many = gif[..33].to_vec();
        for _ in 0..MAX_GIF_FRAMES {
            many.extend_from_slice(picture);
        }
        assert!(probe(&many).is_some());
        many.extend_from_slice(picture);
        assert_eq!(probe(&many), None);
    }

    /// The first bytes of WebP files a library wrote, in the three forms
    /// there are.
    #[test]
    fn a_webp_states_its_size_in_three_ways() {
        let head = |hex: &str| hex::decode(hex).unwrap();
        let lossy = head("52494646b00000005745425056503820a40000007010009d012a2c01c8003e6d");
        let lossless = head("5249464624000000574542505650384c180000002f2bc1310007508a2ad4a3ff");
        let extended = head("52494646dc00000057454250565038580a000000100000002c0100c60000414c");
        assert_eq!(picture(&lossy), Some(("image/webp", 300, 200)));
        assert_eq!(picture(&lossless), Some(("image/webp", 300, 200)));
        assert_eq!(picture(&extended), Some(("image/webp", 301, 199)));
        // Cut short or of another kind, it has no size, and is no picture
        // whose size is known.
        for (file, needs) in [(&lossy, 30), (&lossless, 25), (&extended, 30)] {
            for end in 0..needs {
                assert_eq!(picture(&file[..end]), None, "{end}");
            }
        }
        assert_eq!(
            picture(b"RIFF\x10\0\0\0WEBPXXXX\0\0\0\0\0\0\0\0\0\0\0\0\0\0"),
            None
        );
        assert_eq!(picture(b"\0\0\0\x20ftypavif\0\0\0\0"), None);
        // What `probe` reads, it reads too.
        assert_eq!(
            picture(b"GIF89a\x40\x00\x20\x00rest"),
            Some(("image/gif", 64, 32))
        );
    }

    /// An EBML element: its id, its length as eight bytes, its body.
    fn element(id: &[u8], body: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.push(0x01);
        out.extend_from_slice(&(body.len() as u64).to_be_bytes()[1..]);
        out.extend_from_slice(body);
        out
    }

    /// R2-18-1: what a WebM states has to be there.
    #[test]
    fn a_webm_sound_is_elements_that_fit_inside_each_other() {
        // As ffmpeg writes them, and as a recording is written.
        assert!(webm_sound_fits(include_bytes!(
            "../tests/fixtures/tone-opus.webm"
        )));
        assert!(webm_sound_fits(include_bytes!(
            "../tests/fixtures/tone-vorbis.webm"
        )));
        let live = include_bytes!("../tests/fixtures/tone-opus-live.webm");
        assert!(webm_sound_fits(live));
        // Cut short, it is not a tree any more.
        assert!(!webm_sound_fits(&live[..live.len() - 1]));
        assert!(!webm_sound_fits(&live[..40]));
        assert!(!webm_sound_fits(b""));

        let head = element(&[0x1a, 0x45, 0xdf, 0xa3], &element(&[0x42, 0x82], b"webm"));
        let entry = |codec: &[u8]| {
            [
                element(&[0xd7], &[1]),
                element(&[0x83], &[2]),
                codec.to_vec(),
            ]
            .concat()
        };
        let file = |tracks: &[u8]| {
            let mut file = head.clone();
            file.extend_from_slice(&[0x18, 0x53, 0x80, 0x67, 0xff]);
            file.extend_from_slice(tracks);
            file
        };
        let tracks = |entry: &[u8]| element(&[0x16, 0x54, 0xae, 0x6b], &element(&[0xae], entry));
        assert!(webm_sound_fits(&file(&tracks(&entry(&element(
            &[0x86],
            b"A_OPUS"
        ))))));
        // A codec name of a terabyte, in a track entry and a track list
        // that claim more still: what ends the native client.
        let claiming = |id: &[u8], bits: u32, body: &[u8]| {
            let mut out = id.to_vec();
            out.push(0x01);
            out.extend_from_slice(&(1u64 << bits).to_be_bytes()[1..]);
            out.extend_from_slice(body);
            out
        };
        let name = claiming(&[0x86], 40, b"");
        let bomb = file(&claiming(
            &[0x16, 0x54, 0xae, 0x6b],
            42,
            &claiming(&[0xae], 41, &entry(&name)),
        ));
        assert!(!webm_sound_fits(&bomb));
        // The same inside elements that fit: the name alone does not.
        assert!(!webm_sound_fits(&file(&tracks(&entry(&name)))));
        // A length left open where no recording leaves one.
        let open = [&[0x86, 0xff][..], b"A_OPUS"].concat();
        assert!(!webm_sound_fits(&file(&tracks(&entry(&open)))));
        // An index that points into the middle of something.
        let seek = |to: u8| {
            element(
                &[0x11, 0x4d, 0x9b, 0x74],
                &element(&[0x4d, 0xbb], &element(&[0x53, 0xac], &[to])),
            )
        };
        let honest = tracks(&entry(&element(&[0x86], b"A_OPUS")));
        let at_tracks = seek(0).len() as u8;
        assert!(webm_sound_fits(&file(
            &[seek(at_tracks), honest.clone()].concat()
        )));
        assert!(!webm_sound_fits(&file(
            &[seek(at_tracks + 1), honest.clone()].concat()
        )));
        assert!(!webm_sound_fits(&file(&[seek(250), honest].concat())));
        // Bytes that start no element.
        assert!(!webm_sound_fits(
            &[head.clone(), vec![0x00, 0x81, 0x00]].concat()
        ));
        // No segment at all.
        assert!(!webm_sound_fits(&head));
        // Cut or damaged anywhere, the answer is yes or no.
        for n in 0..live.len().min(600) {
            let _ = webm_sound_fits(&live[..n]);
        }
        for i in 0..live.len() {
            for byte in [0x00, 0x01, 0x80, 0xff] {
                let mut damaged = live.to_vec();
                damaged[i] = byte;
                let _ = webm_sound_fits(&damaged);
                let _ = wav_sound_fits(&damaged);
            }
        }
    }

    /// R2-18-1: what a WAV states before its samples has to be there.
    #[test]
    fn a_wav_sound_is_chunks_that_fit() {
        let chunk =
            |id: &[u8; 4], size: u32, body: &[u8]| [&id[..], &size.to_le_bytes(), body].concat();
        let wav = |chunks: &[Vec<u8>]| [&b"RIFF\x10\0\0\0WAVE"[..], &chunks.concat()].concat();
        let fmt = chunk(b"fmt ", 16, &[0; 16]);
        let samples = chunk(b"data", 4, &[0; 4]);
        assert!(wav_sound_fits(&wav(&[fmt.clone(), samples.clone()])));
        // Samples cut short, or said to be more than there are.
        assert!(wav_sound_fits(&wav(&[
            fmt.clone(),
            chunk(b"data", 4000, &[0; 4])
        ])));
        // A tag list, an odd chunk padded to an even length.
        let tag = chunk(b"INAM", 3, b"abc\0");
        let list = |tags: &[u8]| chunk(b"LIST", 4 + tags.len() as u32, &[b"INFO", tags].concat());
        assert!(wav_sound_fits(&wav(&[
            fmt.clone(),
            list(&tag),
            chunk(b"junk", 1, b"x\0"),
            samples.clone()
        ])));
        // A tag of four gigabytes in a list of a few bytes.
        let huge = chunk(b"INAM", 0xffff_fff0, b"");
        assert!(!wav_sound_fits(&wav(&[
            fmt.clone(),
            list(&huge),
            samples.clone()
        ])));
        // A chunk of four gigabytes, a list too short to say what it lists.
        assert!(!wav_sound_fits(&wav(&[
            fmt.clone(),
            chunk(b"LIST", 0xffff_fff0, b"INFO"),
            samples.clone()
        ])));
        assert!(!wav_sound_fits(&wav(&[
            fmt.clone(),
            chunk(b"LIST", 2, b"IN"),
            samples.clone()
        ])));
        // No samples, nothing at all.
        assert!(!wav_sound_fits(&wav(&[fmt])));
        assert!(!wav_sound_fits(b"RIFF\x10\0\0\0WAVE"));
        assert!(!wav_sound_fits(b""));
    }

    #[test]
    fn sounds_are_known_by_their_first_bytes() {
        assert_eq!(audio(b"OggS\0rest"), Some("audio/ogg"));
        assert_eq!(audio(b"RIFF\x10\0\0\0WAVEfmt "), Some("audio/wav"));
        assert_eq!(audio(b"ID3\x04rest"), Some("audio/mpeg"));
        assert_eq!(audio(&[0xff, 0xfb, 0x90, 0]), Some("audio/mpeg"));
        assert_eq!(audio(b"\0\0\0\x20ftypM4A "), Some("audio/mp4"));
        assert_eq!(audio(b"<script>"), None);
        assert_eq!(audio(b"RIFF\x10\0\0\0AVI "), None);
        assert_eq!(audio(b""), None);
    }

    #[test]
    fn png_gif_and_jpeg_are_told_apart_and_measured() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend([0, 0, 1, 0, 0, 0, 0, 0x80]);
        assert_eq!(probe(&png), Some(("image/png", 256, 128)));

        assert_eq!(
            probe(b"GIF89a\x40\x00\x20\x00rest"),
            Some(("image/gif", 64, 32))
        );

        // SOI, an APP0 segment to skip, then SOF2 (progressive) 300 wide, 200 high.
        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2];
        jpeg.extend([0xff, 0xc2, 0, 17, 8, 0, 200, 1, 44]);
        assert_eq!(probe(&jpeg), Some(("image/jpeg", 300, 200)));
    }

    #[test]
    fn everything_else_is_refused() {
        assert_eq!(probe(b""), None);
        assert_eq!(probe(b"<svg xmlns='http://www.w3.org/2000/svg'/>"), None);
        assert_eq!(probe(b"\x89PNG\r\n\x1a\n"), None);
        assert_eq!(probe(b"GIF89a\x40"), None);
        // A JPEG that never says how large it is.
        assert_eq!(probe(&[0xff, 0xd8, 0xff, 0xda, 0, 2]), None);
        assert_eq!(probe(&[0xff, 0xd8, 0xff, 0xe0, 0xff, 0xff]), None);
    }

    #[test]
    fn kind_allows_only_the_listed_types_inline() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend([0, 0, 1, 0, 0, 0, 0, 0x80]);
        assert_eq!(kind(&png), ("image/png", true));
        assert_eq!(kind(b"RIFF\0\0\0\0WEBPVP8 "), ("image/webp", true));
        assert_eq!(kind(b"\0\0\0\x1cftypavif"), ("image/avif", true));
        assert_eq!(kind(b"\0\0\0\x20ftypisom"), ("video/mp4", true));
        assert_eq!(kind(b"\0\0\0\x20ftypM4A "), ("audio/mp4", true));
        assert_eq!(kind(&[0x1a, 0x45, 0xdf, 0xa3, 1]), ("video/webm", true));
        assert_eq!(kind(b"OggS\0rest"), ("audio/ogg", true));
        assert_eq!(kind(b"ID3\x04rest"), ("audio/mpeg", true));
        for head in [&b"<html>"[..], b"<svg xmlns=''/>", b"%PDF-1.7", b""] {
            assert_eq!(kind(head), ("application/octet-stream", false));
        }
    }

    #[test]
    fn a_jpeg_is_known_before_its_frame_header() {
        // What a canvas writes: SOI, APP0 (JFIF), two tables, then the frame
        // header, well past the 64 bytes the upload looks at.
        let mut jpeg = vec![0xff, 0xd8];
        jpeg.extend([0xff, 0xe0, 0, 16]);
        jpeg.extend(b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
        for table in [0, 1] {
            jpeg.extend([0xff, 0xdb, 0, 67, table]);
            jpeg.extend([1; 64]);
        }
        let sof = jpeg.len();
        jpeg.extend([0xff, 0xc0, 0, 17, 8, 0, 30, 0, 40, 3]);
        assert!(sof > 64);
        assert_eq!(probe(&jpeg), Some(("image/jpeg", 40, 30)));
        assert_eq!(kind(&jpeg[..64]), ("image/jpeg", true));
    }

    // fix-04: what an MP4 sound asks of a decoder.
    #[test]
    fn an_mp4_sound_may_ask_for_so_many_frames_a_packet_and_no_more() {
        use super::{MAX_FRAMES_PER_PACKET, mp4_sound_fits};
        // One `lpcm` (version 2) entry; its frames per packet are at 438.
        let file = include_bytes!("../tests/fixtures/lpcm-v2-fpp-1.mp4");
        let with = |frames: u32| {
            let mut f = file.to_vec();
            f[438..442].copy_from_slice(&frames.to_be_bytes());
            f
        };
        assert!(mp4_sound_fits(file));
        assert!(mp4_sound_fits(&with(MAX_FRAMES_PER_PACKET)));
        assert!(!mp4_sound_fits(&with(MAX_FRAMES_PER_PACKET + 1)));
        assert!(!mp4_sound_fits(&with(u32::MAX)));
        assert!(!mp4_sound_fits(include_bytes!(
            "../tests/fixtures/lpcm-v2-fpp-max.mp4"
        )));
        // Boxes that do not fit: cut short, a size below its own header,
        // one past the end.
        assert!(!mp4_sound_fits(&file[..file.len() - 1]));
        let mut small = file.to_vec();
        small[0..4].copy_from_slice(&4u32.to_be_bytes());
        assert!(!mp4_sound_fits(&small));
        let mut long = file.to_vec();
        long[0..4].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(!mp4_sound_fits(&long));
        // The last box may run to the end (size 0) or say its size in 64 bits.
        let mdat = file.len() - 24;
        assert_eq!(&file[mdat + 4..mdat + 8], b"mdat");
        let mut open_end = file.to_vec();
        open_end[mdat..mdat + 4].copy_from_slice(&0u32.to_be_bytes());
        assert!(mp4_sound_fits(&open_end));
        let mut large = file[..mdat].to_vec();
        large.extend(1u32.to_be_bytes());
        large.extend(b"mdat");
        large.extend(32u64.to_be_bytes());
        large.extend([0; 16]);
        assert!(mp4_sound_fits(&large));
        // An entry of version 2 too short to say how many frames is
        // refused; one of version 0 (no such field) is not.
        fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
            let mut b = (8 + body.len() as u32).to_be_bytes().to_vec();
            b.extend(kind);
            b.extend(body);
            b
        }
        let sound = |entry: &[u8]| {
            let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
            stsd.extend(boxed(b"mp4a", entry));
            let mut tree = boxed(b"stsd", &stsd);
            for kind in [b"stbl", b"minf", b"mdia", b"trak", b"moov"] {
                tree = boxed(kind, &tree);
            }
            let mut file = boxed(b"ftyp", b"M4A \0\0\0\0");
            file.extend(tree);
            file
        };
        let mut v2 = vec![0; 64];
        v2[9] = 2;
        assert!(mp4_sound_fits(&sound(&v2)));
        assert!(!mp4_sound_fits(&sound(&v2[..63])));
        v2[60..64].copy_from_slice(&(MAX_FRAMES_PER_PACKET + 1).to_be_bytes());
        assert!(!mp4_sound_fits(&sound(&v2)));
        v2[9] = 0;
        assert!(mp4_sound_fits(&sound(&v2)));
        assert!(mp4_sound_fits(&sound(&v2[..28])));
    }

    /// Two bytes that are no marker do not hide the real size behind a
    /// made-up one: a decoder steps over them and reads what they cover.
    #[test]
    fn stray_bytes_do_not_hide_the_size_of_a_jpeg() {
        let frame = |side: u8| [0xff, 0xc0, 0, 11, 8, side, 0, side, 0, 1, 1, 0x11, 0];
        let honest = [&[0xff, 0xd8][..], &frame(1)].concat();
        assert_eq!(picture(&honest), Some(("image/jpeg", 256, 256)));
        for stray in [0x00, 0x02, 0xbf] {
            let hidden = frame(0xff);
            let covered = [0xff, stray, 0, 2 + hidden.len() as u8];
            let file = [&[0xff, 0xd8][..], &covered, &hidden, &frame(1)].concat();
            assert_eq!(picture(&file), None, "{stray:#x}");
        }
    }

    /// A recording leaves the length of each cluster open; the next one
    /// starts beside it, not in it.
    #[test]
    fn a_long_recording_has_any_number_of_open_clusters() {
        let cluster = [0x1f, 0x43, 0xb6, 0x75, 0xff, 0xe7, 0x81, 0x00];
        for n in [1, 8, 200] {
            let mut file = vec![0x1a, 0x45, 0xdf, 0xa3, 0x80, 0x18, 0x53, 0x80, 0x67, 0xff];
            file.extend(cluster.repeat(n));
            // Cues at the end are beside the clusters too.
            file.extend([0x1c, 0x53, 0xbb, 0x6b, 0x80]);
            assert!(webm_sound_fits(&file), "{n}");
            // What does not fit in one of them still does not.
            file.extend([0x1f, 0x43, 0xb6, 0x75, 0xff, 0xa3, 0x90, 0x00]);
            assert!(!webm_sound_fits(&file), "{n}");
        }
    }
}
