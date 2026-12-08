//! A music file: what it is (title, length) and its sound as Opus frames.
//!
//! The file came from a server and was put there by anyone, so reading it
//! is held to an end: at most [`MAX_CHANNELS`] channels, a sample rate
//! between [`MIN_RATE`] and [`MAX_RATE`], at most as long as the caller
//! allows, and a file that keeps failing to decode is given up on. The
//! decoder runs on a thread of its own ([`schatter_bot_media::ahead`]);
//! should the library underneath ever panic on a file, that ends the
//! thread, which the player sees as the end of the track.

use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use rubato::{FftFixedIn, Resampler};
use schatter_bot_media::ahead::Feed;
use schatter_bot_media::clock::RATE;
use schatter_bot_media::opus::{FRAME, music_encoder};
use schatter_bot_media::text;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, Decoder, DecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, FormatReader};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, StandardTagKey, Tag};
use symphonia::core::probe::Hint;

pub const MAX_CHANNELS: usize = 8;
pub const MIN_RATE: u32 = 8_000;
pub const MAX_RATE: u32 = 192_000;
/// Packets in a row that may fail to decode before the file is given up.
const MAX_BAD_PACKETS: u32 = 200;
/// Characters of a title kept (a panel's value holds 120).
pub const MAX_TITLE: usize = 100;

/// What a file is, found by reading all of it once.
#[derive(Debug, Clone, PartialEq)]
pub struct Info {
    /// From its tags ("Artist – Title"), else its name.
    pub title: String,
    pub length: Duration,
}

struct Opened {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track: u32,
    rate: u32,
    tags: Vec<Tag>,
}

fn open(data: Arc<[u8]>, name: &str) -> Result<Opened, String> {
    let stream = MediaSourceStream::new(Box::new(Cursor::new(data)), Default::default());
    let mut hint = Hint::new();
    if let Some((_, ext)) = name.rsplit_once('.')
        && ext.len() <= 5
    {
        hint.with_extension(&ext.to_ascii_lowercase());
    }
    let mut probed = symphonia::default::get_probe()
        .format(
            &hint,
            stream,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|_| "not a music file this bot reads".to_owned())?;
    let mut tags: Vec<Tag> = Vec::new();
    if let Some(meta) = probed.metadata.get()
        && let Some(rev) = meta.current()
    {
        tags.extend(rev.tags().iter().take(64).cloned());
    }
    if let Some(rev) = probed.format.metadata().current() {
        tags.extend(rev.tags().iter().take(64).cloned());
    }
    let format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or("it holds no sound")?;
    let rate = track
        .codec_params
        .sample_rate
        .ok_or("it names no sample rate")?;
    if !(MIN_RATE..=MAX_RATE).contains(&rate) {
        return Err(format!("a sample rate of {rate} Hz"));
    }
    if track
        .codec_params
        .channels
        .is_some_and(|c| c.count() > MAX_CHANNELS)
    {
        return Err("too many channels".into());
    }
    let decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|_| "its sound is in a form this bot does not decode".to_owned())?;
    let track = track.id;
    Ok(Opened {
        format,
        decoder,
        track,
        rate,
        tags,
    })
}

fn tag(tags: &[Tag], key: StandardTagKey) -> Option<String> {
    tags.iter()
        .find(|t| t.std_key == Some(key))
        .and_then(|t| text::plain(&t.value.to_string(), MAX_TITLE))
}

/// Decodes every packet of the file, handing each block of samples
/// (interleaved, `channels` of them, at the file's rate) to `each`, until
/// `each` says stop or the file ends. Returns the file's rate.
fn decode_all(
    opened: &mut Opened,
    mut each: impl FnMut(&[f32], usize) -> bool,
) -> Result<(), String> {
    let mut bad = 0u32;
    let mut buf: Option<SampleBuffer<f32>> = None;
    loop {
        let packet = match opened.format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(_)) | Err(SymError::ResetRequired) => return Ok(()),
            Err(_) => {
                bad += 1;
                if bad > MAX_BAD_PACKETS {
                    return Err("it cannot be read".into());
                }
                continue;
            }
        };
        if packet.track_id() != opened.track {
            continue;
        }
        let decoded = match opened.decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymError::DecodeError(_)) => {
                bad += 1;
                if bad > MAX_BAD_PACKETS {
                    return Err("its sound cannot be decoded".into());
                }
                continue;
            }
            Err(SymError::IoError(_)) | Err(SymError::ResetRequired) => return Ok(()),
            Err(_) => return Err("its sound cannot be decoded".into()),
        };
        bad = 0;
        let spec = *decoded.spec();
        let channels = spec.channels.count();
        if channels == 0 || channels > MAX_CHANNELS || spec.rate != opened.rate {
            return Err("its sound changes form midway".into());
        }
        let needed = decoded.capacity() as u64;
        let sb = match &mut buf {
            Some(sb) if sb.capacity() as u64 >= needed * channels as u64 => sb,
            _ => buf.insert(SampleBuffer::<f32>::new(needed, spec)),
        };
        sb.copy_interleaved_ref(decoded);
        if !each(sb.samples(), channels) {
            return Ok(());
        }
    }
}

