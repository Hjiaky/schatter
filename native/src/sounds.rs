//! The soundboard's sounds: a file in what the server takes (Ogg, WAV,
//! FLAC, WebM, MP4, MP3) made into mono at 48 kHz, to be mixed into what
//! the microphone sends and played here.
//!
//! A sound is anyone's file: at most [`MAX_BYTES`] are read and at most
//! [`MAX_SECONDS`] of it are kept; what does not decode ends the sound
//! where it is; nothing in it can make this panic or grow beyond that.
//!
//! Two kinds of file are not read by symphonia (R2-18-1). Its Matroska
//! reader makes room for as many bytes as an element says it has, before
//! it reads one, and its WAV reader does so for a tag in a `LIST` chunk: a
//! file of 4 kB that claims a terabyte ends the process. So a WebM is read
//! here ([`webm`]: Opus and Vorbis, which is what WebM holds), and of a WAV
//! only the format and the samples are handed on ([`plain_wav`]). Neither
//! reader is among those a file is offered to ([`probe`]), so no file gets
//! to them by starting with other bytes.

use std::io::Cursor;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{
    CODEC_TYPE_OPUS, CODEC_TYPE_VORBIS, CodecParameters, DecoderOptions,
};
use symphonia::core::formats::{FormatOptions, FormatReader, Packet};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::{Hint, Probe};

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

/// The sound in `data` as mono samples at 48 kHz, or why not.
pub fn decode(data: &[u8]) -> Result<Vec<f32>, String> {
    if data.len() > MAX_BYTES {
        return Err("too large".into());
    }
    // catch_unwind: a decoder of somebody else's making meets anyone's file.
    std::panic::catch_unwind(|| decode_inner(data)).unwrap_or_else(|_| Err("not a sound".into()))
}

/// The readers a file is offered to: Ogg, FLAC, MP4, MP3 and AAC. Not
/// WAV and not Matroska, which allocate by what a file claims.
fn probe() -> &'static Probe {
    static PROBE: std::sync::OnceLock<Probe> = std::sync::OnceLock::new();
    PROBE.get_or_init(|| {
        use symphonia::default::formats::{
            AdtsReader, FlacReader, IsoMp4Reader, MpaReader, OggReader,
        };
        let mut probe = Probe::default();
        probe.register_all::<OggReader>();
        probe.register_all::<FlacReader>();
        probe.register_all::<IsoMp4Reader>();
        probe.register_all::<MpaReader>();
        probe.register_all::<AdtsReader>();
        probe
    })
}

fn stream(data: Vec<u8>) -> MediaSourceStream {
    MediaSourceStream::new(Box::new(Cursor::new(data)), Default::default())
}

/// `data` without an ID3v2 tag at its start: ten bytes that say how many
/// follow. What is behind it is the sound.
fn past_id3(data: &[u8]) -> &[u8] {
    let Some(&[b'I', b'D', b'3', _, _, flags, a, b, c, d]) = data.first_chunk::<10>() else {
        return data;
    };
    if (a | b | c | d) & 0x80 != 0 {
        return data;
    }
    let size = usize::from(a) << 21 | usize::from(b) << 14 | usize::from(c) << 7 | usize::from(d);
    let footer = if flags & 0x10 != 0 { 10 } else { 0 };
    data.get(10 + size + footer..).unwrap_or(&[])
}

