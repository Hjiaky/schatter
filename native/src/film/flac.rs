//! FLAC files, read from bytes that are anyone's: the stream information,
//! then the frames, which FLAC writes without their lengths. A frame is
//! found by its header (its sync code, fields that agree with the stream's
//! and its CRC-8), and where it ends by the next one: there the CRC-16 of
//! the frame before comes out right, or the next frame's number follows
//! on from it (so that a damaged frame costs itself, not the rest). Every
//! count and time is held to the bounds of [`super::index`].

use super::index::{
    Audio, Index, MAX_SAMPLE_BYTES, MAX_SAMPLES, Read, Refused, Sample, Sound, after_id3, micros,
};

/// The most metadata blocks looked at.
const MAX_BLOCKS: usize = 1024;

/// Whether `data` looks like a FLAC file (behind ID3 tags, if any).
pub fn looks_like(data: &[u8]) -> bool {
    data.get(after_id3(data)..)
        .is_some_and(|d| d.starts_with(b"fLaC"))
}

fn damaged(why: &str) -> Refused {
    Refused::damaged(why)
}

fn crc8(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |mut c, &b| {
        c ^= b;
        for _ in 0..8 {
            c = if c & 0x80 != 0 {
                (c << 1) ^ 0x07
            } else {
                c << 1
            };
        }
        c
    })
}

fn crc16_table() -> &'static [u16; 256] {
    static TABLE: std::sync::OnceLock<[u16; 256]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0u16; 256];
        for (i, slot) in t.iter_mut().enumerate() {
            let mut c = (i as u16) << 8;
            for _ in 0..8 {
                c = if c & 0x8000 != 0 {
                    (c << 1) ^ 0x8005
                } else {
                    c << 1
                };
            }
            *slot = c;
        }
        t
    })
}

/// What a frame's header says.
#[derive(Clone, Copy)]
struct Head {
    /// The frame's number (fixed block size) or its first sample's.
    number: u64,
    variable: bool,
    block: u32,
}

/// The stream information a frame has to agree with.
struct Stream {
    rate: u32,
    channels: u8,
    bits: u8,
    max_block: u32,
}

/// Reads a frame's header at `at`, if one is there and agrees with the
/// stream.
fn head(data: &[u8], at: usize, s: &Stream) -> Option<Head> {
    let b = data.get(at..at + 4)?;
    if b[0] != 0xff || b[1] & 0xfe != 0xf8 {
        return None;
    }
    let variable = b[1] & 1 == 1;
    let (block_code, rate_code) = (b[2] >> 4, b[2] & 0x0f);
    let (channel_code, bits_code) = (b[3] >> 4, (b[3] >> 1) & 7);
    if b[3] & 1 != 0 || rate_code == 15 || channel_code > 10 || bits_code == 3 || block_code == 0 {
        return None;
    }
    let channels = if channel_code < 8 {
        channel_code + 1
    } else {
        2
    };
    if channels != s.channels {
        return None;
    }
    let bits = match bits_code {
        0 => s.bits,
        1 => 8,
        2 => 12,
        4 => 16,
        5 => 20,
        6 => 24,
        _ => 32,
    };
    if bits != s.bits {
        return None;
    }
    // The number, UTF-8 as FLAC writes it: up to seven bytes.
    let mut i = at + 4;
    let first = *data.get(i)?;
    let extra = first.leading_ones() as usize;
    if extra == 1 || extra > 7 {
        return None;
    }
    let mut number = if extra == 0 {
        u64::from(first)
    } else {
        u64::from(first & (0x7f >> extra))
    };
    for _ in 1..extra {
        i += 1;
        let c = *data.get(i)?;
        if c & 0xc0 != 0x80 {
            return None;
        }
        number = (number << 6) | u64::from(c & 0x3f);
    }
    i += 1;
    let block = match block_code {
        1 => 192,
        2..=5 => 576 << (block_code - 2),
        6 => {
            i += 1;
            u32::from(*data.get(i - 1)?) + 1
        }
        7 => {
            i += 2;
            u32::from(u16::from_be_bytes([*data.get(i - 2)?, *data.get(i - 1)?])) + 1
        }
        _ => 256 << (block_code - 8),
    };
    match rate_code {
        12 => i += 1,
        13 | 14 => i += 2,
        _ => {}
    }
    let header = data.get(at..i)?;
    if crc8(header) != *data.get(i)? || block > s.max_block.max(16) {
        return None;
    }
    Some(Head {
        number,
        variable,
        block,
    })
}

