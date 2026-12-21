//! The soundboard's sounds: a file in what the server takes (Ogg, WAV,
//! FLAC, WebM, MP4, MP3) made into mono at 48 kHz, to be mixed into what
//! the microphone sends and played here.
//!
//! A sound is anyone's file: at most [`MAX_BYTES`] are read and at most
//! [`MAX_SECONDS`] of it are kept; what does not decode ends the sound
//! where it is; nothing in it can make this panic or grow beyond that.

use std::io::Cursor;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_OPUS, CODEC_TYPE_VORBIS, DecoderOptions};
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// The largest sound file read: what the web client takes for one of its
/// own, more than a server takes.
pub const MAX_BYTES: usize = 5 << 20;
/// The longest sound kept.
pub const MAX_SECONDS: usize = 30;

const RATE: u32 = 48_000;
const MAX_SAMPLES: usize = RATE as usize * MAX_SECONDS;
/// The most frames a file may say one packet holds. A decoder allocates
/// that many frames for every channel when it is made, before anything is
/// decoded, and an allocation that fails aborts the process, which no
/// `catch_unwind` sees. Every honest file is far below it (FLAC's largest
/// block is 65 535 frames); 2^18 frames of 26 channels of `f64` is 52 MB.
const MAX_FRAMES_PER_PACKET: u64 = 1 << 18;
/// The most samples (frames times channels) decoded from one file, all
/// packets together, including what is decoded and not kept: 30 s of 8
/// channels at 192 kHz, with room to spare.
const MAX_DECODED: u64 = 1 << 26;
/// The most packets read from one file: a container may name the same
/// bytes as a packet again and again.
const MAX_PACKETS: usize = 1 << 18;

/// The largest file played in the chat: the web client's, read and
/// decoded as it plays by the player of films (`film/`), not here.
pub const CHAT_BYTES: usize = crate::film::SOUND_BYTES;

/// The sound in `data` as mono samples at 48 kHz, or why not.
pub fn decode(data: &[u8]) -> Result<Vec<f32>, String> {
    if data.len() > MAX_BYTES {
        return Err("too large".into());
    }
    // catch_unwind: a decoder of somebody else's making meets anyone's file.
    std::panic::catch_unwind(|| decode_inner(data, MAX_SAMPLES))
        .unwrap_or_else(|_| Err("not a sound".into()))
}

fn decode_inner(data: &[u8], max_samples: usize) -> Result<Vec<f32>, String> {
    if !sizes_hold(data) {
        return Err("not a sound".into());
    }
    let source = MediaSourceStream::new(Box::new(Cursor::new(data.to_vec())), Default::default());
    let probed = symphonia::default::get_probe()
        .format(
            &Hint::new(),
            source,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|_| "not a sound".to_string())?;
    let mut format = probed.format;
    let track = format
        .default_track()
        .ok_or_else(|| "no sound in it".to_string())?
        .clone();
    let channels = track
        .codec_params
        .channels
        .map_or(1, |c| c.count())
        .clamp(1, 8);
    let rate = track
        .codec_params
        .sample_rate
        .unwrap_or(RATE)
        .clamp(8_000, 192_000);
    let mut mono: Vec<f32> = Vec::new();
    let room = |rate: u32| (max_samples as u64 * u64::from(rate) / u64::from(RATE)) as usize;
    if track.codec_params.codec == CODEC_TYPE_OPUS {
        // Opus is always 48 kHz once decoded.
        let opus_channels = if channels >= 2 {
            opus::Channels::Stereo
        } else {
            opus::Channels::Mono
        };
        let n = if channels >= 2 { 2 } else { 1 };
        let mut decoder = opus::Decoder::new(RATE, opus_channels).map_err(|e| e.to_string())?;
        let mut pcm = vec![0f32; 5760 * n];
        for _ in 0..MAX_PACKETS {
            if mono.len() >= max_samples {
                break;
            }
            let Ok(packet) = format.next_packet() else {
                break;
            };
            if packet.track_id() != track.id {
                continue;
            }
            let Ok(got) = decoder.decode_float(&packet.data, &mut pcm, false) else {
                break;
            };
            for frame in pcm[..got * n].chunks_exact(n) {
                mono.push(frame.iter().sum::<f32>() / n as f32);
            }
        }
        mono.truncate(max_samples);
        return Ok(mono);
    }
    // What the file says is checked before a decoder is made of it: the
    // decoder allocates by it at once (Vorbis: by its codebooks, which
    // `film::ogg::vorbis` bounds).
    if track.codec_params.codec == CODEC_TYPE_VORBIS {
        let headers = track.codec_params.extra_data.as_deref().unwrap_or_default();
        let ident = headers.get(..30).unwrap_or_default();
        let setup = headers.get(30..).unwrap_or_default();
        if crate::film::ogg::vorbis(ident, setup).is_err() {
            return Err("a kind of sound that cannot be played".into());
        }
    }
    if track
        .codec_params
        .max_frames_per_packet
        .is_some_and(|n| n > MAX_FRAMES_PER_PACKET)
        || track
            .codec_params
            .frames_per_block
            .is_some_and(|n| n > MAX_FRAMES_PER_PACKET)
    {
        return Err("a kind of sound that cannot be played".into());
    }
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|_| "a kind of sound that cannot be played".to_string())?;
    let limit = room(rate);
    let mut decoded_total = 0u64;
    let mut buffer: Option<SampleBuffer<f32>> = None;
    for _ in 0..MAX_PACKETS {
        if mono.len() >= limit {
            break;
        }
        let Ok(packet) = format.next_packet() else {
            break;
        };
        if packet.track_id() != track.id {
            continue;
        }
        let Ok(decoded) = decoder.decode(&packet) else {
            break;
        };
        let spec = *decoded.spec();
        let n = spec.channels.count().max(1);
        // What is decoded is held to an end for the whole file, and the
        // buffer it is copied into (as large as the decoder's) is made once,
        // not for every packet.
        let room = decoded.capacity() as u64;
        decoded_total =
            decoded_total.saturating_add((decoded.frames() as u64).saturating_mul(n as u64));
        if room > MAX_FRAMES_PER_PACKET || decoded_total > MAX_DECODED {
            break;
        }
        let fits = buffer
            .as_ref()
            .is_some_and(|b: &SampleBuffer<f32>| b.capacity() >= decoded.capacity() * n);
        if !fits {
            buffer = Some(SampleBuffer::<f32>::new(room, spec));
        }
        let Some(samples) = buffer.as_mut() else {
            break;
        };
        samples.copy_interleaved_ref(decoded);
        for frame in samples.samples().chunks_exact(n) {
            mono.push(frame.iter().sum::<f32>() / n as f32);
        }
    }
    mono.truncate(limit);
    Ok(resample(&mono, rate, max_samples))
}

// ------------------------------------------------ sizes, before symphonia