fn decode_inner(data: &[u8]) -> Result<Vec<f32>, String> {
    let not_a_sound = || "not a sound".to_string();
    if data.starts_with(&EBML) {
        let file = webm(data).ok_or_else(not_a_sound)?;
        let mut packets = file.packets.iter();
        let mut next = || Some(Packet::new_from_slice(0, 0, 0, packets.next()?));
        return match file.codec {
            WebmCodec::Opus => Ok(opus_to_mono(file.channels, &mut next)?),
            WebmCodec::Vorbis { extra, rate } => {
                let mut params = CodecParameters::new();
                params.for_codec(CODEC_TYPE_VORBIS).with_extra_data(extra);
                to_mono(&params, rate.clamp(8_000, 192_000), &mut next)
            }
        };
    }
    let mut format: Box<dyn FormatReader> = if data.starts_with(b"RIFF") {
        let plain = plain_wav(data).ok_or_else(not_a_sound)?;
        let reader = symphonia::default::formats::WavReader::try_new(
            stream(plain),
            &FormatOptions::default(),
        )
        .map_err(|_| not_a_sound())?;
        Box::new(reader)
    } else {
        probe()
            .format(
                &Hint::new(),
                stream(past_id3(data).to_vec()),
                &FormatOptions::default(),
                &MetadataOptions::default(),
            )
            .map_err(|_| not_a_sound())?
            .format
    };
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
    let mut next = || loop {
        let packet = format.next_packet().ok()?;
        if packet.track_id() == track.id {
            return Some(packet);
        }
    };
    if track.codec_params.codec == CODEC_TYPE_OPUS {
        return opus_to_mono(channels, &mut next);
    }
    to_mono(&track.codec_params, rate, &mut next)
}

/// Opus packets, which libopus decodes: always 48 kHz once decoded.
fn opus_to_mono(
    channels: usize,
    next: &mut dyn FnMut() -> Option<Packet>,
) -> Result<Vec<f32>, String> {
    let mut mono: Vec<f32> = Vec::new();
    let opus_channels = if channels >= 2 {
        opus::Channels::Stereo
    } else {
        opus::Channels::Mono
    };
    let n = if channels >= 2 { 2 } else { 1 };
    let mut decoder = opus::Decoder::new(RATE, opus_channels).map_err(|e| e.to_string())?;
    let mut pcm = vec![0f32; 5760 * n];
    for _ in 0..MAX_PACKETS {
        if mono.len() >= MAX_SAMPLES {
            break;
        }
        let Some(packet) = next() else {
            break;
        };
        let Ok(got) = decoder.decode_float(&packet.data, &mut pcm, false) else {
            break;
        };
        for frame in pcm[..got * n].chunks_exact(n) {
            mono.push(frame.iter().sum::<f32>() / n as f32);
        }
    }
    mono.truncate(MAX_SAMPLES);
    Ok(mono)
}

/// Packets of any other codec, which symphonia decodes, at `rate`.
fn to_mono(
    params: &CodecParameters,
    rate: u32,
    next: &mut dyn FnMut() -> Option<Packet>,
) -> Result<Vec<f32>, String> {
    let mut mono: Vec<f32> = Vec::new();
    let room = |rate: u32| (MAX_SAMPLES as u64 * u64::from(rate) / u64::from(RATE)) as usize;
    // What the file says is checked before a decoder is made of it: the
    // decoder allocates by it at once.
    if params
        .max_frames_per_packet
        .is_some_and(|n| n > MAX_FRAMES_PER_PACKET)
        || params
            .frames_per_block
            .is_some_and(|n| n > MAX_FRAMES_PER_PACKET)
    {
        return Err("a kind of sound that cannot be played".into());
    }
    let mut decoder = symphonia::default::get_codecs()
        .make(params, &DecoderOptions::default())
        .map_err(|_| "a kind of sound that cannot be played".to_string())?;
    let limit = room(rate);
    let mut decoded_total = 0u64;
    let mut buffer: Option<SampleBuffer<f32>> = None;
    for _ in 0..MAX_PACKETS {
        if mono.len() >= limit {
            break;
        }
        let Some(packet) = next() else {
            break;
        };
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
    Ok(resample(&mono, rate))
}

// ------------------------------------------------------------- containers
//
// Read here, from a slice: every length a file states is held to the bytes
// that are there before anything is done with it, and nothing is allocated
// by it.

/// Of a WAV, what a decoder needs and nothing else: the `fmt ` chunk, a
/// `fact` chunk, and the samples that are there, under lengths counted
/// here. Tags (`LIST`) and whatever else a file brings are left out.
fn plain_wav(data: &[u8]) -> Option<Vec<u8>> {
    if data.get(8..12)? != b"WAVE" {
        return None;
    }
    let (mut fmt, mut fact, mut samples) = (None, None, None);
    let mut at = 12usize;
    while let Some(head) = data.get(at..at.checked_add(8)?) {
        let (id, size) = head.split_at(4);
        let size = u32::from_le_bytes(size.try_into().ok()?) as usize;
        let body = at + 8;
        let rest = data.get(body..)?;
        match id {
            b"data" => {
                // A file cut short plays as far as it goes.
                samples = Some(&rest[..size.min(rest.len())]);
                break;
            }
            b"fmt " if (16..=64).contains(&size) => fmt = Some(rest.get(..size)?),
            b"fact" if size == 4 => fact = Some(rest.get(..size)?),
            _ => {}
        }
        // Chunks start on even bytes.
        at = body.checked_add(size)?.checked_add(size & 1)?;
    }
    let (fmt, samples) = (fmt?, samples?);
    let mut out = Vec::with_capacity(samples.len() + 128);
    let chunk = |out: &mut Vec<u8>, id: &[u8; 4], body: &[u8]| {
        out.extend_from_slice(id);
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(body);
        if body.len() % 2 == 1 {
            out.push(0);
        }
    };
    out.extend_from_slice(b"RIFF\0\0\0\0WAVE");
    chunk(&mut out, b"fmt ", fmt);
    if let Some(fact) = fact {
        chunk(&mut out, b"fact", fact);
    }
    chunk(&mut out, b"data", samples);
    let total = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&total.to_le_bytes());
    Some(out)
}