/// Reads the whole file once: whether it decodes, how long it is (at most
/// `most`: longer is refused), and its title.
pub fn inspect(data: Arc<[u8]>, name: &str, most: Duration) -> Result<Info, String> {
    let mut opened = open(data, name)?;
    let rate = u64::from(opened.rate);
    let limit = most.as_secs().saturating_add(1).saturating_mul(rate);
    let mut frames: u64 = 0;
    decode_all(&mut opened, |samples, channels| {
        frames += (samples.len() / channels) as u64;
        frames <= limit
    })?;
    if frames > most.as_secs().saturating_mul(rate) {
        return Err(format!(
            "it is longer than {} minutes",
            most.as_secs().div_ceil(60)
        ));
    }
    if frames == 0 {
        return Err("it holds no sound".into());
    }
    let length = Duration::from_millis(frames.saturating_mul(1000) / rate);
    let title = match (
        tag(&opened.tags, StandardTagKey::Artist),
        tag(&opened.tags, StandardTagKey::TrackTitle),
    ) {
        (Some(artist), Some(title)) => {
            text::plain(&format!("{artist} – {title}"), MAX_TITLE).unwrap_or(title)
        }
        (None, Some(title)) => title,
        _ => text::title_of_name(name, MAX_TITLE),
    };
    Ok(Info { title, length })
}

