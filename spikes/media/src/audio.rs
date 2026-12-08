//! A music file as 48 kHz stereo, 20 ms at a time: symphonia reads and
//! decodes, rubato resamples, libopus encodes.

use std::fs::File;
use std::path::Path;

use anyhow::{Context, Result, anyhow};
use rubato::{FftFixedIn, Resampler};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

pub const RATE: u32 = 48_000;
/// 20 ms at 48 kHz.
pub const FRAME: usize = 960;

/// Reads a whole file into interleaved stereo at 48 kHz. A bot would stream
/// it; for a spike of a few minutes, memory is cheaper than code.
pub fn read(path: &Path) -> Result<Vec<f32>> {
    let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe().format(
        &hint,
        stream,
        &FormatOptions::default(),
        &MetadataOptions::default(),
    )?;
    let mut format = probed.format;
    let track = format
        .default_track()
        .ok_or(anyhow!("no audio track"))?
        .clone();
    let mut decoder =
        symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default())?;
    let rate = track
        .codec_params
        .sample_rate
        .ok_or(anyhow!("no sample rate"))?;
    let mut left = Vec::new();
    let mut right = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(symphonia::core::errors::Error::IoError(_)) => break,
            Err(e) => return Err(e.into()),
        };
        if packet.track_id() != track.id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(symphonia::core::errors::Error::DecodeError(_)) => continue,
            Err(e) => return Err(e.into()),
        };
        let spec = *decoded.spec();
        let channels = spec.channels.count();
        let mut buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        buf.copy_interleaved_ref(decoded);
        for frame in buf.samples().chunks_exact(channels) {
            left.push(frame[0]);
            right.push(*frame.get(1).unwrap_or(&frame[0]));
        }
    }
    let (left, right) = if rate == RATE {
        (left, right)
    } else {
        resample(rate, left, right)?
    };
    Ok(left
        .iter()
        .zip(&right)
        .flat_map(|(l, r)| [*l, *r])
        .collect())
}

fn resample(from: u32, left: Vec<f32>, right: Vec<f32>) -> Result<(Vec<f32>, Vec<f32>)> {
    let chunk = 1024;
    let mut r = FftFixedIn::<f32>::new(from as usize, RATE as usize, chunk, 2, 2)?;
    let (mut l_out, mut r_out) = (Vec::new(), Vec::new());
    let mut at = 0;
    while at + chunk <= left.len() {
        let out = r.process(&[&left[at..at + chunk], &right[at..at + chunk]], None)?;
        l_out.extend_from_slice(&out[0]);
        r_out.extend_from_slice(&out[1]);
        at += chunk;
    }
    Ok((l_out, r_out))
}

/// Opus for music: stereo, full band, 128 kbit/s, 20 ms frames, in-band FEC.
pub fn music_encoder(bitrate: i32) -> Result<opus::Encoder> {
    let mut e = opus::Encoder::new(RATE, opus::Channels::Stereo, opus::Application::Audio)?;
    e.set_bitrate(opus::Bitrate::Bits(bitrate))?;
    e.set_inband_fec(true)?;
    e.set_packet_loss_perc(5)?;
    Ok(e)
}

/// Power of `freq` in mono `pcm` against all the power there is (Goertzel).
pub fn purity(pcm: &[f32], freq: f32) -> f32 {
    let coeff = 2.0 * (std::f32::consts::TAU * freq / RATE as f32).cos();
    let (mut s1, mut s2) = (0.0f32, 0.0f32);
    for &x in pcm {
        let s = x + coeff * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    let energy: f32 = pcm.iter().map(|x| x * x).sum();
    if energy == 0.0 {
        return 0.0;
    }
    2.0 * (s1 * s1 + s2 * s2 - coeff * s1 * s2) / (pcm.len() as f32 * energy)
}

pub fn write_wav(path: &Path, stereo: &[f32]) -> Result<()> {
    use std::io::Write;
    let mut f = std::io::BufWriter::new(File::create(path)?);
    let data = (stereo.len() * 2) as u32;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?;
    f.write_all(&2u16.to_le_bytes())?;
    f.write_all(&RATE.to_le_bytes())?;
    f.write_all(&(RATE * 4).to_le_bytes())?;
    f.write_all(&4u16.to_le_bytes())?;
    f.write_all(&16u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&data.to_le_bytes())?;
    for s in stereo {
        f.write_all(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())?;
    }
    Ok(())
}
