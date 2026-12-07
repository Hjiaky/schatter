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
