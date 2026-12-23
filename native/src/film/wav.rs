//! WAV files (RIFF): PCM of 8 to 32 bits and floats of 32 or 64, as a
//! browser plays them, read from bytes that are anyone's. The samples are
//! cut from the `data` chunk; a `data` chunk that says it is larger than
//! the file (a recording that was never finished) reaches to its end.

use super::index::{Audio, Index, Pcm, Read, Refused, Sound, pcm_samples};

/// The most chunks looked at.
const MAX_CHUNKS: usize = 4096;

/// Whether `data` looks like a WAV file.
pub fn looks_like(data: &[u8]) -> bool {
    data.get(..4) == Some(b"RIFF") && data.get(8..12) == Some(b"WAVE")
}

fn damaged(why: &str) -> Refused {
    Refused::damaged(why)
}

fn le16(b: &[u8], at: usize) -> Read<u16> {
    b.get(at..at + 2)
        .map(|x| u16::from_le_bytes([x[0], x[1]]))
        .ok_or_else(|| damaged("a WAV's format ends early"))
}

/// Reads the sound in `data`.
pub fn read(data: &[u8]) -> Read<Index> {
    if !looks_like(data) {
        return Err(damaged("not WAV"));
    }
    let mut at = 12usize;
    let mut format: Option<(Pcm, u32)> = None;
    let mut found = None;
    for _ in 0..MAX_CHUNKS {
        let Some(head) = data.get(at..at + 8) else {
            break;
        };
        let id = &head[..4];
        let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let body = at + 8;
        let end = body.saturating_add(size).min(data.len());
        match id {
            b"fmt " => {
                let f = &data[body..end];
                let mut tag = le16(f, 0)?;
                let channels = u32::from(le16(f, 2)?);
                let rate = f
                    .get(4..8)
                    .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
                    .ok_or_else(|| damaged("a WAV's format ends early"))?;
                let align = u32::from(le16(f, 12)?);
                let bits = u32::from(le16(f, 14)?);
                if tag == 0xfffe {
                    // Extensible: the format is the first two bytes of its
                    // GUID.
                    tag = le16(f, 24)?;
                }
                let float = match tag {
                    1 => false,
                    3 => true,
                    6 => return Err(Refused::Format("A-law".into())),
                    7 => return Err(Refused::Format("µ-law".into())),
                    0x11 | 2 => return Err(Refused::Format("ADPCM".into())),
                    0x55 => return Err(Refused::Format("MP3 in WAV".into())),
                    t => return Err(Refused::Format(format!("WAV of type {t:#x}"))),
                };
                // Samples are written in whole bytes.
                let bits = bits.div_ceil(8) * 8;
                let p = Pcm::new(bits, float, false, channels)?;
                if align as usize != p.frame_bytes() {
                    return Err(damaged("a WAV whose frames are not their size"));
                }
                if !(8_000..=192_000).contains(&rate) {
                    return Err(Refused::Format(format!("WAV at {rate} Hz")));
                }
                format = Some((p, rate));
            }
            b"data" => {
                found = Some((body, end));
                break;
            }
            _ => {}
        }
        // Chunks are padded to an even length.
        at = match body.checked_add(size).and_then(|e| e.checked_add(size & 1)) {
            Some(next) if next <= data.len() => next,
            _ => break,
        };
    }
    let (p, rate) = format.ok_or_else(|| damaged("a WAV without its format"))?;
    let (body, end) = found.ok_or_else(|| damaged("a WAV without its sound"))?;
    let frame = p.frame_bytes();
    let frames = ((end - body) / frame) as u64;
    let mut samples = Vec::new();
    pcm_samples(&mut samples, body, frames, frame, rate, 0)?;
    let duration = super::index::micros(i128::from(frames), u64::from(rate))?;
    let audio = Audio {
        sound: Sound::Pcm(p),
        rate,
        channels: p.channels,
        samples,
    };
    Index::of(None, Some(Ok(audio)), duration)
}
