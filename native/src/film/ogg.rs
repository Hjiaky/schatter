//! Ogg files (`.ogg`, `.oga`, `.opus`): Vorbis, Opus or FLAC, read from
//! bytes that are anyone's.
//!
//! An Ogg file is pages, and a packet may run over from one page into the
//! next, so its bytes are not in one piece in the file. The pages are taken
//! out in place: the packets of the stream that is played are moved to the
//! front of the same bytes, one after another, and the samples name where
//! they lie there. Nothing is copied beside the file but the codec's
//! headers. Every page is held to its checksum (one that fails is left out,
//! and the packet it broke with it), every packet to [`MAX_SAMPLE_BYTES`],
//! every count and time to the bounds of [`super::index`]. A packet's time
//! is its page's, from the granule positions, spread over the packets the
//! page ends.

use super::index::{
    Audio, Index, MAX_PRIVATE, MAX_SAMPLE_BYTES, MAX_SAMPLES, Read, Refused, Sample, Sound, micros,
};

/// The most pages looked at.
const MAX_PAGES: usize = 1 << 22;
/// The most logical streams looked at.
const MAX_STREAMS: usize = 16;

/// Whether `data` looks like an Ogg file.
pub fn looks_like(data: &[u8]) -> bool {
    data.starts_with(b"OggS")
}

fn damaged(why: &str) -> Refused {
    Refused::damaged(why)
}

/// Ogg's checksum: CRC-32, polynomial 0x04c11db7, not reflected.
pub(super) fn crc(bytes: impl Iterator<Item = u8>) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (i, slot) in t.iter_mut().enumerate() {
            let mut r = (i as u32) << 24;
            for _ in 0..8 {
                r = if r & 0x8000_0000 != 0 {
                    (r << 1) ^ 0x04c1_1db7
                } else {
                    r << 1
                };
            }
            *slot = r;
        }
        t
    });
    bytes.fold(0u32, |c, b| {
        (c << 8) ^ table[((c >> 24) as u8 ^ b) as usize]
    })
}

/// What a stream's first packet says it is.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Vorbis,
    Opus,
    Flac,
}

fn kind_of(first: &[u8]) -> Result<Kind, String> {
    if first.starts_with(b"\x01vorbis") {
        Ok(Kind::Vorbis)
    } else if first.starts_with(b"OpusHead") {
        Ok(Kind::Opus)
    } else if first.starts_with(b"\x7fFLAC") {
        Ok(Kind::Flac)
    } else if first.starts_with(b"\x80theora") {
        Err("Theora".into())
    } else if first.starts_with(b"Speex   ") {
        Err("Speex".into())
    } else {
        Err("Ogg of another kind".into())
    }
}

/// Vorbis' identification and setup headers, checked as far as the decoder
/// would believe them, one after the other as it takes them.
pub fn vorbis(ident: &[u8], setup: &[u8]) -> Read<Vec<u8>> {
    let (channels, _) = vorbis_ident(ident)?;
    if !setup.starts_with(b"\x05vorbis") || setup.len() > MAX_PRIVATE {
        return Err(damaged("Vorbis without its setup"));
    }
    super::heads::vorbis_setup(setup, channels)?;
    let mut out = ident.to_vec();
    out.extend_from_slice(setup);
    Ok(out)
}

/// The channels and rate of a Vorbis identification header.
fn vorbis_ident(ident: &[u8]) -> Read<(u8, u32)> {
    if ident.len() < 30 || !ident.starts_with(b"\x01vorbis") || ident[7..11] != [0; 4] {
        return Err(damaged("Vorbis without its identification"));
    }
    let channels = ident[11];
    let rate = u32::from_le_bytes([ident[12], ident[13], ident[14], ident[15]]);
    let (short, long) = (ident[28] & 0x0f, ident[28] >> 4);
    if !(6..=13).contains(&short) || !(6..=13).contains(&long) || short > long {
        return Err(damaged("Vorbis of block sizes that are not"));
    }
    if !(1..=8).contains(&channels) {
        return Err(Refused::Format(format!("Vorbis of {channels} channels")));
    }
    if !(8_000..=192_000).contains(&rate) {
        return Err(Refused::Format(format!("Vorbis at {rate} Hz")));
    }
    Ok((channels, rate))
}

