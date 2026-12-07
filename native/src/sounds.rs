//! The soundboard's sounds: a file in what the server takes (Ogg, WAV,
//! FLAC, WebM, MP4, MP3) made into mono at 48 kHz, to be mixed into what
//! the microphone sends and played here.
//!
//! A sound is anyone's file: at most [`MAX_BYTES`] are read and at most
//! [`MAX_SECONDS`] of it are kept; what does not decode ends the sound
//! where it is; nothing in it can make this panic or grow beyond that.

use std::io::Cursor;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_OPUS, DecoderOptions};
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

/// The largest file played in the chat, and the most of it that is
/// played: more than a sound of the soundboard, less than the web client's
/// player takes. A longer one is not played, never played in part.
pub const CHAT_BYTES: usize = 16 << 20;
pub const CHAT_SECONDS: usize = 180;

/// The sound in `data` as mono samples at 48 kHz, or why not.
pub fn decode(data: &[u8]) -> Result<Vec<f32>, String> {
    if data.len() > MAX_BYTES {
        return Err("too large".into());
    }
    // catch_unwind: a decoder of somebody else's making meets anyone's file.
    std::panic::catch_unwind(|| decode_inner(data, MAX_SAMPLES))
        .unwrap_or_else(|_| Err("not a sound".into()))
}

/// The sound of a file of the chat, as [`decode`] makes it, for as long as
/// [`CHAT_SECONDS`]: what is longer is refused, not cut. The same decoder,
/// with the same guards.
pub fn decode_chat(data: &[u8]) -> Result<Vec<f32>, String> {
    if data.len() > CHAT_BYTES {
        return Err("too large".into());
    }
    let most = RATE as usize * CHAT_SECONDS;
    let samples = std::panic::catch_unwind(|| decode_inner(data, most))
        .unwrap_or_else(|_| Err("not a sound".into()))?;
    // A file cut at the end of its room is one that is longer (the cut may
    // fall a few samples short once the rate is made 48 kHz).
    if samples.len() >= most - most / 1000 {
        return Err("too long".into());
    }
    Ok(samples)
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
    // decoder allocates by it at once.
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
/// sizes can be that large; Ogg, FLAC and MP3 state none above 32 bits.
fn sizes_hold(data: &[u8]) -> bool {
    // Symphonia looks for the first mark of a format it knows within the
    // first MiB, wherever it stands, and reads from there: what comes
    // before a file's own start does not hide it.
    let most = data.len().min(PROBE_SEARCH);
    for at in 0..most {
        let rest = &data[at..];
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
        // Another format's reader, whose sizes are of 32 bits at most.
        if rest.starts_with(b"OggS") || rest.starts_with(b"fLaC") || rest.starts_with(b"FORM") {
            return true;
        }
    }
    true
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
                    table_fits(body, 8, 4) && body[12..].chunks_exact(4).all(|b| within(b, file))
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
    fn a_sound_of_the_chat_is_played_up_to_three_minutes_and_never_in_part() {
        // A minute is played, whole: more than the soundboard keeps.
        let minute = decode_chat(&silence(60, 8_000)).unwrap();
        assert!(minute.len() > MAX_SAMPLES);
        assert_eq!(minute.len(), 60 * 48_000);
        // The soundboard still keeps 30 seconds, and cuts there.
        assert_eq!(decode(&silence(60, 8_000)).unwrap().len(), MAX_SAMPLES);
        // Beyond three minutes it is refused, not cut.
        assert_eq!(
            decode_chat(&silence(190, 8_000)).unwrap_err(),
            "too long".to_string()
        );
        // And what is no sound is none, with no panic.
        assert!(decode_chat(b"RIFFnot really").is_err());
        assert_eq!(
            decode_chat(&vec![0u8; CHAT_BYTES + 1]).unwrap_err(),
            "too large"
        );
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
                assert_eq!(decode_chat(&bad).unwrap_err(), "not a sound");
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
}
