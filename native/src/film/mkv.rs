//! Matroska and WebM files: their tracks and every block of every cluster,
//! read once from bytes that are anyone's. Every element is held to the one
//! around it and to the file, every count and time to the bounds of
//! [`super::index`]; a size the file leaves unknown (a recording that was
//! never finished) reaches as far as the elements in it belong there.

use super::index::{
    Audio, FilmCodec, Index, MAX_PRIVATE, MAX_SAMPLE_BYTES, MAX_SAMPLES, MAX_SIDE, Pcm, Read,
    Refused, Sample, Sound, Video, micros,
};

const EBML: u32 = 0x1A45_DFA3;
const DOC_TYPE: u32 = 0x4282;
const SEGMENT: u32 = 0x1853_8067;
const INFO: u32 = 0x1549_A966;
const TIMESTAMP_SCALE: u32 = 0x2A_D7B1;
const DURATION: u32 = 0x4489;
const TRACKS: u32 = 0x1654_AE6B;
const TRACK_ENTRY: u32 = 0xAE;
const TRACK_NUMBER: u32 = 0xD7;
const TRACK_TYPE: u32 = 0x83;
const CODEC_ID: u32 = 0x86;
const CODEC_PRIVATE: u32 = 0x63A2;
const CODEC_DELAY: u32 = 0x56AA;
const CONTENT_ENCODINGS: u32 = 0x6D80;
const VIDEO: u32 = 0xE0;
const PIXEL_WIDTH: u32 = 0xB0;
const PIXEL_HEIGHT: u32 = 0xBA;
const AUDIO: u32 = 0xE1;
const SAMPLING_FREQUENCY: u32 = 0xB5;
const CHANNELS: u32 = 0x9F;
const BIT_DEPTH: u32 = 0x6264;
const CLUSTER: u32 = 0x1F43_B675;
const CLUSTER_TIMESTAMP: u32 = 0xE7;
const SIMPLE_BLOCK: u32 = 0xA3;
const BLOCK_GROUP: u32 = 0xA0;
const BLOCK: u32 = 0xA1;
const REFERENCE_BLOCK: u32 = 0xFB;

/// The elements of a segment that end a cluster of unknown size.
const TOP_LEVEL: [u32; 7] = [
    CLUSTER,
    INFO,
    TRACKS,
    0x114D_9B74, // SeekHead
    0x1C53_BB6B, // Cues
    0x1043_A770, // Chapters
    0x1254_C367, // Tags
];

/// The most elements looked at in one file.
const MAX_ELEMENTS: usize = 1 << 22;
/// The most tracks looked at.
const MAX_TRACKS: usize = 16;
/// The most frames one block may lace together.
const MAX_LACED: usize = 256;

/// Whether `data` looks like an EBML file.
pub fn looks_like(data: &[u8]) -> bool {
    data.get(..4) == Some(&EBML.to_be_bytes())
}

fn damaged(why: &str) -> Refused {
    Refused::damaged(why)
}

/// A variable-length number: its value and how many bytes it took. For a
/// size, all ones means "unknown" (`None`).
fn vint(bytes: &[u8], at: usize, keep_marker: bool) -> Read<(Option<u64>, usize)> {
    let first = *bytes
        .get(at)
        .ok_or_else(|| damaged("an element ends early"))?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 {
        return Err(damaged("a number of more than eight bytes"));
    }
    let part = bytes
        .get(at..at + len)
        .ok_or_else(|| damaged("an element ends early"))?;
    let mut value = if keep_marker {
        u64::from(first)
    } else {
        u64::from(first) & (0xff >> len)
    };
    for &b in &part[1..] {
        value = (value << 8) | u64::from(b);
    }
    let all_ones = !keep_marker && value == (1u64 << (7 * len)) - 1;
    Ok((if all_ones { None } else { Some(value) }, len))
}