/// The stream that is played, as far as it was read.
struct Chosen {
    serial: u32,
    kind: Kind,
    /// Packets so far, headers included.
    packets: u64,
    /// Header packets after the first (FLAC's metadata).
    headers: u64,
    ident: Vec<u8>,
    setup: Vec<u8>,
    sound: Option<Sound>,
    rate: u32,
    channels: u8,
    /// Frames at the start not played (Opus).
    skip: i64,
    samples: Vec<Sample>,
    /// The granule position where the page before ended.
    granule: i64,
    /// A packet begun on an earlier page, from here in the bytes kept.
    partial: Option<usize>,
}

/// Reads the sound in `data`, and makes `data` the packets of the stream
/// played, one after another.
pub fn read(data: &mut Vec<u8>) -> Read<Index> {
    let mut chosen: Option<Chosen> = None;
    let mut other: Option<String> = None;
    let mut video: Option<String> = None;
    let mut streams = 0usize;
    let (mut r, mut w) = (0usize, 0usize);
    let mut pages = 0usize;
    let mut last_granule = 0i64;
    while r + 27 <= data.len() {
        pages += 1;
        if pages > MAX_PAGES {
            return Err(damaged("too many pages"));
        }
        if &data[r..r + 4] != b"OggS" {
            // Out of step: on to the next page.
            match data[r + 1..].windows(4).position(|x| x == b"OggS") {
                Some(p) => {
                    r += 1 + p;
                    continue;
                }
                None => break,
            }
        }
        let flags = data[r + 5];
        let granule = i64::from_le_bytes(data[r + 6..r + 14].try_into().unwrap_or([0; 8]));
        let serial = u32::from_le_bytes(data[r + 14..r + 18].try_into().unwrap_or([0; 4]));
        let stored = u32::from_le_bytes(data[r + 22..r + 26].try_into().unwrap_or([0; 4]));
        let segments = usize::from(data[r + 26]);
        let Some(lacing) = data.get(r + 27..r + 27 + segments) else {
            break;
        };
        let mut sizes = [0u8; 255];
        sizes[..segments].copy_from_slice(lacing);
        let body_len: usize = sizes[..segments].iter().map(|&b| usize::from(b)).sum();
        let body = r + 27 + segments;
        let end = body + body_len;
        if end > data.len() {
            break;
        }
        let computed = crc(data[r..r + 22]
            .iter()
            .copied()
            .chain([0u8; 4])
            .chain(data[r + 26..end].iter().copied()));
        if data[r + 4] != 0 || computed != stored {
            // A damaged page: what it held is lost, the packet it was part
            // of with it.
            if let Some(c) = &mut chosen
                && let Some(start) = c.partial.take()
            {
                w = start;
            }
            r += 1;
            continue;
        }
        if flags & 2 != 0 {
            // The first page of a stream: its first packet says what it is.
            streams += 1;
            let first_len = sizes[..segments]
                .iter()
                .position(|&b| b < 255)
                .map_or(body_len, |i| {
                    sizes[..=i].iter().map(|&b| usize::from(b)).sum()
                });
            let first = &data[body..body + first_len];
            match kind_of(first) {
                Ok(kind) if chosen.is_none() && streams <= MAX_STREAMS => {
                    chosen = Some(Chosen {
                        serial,
                        kind,
                        packets: 0,
                        headers: 0,
                        ident: Vec::new(),
                        setup: Vec::new(),
                        sound: None,
                        rate: 48_000,
                        channels: 1,
                        skip: 0,
                        samples: Vec::new(),
                        granule: 0,
                        partial: None,
                    });
                }
                Ok(_) => {}
                Err(name) if name == "Theora" => video = Some(name),
                Err(name) => {
                    other.get_or_insert(name);
                }
            }
        }
        let Some(c) = chosen.as_mut().filter(|c| c.serial == serial) else {
            r = end;
            continue;
        };
        // A page that does not go on with the packet before drops it; one
        // that goes on with a packet lost drops its first piece.
        let continued = flags & 1 != 0;
        let mut skipping = continued && c.partial.is_none() && c.packets > 0;
        if !continued && let Some(start) = c.partial.take() {
            w = start;
        }
        let first_of_page = c.samples.len();
        let mut src = body;
        for &size in &sizes[..segments] {
            let size = usize::from(size);
            if skipping {
                src += size;
                if size < 255 {
                    skipping = false;
                }
                continue;
            }
            let start = *c.partial.get_or_insert(w);
            data.copy_within(src..src + size, w);
            w += size;
            src += size;
            if w - start > MAX_SAMPLE_BYTES.max(MAX_PRIVATE) {
                return Err(damaged("a packet is too large"));
            }
            if size == 255 {
                continue;
            }
            c.partial = None;
            let keep = packet(c, &data[start..w])?;
            if keep {
                if w - start > MAX_SAMPLE_BYTES {
                    return Err(damaged("a packet is too large"));
                }
                if c.samples.len() >= MAX_SAMPLES {
                    return Err(Refused::TooLong);
                }
                c.samples.push(Sample {
                    offset: start,
                    size: (w - start) as u32,
                    at: 0,
                    key: true,
                });
            } else {
                w = start;
            }
        }
        // The times of the packets this page ended: from where the page
        // before ended to where this one does, evenly.
        if granule >= 0 {
            let to = granule.max(c.granule);
            let ended = &mut c.samples[first_of_page..];
            let n = ended.len() as i128;
            for (i, s) in ended.iter_mut().enumerate() {
                let g = i128::from(c.granule) + (i128::from(to - c.granule) * i as i128) / n.max(1);
                let frames = (g - i128::from(c.skip)).max(0);
                s.at = micros(frames, u64::from(c.rate))?;
            }
            c.granule = to;
            last_granule = to;
        }
        r = end;
    }
    let Some(c) = chosen else {
        return Err(match (video, other) {
            (Some(v), _) => Refused::Format(v),
            (None, Some(o)) => Refused::Format(o),
            (None, None) => damaged("no stream in it"),
        });
    };
    let end = c.samples.last().map_or(0, |s| s.offset + s.size as usize);
    data.truncate(end);
    let sound = c
        .sound
        .ok_or_else(|| damaged("a stream without its headers"))?;
    let duration = micros(
        (i128::from(last_granule) - i128::from(c.skip)).max(0),
        u64::from(c.rate),
    )?;
    let audio = Audio {
        sound,
        rate: c.rate,
        channels: c.channels,
        samples: c.samples,
    };
    let video = video.map(|v| Err(Refused::Format(v)));
    Index::of(video, Some(Ok(audio)), duration)
}