/// The first bytes of a WebM, as of any Matroska file.
const EBML: [u8; 4] = [0x1a, 0x45, 0xdf, 0xa3];
/// Elements looked at in one file. Each takes at least two bytes, so the
/// file's size is an end already; this is one in steps.
const MAX_ELEMENTS: usize = 1 << 20;

enum WebmCodec {
    Opus,
    /// The identification and setup headers, as symphonia's decoder takes
    /// them, and the rate the first of them names.
    Vorbis {
        extra: Box<[u8]>,
        rate: u32,
    },
}

/// The sound of a WebM: the packets of its first audio track.
struct Webm<'a> {
    codec: WebmCodec,
    channels: usize,
    packets: Vec<&'a [u8]>,
}

/// An element's id at `at`: one to four bytes, their number said by the
/// zero bits the first one starts with. With how many bytes it took.
fn ebml_id(data: &[u8], at: usize) -> Option<(u32, usize)> {
    let first = *data.get(at)?;
    let more = first.leading_zeros() as usize;
    if more > 3 {
        return None;
    }
    let mut id = u32::from(first);
    for byte in data.get(at + 1..at + 1 + more)? {
        id = id << 8 | u32::from(*byte);
    }
    Some((id, more + 1))
}

/// A length at `at`: one to eight bytes. `None` inside for one the file
/// does not state (all bits set). With how many bytes it took.
fn ebml_size(data: &[u8], at: usize) -> Option<(Option<u64>, usize)> {
    let first = *data.get(at)?;
    let more = first.leading_zeros() as usize;
    if more > 7 {
        return None;
    }
    let mut value = u64::from(first) & (0xff >> (more + 1));
    for byte in data.get(at + 1..at + 1 + more)? {
        value = value << 8 | u64::from(*byte);
    }
    let unknown = value == (1u64 << (7 * (more + 1))) - 1;
    Some(((!unknown).then_some(value), more + 1))
}

/// The element at `at`: its id, its body if the file states a length and
/// holds that many bytes, where its body starts, and where it ends.
fn ebml_element(data: &[u8], at: usize) -> Option<(u32, Option<&[u8]>, usize)> {
    let (id, n) = ebml_id(data, at)?;
    let (size, m) = ebml_size(data, at + n)?;
    let start = at + n + m;
    let body = size
        .and_then(|size| usize::try_from(size).ok())
        .and_then(|size| data.get(start..start.checked_add(size)?));
    Some((id, body, start))
}

