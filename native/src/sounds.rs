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
/// The most frames one packet of a sound may hold. FLAC's largest block is
/// 65 535 frames, and nothing else that is decoded here comes near it.
const MAX_PACKET_FRAMES: u64 = 1 << 16;

/// Whether a decoder for this may be made. A decoder makes room for the
/// largest packet the file says it has before it has read one, and a file
/// can say four thousand million frames (an MP4 of plain samples does, in
/// a number of its own): an allocation that fails ends the whole program,
/// which no guard catches.
fn packets_fit(params: &symphonia::core::codecs::CodecParameters) -> bool {
    params
        .max_frames_per_packet
        .is_none_or(|frames| frames <= MAX_PACKET_FRAMES)
}

/// The sound in `data` as mono samples at 48 kHz, or why not.
pub fn decode(data: &[u8]) -> Result<Vec<f32>, String> {
    if data.len() > MAX_BYTES {
        return Err("too large".into());
    }
    // catch_unwind: a decoder of somebody else's making meets anyone's file.
    std::panic::catch_unwind(|| decode_inner(data)).unwrap_or_else(|_| Err("not a sound".into()))
}

fn decode_inner(data: &[u8]) -> Result<Vec<f32>, String> {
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
    if !packets_fit(&track.codec_params) {
        return Err("a kind of sound that cannot be played".into());
    }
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
    let room = |rate: u32| (MAX_SAMPLES as u64 * u64::from(rate) / u64::from(RATE)) as usize;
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
        while mono.len() < MAX_SAMPLES {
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
        mono.truncate(MAX_SAMPLES);
        return Ok(mono);
    }
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|_| "a kind of sound that cannot be played".to_string())?;
    let limit = room(rate);
    while mono.len() < limit {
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
        if decoded.capacity() as u64 > MAX_PACKET_FRAMES {
            break;
        }
        let mut samples = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        samples.copy_interleaved_ref(decoded);
        for frame in samples.samples().chunks_exact(n) {
            mono.push(frame.iter().sum::<f32>() / n as f32);
        }
    }
    mono.truncate(limit);
    Ok(resample(&mono, rate))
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

    /// A file that says its packets hold more than any sound's do gets no
    /// decoder: making one would ask for that much memory at once.
    #[test]
    fn a_sound_that_claims_huge_packets_gets_no_decoder() {
        use symphonia::core::codecs::{CODEC_TYPE_PCM_F64LE, CodecParameters};
        let mut params = CodecParameters::new();
        params
            .for_codec(CODEC_TYPE_PCM_F64LE)
            .with_sample_rate(48_000);
        assert!(packets_fit(&params));
        params.with_max_frames_per_packet(65_535);
        assert!(packets_fit(&params));
        params.with_max_frames_per_packet(u64::from(u32::MAX));
        assert!(!packets_fit(&params));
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
}