/// Takes in one packet of the stream played; says whether it is one to
/// play (`false`: a header, read here and not kept).
fn packet(c: &mut Chosen, bytes: &[u8]) -> Read<bool> {
    let n = c.packets;
    c.packets += 1;
    match c.kind {
        Kind::Vorbis => match n {
            0 => {
                let (channels, rate) = vorbis_ident(bytes)?;
                (c.channels, c.rate) = (channels, rate);
                c.ident = bytes.to_vec();
                Ok(false)
            }
            1 => Ok(false),
            2 => {
                c.setup = bytes.to_vec();
                c.sound = Some(Sound::Vorbis(vorbis(&c.ident, &c.setup)?));
                Ok(false)
            }
            _ => Ok(c.sound.is_some()),
        },
        Kind::Opus => match n {
            0 => {
                if bytes.len() < 19 {
                    return Err(damaged("Opus without its head"));
                }
                let skip = u32::from(u16::from_le_bytes([bytes[10], bytes[11]]));
                let sound = super::mp4::opus(bytes[9], skip)?;
                if let Sound::Opus { channels, skip } = sound {
                    (c.channels, c.skip) = (channels, i64::from(skip));
                }
                c.rate = 48_000;
                c.sound = Some(sound);
                Ok(false)
            }
            1 => Ok(false),
            _ => Ok(true),
        },
        Kind::Flac => {
            if n == 0 {
                // 0x7f "FLAC", its version, the headers that follow, then
                // "fLaC" and the stream information.
                if bytes.len() < 13 + 38 || &bytes[9..13] != b"fLaC" {
                    return Err(damaged("FLAC in Ogg without its head"));
                }
                c.headers = u64::from(u16::from_be_bytes([bytes[7], bytes[8]]));
                let sound = super::mp4::streaminfo(&bytes[13..])?;
                if let Sound::Flac(info) = &sound {
                    let (rate, channels) = super::heads::flac_info(info)?;
                    (c.rate, c.channels) = (rate, channels);
                }
                c.sound = Some(sound);
                return Ok(false);
            }
            // A count of zero says "unknown": the headers end where the
            // frames begin.
            if n <= c.headers || (c.headers == 0 && bytes.first().is_some_and(|b| b & 0x7f <= 6)) {
                return Ok(false);
            }
            Ok(true)
        }
    }
}