/// The elements directly inside `body`, each with a stated length that
/// fits: what is beyond the first that does not is not looked at.
fn ebml_children(body: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let (id, inner, start) = ebml_element(body, at)?;
        let inner = inner?;
        at = start + inner.len();
        Some((id, inner))
    })
    .take(MAX_ELEMENTS)
}

fn ebml_uint(body: &[u8]) -> Option<u64> {
    (body.len() <= 8).then(|| body.iter().fold(0, |n, b| n << 8 | u64::from(*b)))
}

/// What a track entry says of an audio track this can play: its number,
/// its codec and its channels.
fn webm_track(entry: &[u8]) -> Option<(u64, WebmCodec, usize)> {
    let (mut number, mut kind, mut codec, mut private, mut channels) = (None, None, None, None, 1);
    for (id, body) in ebml_children(entry) {
        match id {
            0xd7 => number = ebml_uint(body),
            0x83 => kind = ebml_uint(body),
            0x86 => codec = Some(body),
            0x63a2 => private = Some(body),
            0xe1 => {
                for (id, body) in ebml_children(body) {
                    if id == 0x9f {
                        channels = ebml_uint(body)?.clamp(1, 8) as usize;
                    }
                }
            }
            // Compressed or encrypted: not what this reads.
            0x6d80 => return None,
            _ => {}
        }
    }
    if kind? != 2 {
        return None;
    }
    // A name may end in zero bytes.
    let name = codec?.split(|b| *b == 0).next()?;
    let codec = match name {
        b"A_OPUS" => WebmCodec::Opus,
        b"A_VORBIS" => vorbis_headers(private?)?,
        _ => return None,
    };
    Some((number?, codec, channels))
}

/// Lengths as Xiph writes them: bytes that add up, the first below 255
/// ending each. `count` of them from `at`, and where they end.
fn xiph_sizes(data: &[u8], mut at: usize, count: usize) -> Option<(Vec<usize>, usize)> {
    let mut sizes = Vec::with_capacity(count.min(256));
    let mut size = 0usize;
    while sizes.len() < count {
        let byte = *data.get(at)?;
        at += 1;
        size += usize::from(byte);
        if byte != 255 {
            sizes.push(size);
            size = 0;
        }
    }
    Some((sizes, at))
}

/// Vorbis in Matroska brings its three headers in one piece: how many
/// there are less one, the lengths of all but the last, then the headers.
/// The decoder is given the first (identification) and the third (setup).
fn vorbis_headers(private: &[u8]) -> Option<WebmCodec> {
    if *private.first()? != 2 {
        return None;
    }
    let (sizes, at) = xiph_sizes(private, 1, 2)?;
    let ident = private.get(at..at.checked_add(sizes[0])?)?;
    let setup = private.get(at.checked_add(sizes[0])?.checked_add(sizes[1])?..)?;
    // 1, "vorbis", a version, the channels, the rate.
    let rate = u32::from_le_bytes(ident.get(12..16)?.try_into().ok()?);
    if ident.first() != Some(&1) || setup.first() != Some(&5) {
        return None;
    }
    Some(WebmCodec::Vorbis {
        extra: [ident, setup].concat().into_boxed_slice(),
        rate,
    })
}