/// The decoder's thread: the file as stereo Opus frames of 20 ms at
/// `kbit`, into `feed`, until the file ends, `most` is reached or nobody
/// wants more.
pub fn play(data: Arc<[u8]>, name: &str, kbit: u32, most: Duration, feed: Feed<Vec<u8>>) {
    let Ok(mut opened) = open(data, name) else {
        return;
    };
    let Ok(mut encoder) = music_encoder(kbit) else {
        return;
    };
    let from = opened.rate;
    const CHUNK: usize = 1024;
    let mut resampler = if from == RATE {
        None
    } else {
        match FftFixedIn::<f32>::new(from as usize, RATE as usize, CHUNK, 2, 2) {
            Ok(r) => Some(r),
            Err(_) => return,
        }
    };
    let most_samples = most.as_secs().saturating_mul(u64::from(RATE)) as usize;
    let mut sent_samples = 0usize;
    // Stereo at the file's rate, waiting to be resampled.
    let (mut left, mut right): (Vec<f32>, Vec<f32>) = (Vec::new(), Vec::new());
    // Stereo at 48 kHz, interleaved, waiting to be encoded.
    let mut pending: Vec<f32> = Vec::with_capacity(FRAME * 4);
    let mut packet = vec![0u8; 4000];
    let mut stopped = false;

    let mut emit = |pending: &mut Vec<f32>, flush: bool| -> bool {
        if flush && !pending.is_empty() {
            let want = FRAME * 2;
            let rem = pending.len() % want;
            if rem != 0 {
                pending.resize(pending.len() + want - rem, 0.0);
            }
        }
        let mut used = 0;
        while pending.len() - used >= FRAME * 2 {
            let pcm = &pending[used..used + FRAME * 2];
            used += FRAME * 2;
            let Ok(len) = encoder.encode_float(pcm, &mut packet) else {
                return false;
            };
            sent_samples += FRAME;
            if sent_samples > most_samples || !feed.put(packet[..len].to_vec()) {
                return false;
            }
        }
        pending.drain(..used);
        true
    };

    let mut run =
        |left: &mut Vec<f32>, right: &mut Vec<f32>, pending: &mut Vec<f32>, flush: bool| -> bool {
            match &mut resampler {
                None => {
                    for (l, r) in left.iter().zip(right.iter()) {
                        pending.push(*l);
                        pending.push(*r);
                    }
                    left.clear();
                    right.clear();
                }
                Some(rs) => {
                    let mut at = 0;
                    while left.len() - at >= CHUNK {
                        let Ok(out) =
                            rs.process(&[&left[at..at + CHUNK], &right[at..at + CHUNK]], None)
                        else {
                            return false;
                        };
                        at += CHUNK;
                        if let [l, r] = out.as_slice() {
                            for (l, r) in l.iter().zip(r) {
                                pending.push(*l);
                                pending.push(*r);
                            }
                        }
                    }
                    left.drain(..at);
                    right.drain(..at);
                    if flush && !left.is_empty() {
                        let (l, r) = (left.clone(), right.clone());
                        if let Ok(out) = rs.process_partial(Some(&[&l[..], &r[..]]), None)
                            && let [l, r] = out.as_slice()
                        {
                            for (l, r) in l.iter().zip(r) {
                                pending.push(*l);
                                pending.push(*r);
                            }
                        }
                        left.clear();
                        right.clear();
                    }
                }
            }
            emit(pending, flush)
        };

    let _ = decode_all(&mut opened, |samples, channels| {
        for frame in samples.chunks_exact(channels) {
            let l = frame.first().copied().unwrap_or(0.0);
            let r = frame.get(1).copied().unwrap_or(l);
            left.push(l);
            right.push(r);
        }
        if left.len() >= CHUNK * 4 && !run(&mut left, &mut right, &mut pending, false) {
            stopped = true;
            return false;
        }
        true
    });
    if !stopped {
        run(&mut left, &mut right, &mut pending, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use schatter_bot_media::ahead::{Ahead, Pool, Taken};

    /// A WAV file of a tone, `seconds` long, at `rate`, mono.
    pub fn wav(rate: u32, seconds: f32, freq: f32) -> Vec<u8> {
        let n = (rate as f32 * seconds) as u32;
        let mut out = Vec::new();
        out.extend(b"RIFF");
        out.extend((36 + n * 2).to_le_bytes());
        out.extend(b"WAVEfmt ");
        out.extend(16u32.to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend(rate.to_le_bytes());
        out.extend((rate * 2).to_le_bytes());
        out.extend(2u16.to_le_bytes());
        out.extend(16u16.to_le_bytes());
        out.extend(b"data");
        out.extend((n * 2).to_le_bytes());
        for i in 0..n {
            let s = (0.4 * (std::f32::consts::TAU * freq * i as f32 / rate as f32).sin() * 32767.0)
                as i16;
            out.extend(s.to_le_bytes());
        }
        out
    }

    #[test]
    fn a_file_is_read_for_its_length_and_name() {
        let data: Arc<[u8]> = wav(44_100, 2.0, 440.0).into();
        let info = inspect(data.clone(), "A tone.wav", Duration::from_secs(60)).unwrap();
        assert_eq!(info.title, "A tone");
        assert!((1990..=2010).contains(&info.length.as_millis()), "{info:?}");
        assert!(inspect(data, "x.wav", Duration::from_secs(1)).is_err());
        assert!(
            inspect(
                Arc::from(&b"not music at all"[..]),
                "x.mp3",
                Duration::from_secs(60)
            )
            .is_err()
        );
        let mut cut = wav(44_100, 1.0, 440.0);
        cut.truncate(30);
        assert!(inspect(cut.into(), "x.wav", Duration::from_secs(60)).is_err());
    }

    #[test]
    fn its_sound_comes_as_twenty_milliseconds_at_a_time() {
        let data: Arc<[u8]> = wav(44_100, 1.0, 440.0).into();
        let pool = Pool::new(1);
        let ahead = Ahead::start(&pool, "t", 8, move |feed| {
            play(data, "t.wav", 128, Duration::from_secs(60), feed)
        })
        .unwrap();
        let mut frames = Vec::new();
        loop {
            match ahead.wait(Duration::from_secs(5)) {
                Taken::Item(f) => frames.push(f),
                Taken::Done => break,
                Taken::NotYet => panic!("stuck"),
            }
        }
        // One second, give or take the resampler's edge.
        assert!((48..=52).contains(&frames.len()), "{}", frames.len());
        let mut dec = schatter_bot_media::opus::Decoder::new(RATE, opus_channels()).unwrap();
        let mut pcm = vec![0f32; FRAME * 2];
        for f in &frames {
            assert_eq!(dec.decode_float(f, &mut pcm, false).unwrap(), FRAME);
        }
    }

    fn opus_channels() -> schatter_bot_media::opus::Channels {
        schatter_bot_media::opus::Channels::Stereo
    }
}