/// Reads the sound in `data`.
pub fn read(data: &[u8]) -> Read<Index> {
    let mut at = after_id3(data);
    if data.get(at..at + 4) != Some(b"fLaC") {
        return Err(damaged("not FLAC"));
    }
    at += 4;
    let mut info = None;
    for i in 0..MAX_BLOCKS {
        let b = data
            .get(at..at + 4)
            .ok_or_else(|| damaged("FLAC's metadata ends early"))?;
        let last = b[0] & 0x80 != 0;
        let len = (usize::from(b[1]) << 16) | (usize::from(b[2]) << 8) | usize::from(b[3]);
        if i == 0 {
            info = Some(super::mp4::streaminfo(&data[at..])?);
        }
        at = at
            .checked_add(4 + len)
            .filter(|&e| e <= data.len())
            .ok_or_else(|| damaged("FLAC's metadata ends early"))?;
        if last {
            break;
        }
    }
    let Some(Sound::Flac(info)) = info else {
        return Err(damaged("FLAC without its stream information"));
    };
    let (rate, channels) = super::audio::flac_info(&info)?;
    let stream = Stream {
        rate,
        channels,
        bits: (((info[12] & 1) << 4) | (info[13] >> 4)) + 1,
        max_block: u32::from(u16::from_be_bytes([info[2], info[3]])),
    };
    let samples = frames(data, at, &stream)?;
    let ends = samples.last().map_or(0, |s| s.at);
    let audio = Audio {
        sound: Sound::Flac(info),
        rate,
        channels,
        samples,
    };
    Index::of(None, Some(Ok(audio)), ends)
}

/// The frames from `at` on, as samples.
fn frames(data: &[u8], at: usize, s: &Stream) -> Read<Vec<Sample>> {
    let table = crc16_table();
    let mut out: Vec<Sample> = Vec::new();
    // The frame being read: where it starts, its header, its CRC so far.
    let mut current: Option<(usize, Head)> = None;
    let mut crc = 0u16;
    let mut played = 0u64;
    let mut close = |out: &mut Vec<Sample>, start: usize, end: usize, h: Head| -> Read<()> {
        if end - start > MAX_SAMPLE_BYTES {
            return Err(damaged("a frame is too large"));
        }
        if out.len() >= MAX_SAMPLES {
            return Err(Refused::TooLong);
        }
        out.push(Sample {
            offset: start,
            size: (end - start) as u32,
            at: micros(i128::from(played), u64::from(s.rate))?,
            key: true,
        });
        played += u64::from(h.block);
        Ok(())
    };
    let mut i = at;
    while i < data.len() {
        if data[i] == 0xff
            && let Some(h) = head(data, i, s)
        {
            let ends_one = match current {
                None => true,
                Some((start, before)) => {
                    let follows = if before.variable {
                        h.number == before.number + u64::from(before.block)
                    } else {
                        h.number == before.number + 1
                    };
                    i - start >= 6 && (crc == 0 || (follows && h.variable == before.variable))
                }
            };
            if ends_one {
                if let Some((start, before)) = current {
                    close(&mut out, start, i, before)?;
                }
                current = Some((i, h));
                crc = 0;
            }
        }
        if let Some((start, _)) = current
            && i - start > MAX_SAMPLE_BYTES
        {
            return Err(damaged("a frame is too large"));
        }
        crc = (crc << 8) ^ table[((crc >> 8) as u8 ^ data[i]) as usize];
        i += 1;
    }
    if let Some((start, h)) = current {
        close(&mut out, start, data.len(), h)?;
    }
    Ok(out)
}