/// An element: its id, where its body starts and ends (`end` is the
/// parent's end where its size is unknown).
#[derive(Clone, Copy)]
struct Element {
    id: u32,
    start: usize,
    end: usize,
    unknown: bool,
}

fn element(data: &[u8], at: usize, parent_end: usize) -> Read<Element> {
    let (id, id_len) = vint(data, at, true)?;
    let id = id.unwrap_or(0);
    if id_len > 4 {
        return Err(damaged("an element id of more than four bytes"));
    }
    let (size, size_len) = vint(data, at + id_len, false)?;
    let start = at + id_len + size_len;
    if start > parent_end {
        return Err(damaged("an element ends early"));
    }
    let (end, unknown) = match size {
        Some(size) => {
            let end = (start as u64)
                .checked_add(size)
                .filter(|&e| e <= parent_end as u64)
                .ok_or_else(|| damaged("an element is larger than what holds it"))?;
            (end as usize, false)
        }
        None => (parent_end, true),
    };
    Ok(Element {
        id: id as u32,
        start,
        end,
        unknown,
    })
}

/// Walks the children of `start..end`, counting against the budget.
struct Children<'a> {
    data: &'a [u8],
    at: usize,
    end: usize,
    budget: &'a std::cell::Cell<usize>,
}

impl Iterator for Children<'_> {
    type Item = Read<Element>;
    fn next(&mut self) -> Option<Read<Element>> {
        if self.at >= self.end {
            return None;
        }
        let used = self.budget.get() + 1;
        self.budget.set(used);
        if used > MAX_ELEMENTS {
            self.at = self.end;
            return Some(Err(damaged("too many elements")));
        }
        match element(self.data, self.at, self.end) {
            Ok(e) => {
                self.at = e.end;
                Some(Ok(e))
            }
            Err(e) => {
                self.at = self.end;
                Some(Err(e))
            }
        }
    }
}

fn uint(data: &[u8], e: &Element) -> Read<u64> {
    let body = &data[e.start..e.end];
    if body.len() > 8 {
        return Err(damaged("a number of more than eight bytes"));
    }
    Ok(body.iter().fold(0u64, |v, &b| (v << 8) | u64::from(b)))
}

fn float(data: &[u8], e: &Element) -> Option<f64> {
    let body = &data[e.start..e.end];
    let v = match body.len() {
        4 => f64::from(f32::from_be_bytes(body.try_into().ok()?)),
        8 => f64::from_be_bytes(body.try_into().ok()?),
        _ => return None,
    };
    v.is_finite().then_some(v)
}

struct TrackEntry {
    number: u64,
    kind: u64,
    codec: String,
    private: Vec<u8>,
    delay_ns: u64,
    width: u64,
    height: u64,
    rate: f64,
    channels: u64,
    bits: u64,
    encoded: bool,
}