/// Whether the sizes and counts a container states fit in what holds them.
///
/// Symphonia's readers allocate by what a file says before they read it:
/// an MP4's tables by their counts (`Vec::with_capacity`), its boxes and a
/// Matroska's elements and laced frames by their sizes (`vec![0; n]`),
/// a WAV's chunks of text by theirs. Of a file of a few megabytes, a count
/// or a size of 64 bits asks for more than any machine has, and an
/// allocation that fails ends the process, which no `catch_unwind` sees.
/// So what the file says is held to the file first, for the formats whose
/// sizes can be that large, and for those whose 32 bits were found to ask
/// for gigabytes: a comment or a picture in FLAC's metadata (whose blocks
/// are of 24 bits), held to its block, and a frame of an ID3v2 tag (before
/// an MP3, mostly; up to 4 GiB in version 2.3), held to its tag, as much
/// of either as the file has; and in Ogg the comments of a stream (and the
/// pictures in them), held to the packets that hold them. AIFF is not built in
/// (see below), and is not looked at.
fn sizes_hold(data: &[u8]) -> bool {
    // Symphonia looks for the first mark of a format it knows within the
    // first MiB, wherever it stands, and reads from there: what comes
    // before a file's own start does not hide it.
    let most = data.len().min(PROBE_SEARCH);
    let mut at = 0;
    while at < most {
        let rest = &data[at..];
        if rest.starts_with(b"ID3") {
            // A tag is read and passed over, and the search goes on after it.
            match id3_len(rest) {
                Some(len) => {
                    at += len;
                    continue;
                }
                None => return false,
            }
        }
        if rest.starts_with(b"ftyp") {
            // Its reader starts at the size of the box the mark names.
            return boxes_hold(&data[at.saturating_sub(4)..], 0, false, data.len() as u64);
        }
        if rest.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
            return elements_hold(rest, 0, rest.len(), 0, false).is_some();
        }
        if rest.starts_with(b"RIFF") {
            return rest.get(8..12) != Some(b"WAVE") || chunks_hold(&rest[12..]);
        }
        if rest.starts_with(b"fLaC") {
            return flac_blocks_hold(&rest[4..]);
        }
        if rest.starts_with(b"OggS") {
            return ogg_holds(rest);
        }
        // AIFF: symphonia is built here with its WAV reader and not its
        // AIFF reader (`Cargo.toml` names no `aiff` feature), so nothing
        // reads it. Were it built, it makes no buffer of what a chunk says
        // (it seeks past the chunks it does not read) but one of its
        // sound's packet, of 1152 frames at most. See the tests.
        if rest.starts_with(b"FORM") {
            return true;
        }
        at += 1;
    }
    true
}

/// How far past the ID3v2 tag at the start of `tag` symphonia goes on
/// looking for a format, if each of the tag's frames fits in what is left
/// of it: symphonia reads a frame into a buffer of the size it states
/// before it reads it. This walks the tag as symphonia does (its extended
/// header field by field, a frame whose name is not one ending the frames);
/// what symphonia would refuse is refused. A version it does not read is
/// passed over by its mark.
fn id3_len(tag: &[u8]) -> Option<usize> {
    let head = tag.get(..10)?;
    let (version, flags) = (head[3], head[5]);
    if !(2..=4).contains(&version) || head[4] == 0xff || (version == 2 && flags & 0x40 != 0) {
        return Some(3);
    }
    let size = syncsafe(&head[6..10]);
    // Of a tag cut short, the frames are held to what there is of it.
    let raw = &tag[10..tag.len().min(10 + size)];
    // Before version 4 the whole tag may be unsynchronised (each 0xFF 0x00
    // is a 0xFF), and the sizes are of what it is after.
    let synced: Vec<u8>;
    let mut body: &[u8] = if version < 4 && flags & 0x80 != 0 {
        synced = resync(raw);
        &synced
    } else {
        raw
    };
    if version == 3 && flags & 0x40 != 0 {
        let b = body.get(..10)?;
        let len = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        let crc = len == 10 && b[4] & 0x80 != 0;
        if len != 6 && len != 10 {
            return None;
        }
        body = body.get(if crc { 14 } else { 10 }..)?;
    }
    if version == 4 && flags & 0x40 != 0 {
        let b = body.get(..6)?;
        if b[4] != 1 {
            return None;
        }
        let extended = b[5];
        body = &body[6..];
        // Each part it flags: a length that must be what it is, and that.
        for (flag, len) in [(0x40, 0), (0x20, 5), (0x10, 1)] {
            if extended & flag != 0 {
                let stated = *body.first()?;
                if (flag == 0x40 && stated != 1) || (flag != 0x40 && usize::from(stated) != len) {
                    return None;
                }
                body = body.get(1 + len..)?;
            }
        }
    }
    let (id, header) = if version == 2 { (3, 6) } else { (4, 10) };
    while body.len() >= header {
        if !body[..id]
            .iter()
            .all(|b| b.is_ascii_digit() || b.is_ascii_uppercase())
        {
            break;
        }
        let len = match version {
            2 => body[3..6].iter().fold(0, |n, &b| (n << 8) | usize::from(b)),
            3 => body[4..8].iter().fold(0, |n, &b| (n << 8) | usize::from(b)),
            _ => syncsafe(&body[4..8]),
        };
        body = body[header..].get(len..)?;
    }
    Some(10 + size)
}

/// Four bytes of seven bits each, the first the highest (ID3v2's sizes).
fn syncsafe(b: &[u8]) -> usize {
    b.iter().fold(0, |n, &b| (n << 7) | usize::from(b & 0x7f))
}

/// `n` bytes off the front of `b`, if it has them.
fn take<'a>(b: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (head, rest) = b.split_at_checked(n)?;
    *b = rest;
    Some(head)
}

/// A number of any length in bytes, big-endian.
fn be(b: &[u8]) -> usize {
    b.iter().fold(0, |n, &b| (n << 8) | usize::from(b))
}

/// What a block of Vorbis comments (in FLAC's metadata, or in the second
/// packet of an Ogg Vorbis or Opus stream, once past its mark) reads, if
/// it fits: `None` where it ends early (an end for symphonia too),
/// `Some(false)` where a length is beyond it.
fn comments(mut b: &[u8]) -> Option<bool> {
    let vendor = u32::from_le_bytes(take(&mut b, 4)?.try_into().ok()?) as usize;
    take(&mut b, vendor)?;
    let count = u32::from_le_bytes(take(&mut b, 4)?.try_into().ok()?);
    for _ in 0..count {
        let len = u32::from_le_bytes(take(&mut b, 4)?.try_into().ok()?) as usize;
        if len > b.len() {
            return Some(false);
        }
        let comment = take(&mut b, len)?;
        // A picture is a comment too, a FLAC picture block in base64, and
        // symphonia makes what its lengths say as it reads them, as in FLAC.
        let text = String::from_utf8_lossy(comment);
        if let Some((key, value)) = text.split_once('=')
            && key.to_lowercase() == "metadata_block_picture"
            && let Some(block) = unbase64(value)
            && picture(&block) == Some(false)
        {
            return Some(false);
        }
    }
    Some(true)
}

/// RFC 4648's base64 as symphonia reads it, padding or none: `None` at a
/// byte that is no symbol.
fn unbase64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3 + 3);
    let (mut bits, mut have) = (0u32, 0u32);
    for &c in text.trim_end_matches('=').as_bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = (bits << 6) | u32::from(v);
        have += 6;
        if have >= 8 {
            have -= 8;
            out.push((bits >> have) as u8);
            bits &= (1 << have) - 1;
        }
    }
    Some(out)
}

/// The same of a FLAC picture block: its type, the lengths of its media
/// type, its description and its bytes.
fn picture(mut b: &[u8]) -> Option<bool> {
    take(&mut b, 4)?;
    for skip in [0, 0, 16] {
        take(&mut b, skip)?;
        let len = be(take(&mut b, 4)?);
        if len > b.len() {
            return Some(false);
        }
        take(&mut b, len)?;
    }
    Some(true)
}

/// Whether what FLAC's metadata blocks say they hold fits in each block:
/// symphonia makes a comment (Vorbis' comments) and a picture's type,
/// description and bytes as large as they say, in 32 bits, before it reads
/// them. A block is held to what the file has of it; one that is cut
/// short ends symphonia's reading where it ends.
fn flac_blocks_hold(mut blocks: &[u8]) -> bool {
    while let Some(head) = take(&mut blocks, 4) {
        let len = be(&head[1..]).min(blocks.len());
        let block = take(&mut blocks, len).unwrap_or_default();
        let holds = match head[0] & 0x7f {
            4 => comments(block),
            6 => picture(block),
            _ => Some(true),
        };
        if holds == Some(false) {
            return false;
        }
        if head[0] & 0x80 != 0 || holds.is_none() {
            break;
        }
    }
    true
}