/// The frames of one block of track `wanted`, added to `packets`: after
/// the track's number, a time and flags there is one frame, or several
/// laced in one of three ways.
fn webm_block<'a>(block: &'a [u8], wanted: u64, packets: &mut Vec<&'a [u8]>) -> Option<()> {
    let (track, n) = ebml_size(block, 0)?;
    if track? != wanted {
        return Some(());
    }
    let flags = *block.get(n + 2)?;
    let mut at = n + 3;
    let lacing = (flags >> 1) & 3;
    if lacing == 0 {
        packets.push(block.get(at..)?);
        return Some(());
    }
    let count = usize::from(*block.get(at)?) + 1;
    at += 1;
    let sizes: Vec<usize> = match lacing {
        // Xiph.
        1 => {
            let (sizes, end) = xiph_sizes(block, at, count - 1)?;
            at = end;
            sizes
        }
        // All of one size.
        2 => {
            let rest = block.len().checked_sub(at)?;
            if rest % count != 0 {
                return None;
            }
            vec![rest / count; count - 1]
        }
        // EBML: the first length, then each as a difference to the last.
        _ => {
            let mut sizes = Vec::with_capacity(count - 1);
            let mut last = 0i64;
            for i in 0..count - 1 {
                let (value, n) = ebml_size(block, at)?;
                // An unstated length is no length; as a difference it is
                // the largest there is, which no frame is.
                let value = i64::try_from(value?).ok()?;
                at += n;
                last = if i == 0 {
                    value
                } else {
                    last.checked_add(value - ((1i64 << (7 * n - 1)) - 1))?
                };
                sizes.push(usize::try_from(last).ok()?);
            }
            sizes
        }
    };
    for size in sizes {
        packets.push(block.get(at..at.checked_add(size)?)?);
        at += size;
    }
    packets.push(block.get(at..)?);
    Some(())
}

/// Reads a WebM: the first audio track in Opus or Vorbis, and its packets
/// in the order they are in the file. The segment, its clusters and their
/// block groups are stepped into, with or without a stated length (a
/// recording has none); everything else is stepped over by its length,
/// and where a length is missing or more than the file holds, the sound
/// ends there. `None` for a file with no such track.
fn webm(data: &[u8]) -> Option<Webm<'_>> {
    let (id, header, start) = ebml_element(data, 0)?;
    if id != u32::from_be_bytes(EBML) {
        return None;
    }
    let mut at = start + header?.len();
    let mut track: Option<(u64, WebmCodec, usize)> = None;
    let mut packets = Vec::new();
    for _ in 0..MAX_ELEMENTS {
        let Some((id, body, start)) = ebml_element(data, at) else {
            break;
        };
        match (id, body) {
            // Segment, tracks, cluster, block group: what is in them is
            // next, whatever length they state.
            (0x1853_8067 | 0x1654_ae6b | 0x1f43_b675 | 0xa0, _) => {
                at = start;
                continue;
            }
            (0xae, Some(entry)) if track.is_none() => track = webm_track(entry),
            // A block, alone or in a group.
            (0xa3 | 0xa1, Some(block)) => {
                if let Some((wanted, ..)) = &track
                    && packets.len() < MAX_PACKETS
                    && webm_block(block, *wanted, &mut packets).is_none()
                {
                    break;
                }
            }
            (_, Some(_)) => {}
            (_, None) => break,
        }
        at = start + body.map_or(0, <[u8]>::len);
    }
    packets.truncate(MAX_PACKETS);
    let (_, codec, channels) = track?;
    Some(Webm {
        codec,
        channels,
        packets,
    })
}