/// Reads the film in `data`.
pub fn read(data: &[u8]) -> Read<Index> {
    let budget = std::cell::Cell::new(0);
    let children = |start: usize, end: usize| Children {
        data,
        at: start,
        end,
        budget: &budget,
    };
    let mut segment = None;
    for e in children(0, data.len()) {
        let e = e?;
        match e.id {
            EBML => {
                for c in children(e.start, e.end) {
                    let c = c?;
                    if c.id == DOC_TYPE {
                        let kind = &data[c.start..c.end];
                        if kind != b"matroska" && kind != b"webm" {
                            return Err(damaged("an EBML file of another kind"));
                        }
                    }
                }
            }
            SEGMENT => {
                segment = Some(e);
                break;
            }
            _ => {}
        }
    }
    let segment = segment.ok_or_else(|| damaged("no segment"))?;
    let mut scale_ns = 1_000_000u64;
    let mut duration = None;
    let mut tracks: Vec<TrackEntry> = Vec::new();
    let mut video_samples: Vec<Sample> = Vec::new();
    let mut audio_samples: Vec<Sample> = Vec::new();
    // Which track numbers are the picture and the sound, once known.
    let mut chosen: Option<(Option<u64>, Option<u64>)> = None;

    let mut at = segment.start;
    while at < segment.end {
        let e = match children(at, segment.end).next() {
            Some(e) => e?,
            None => break,
        };
        at = e.end;
        match e.id {
            INFO => {
                for c in children(e.start, e.end) {
                    let c = c?;
                    match c.id {
                        TIMESTAMP_SCALE => scale_ns = uint(data, &c)?,
                        DURATION => duration = float(data, &c),
                        _ => {}
                    }
                }
                if scale_ns == 0 || scale_ns > 1_000_000_000 {
                    return Err(damaged("a timestamp scale that is not one"));
                }
            }
            TRACKS if tracks.is_empty() => {
                for t in children(e.start, e.end) {
                    let t = t?;
                    if t.id != TRACK_ENTRY {
                        continue;
                    }
                    if tracks.len() >= MAX_TRACKS {
                        break;
                    }
                    tracks.push(track_entry(data, t, &children)?);
                }
            }
            CLUSTER => {
                let picks = *chosen.get_or_insert_with(|| choose(&tracks));
                // A cluster of unknown size ends where an element of the
                // segment's own level begins.
                let mut end = e.end;
                let mut cluster_time = 0u64;
                let mut inner = e.start;
                while inner < end {
                    let c = match children(inner, end).next() {
                        Some(c) => c?,
                        None => break,
                    };
                    if e.unknown && TOP_LEVEL.contains(&c.id) {
                        end = inner;
                        break;
                    }
                    inner = c.end;
                    match c.id {
                        CLUSTER_TIMESTAMP => cluster_time = uint(data, &c)?,
                        SIMPLE_BLOCK => {
                            block(
                                data,
                                c.start,
                                c.end,
                                None,
                                cluster_time,
                                scale_ns,
                                picks,
                                &mut video_samples,
                                &mut audio_samples,
                            )?;
                        }
                        BLOCK_GROUP => {
                            let (mut b, mut referenced) = (None, false);
                            for g in children(c.start, c.end) {
                                let g = g?;
                                match g.id {
                                    BLOCK => b = Some((g.start, g.end)),
                                    REFERENCE_BLOCK => referenced = true,
                                    _ => {}
                                }
                            }
                            if let Some((s, t)) = b {
                                block(
                                    data,
                                    s,
                                    t,
                                    Some(!referenced),
                                    cluster_time,
                                    scale_ns,
                                    picks,
                                    &mut video_samples,
                                    &mut audio_samples,
                                )?;
                            }
                        }
                        _ => {}
                    }
                }
                if e.unknown {
                    at = end;
                }
            }
            _ => {}
        }
    }
    let (video_no, audio_no) = chosen.unwrap_or_else(|| choose(&tracks));
    let video = tracks
        .iter()
        .find(|t| Some(t.number) == video_no)
        .map(|t| video_track(t, std::mem::take(&mut video_samples)))
        .or_else(|| refused_video(&tracks).map(Err));
    let audio = tracks
        .iter()
        .find(|t| Some(t.number) == audio_no)
        .map(|t| audio_track(t, std::mem::take(&mut audio_samples)))
        .or_else(|| refused_audio(&tracks).map(Err));
    let duration = duration
        .map(|d| (d * scale_ns as f64 / 1000.0).clamp(0.0, 1e13) as i64)
        .unwrap_or(0);
    Index::of(video, audio, duration)
}