/// Whether the comments in the packets of an Ogg file, and the pictures in
/// them, fit in the packets that hold them: symphonia makes each as large
/// as it says (32 bits) before it reads it, in a Vorbis stream's second
/// packet, an Opus stream's `OpusTags` and the metadata blocks of an Ogg
/// FLAC stream. The pages are walked as symphonia walks them (where it
/// cannot read one, it looks on for the next mark), the packets of each
/// stream put together from them, and only those that can be comments kept.
fn ogg_holds(data: &[u8]) -> bool {
    #[derive(Default)]
    struct Stream {
        packet: Vec<u8>,
        /// This packet is none of those that matter, and not kept.
        skip: bool,
        /// A FLAC stream: its packets after the first are metadata blocks.
        flac: bool,
    }
    /// Whether the packet so far may be one that matters.
    fn wanted(p: &[u8], flac: bool) -> bool {
        let prefix = |mark: &[u8]| p[..p.len().min(mark.len())] == mark[..p.len().min(mark.len())];
        prefix(b"\x03vorbis")
            || prefix(b"OpusTags")
            || prefix(b"\x7fFLAC")
            || (flac && p.first().is_some_and(|b| matches!(b & 0x7f, 4 | 6)))
    }
    /// Whether what the packet says holds, if it is one that says.
    fn holds(p: &[u8], flac: bool) -> bool {
        let found = if let Some(rest) = p.strip_prefix(b"\x03vorbis") {
            comments(rest)
        } else if let Some(rest) = p.strip_prefix(b"OpusTags") {
            comments(rest)
        } else if flac && p.len() >= 4 {
            match p[0] & 0x7f {
                4 => comments(&p[4..]),
                6 => picture(&p[4..]),
                _ => Some(true),
            }
        } else {
            Some(true)
        };
        found != Some(false)
    }
    let mut streams: std::collections::HashMap<u32, Stream> = std::collections::HashMap::new();
    let mut at = 0;
    while let Some(i) = data[at..].windows(4).position(|w| w == b"OggS") {
        let page = &data[at + i..];
        let Some(table) = page
            .get(26)
            .and_then(|&n| page.get(27..27 + usize::from(n)))
        else {
            break;
        };
        let serial = u32::from_le_bytes([page[14], page[15], page[16], page[17]]);
        let mut body = page.get(27 + table.len()..).unwrap_or_default();
        let stream = streams.entry(serial).or_default();
        let mut taken = 27 + table.len();
        for &lace in table {
            let n = usize::from(lace).min(body.len());
            let part = take(&mut body, n).unwrap_or_default();
            taken += part.len();
            if !stream.skip {
                stream.packet.extend_from_slice(part);
                if !wanted(&stream.packet, stream.flac) {
                    stream.skip = true;
                    stream.packet = Vec::new();
                }
            }
            if lace < 255 {
                // A packet ends.
                if !stream.skip {
                    if !holds(&stream.packet, stream.flac) {
                        return false;
                    }
                    stream.flac |= stream.packet.starts_with(b"\x7fFLAC");
                }
                stream.packet.clear();
                stream.skip = false;
            }
        }
        at += i + taken.max(4);
    }
    // Packets that end with the file: symphonia has read them as far as
    // they go.
    streams.values().all(|s| s.skip || holds(&s.packet, s.flac))
}

/// `bytes` with each 0xFF 0x00 made a 0xFF (ID3v2's unsynchronisation).
fn resync(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut after_ff = false;
    for &b in bytes {
        if !(after_ff && b == 0) {
            out.push(b);
        }
        after_ff = b == 0xff;
    }
    out
}

/// How far symphonia looks for the start of a format (its
/// `PROBE_SEARCH_LIMIT`), and the window it compares.
const PROBE_SEARCH: usize = (1 << 20) + 16;

/// How deep boxes and elements are walked: deeper ones are refused.
const MAX_NESTING: usize = 16;

/// The boxes of an MP4 (or QuickTime file) that hold boxes.
const ISO_CONTAINERS: [&[u8; 4]; 12] = [
    b"moov", b"trak", b"mdia", b"minf", b"stbl", b"edts", b"dinf", b"udta", b"mvex", b"moof",
    b"traf", b"mfra",
];

/// `items`: the boxes are the items of an `ilst`, each holding boxes.
/// `file`: how long the file is, which no sample is longer than.
fn boxes_hold(bytes: &[u8], depth: usize, items: bool, file: u64) -> bool {
    if depth > MAX_NESTING {
        return false;
    }
    let mut rest = bytes;
    while !rest.is_empty() {
        if rest.len() < 8 {
            // Padding at the end of a box.
            return rest.iter().all(|&b| b == 0);
        }
        let size32 = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]) as u64;
        let kind: [u8; 4] = [rest[4], rest[5], rest[6], rest[7]];
        let (head, size) = match size32 {
            0 => (8, rest.len() as u64),
            1 => match rest.get(8..16) {
                Some(b) => (
                    16,
                    u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]),
                ),
                None => return false,
            },
            n => (8, n),
        };
        if size < head || size > rest.len() as u64 {
            return false;
        }
        let body = &rest[head as usize..size as usize];
        let fits = match &kind {
            _ if items => boxes_hold(body, depth + 1, false, file),
            k if ISO_CONTAINERS.contains(&k) => boxes_hold(body, depth + 1, false, file),
            b"ilst" => boxes_hold(body, depth + 1, true, file),
            // A full box (version, flags) in MP4, a plain one in QuickTime.
            b"meta" => match body.get(4..8) {
                Some(b"hdlr") => boxes_hold(body, depth + 1, false, file),
                _ => boxes_hold(body.get(4..).unwrap_or_default(), depth + 1, false, file),
            },
            b"stts" => table_fits(body, 4, 8),
            b"stsc" => table_fits(body, 4, 12),
            b"stco" => table_fits(body, 4, 4),
            b"co64" => table_fits(body, 4, 8),
            b"stss" => table_fits(body, 4, 4),
            b"ctts" => table_fits(body, 4, 8),
            b"elst" => table_fits(body, 4, if body.first() == Some(&1) { 20 } else { 12 }),
            // Sizes one by one, unless all are one size; a sample is read
            // into as much as its size says.
            b"stsz" => match body.get(4..8) {
                Some([0, 0, 0, 0]) => {
                    table_fits(body, 8, 4)
                        && body[12..]
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .all(|b| within(b, file))
                }
                Some(b) => body.len() >= 12 && within(b, file),
                None => false,
            },
            _ => true,
        };
        if !fits {
            return false;
        }
        rest = &rest[size as usize..];
    }
    true
}

/// Whether the four bytes of `size` (big-endian) are no more than `file`.
fn within(size: &[u8], file: u64) -> bool {
    size.try_into()
        .is_ok_and(|b: [u8; 4]| u64::from(u32::from_be_bytes(b)) <= file)
}