/// From `rate` to 48 kHz, by straight lines between samples: enough for a
/// sound of the soundboard.
fn resample(input: &[f32], rate: u32) -> Vec<f32> {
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
    (0..out_len.min(MAX_SAMPLES))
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

    /// An EBML element: its id, its length as eight bytes, its body.
    fn element(id: &[u8], body: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.push(0x01);
        out.extend_from_slice(&(body.len() as u64).to_be_bytes()[1..]);
        out.extend_from_slice(body);
        out
    }

    /// A WebM whose one track names its codec in 2^40 bytes, of which the
    /// file holds none.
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

    /// R2-18-1: symphonia's Matroska reader makes room for as many bytes
    /// as an element says it has before it reads one; a terabyte ends the
    /// process, which no `catch_unwind` sees. Run in a child copy of the
    /// test binary, as above.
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

    /// Honest WebM files still play: Opus and Vorbis as ffmpeg writes
    /// them (`ffmpeg -f lavfi -i sine=frequency=440:duration=1 -c:a libopus`
    /// or `libvorbis`), and Opus as a recording is written, with a segment
    /// and clusters of no stated length (`-live 1`).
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

    #[test]
    fn r2_18_laced_blocks_are_taken_apart_within_what_is_there() {
        let frames = |block: &[u8]| {
            let mut out = Vec::new();
            webm_block(block, 1, &mut out).map(|()| out.iter().map(|f| f.len()).collect::<Vec<_>>())
        };
        // Track 1, a time, flags, then the frames.
        assert_eq!(frames(&[0x81, 0, 0, 0x00, 9, 9, 9]), Some(vec![3]));
        // Another track's block is passed over.
        assert_eq!(frames(&[0x82, 0, 0, 0x00, 9, 9, 9]), Some(vec![]));
        // Xiph: three frames, of 2 and 1 and the rest.
        assert_eq!(
            frames(&[0x81, 0, 0, 0x02, 2, 2, 1, 7, 7, 8, 9, 9]),
            Some(vec![2, 1, 2])
        );
        // Of one size: three of two bytes; seven bytes are not three frames.
        assert_eq!(
            frames(&[0x81, 0, 0, 0x04, 2, 1, 1, 2, 2, 3, 3]),
            Some(vec![2, 2, 2])
        );
        assert_eq!(frames(&[0x81, 0, 0, 0x04, 2, 1, 1, 2, 2, 3, 3, 4]), None);
        // EBML: 3 bytes, then one fewer (0xbe is -1), then the rest.
        assert_eq!(
            frames(&[0x81, 0, 0, 0x06, 2, 0x83, 0xbe, 1, 1, 1, 2, 2, 3]),
            Some(vec![3, 2, 1])
        );
        // Lengths beyond the block, a negative one, none stated: refused.
        assert_eq!(frames(&[0x81, 0, 0, 0x02, 1, 200, 7, 7]), None);
        assert_eq!(frames(&[0x81, 0, 0, 0x06, 2, 0x81, 0x81, 1, 1, 1]), None);
        assert_eq!(frames(&[0x81, 0, 0, 0x06, 1, 0xff, 1, 1, 1]), None);
        assert_eq!(frames(&[0x81, 0, 0]), None);
        assert_eq!(frames(&[]), None);
    }

    /// R2-18-1, the WAV half: a tag in a `LIST` chunk that claims four
    /// gigabytes. symphonia's reader makes room for that; it is not shown
    /// the chunk.
    #[test]
    fn r2_18_of_a_wav_only_its_format_and_samples_are_handed_on() {
        let honest = wav();
        let mut file = honest[..36].to_vec();
        file.extend_from_slice(b"LIST");
        file.extend_from_slice(&12u32.to_le_bytes());
        file.extend_from_slice(b"INFOINAM");
        file.extend_from_slice(&0xffff_fff0u32.to_le_bytes());
        // An odd chunk nobody knows, padded to an even length.
        file.extend_from_slice(b"junk\x03\0\0\0abc\0");
        file.extend_from_slice(&honest[36..]);
        assert_eq!(plain_wav(&file), Some(honest.clone()));
        assert_eq!(decode(&file).unwrap(), decode(&honest).unwrap());
        // A chunk that claims more than the file holds ends it: no samples.
        let mut cut = honest[..36].to_vec();
        cut.extend_from_slice(b"LIST");
        cut.extend_from_slice(&0xffff_fff0u32.to_le_bytes());
        cut.extend_from_slice(&honest[36..]);
        assert_eq!(plain_wav(&cut), None);
        assert!(decode(&cut).is_err());
        // Samples cut short play as far as they go.
        let short = plain_wav(&honest[..1000]).unwrap();
        assert_eq!(short.len(), 1000);
        assert_eq!(&short[40..44], &(1000u32 - 44).to_le_bytes());
        assert!(decode(&honest[..1000]).is_ok());
        // Behind other bytes a WAV is no sound: the reader that would take
        // it is not among those a file is offered to.
        let mut behind = vec![0xff, 0xfb, 0x90, 0x00];
        behind.extend_from_slice(&file);
        assert!(decode(&behind).is_err());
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
}
