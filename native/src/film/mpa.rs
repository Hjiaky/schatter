//! Sound as a stream of frames, without a container: MP3 (`.mp3`, behind
//! its ID3 tags) and AAC in ADTS (`.aac`), read from bytes that are
//! anyone's. Every frame's header says its length; the stream is taken up
//! where two headers in a row agree, and after damage found again the same
//! way, by looking at every byte at most once more. Every count and time is
//! held to the bounds of [`super::index`].

use super::index::{Audio, Index, MAX_SAMPLES, Read, Refused, Sample, Sound, after_id3, micros};

/// Whether `data` looks like MP3 or ADTS (behind ID3 tags, if any).
pub fn looks_like(data: &[u8]) -> bool {
    let at = after_id3(data);
    at > 0 || first(data, at).is_some()
}

fn damaged(why: &str) -> Refused {
    Refused::damaged(why)
}

/// What a frame's header says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    /// MPEG audio layer III: version (1, 2 or 25 for 2.5) and its rate.
    Mp3 { version: u8, rate: u32 },
    /// ADTS: the AAC object type, the rate's index and the channels.
    Adts { object: u8, rate: u8, channels: u8 },
}

#[derive(Clone, Copy, Debug)]
struct Frame {
    kind: Kind,
    /// The whole frame, header included.
    len: usize,
    /// Where its payload starts after the header.
    head: usize,
    /// Frames of sound it holds.
    frames: u32,
}

const MP3_RATES: [[u32; 3]; 3] = [
    [44_100, 48_000, 32_000],
    [22_050, 24_000, 16_000],
    [11_025, 12_000, 8_000],
];
/// kbit/s of layer III: MPEG-1, then MPEG-2 and 2.5.
const MP3_BITRATES: [[u32; 15]; 2] = [
    [
        0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
    ],
    [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
];
const ADTS_RATES: [u32; 13] = [
    96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000,
    7_350,
];

/// The frame whose header stands at `at`, if one does.
fn frame(data: &[u8], at: usize) -> Option<Frame> {
    let b = data.get(at..at + 7).or_else(|| data.get(at..at + 4))?;
    if b[0] != 0xff || b[1] & 0xe0 != 0xe0 {
        return None;
    }
    let layer = (b[1] >> 1) & 3;
    if b[1] & 0xf0 == 0xf0 && layer == 0 {
        // ADTS.
        let b = data.get(at..at + 7)?;
        let object = (b[2] >> 6) + 1;
        let rate = (b[2] >> 2) & 0x0f;
        let channels = ((b[2] & 1) << 2) | (b[3] >> 6);
        let len = (usize::from(b[3] & 3) << 11) | (usize::from(b[4]) << 3) | usize::from(b[5] >> 5);
        let head = if b[1] & 1 == 0 { 9 } else { 7 };
        if usize::from(rate) >= ADTS_RATES.len() || len <= head {
            return None;
        }
        let blocks = u32::from(b[6] & 3) + 1;
        return Some(Frame {
            kind: Kind::Adts {
                object,
                rate,
                channels,
            },
            len,
            head,
            frames: 1024 * blocks,
        });
    }
    // MPEG audio: version, layer, bit rate, rate.
    let version = match (b[1] >> 3) & 3 {
        0 => 25,
        2 => 2,
        3 => 1,
        _ => return None,
    };
    if layer != 1 {
        // Layer I or II: not this program's.
        return None;
    }
    let bitrate_i = usize::from(b[2] >> 4);
    let rate_i = usize::from((b[2] >> 2) & 3);
    if bitrate_i == 0 || bitrate_i == 15 || rate_i == 3 {
        return None;
    }
    let row = match version {
        1 => 0,
        2 => 1,
        _ => 2,
    };
    let rate = MP3_RATES[row][rate_i];
    let kbps = MP3_BITRATES[usize::from(version != 1)][bitrate_i];
    let padding = usize::from((b[2] >> 1) & 1);
    let (per, frames) = if version == 1 { (144, 1152) } else { (72, 576) };
    let len = (per * kbps * 1000 / rate) as usize + padding;
    Some(Frame {
        kind: Kind::Mp3 { version, rate },
        len,
        head: 0,
        frames,
    })
}

/// The first frame from `at` whose next frame agrees with it, within the
/// first 64 KiB.
fn first(data: &[u8], at: usize) -> Option<(usize, Frame)> {
    let end = data.len().min(at.saturating_add(64 << 10));
    (at..end).find_map(|i| {
        let f = frame(data, i)?;
        let next = frame(data, i + f.len)?;
        (next.kind == f.kind).then_some((i, f))
    })
}

/// Whether an MP3 frame is the Xing, Info or VBRI frame an encoder puts
/// first, which holds no sound.
fn is_tag_frame(data: &[u8], at: usize, f: &Frame) -> bool {
    let body = data
        .get(at..at + f.len.min(data.len() - at))
        .unwrap_or_default();
    body.windows(4)
        .take(64)
        .any(|w| w == b"Xing" || w == b"Info" || w == b"VBRI")
}

/// Reads the sound in `data`.
pub fn read(data: &[u8]) -> Read<Index> {
    let start = after_id3(data);
    let Some((mut at, first)) = first(data, start) else {
        // Layer I or II, said by name where the header is one of theirs.
        let named = data
            .get(start..start + 2)
            .is_some_and(|b| b[0] == 0xff && b[1] & 0xe0 == 0xe0 && (b[1] >> 1) & 3 >= 2);
        return Err(if named {
            Refused::Format("MPEG audio layer I or II".into())
        } else {
            damaged("no frames in it")
        });
    };
    let (sound, rate, channels) = match first.kind {
        Kind::Mp3 { rate, .. } => (Sound::Mp3, rate, 2),
        Kind::Adts {
            object,
            rate,
            channels,
        } => {
            let config = (u16::from(object.min(31)) << 11)
                | (u16::from(rate) << 7)
                | (u16::from(channels) << 3);
            (
                Sound::Aac(config.to_be_bytes().to_vec()),
                ADTS_RATES[usize::from(rate)],
                channels.clamp(1, 8),
            )
        }
    };
    let mut samples = Vec::new();
    let mut played = 0u64;
    let mut skipped_tag = false;
    while at < data.len() {
        match frame(data, at).filter(|f| f.kind == first.kind && at + f.len <= data.len()) {
            Some(f) => {
                if !skipped_tag && matches!(f.kind, Kind::Mp3 { .. }) {
                    skipped_tag = true;
                    if is_tag_frame(data, at, &f) {
                        at += f.len;
                        continue;
                    }
                }
                if samples.len() >= MAX_SAMPLES {
                    return Err(Refused::TooLong);
                }
                samples.push(Sample {
                    offset: at + f.head,
                    size: (f.len - f.head) as u32,
                    at: micros(i128::from(played), u64::from(rate))?,
                    key: true,
                });
                played += u64::from(f.frames);
                at += f.len;
            }
            // Out of step (damage, a tag at the end): on to the next
            // header that the one after it agrees with.
            None => {
                let next = (at + 1..data.len()).find(|&i| {
                    frame(data, i).is_some_and(|f| {
                        f.kind == first.kind
                            && (i + f.len == data.len()
                                || frame(data, i + f.len).is_some_and(|n| n.kind == f.kind))
                    })
                });
                match next {
                    Some(i) => at = i,
                    None => break,
                }
            }
        }
    }
    let duration = micros(i128::from(played), u64::from(rate))?;
    let audio = Audio {
        sound,
        rate,
        channels,
        samples,
    };
    Index::of(None, Some(Ok(audio)), duration)
}