/// Whether the count at `at` of entries of `each` bytes fits in `body`.
fn table_fits(body: &[u8], at: usize, each: u64) -> bool {
    match body.get(at..at + 4) {
        Some(b) => {
            let count = u64::from(u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
            count * each <= (body.len() - at - 4) as u64
        }
        None => false,
    }
}

/// The Matroska elements symphonia reads children of.
const EBML_MASTERS: [u32; 30] = [
    0x1A45_DFA3,
    0x1853_8067,
    0x114D_9B74,
    0x4DBB,
    0x1549_A966,
    0x1F43_B675,
    0xA0,
    0x75A1,
    0xA6,
    0x1654_AE6B,
    0xAE,
    0xE0,
    0xE1,
    0x6D80,
    0x6240,
    0x5035,
    0x47E7,
    0x55B0,
    0x55D0,
    0x1C53_BB6B,
    0xBB,
    0xB7,
    0x1043_A770,
    0x45B9,
    0xB6,
    0x80,
    0x1254_C367,
    0x7373,
    0x63C0,
    0x67C8,
];
const SEGMENT: u32 = 0x1853_8067;
const CLUSTER: u32 = 0x1F43_B675;
/// The elements of a segment, which end a cluster of unknown size.
const SEGMENT_LEVEL: [u32; 8] = [
    CLUSTER,
    0x1549_A966,
    0x1654_AE6B,
    0x114D_9B74,
    0x1C53_BB6B,
    0x1043_A770,
    0x1254_C367,
    0x1941_A469,
];
/// A codec's own data, which symphonia may take apart into packets.
const CODEC_PRIVATE: u32 = 0x63A2;
const MAX_CODEC_PRIVATE: usize = 1 << 20;

/// A variable-length number of EBML at `at`: its value (`None`: all ones,
/// a size not known) and its length.
fn ebml_number(data: &[u8], at: usize, marker: bool) -> Option<(Option<u64>, usize)> {
    let first = *data.get(at)?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 {
        return None;
    }
    let bytes = data.get(at..at.checked_add(len)?)?;
    let mut value = if marker {
        u64::from(first)
    } else {
        u64::from(first) & (0xff >> len)
    };
    for &b in &bytes[1..] {
        value = (value << 8) | u64::from(b);
    }
    let unknown = !marker && value == (1u64 << (7 * len)) - 1;
    Some(((!unknown).then_some(value), len))
}

/// Walks the elements of `start..end`; where they end, or `None` where a
/// size does not fit. `open`: the body of a cluster of unknown size, which
/// ends where an element of the segment's own begins.
fn elements_hold(data: &[u8], start: usize, end: usize, depth: usize, open: bool) -> Option<usize> {
    if depth > MAX_NESTING {
        return None;
    }
    let mut at = start;
    while at < end {
        let (id, id_len) = ebml_number(data, at, true)?;
        let id = id? as u32;
        if id_len > 4 {
            return None;
        }
        if open && SEGMENT_LEVEL.contains(&id) {
            return Some(at);
        }
        let (size, size_len) = ebml_number(data, at + id_len, false)?;
        let body = at + id_len + size_len;
        if body > end {
            return None;
        }
        let stop = match size {
            Some(size) => {
                let stop = (body as u64).checked_add(size)?;
                if stop > end as u64 {
                    return None;
                }
                stop as usize
            }
            None if id == SEGMENT || id == CLUSTER => end,
            None => return None,
        };
        at = match id {
            _ if EBML_MASTERS.contains(&id) => {
                let open = size.is_none() && id == CLUSTER;
                let reached = elements_hold(data, body, stop, depth + 1, open)?;
                if open { reached } else { stop }
            }
            0xA3 | 0xA1 => {
                lace_holds(data.get(body..stop)?)?;
                stop
            }
            CODEC_PRIVATE if stop - body > MAX_CODEC_PRIVATE => return None,
            _ => stop,
        };
    }
    Some(at.min(end))
}

/// Whether the frames a block laces together fit in it.
fn lace_holds(block: &[u8]) -> Option<()> {
    let (_, track_len) = ebml_number(block, 0, false)?;
    let flags = *block.get(track_len + 2)?;
    let mut at = track_len + 3;
    let lacing = (flags >> 1) & 3;
    if lacing == 0 {
        return Some(());
    }
    let count = usize::from(*block.get(at)?) + 1;
    at += 1;
    let mut used = 0u64;
    match lacing {
        1 => {
            for _ in 0..count - 1 {
                loop {
                    let b = *block.get(at)?;
                    at += 1;
                    used += u64::from(b);
                    if b != 255 {
                        break;
                    }
                }
            }
        }
        3 if count > 1 => {
            let (first, len) = ebml_number(block, at, false)?;
            at += len;
            let mut size = first? as i64;
            used = size as u64;
            for _ in 1..count - 1 {
                let (raw, len) = ebml_number(block, at, false)?;
                at += len;
                let bias = (1i64 << (7 * len - 1)) - 1;
                size = size.checked_add(raw? as i64 - bias).filter(|s| *s >= 0)?;
                used = used.checked_add(size as u64)?;
            }
        }
        _ => {}
    }
    (used <= block.len().saturating_sub(at) as u64).then_some(())
}

/// The chunks of a WAV: each within the file, but for the sound itself,
/// which a recording that was never finished may say is longer.
fn chunks_hold(mut rest: &[u8]) -> bool {
    while rest.len() >= 8 {
        let size = u64::from(u32::from_le_bytes([rest[4], rest[5], rest[6], rest[7]]));
        if &rest[..4] == b"data" {
            return true;
        }
        let end = 8 + size + (size & 1);
        if size > (rest.len() - 8) as u64 {
            return false;
        }
        if &rest[..4] == b"LIST"
            && !chunks_hold(rest.get(12..8 + size as usize).unwrap_or_default())
        {
            return false;
        }
        rest = rest
            .get(end.min(rest.len() as u64) as usize..)
            .unwrap_or_default();
    }
    true
}

/// From `rate` to 48 kHz, by straight lines between samples: enough for a
/// sound of the soundboard.
fn resample(input: &[f32], rate: u32, max_samples: usize) -> Vec<f32> {
    if rate == RATE || input.is_empty() {
        return input
            .iter()
            .map(|s| {
                if s.is_finite() {
                    s.clamp(-1.0, 1.0)
                } else {
                    0.0
                }
            })
            .collect();
    }
    let out_len = (input.len() as u64 * u64::from(RATE) / u64::from(rate)) as usize;
    let step = f64::from(rate) / f64::from(RATE);
    (0..out_len.min(max_samples))
        .map(|i| {
            let at = i as f64 * step;
            let a = at as usize;
            let t = (at - a as f64) as f32;
            let x = input.get(a).copied().unwrap_or(0.0);
            let y = input.get(a + 1).copied().unwrap_or(x);
            let s = x + (y - x) * t;
            if s.is_finite() {
                s.clamp(-1.0, 1.0)
            } else {
                0.0
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A WAV of a second of 440 Hz at 22050 Hz, stereo, 16 bits.
    fn wav() -> Vec<u8> {
        let rate = 22_050u32;
        let mut pcm = Vec::new();
        for i in 0..rate {
            let s =
                ((i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 12_000.0) as i16;
            pcm.extend_from_slice(&s.to_le_bytes());
            pcm.extend_from_slice(&s.to_le_bytes());
        }
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * 4).to_le_bytes());
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
        out.extend_from_slice(&pcm);
        out
    }

    /// A WAV of silence, mono, 16 bits.
    fn silence(seconds: u32, rate: u32) -> Vec<u8> {
        let pcm = vec![0u8; (seconds * rate * 2) as usize];
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * 2).to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
        out.extend_from_slice(&pcm);
        out
    }

    #[test]
    fn a_vorbis_sound_passes_the_check_of_its_codebooks() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/films/tone.ogg");
        let sound = decode(&std::fs::read(path).unwrap()).unwrap();
        assert!((90_000..=100_000).contains(&sound.len()), "{}", sound.len());
    }

    #[test]
    fn the_soundboard_keeps_thirty_seconds_and_cuts_there() {
        assert_eq!(decode(&silence(60, 8_000)).unwrap().len(), MAX_SAMPLES);
        assert!(decode(b"RIFFnot really").is_err());
        assert_eq!(decode(&vec![0u8; MAX_BYTES + 1]).unwrap_err(), "too large");
    }

    #[test]
    fn a_sound_becomes_mono_at_48_khz() {
        let sound = decode(&wav()).unwrap();
        assert!((47_000..=48_100).contains(&sound.len()), "{}", sound.len());
        let peak = sound.iter().fold(0f32, |m, s| m.max(s.abs()));
        assert!(peak > 0.3 && peak <= 1.0, "{peak}");
    }

    #[test]
    fn what_is_no_sound_is_refused_and_nothing_panics() {
        assert!(decode(b"not a sound at all").is_err());
        assert!(decode(&vec![0u8; MAX_BYTES + 1]).is_err());
        let wav = wav();
        for n in (0..200).chain((200..wav.len()).step_by(997)) {
            let _ = decode(&wav[..n]);
        }
        let mut damaged = wav.clone();
        for i in (44..damaged.len()).step_by(13) {
            damaged[i] = damaged[i].wrapping_mul(31).wrapping_add(7);
        }
        let _ = decode(&damaged);
    }

    // fix-09: R13-1, files that drive a decoder's allocations.

    /// An MP4 whose one track is an `lpcm` sample entry of version 2
    /// claiming 2^32 - 1 frames per packet (made by
    /// `tests/sounds/make_mp4.py`). Made into a decoder, symphonia 0.5.5
    /// asks for 2^32 x 2 x 8 B = 64 GiB up front; where that fails the
    /// process aborts, which `catch_unwind` does not see. It must be "not a
    /// sound", and this process must live: the decode is run in a child copy
    /// of the test binary, so an abort fails the test instead of the suite.
    #[test]
    fn a_sound_that_asks_for_64_gib_is_refused_and_nothing_aborts() {
        const CHILD: &str = "SCHATTER_R13_1_CHILD";
        let sane = include_bytes!("../tests/sounds/lpcm-v2-fpp-1.mp4");
        let bomb = include_bytes!("../tests/sounds/lpcm-v2-fpp-max.mp4");
        // u8 is not zero: on a machine that grants it, 104 GiB are written.
        let written = include_bytes!("../tests/sounds/lpcm-v2-u8-26ch.mp4");
        if std::env::var_os(CHILD).is_some() {
            // The same file with one frame a packet does reach the decoder.
            assert!(decode(sane).is_ok());
            assert!(decode(bomb).is_err());
            assert!(decode(written).is_err());
            return;
        }
        let exe = std::env::current_exe().unwrap();
        let out = std::process::Command::new(exe)
            .args([
                "--exact",
                "sounds::tests::a_sound_that_asks_for_64_gib_is_refused_and_nothing_aborts",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{:?}: {said}", out.status);
        assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"));
    }

    /// An MP4 whose time-to-sample table says it holds 2^32 - 1 entries in
    /// a box of a few bytes (found by `attack.rs`): symphonia asks for
    /// 32 GiB for it before it reads one, and the process was ended. Run
    /// in a child copy of the test binary, so that an abort fails the test.
    #[test]
    fn a_table_that_counts_more_than_its_box_holds_is_refused() {
        const CHILD: &str = "SCHATTER_TABLE_CHILD";
        if std::env::var_os(CHILD).is_some() {
            let mut file = include_bytes!("../tests/sounds/lpcm-v2-fpp-1.mp4").to_vec();
            for table in [&b"stts"[..], b"stsc", b"stco", b"stsz"] {
                let mut bad = file.clone();
                let at = bad.windows(4).position(|w| w == table).unwrap() + 8;
                let at = if table == b"stsz" { at + 4 } else { at };
                bad[at..at + 4].copy_from_slice(&u32::MAX.to_be_bytes());
                if table == b"stsz" {
                    // Sizes one by one.
                    bad[at - 4..at].copy_from_slice(&[0; 4]);
                }
                assert_eq!(decode(&bad).unwrap_err(), "not a sound", "{table:?}");
                // A sound of the chat is read by the film's own reader,
                // which holds what a table says to the file as it reads: it
                // may keep what the file holds, but asks for no more.
                let _ = crate::film::index::Index::sound(&mut bad.clone());
            }
            // A sample larger than the file, one size for all or its own.
            let mut bad = file.clone();
            let at = bad.windows(4).position(|w| w == b"stsz").unwrap() + 8;
            bad[at..at + 4].copy_from_slice(&0x7400_0000u32.to_be_bytes());
            assert_eq!(decode(&bad).unwrap_err(), "not a sound");
            bad[at..at + 4].copy_from_slice(&[0; 4]);
            bad[at + 4..at + 8].copy_from_slice(&1u32.to_be_bytes());
            bad.splice(at + 8..at + 8, u32::MAX.to_be_bytes());
            for name in [&b"stsz"[..], b"stbl", b"minf", b"mdia", b"trak", b"moov"] {
                let at = bad.windows(4).position(|w| w == name).unwrap() - 4;
                let size = u32::from_be_bytes(bad[at..at + 4].try_into().unwrap()) + 4;
                bad[at..at + 4].copy_from_slice(&size.to_be_bytes());
            }
            assert!(!sizes_hold(&bad));
            bad[at + 8..at + 12].copy_from_slice(&16u32.to_be_bytes());
            assert!(sizes_hold(&bad));
            // A box larger than the one around it.
            let at = file.windows(4).position(|w| w == b"hdlr").unwrap() - 4;
            file[at..at + 4].copy_from_slice(&u32::MAX.to_be_bytes());
            assert_eq!(decode(&file).unwrap_err(), "not a sound");
            return;
        }
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "sounds::tests::a_table_that_counts_more_than_its_box_holds_is_refused",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{:?}: {said}", out.status);
        assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"));
    }

    /// Symphonia looks for a format's mark past what comes before it: two
    /// bytes in front of the MP4 of a table of 2^32 - 1 entries (found by
    /// `attack.rs`) hid it from a check that looked at the start alone.
    #[test]
    fn a_file_behind_other_bytes_is_checked_all_the_same() {
        let mut file = include_bytes!("../tests/sounds/lpcm-v2-fpp-1.mp4").to_vec();
        let at = file.windows(4).position(|w| w == b"stts").unwrap() + 8;
        file[at..at + 4].copy_from_slice(&u32::MAX.to_be_bytes());
        for junk in [&[0xfd, 0xc8][..], b"ID3", &[0; 1000]] {
            let mut hidden = junk.to_vec();
            hidden.extend(&file);
            assert!(!sizes_hold(&hidden), "{junk:?}");
        }
        let mut long = include_bytes!("../tests/films/h264-opus.mkv").to_vec();
        long.extend([0xEC, 0x01, 0x04, 0, 0, 0, 0, 0, 0]);
        long.insert(0, 7);
        assert!(!sizes_hold(&long));
        // An honest file behind a few bytes still reads.
        let mut honest = vec![0xfd, 0xc8];
        honest.extend(include_bytes!("../tests/sounds/lpcm-v2-fpp-1.mp4"));
        assert!(sizes_hold(&honest));
    }

    /// An ID3v2.3 frame says how large it is in 32 bits, and symphonia
    /// makes a buffer of that size before it reads the frame: an MP3 whose
    /// tag named a frame of 2 GB (found by `attack.rs`) had it made.
    #[test]
    fn an_id3_frame_larger_than_its_tag_is_refused() {
        let good = include_bytes!("../tests/films/tone.mp3");
        assert_eq!(&good[..4], b"ID3\x03");
        assert!(sizes_hold(good));
        assert!(decode(good).is_ok_and(|s| !s.is_empty()));
        for version in [3, 4] {
            let mut tag = good.to_vec();
            tag[3] = version;
            assert!(sizes_hold(&tag), "2.{version}");
            // The second frame (TSSE): 0x7f00000f bytes, or 2^28 - 1 in 2.4.
            let mut bad = tag.clone();
            bad[29] = 0x7f;
            assert!(!sizes_hold(&bad), "2.{version}");
            assert_eq!(decode(&bad).unwrap_err(), "not a sound");
            // Behind other bytes, and unsynchronised (2.3), all the same.
            let mut hidden = vec![0xfd, 0xc8];
            hidden.extend(&bad);
            assert!(!sizes_hold(&hidden));
            bad[5] |= 0x80;
            assert!(!sizes_hold(&bad));
        }
        // A tag cut anywhere is never a panic, nor held to more than there is.
        for cut in 0..64 {
            let _ = sizes_hold(&good[..cut]);
        }
        // A version symphonia does not read is passed over by its mark.
        let mut other = good.to_vec();
        other[3] = 5;
        assert!(sizes_hold(&other));
    }

    /// FLAC's comments and pictures say their lengths in 32 bits, and
    /// symphonia makes each as large before it reads it: a FLAC whose
    /// comment said 800 MB (found by `attack.rs`) had it made.
    #[test]
    fn a_flac_comment_or_picture_larger_than_its_block_is_refused() {
        let good = include_bytes!("../tests/films/tone.flac");
        assert!(sizes_hold(good));
        assert!(decode(good).is_ok_and(|s| !s.is_empty()));
        // The one comment, "encoder=…", its length at 67: 21 bytes.
        assert_eq!(good[67], 0x15);
        let mut bad = good.to_vec();
        bad[67..71].copy_from_slice(&0x3000_0000u32.to_le_bytes());
        assert!(!sizes_hold(&bad));
        assert_eq!(decode(&bad).unwrap_err(), "not a sound");
        // A picture after the stream information: its type, its media
        // type's length, its description's, four numbers, its bytes' length.
        let picture = |lengths: [u32; 3]| {
            let mut block = vec![6, 0, 0, 32];
            block.extend(3u32.to_be_bytes());
            block.extend(lengths[0].to_be_bytes());
            block.extend(lengths[1].to_be_bytes());
            block.extend([0; 16]);
            block.extend(lengths[2].to_be_bytes());
            let mut file = good.to_vec();
            file.splice(42..42, block);
            file
        };
        assert!(sizes_hold(&picture([0, 0, 0])));
        assert!(decode(&picture([0, 0, 0])).is_ok());
        for at in 0..3 {
            let mut lengths = [0; 3];
            lengths[at] = u32::MAX;
            assert!(!sizes_hold(&picture(lengths)), "{at}");
            assert_eq!(decode(&picture(lengths)).unwrap_err(), "not a sound");
        }
        for cut in 0..120 {
            let _ = sizes_hold(&good[..cut]);
        }
    }

    /// Matroska: symphonia makes an element's bytes, and a laced frame's,
    /// as large as they say before it reads them.
    #[test]
    fn an_element_or_a_frame_larger_than_what_holds_it_is_refused() {
        let good = include_bytes!("../tests/films/h264-opus.mkv");
        let films = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/films");
        for film in std::fs::read_dir(films).unwrap() {
            let path = film.unwrap().path();
            assert!(sizes_hold(&std::fs::read(&path).unwrap()), "{path:?}");
        }
        // An element at the end that says it is 2^50 bytes.
        let mut long = good.to_vec();
        long.extend([0xEC, 0x01, 0x04, 0, 0, 0, 0, 0, 0]);
        assert!(!sizes_hold(&long));
        // A codec's data of 2 MiB.
        // A size in eight bytes.
        let size = |n: usize| {
            let mut out = vec![0x01];
            out.extend(&(n as u64).to_be_bytes()[1..]);
            out
        };
        let private = |n: usize| {
            let mut e = vec![0x63, 0xA2];
            e.extend(size(n));
            e.resize(e.len() + n, 0);
            let mut tracks = vec![0x16, 0x54, 0xAE, 0x6B];
            tracks.extend(size(e.len()));
            tracks.extend(e);
            let mut file = vec![0x1A, 0x45, 0xDF, 0xA3, 0x80, 0x18, 0x53, 0x80, 0x67];
            file.extend(size(tracks.len()));
            file.extend(tracks);
            file
        };
        assert!(sizes_hold(&private(4096)));
        assert!(!sizes_hold(&private(2 << 20)));
        // Blocks: track 1, time 0, flags with EBML lacing, three frames.
        let block = |first: u8| vec![0x81, 0, 0, 0x06, 2, 0x80 | first, 0xBF, 1, 2, 3, 4, 5, 6];
        assert!(lace_holds(&block(2)).is_some());
        assert!(lace_holds(&block(0x7e)).is_none());
        // Xiph lacing that names more than there is.
        assert!(lace_holds(&[0x81, 0, 0, 0x02, 1, 255, 255, 3, 1, 2]).is_none());
        assert!(lace_holds(&[0x81, 0, 0, 0x02, 1, 2, 1, 2, 3]).is_some());
    }

    #[test]
    fn a_chunk_of_a_wav_larger_than_the_file_is_refused() {
        let good = wav();
        assert!(sizes_hold(&good));
        let mut bad = good[..12].to_vec();
        bad.extend(b"LIST");
        bad.extend(u32::MAX.to_le_bytes());
        bad.extend(b"INFO");
        bad.extend(&good[12..]);
        assert!(!sizes_hold(&bad));
        assert_eq!(decode(&bad).unwrap_err(), "not a sound");
    }

    /// A container may say a file holds millions of packets, each too
    /// short for a frame. Reading them all is work without end in sight;
    /// only so many are read.
    #[test]
    fn a_file_of_millions_of_empty_packets_ends_soon() {
        let mut file = include_bytes!("../tests/sounds/lpcm-v2-fpp-1.mp4").to_vec();
        let n = (MAX_BYTES - 1000) as u32;
        // One chunk of `n` packets of one byte each (a frame is 16).
        let mut set = |kind: &[u8], at: usize, value: &[u8]| {
            let i = file.windows(4).position(|w| w == kind).unwrap() + at;
            file[i..i + value.len()].copy_from_slice(value);
        };
        set(b"stts", 12, &n.to_be_bytes());
        set(b"stsz", 8, &[1u32.to_be_bytes(), n.to_be_bytes()].concat());
        set(b"stsc", 16, &n.to_be_bytes());
        let mdat = file.windows(4).position(|w| w == b"mdat").unwrap();
        file.truncate(mdat - 4);
        file.extend_from_slice(&(8 + n).to_be_bytes());
        file.extend_from_slice(b"mdat");
        file.resize(file.len() + n as usize, 0);
        assert!(file.len() <= MAX_BYTES);
        let started = std::time::Instant::now();
        assert!(decode(&file).is_ok_and(|s| s.is_empty()));
        let took = started.elapsed();
        assert!(took < std::time::Duration::from_secs(2), "{took:?}");
    }

    #[test]
    fn a_name_is_made_clean_and_held_to_what_a_server_takes() {
        use crate::names::{Problem as NameProblem, clean as clean_name, problem as name_problem};
        assert_eq!(clean_name("  a\tb \u{0}  c\n"), "a b c");
        assert_eq!(clean_name(" \u{7} "), "");
        assert_eq!(name_problem("klack", 32), None);
        assert_eq!(name_problem("", 32), Some(NameProblem::Empty));
        assert_eq!(
            name_problem(" \u{a0}\u{3000}", 32),
            Some(NameProblem::Empty)
        );
        assert_eq!(name_problem(&"x".repeat(33), 32), Some(NameProblem::Long));
        assert_eq!(name_problem(&"x".repeat(32), 32), None);
        // An emoji is one character, as the server counts.
        assert_eq!(name_problem(&"🎺".repeat(32), 32), None);
        for hidden in [
            "a\u{200b}b",
            "a\u{202e}b",
            "a\u{3164}b",
            "a\u{feff}",
            "a\u{e0041}",
        ] {
            assert_eq!(
                name_problem(hidden, 32),
                Some(NameProblem::Invisible),
                "{hidden:?}"
            );
        }
        // White space inside is allowed; a joiner is not (it is in the web's table).
        assert_eq!(name_problem("a  b", 32), None);
        assert_eq!(name_problem("a\u{200d}c", 32), Some(NameProblem::Invisible));
    }

    /// Ogg's checksum of a page (CRC-32, polynomial 0x04c11db7, no
    /// reflection) with its own four bytes zero.
    fn ogg_crc(page: &[u8]) -> u32 {
        let mut crc = 0u32;
        for &byte in page {
            crc ^= u32::from(byte) << 24;
            for _ in 0..8 {
                crc = if crc & 0x8000_0000 != 0 {
                    (crc << 1) ^ 0x04c1_1db7
                } else {
                    crc << 1
                };
            }
        }
        crc
    }

    /// A page of `serial` with `packets` whole in it, made right.
    fn ogg_page(serial: u32, first: bool, packets: &[Vec<u8>]) -> Vec<u8> {
        let mut table = Vec::new();
        for p in packets {
            table.extend(std::iter::repeat_n(255u8, p.len() / 255));
            table.push((p.len() % 255) as u8);
        }
        let mut page = b"OggS\0".to_vec();
        page.push(if first { 2 } else { 0 });
        page.extend(0u64.to_le_bytes());
        page.extend(serial.to_le_bytes());
        page.extend(0u32.to_le_bytes());
        page.extend(0u32.to_le_bytes());
        page.push(table.len() as u8);
        page.extend(table);
        for p in packets {
            page.extend(p);
        }
        let crc = ogg_crc(&page);
        page[22..26].copy_from_slice(&crc.to_le_bytes());
        page
    }

    /// `file`, an Ogg file, with the first packet for which `which` says
    /// yes made into what `make` makes of it, its page made right again.
    fn ogg_with(
        file: &[u8],
        which: impl Fn(&[u8]) -> bool,
        make: impl Fn(&[u8]) -> Vec<u8>,
    ) -> Vec<u8> {
        let mut at = 0;
        while at < file.len() {
            let n = usize::from(file[at + 26]);
            let table = &file[at + 27..at + 27 + n];
            let end = at + 27 + n + table.iter().map(|&b| usize::from(b)).sum::<usize>();
            let mut packets: Vec<Vec<u8>> = Vec::new();
            let mut cut = at + 27 + n;
            let mut len = 0;
            for &lace in table {
                len += usize::from(lace);
                if lace < 255 {
                    packets.push(file[cut..cut + len].to_vec());
                    cut += len;
                    len = 0;
                }
            }
            if let Some(i) = packets.iter().position(|p| which(p)) {
                packets[i] = make(&packets[i]);
                let serial = u32::from_le_bytes(file[at + 14..at + 18].try_into().unwrap());
                let mut page = ogg_page(serial, file[at + 5] & 2 != 0, &packets);
                page[5] = file[at + 5];
                page[6..14].copy_from_slice(&file[at + 6..at + 14]);
                page[18..22].copy_from_slice(&file[at + 18..at + 22]);
                page[22..26].copy_from_slice(&[0; 4]);
                let crc = ogg_crc(&page);
                page[22..26].copy_from_slice(&crc.to_le_bytes());
                return [&file[..at], &page, &file[end..]].concat();
            }
            at = end;
        }
        panic!("no such packet");
    }

    /// A block of comments: a vendor, and these, each with the length it
    /// states (which may be more than it has).
    fn comment_block(comments: &[(u32, &[u8])]) -> Vec<u8> {
        let mut out = 4u32.to_le_bytes().to_vec();
        out.extend(b"test");
        out.extend((comments.len() as u32).to_le_bytes());
        for (len, text) in comments {
            out.extend(len.to_le_bytes());
            out.extend(*text);
        }
        out
    }

    /// `METADATA_BLOCK_PICTURE=` and a FLAC picture block in base64: its
    /// type, a media type that says it is `media` long, and nothing more.
    fn picture_comment(media: u32) -> Vec<u8> {
        let mut block = 3u32.to_be_bytes().to_vec();
        block.extend(media.to_be_bytes());
        block.extend([0; 2]);
        let table = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut text = b"METADATA_BLOCK_PICTURE=".to_vec();
        for chunk in block.chunks(3) {
            let n =
                chunk.iter().fold(0u32, |n, &b| (n << 8) | u32::from(b)) << (8 * (3 - chunk.len()));
            for i in 0..=chunk.len() {
                text.push(table[(n >> (18 - 6 * i) & 63) as usize]);
            }
        }
        text
    }

    /// Ogg's Vorbis, Opus and FLAC streams say how long a comment is in 32
    /// bits, and symphonia makes a buffer of that size before it reads the
    /// comment, as for FLAC's own: held to the packet, with the pictures
    /// in the comments held to theirs. (Each page carries a checksum, so
    /// the files are made right, not damaged.)
    #[test]
    fn an_ogg_comment_or_a_picture_in_one_larger_than_its_packet_is_refused() {
        let vorbis = include_bytes!("../tests/films/tone.ogg");
        let opus = include_bytes!("../tests/films/tone.opus");
        let flac = include_bytes!("../tests/films/tone-flac.oga");
        let is_vorbis = |p: &[u8]| p.starts_with(b"\x03vorbis");
        let is_opus = |p: &[u8]| p.starts_with(b"OpusTags");
        let is_flac = |p: &[u8]| p.first().is_some_and(|b| b & 0x7f == 4);
        let flac_block = |block: Vec<u8>| {
            move |p: &[u8]| {
                let mut out = vec![p[0], 0, (block.len() >> 8) as u8, block.len() as u8];
                out.extend(&block);
                out
            }
        };
        let honest = comment_block(&[(9, b"TITLE=test")]);
        // The files as made right again read, and say what they said.
        for (file, which, mark) in [
            (
                &vorbis[..],
                &is_vorbis as &dyn Fn(&[u8]) -> bool,
                &b"\x03vorbis"[..],
            ),
            (&opus[..], &is_opus, b"OpusTags"),
        ] {
            let same = ogg_with(file, which, |p| p.to_vec());
            assert_eq!(&same[..], file);
            let mut tag = mark.to_vec();
            tag.extend(&honest);
            let good = ogg_with(file, which, |_| tag.clone());
            assert!(sizes_hold(&good));
            assert!(decode(&good).is_ok_and(|s| !s.is_empty()), "{mark:?}");
            // A comment that says more than the packet has.
            for lie in [0x7fff_fff0u32, u32::MAX, 5000] {
                let mut bad = mark.to_vec();
                bad.extend(comment_block(&[(lie, b"TITLE=test")]));
                let bad = ogg_with(file, which, |_| bad.clone());
                assert!(!sizes_hold(&bad), "{mark:?} {lie}");
                assert_eq!(decode(&bad).unwrap_err(), "not a sound", "{mark:?} {lie}");
            }
            // A picture in a comment, whose block says more than it has,
            // in each of its three lengths' places: only the first here.
            let text = picture_comment(u32::MAX);
            let mut bad = mark.to_vec();
            bad.extend(comment_block(&[(text.len() as u32, &text)]));
            let bad = ogg_with(file, which, |_| bad.clone());
            assert!(!sizes_hold(&bad), "{mark:?} picture");
            assert_eq!(decode(&bad).unwrap_err(), "not a sound");
            // The same with a key in other letters (and one whose lower
            // case is another letter's: the Kelvin sign is a K).
            for key in [
                &b"metadata_block_picture"[..],
                "METADATA_BLOC\u{212a}_PICTURE".as_bytes(),
            ] {
                let mut text = text.clone();
                text.splice(..22, key.iter().copied());
                let mut bad = mark.to_vec();
                bad.extend(comment_block(&[(text.len() as u32, &text)]));
                assert!(!sizes_hold(&ogg_with(file, which, |_| bad.clone())));
            }
            // A picture that is no base64, or short, is not one.
            let mut other = mark.to_vec();
            other.extend(comment_block(&[
                (27, b"METADATA_BLOCK_PICTURE=!!!!"),
                (23, b"METADATA_BLOCK_PICTURE="),
            ]));
            assert!(sizes_hold(&ogg_with(file, which, |_| other.clone())));
        }
        // FLAC in Ogg: the metadata blocks after its first packet.
        assert!(sizes_hold(flac));
        assert!(decode(flac).is_ok_and(|s| !s.is_empty()));
        let same = ogg_with(flac, is_flac, |p| p.to_vec());
        assert_eq!(&same[..], &flac[..]);
        let lie = flac_block(comment_block(&[(u32::MAX, b"TITLE=test")]));
        let bad = ogg_with(flac, is_flac, &lie);
        assert!(!sizes_hold(&bad));
        assert_eq!(decode(&bad).unwrap_err(), "not a sound");
        let text = picture_comment(u32::MAX);
        let bad = ogg_with(
            flac,
            is_flac,
            flac_block(comment_block(&[(text.len() as u32, &text)])),
        );
        assert!(!sizes_hold(&bad));
        // Its picture block: the media type's length, the description's.
        let mut block = vec![0, 0, 0, 3];
        block.extend(u32::MAX.to_be_bytes());
        let bad = ogg_with(flac, is_flac, |p| {
            let mut out = vec![(p[0] & 0x80) | 6, 0, 0, block.len() as u8];
            out.extend(&block);
            out
        });
        assert!(!sizes_hold(&bad));
    }

    /// A packet of comments over two pages is held to both of them, and
    /// what is no comment, or in a stream of another kind, is left alone.
    #[test]
    fn an_ogg_comment_over_several_pages_is_held_to_all_of_them() {
        // A page (its checksum is not looked at by what is tested here)
        // of `serial` holding `body` in segments of `lacing`.
        let page = |serial: u32, lacing: &[u8], body: &[u8]| {
            let mut out = b"OggS\0\0".to_vec();
            out.extend([0; 8]);
            out.extend(serial.to_le_bytes());
            out.extend([0; 8]);
            out.push(lacing.len() as u8);
            out.extend(lacing);
            out.extend(body);
            out
        };
        // The packet: 7 + 4 + 4 + 4 + 4 bytes of head and one comment of 300.
        let mut packet = b"\x03vorbis".to_vec();
        packet.extend(comment_block(&[(300, &[b'x'; 300])]));
        assert_eq!(packet.len(), 323);
        // Over two pages: 255 and 68 bytes, the first segment goes on.
        let split = |packet: &[u8], serial: u32| {
            let mut file = page(serial, &[255], &packet[..255]);
            let rest = &packet[255..];
            file.extend(page(serial, &[rest.len() as u8], rest));
            file
        };
        assert!(ogg_holds(&split(&packet, 7)));
        // The comment says 300 and the packet has 285 - 23.
        assert!(!ogg_holds(&split(&packet[..285], 7)));
        // Another stream's pages between them do not mix the two.
        let mut mixed = page(7, &[255], &packet[..255]);
        mixed.extend(page(1, &[3], b"abc"));
        mixed.extend(page(7, &[68], &packet[255..]));
        assert!(ogg_holds(&mixed));
        // Bytes that are no page, and pages cut anywhere, are no panic.
        let file = split(&packet, 7);
        for n in 0..file.len() {
            let _ = ogg_holds(&file[..n]);
        }
        assert!(ogg_holds(b"OggS"));
        assert!(ogg_holds(&[b"OggS".as_slice(), &[0; 30]].concat()));
        assert!(ogg_holds(
            &[
                b"OggS".as_slice(),
                &[
                    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 255
                ]
            ]
            .concat()
        ));
        // Something that is none of the three is left to say what it likes.
        let mut other = b"\x05vorbis".to_vec();
        other.extend(comment_block(&[(u32::MAX, b"x")]));
        assert!(ogg_holds(&page(7, &[other.len() as u8], &other)));
    }

    /// The known gap named AIFF's reader as one that allocates by lengths
    /// a file states. It is not in this program: symphonia is built here
    /// without its `aiff` feature, so a file in AIFF is no sound, whatever
    /// it states, and costs no more than a file of that size. Measured, so
    /// that a build with the feature (whose reader makes a buffer for its
    /// sound's packet, of 1152 frames) is looked at again.
    #[test]
    fn an_aiff_is_no_sound_here_and_states_sizes_for_nothing() {
        let aiff = |chunks_before: &[u8], ssnd_len: u32, form: &[u8; 4], channels: i16| {
            let mut comm = channels.to_be_bytes().to_vec();
            comm.extend(1_000_000u32.to_be_bytes());
            comm.extend(16i16.to_be_bytes());
            comm.extend([0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0]);
            if form == b"AIFC" {
                comm.extend(b"NONE\x04none");
            }
            let mut body = form.to_vec();
            body.extend(chunks_before);
            body.extend(b"COMM");
            body.extend((comm.len() as u32).to_be_bytes());
            body.extend(comm);
            body.extend(b"SSND");
            body.extend(ssnd_len.to_be_bytes());
            body.extend([0; 8]);
            for i in 0..4000i32 {
                body.extend(((i * 7 % 2000 - 1000) as i16).to_be_bytes());
            }
            let mut out = b"FORM".to_vec();
            out.extend((body.len() as u32).to_be_bytes());
            out.extend(body);
            out
        };
        let mut text = b"ANNO".to_vec();
        text.extend(u32::MAX.to_be_bytes());
        let mut name = b"NAME".to_vec();
        name.extend(0x7fff_fff0u32.to_be_bytes());
        for form in [b"AIFF", b"AIFC"] {
            for (file, what) in [
                (aiff(&[], 8 + 8000, form, 1), "as it should be"),
                (aiff(&[], u32::MAX, form, 2), "a sound of 4 GiB"),
                (
                    aiff(&[], 0x7fff_fff0, form, 32),
                    "a sound of 2 GiB, 32 channels",
                ),
                (aiff(&text, 8 + 8000, form, 1), "an annotation of 4 GiB"),
                (aiff(&name, 8 + 8000, form, 1), "a name of 2 GiB"),
            ] {
                let (out, peak) = crate::attack::peak_of(|| decode(&file));
                assert_eq!(out.unwrap_err(), "not a sound", "{form:?} {what}");
                assert!(peak < 4 << 20, "{form:?} {what}: {peak} bytes at once");
            }
        }
    }

    fn element(id: &[u8], body: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.push(0x01);
        out.extend_from_slice(&(body.len() as u64).to_be_bytes()[1..]);
        out.extend_from_slice(body);
        out
    }

    fn webm_that_claims_a_terabyte() -> Vec<u8> {
        let mut codec = vec![0x86, 0x01];
        codec.extend_from_slice(&(1u64 << 40).to_be_bytes()[1..]);
        let entry = [element(&[0xd7], &[1]), element(&[0x83], &[2]), codec].concat();
        // The elements around it claim more still: the reader holds an
        // element to the end of the one it is in.
        let claiming = |id: &[u8], bits: u32, body: &[u8]| {
            let mut out = id.to_vec();
            out.push(0x01);
            out.extend_from_slice(&(1u64 << bits).to_be_bytes()[1..]);
            out.extend_from_slice(body);
            out
        };
        let tracks = claiming(
            &[0x16, 0x54, 0xae, 0x6b],
            42,
            &claiming(&[0xae], 41, &entry),
        );
        let mut file = element(&[0x1a, 0x45, 0xdf, 0xa3], &element(&[0x42, 0x82], b"webm"));
        // The segment, of no stated length.
        file.extend_from_slice(&[0x18, 0x53, 0x80, 0x67, 0xff]);
        file.extend_from_slice(&tracks);
        file.resize(4096, 0);
        file
    }

    #[test]
    fn r2_18_a_webm_that_claims_a_terabyte_is_refused_and_nothing_aborts() {
        const CHILD: &str = "SCHATTER_R2_18_1_CHILD";
        if std::env::var_os(CHILD).is_some() {
            assert!(decode(&webm_that_claims_a_terabyte()).is_err());
            // Nor behind bytes that look like the start of an MP3, which is
            // all a server asks of a sound.
            let mut behind = vec![0xff, 0xfb, 0x90, 0x00];
            behind.extend_from_slice(&webm_that_claims_a_terabyte());
            let _ = decode(&behind);
            return;
        }
        let exe = std::env::current_exe().unwrap();
        let out = std::process::Command::new(exe)
            .args([
                "--exact",
                "sounds::tests::r2_18_a_webm_that_claims_a_terabyte_is_refused_and_nothing_aborts",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{:?}: {said}", out.status);
        assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"));
    }

    #[test]
    fn r2_18_an_honest_webm_still_plays() {
        for (name, file) in [
            (
                "opus",
                &include_bytes!("../tests/sounds/tone-opus.webm")[..],
            ),
            ("vorbis", include_bytes!("../tests/sounds/tone-vorbis.webm")),
            (
                "live",
                include_bytes!("../tests/sounds/tone-opus-live.webm"),
            ),
        ] {
            let sound = decode(file).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(
                (46_000..=50_000).contains(&sound.len()),
                "{name}: {}",
                sound.len()
            );
            let peak = sound.iter().fold(0f32, |m, s| m.max(s.abs()));
            assert!(peak > 0.05 && peak <= 1.0, "{name}: {peak}");
            // Cut anywhere or damaged anywhere, it ends and nothing panics.
            for n in (0..file.len()).step_by(23) {
                let _ = decode(&file[..n]);
            }
            for i in (0..file.len().min(700)).chain((700..file.len()).step_by(61)) {
                let mut damaged = file.to_vec();
                damaged[i] = damaged[i].wrapping_mul(31).wrapping_add(7);
                let _ = decode(&damaged);
                damaged[i] = 0xff;
                let _ = decode(&damaged);
            }
        }
    }
}