fn track_entry<'a>(
    data: &[u8],
    t: Element,
    children: &impl Fn(usize, usize) -> Children<'a>,
) -> Read<TrackEntry> {
    let mut entry = TrackEntry {
        number: 0,
        kind: 0,
        codec: String::new(),
        private: Vec::new(),
        delay_ns: 0,
        width: 0,
        height: 0,
        rate: 8000.0,
        channels: 1,
        bits: 0,
        encoded: false,
    };
    for c in children(t.start, t.end) {
        let c = c?;
        match c.id {
            TRACK_NUMBER => entry.number = uint(data, &c)?,
            TRACK_TYPE => entry.kind = uint(data, &c)?,
            CODEC_ID => {
                let id = &data[c.start..c.end.min(c.start + 64)];
                entry.codec = String::from_utf8_lossy(id)
                    .trim_end_matches('\0')
                    .to_string();
            }
            CODEC_PRIVATE => {
                if c.end - c.start > MAX_PRIVATE {
                    return Err(damaged("a codec's private data is too large"));
                }
                entry.private = data[c.start..c.end].to_vec();
            }
            CODEC_DELAY => entry.delay_ns = uint(data, &c)?,
            CONTENT_ENCODINGS => entry.encoded = true,
            VIDEO => {
                for v in children(c.start, c.end) {
                    let v = v?;
                    match v.id {
                        PIXEL_WIDTH => entry.width = uint(data, &v)?,
                        PIXEL_HEIGHT => entry.height = uint(data, &v)?,
                        _ => {}
                    }
                }
            }
            AUDIO => {
                for a in children(c.start, c.end) {
                    let a = a?;
                    match a.id {
                        SAMPLING_FREQUENCY => entry.rate = float(data, &a).unwrap_or(8000.0),
                        CHANNELS => entry.channels = uint(data, &a)?,
                        BIT_DEPTH => entry.bits = uint(data, &a)?,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    Ok(entry)
}

/// Whether this program has a decoder for the track.
fn playable(t: &TrackEntry) -> bool {
    !t.encoded
        && match t.kind {
            1 => matches!(
                t.codec.as_str(),
                "V_MPEG4/ISO/AVC" | "V_VP8" | "V_VP9" | "V_AV1"
            ),
            2 => {
                matches!(
                    t.codec.as_str(),
                    "A_AAC"
                        | "A_OPUS"
                        | "A_MPEG/L3"
                        | "A_VORBIS"
                        | "A_FLAC"
                        | "A_PCM/INT/LIT"
                        | "A_PCM/INT/BIG"
                        | "A_PCM/FLOAT/IEEE"
                ) || t.codec.starts_with("A_AAC/")
            }
            _ => false,
        }
}

/// The first picture and the first sound this program plays.
fn choose(tracks: &[TrackEntry]) -> (Option<u64>, Option<u64>) {
    let first = |kind| {
        tracks
            .iter()
            .find(|t| t.kind == kind && playable(t))
            .map(|t| t.number)
    };
    (first(1), first(2))
}

fn format_name(codec: &str) -> String {
    match codec {
        "V_VP8" => "VP8".into(),
        "V_VP9" => "VP9".into(),
        "V_AV1" => "AV1".into(),
        "V_MPEGH/ISO/HEVC" => "HEVC".into(),
        "V_THEORA" => "Theora".into(),
        "A_VORBIS" => "Vorbis".into(),
        "A_FLAC" => "FLAC".into(),
        "A_AC3" => "AC-3".into(),
        "A_EAC3" => "E-AC-3".into(),
        "A_DTS" => "DTS".into(),
        other => other
            .trim_start_matches("V_")
            .trim_start_matches("A_")
            .chars()
            .take(24)
            .collect(),
    }
}

fn refused_video(tracks: &[TrackEntry]) -> Option<Refused> {
    let t = tracks.iter().find(|t| t.kind == 1)?;
    Some(if t.encoded {
        Refused::Format("encrypted or compressed Matroska".into())
    } else {
        Refused::Format(format_name(&t.codec))
    })
}

fn refused_audio(tracks: &[TrackEntry]) -> Option<Refused> {
    let t = tracks.iter().find(|t| t.kind == 2)?;
    Some(Refused::Format(format_name(&t.codec)))
}

fn video_track(t: &TrackEntry, samples: Vec<Sample>) -> Read<Video> {
    if t.width == 0
        || t.height == 0
        || t.width > u64::from(MAX_SIDE)
        || t.height > u64::from(MAX_SIDE)
    {
        return Err(Refused::TooLarge);
    }
    let codec = match t.codec.as_str() {
        "V_VP8" => FilmCodec::Vp8,
        "V_VP9" => FilmCodec::Vp9,
        "V_AV1" => super::index::av1(&t.private)?,
        _ => FilmCodec::H264(t.private.clone()),
    };
    Ok(Video {
        codec,
        width: t.width as u32,
        height: t.height as u32,
        turn: 0,
        samples,
    })
}

fn audio_track(t: &TrackEntry, samples: Vec<Sample>) -> Read<Audio> {
    let channels = t.channels.clamp(1, 8) as u8;
    let rate = if t.rate.is_finite() {
        t.rate.clamp(8000.0, 192_000.0) as u32
    } else {
        48_000
    };
    let sound = match t.codec.as_str() {
        "A_OPUS" => {
            // OpusHead: magic, version, channels, pre-skip (little-endian).
            let head = &t.private;
            if head.len() < 12 || &head[..8] != b"OpusHead" {
                return Err(damaged("Opus without its head"));
            }
            let skip = u32::from(u16::from_le_bytes([head[10], head[11]]));
            let delay = (t.delay_ns.min(1_000_000_000) * 48 / 1_000_000) as u32;
            super::mp4::opus(head[9], skip.max(delay))?
        }
        "A_MPEG/L3" => Sound::Mp3,
        "A_VORBIS" => Sound::Vorbis(xiph_headers(&t.private)?),
        "A_FLAC" => {
            let blocks = t
                .private
                .strip_prefix(b"fLaC")
                .ok_or_else(|| damaged("FLAC without its stream information"))?;
            super::mp4::streaminfo(blocks)?
        }
        "A_PCM/INT/LIT" | "A_PCM/INT/BIG" | "A_PCM/FLOAT/IEEE" => {
            let float = t.codec == "A_PCM/FLOAT/IEEE";
            let big = t.codec == "A_PCM/INT/BIG";
            let bits = u32::try_from(t.bits).unwrap_or(0);
            let channels = u32::try_from(t.channels).unwrap_or(0);
            Sound::Pcm(Pcm::new(bits, float, big, channels)?)
        }
        _ => {
            if t.private.is_empty() || t.private.len() > 64 {
                return Err(damaged("AAC without its configuration"));
            }
            Sound::Aac(t.private.clone())
        }
    };
    Ok(Audio {
        sound,
        rate,
        channels,
        samples,
    })
}

/// Vorbis' three headers as Matroska keeps them (laced as Xiph laces, the
/// count less one first): its identification and its setup, one after the
/// other, as the decoder takes them.
fn xiph_headers(private: &[u8]) -> Read<Vec<u8>> {
    let bad = || damaged("Vorbis without its headers");
    if private.first() != Some(&2) {
        return Err(bad());
    }
    let mut at = 1usize;
    let mut sizes = [0usize; 2];
    for size in &mut sizes {
        loop {
            let b = *private.get(at).ok_or_else(bad)?;
            at += 1;
            *size += usize::from(b);
            if b != 255 {
                break;
            }
        }
    }
    let ident = private.get(at..at + sizes[0]).ok_or_else(bad)?;
    let setup = private.get(at + sizes[0] + sizes[1]..).ok_or_else(bad)?;
    super::ogg::vorbis(ident, setup)
}

/// One block: its frames go to the picture's or the sound's samples.
#[allow(clippy::too_many_arguments)]
fn block(
    data: &[u8],
    start: usize,
    end: usize,
    key_of_group: Option<bool>,
    cluster_time: u64,
    scale_ns: u64,
    (video, audio): (Option<u64>, Option<u64>),
    video_samples: &mut Vec<Sample>,
    audio_samples: &mut Vec<Sample>,
) -> Read<()> {
    let (track, len) = vint(data, start, false)?;
    let track = track.unwrap_or(0);
    let out = if Some(track) == video {
        video_samples
    } else if Some(track) == audio {
        audio_samples
    } else {
        return Ok(());
    };
    let head = start + len;
    let bytes = data
        .get(head..head + 3)
        .filter(|_| head + 3 <= end)
        .ok_or_else(|| damaged("a block ends early"))?;
    let relative = i64::from(i16::from_be_bytes([bytes[0], bytes[1]]));
    let flags = bytes[2];
    let key = key_of_group.unwrap_or(flags & 0x80 != 0);
    let units = i128::from(cluster_time) + i128::from(relative);
    let at = micros(units.saturating_mul(i128::from(scale_ns)), 1_000_000_000)?.max(0);
    let body = head + 3;
    let frames = lace(data, body, end, (flags >> 1) & 3)?;
    if out.len() + frames.len() > MAX_SAMPLES {
        return Err(Refused::TooLong);
    }
    for (offset, size) in frames {
        out.push(Sample {
            offset,
            size,
            at,
            key,
        });
    }
    Ok(())
}

/// The frames of a block's body (`start..end`), laced as `lacing` says:
/// none, Xiph, fixed or EBML.
fn lace(data: &[u8], start: usize, end: usize, lacing: u8) -> Read<Vec<(usize, u32)>> {
    let one = |offset: usize, size: usize| -> Read<(usize, u32)> {
        if size > MAX_SAMPLE_BYTES {
            return Err(damaged("a frame is too large"));
        }
        Ok((offset, size as u32))
    };
    if lacing == 0 {
        return Ok(vec![one(start, end.saturating_sub(start))?]);
    }
    let count = *data
        .get(start)
        .filter(|_| start < end)
        .ok_or_else(|| damaged("a block ends early"))? as usize
        + 1;
    if count > MAX_LACED {
        return Err(damaged("too many frames in a block"));
    }
    let mut at = start + 1;
    let mut sizes = Vec::with_capacity(count);
    match lacing {
        // Xiph: each size as bytes of 255 and the last less.
        1 => {
            for _ in 0..count - 1 {
                let mut size = 0usize;
                loop {
                    let b = *data
                        .get(at)
                        .filter(|_| at < end)
                        .ok_or_else(|| damaged("a lace ends early"))?;
                    at += 1;
                    size += b as usize;
                    if b != 255 {
                        break;
                    }
                }
                sizes.push(size);
            }
        }
        // Fixed: all of one size.
        2 => {
            let all = end.saturating_sub(at);
            if !all.is_multiple_of(count) {
                return Err(damaged("frames of a fixed lace do not divide"));
            }
            sizes.resize(count - 1, all / count);
        }
        // EBML: the first size, then signed differences.
        _ => {
            let (first, len) = vint(data, at, false)?;
            at += len;
            let mut size = first.ok_or_else(|| damaged("a lace of unknown size"))? as i64;
            sizes.push(size as usize);
            for _ in 1..count - 1 {
                let (raw, len) = vint(data, at, false)?;
                at += len;
                let raw = raw.ok_or_else(|| damaged("a lace of unknown size"))? as i64;
                let bias = (1i64 << (7 * len - 1)) - 1;
                size = size
                    .checked_add(raw - bias)
                    .filter(|s| *s >= 0)
                    .ok_or_else(|| damaged("a lace's size does not read"))?;
                sizes.push(size as usize);
            }
        }
    }
    if at > end {
        return Err(damaged("a lace ends early"));
    }
    let used: usize = sizes
        .iter()
        .try_fold(0usize, |a, &s| a.checked_add(s))
        .ok_or_else(|| damaged("a lace's size does not read"))?;
    let last = (end - at)
        .checked_sub(used)
        .ok_or_else(|| damaged("a lace is larger than its block"))?;
    sizes.push(last);
    let mut out = Vec::with_capacity(count);
    for size in sizes {
        out.push(one(at, size)?);
        at += size;
    }
    Ok(out)
}
