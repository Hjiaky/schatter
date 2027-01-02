//! The codec: a voice encoder, a small decoder for tests elsewhere, and a
//! measure of how much of a signal is one tone.

use crate::{FRAME, RATE};
use opus::{Application, Bitrate, Channels, Decoder, Encoder};

/// Bit rate of a voice, in bits per second. At a constant rate this sounds as
/// good as a varying one of 32 kbit/s (`docs/testing.md`, "Voice").
const BITRATE: i32 = 40_000;
/// How much work the encoder puts into a frame, 0 to 10; 9 is libopus' own
/// choice. 7 takes a sixth less and sounds a little worse.
const COMPLEXITY: i32 = 9;
/// The loss the encoder plans for, in percent. Without it libopus adds no
/// forward error correction even when it is switched on.
const EXPECTED_LOSS: i32 = 10;
/// Room for one encoded frame. Opus never needs more than 1275 bytes for
/// 20 ms.
const MAX_ENCODED: usize = 1500;
/// The longest packet Opus allows: 120 ms.
pub(crate) const MAX_PACKET_SAMPLES: usize = 5760;
/// The most bytes of a packet that are looked at. A real packet of 120 ms
/// stays far below this.
pub(crate) const MAX_PACKET_BYTES: usize = 4000;

/// Mono voice encoder: 48 kHz, frames of 20 ms, tuned for speech, in-band
/// forward error correction on, 40 kbit/s, every packet of the same length.
pub struct VoiceEncoder {
    encoder: Encoder,
}

impl VoiceEncoder {
    /// A new encoder, or why libopus would not make one.
    pub fn new() -> Result<Self, String> {
        let mut encoder =
            Encoder::new(RATE, Channels::Mono, Application::Voip).map_err(|e| e.to_string())?;
        encoder
            .set_bitrate(Bitrate::Bits(BITRATE))
            .map_err(|e| e.to_string())?;
        encoder
            .set_complexity(COMPLEXITY)
            .map_err(|e| e.to_string())?;
        // Every packet as long as the next: lengths are not encrypted, and
        // following the speech they would give it away.
        encoder.set_vbr(false).map_err(|e| e.to_string())?;
        encoder.set_inband_fec(true).map_err(|e| e.to_string())?;
        encoder
            .set_packet_loss_perc(EXPECTED_LOSS)
            .map_err(|e| e.to_string())?;
        Ok(VoiceEncoder { encoder })
    }

    /// Encodes one frame. `pcm` must be exactly [`FRAME`] samples; anything
    /// else is an error. Samples that are not numbers count as silence and
    /// the rest is held to [-1, 1].
    pub fn encode(&mut self, pcm: &[f32]) -> Result<Vec<u8>, String> {
        if pcm.len() != FRAME {
            return Err(format!(
                "a frame is {FRAME} samples, not {len}",
                len = pcm.len()
            ));
        }
        let mut clean = [0f32; FRAME];
        for (to, from) in clean.iter_mut().zip(pcm) {
            *to = if from.is_finite() {
                from.clamp(-1.0, 1.0)
            } else {
                0.0
            };
        }
        self.encoder
            .encode_vec_float(&clean, MAX_ENCODED)
            .map_err(|e| e.to_string())
    }
}

/// Decodes one voice to mono samples at 48 kHz. For tests and tools that
/// want to hear what was sent without depending on Opus themselves; what
/// is played goes through the [`Mixer`](crate::Mixer) instead.
pub struct MonoDecoder {
    decoder: Option<Decoder>,
}

impl MonoDecoder {
    /// A new decoder. Should libopus refuse to make one, every
    /// [`decode`](Self::decode) answers `None`.
    pub fn new() -> Self {
        let decoder = Decoder::new(RATE, Channels::Mono)
            .map_err(|e| log::warn!("no opus decoder: {e}"))
            .ok();
        MonoDecoder { decoder }
    }

    /// The samples of one Opus packet (mono, or stereo mixed down), or
    /// `None` when it is empty, too large or does not decode.
    pub fn decode(&mut self, opus: &[u8]) -> Option<Vec<f32>> {
        let decoder = self.decoder.as_mut()?;
        let samples = packet_samples(opus)?;
        let mut pcm = vec![0f32; samples];
        let got = decoder.decode_float(opus, &mut pcm, false).ok()?;
        if got == 0 || got > samples {
            return None;
        }
        pcm.truncate(got);
        Some(pcm)
    }
}

impl Default for MonoDecoder {
    fn default() -> Self {
        Self::new()
    }
}

/// The same as [`MonoDecoder::decode`], as a function.
pub fn decode_mono(decoder_state: &mut MonoDecoder, opus: &[u8]) -> Option<Vec<f32>> {
    decoder_state.decode(opus)
}

/// How many samples per channel a packet holds at 48 kHz, if it is a
/// packet at all and of a size this crate takes.
pub(crate) fn packet_samples(opus: &[u8]) -> Option<usize> {
    if opus.is_empty() || opus.len() > MAX_PACKET_BYTES {
        return None;
    }
    let samples = opus::packet::get_nb_samples(opus, RATE).ok()?;
    (1..=MAX_PACKET_SAMPLES)
        .contains(&samples)
        .then_some(samples)
}

/// How much of `pcm` (mono, 48 kHz) is a sine of `freq` Hz: its power at
/// that frequency over its whole power (Goertzel). About 1.0 for a clean
/// sine with a whole number of periods in `pcm`, 0.0 for silence, for an
/// empty slice and for a frequency that is not a number.
pub fn purity(pcm: &[f32], freq: f32) -> f32 {
    if pcm.is_empty() || !freq.is_finite() {
        return 0.0;
    }
    let omega = std::f64::consts::TAU * freq as f64 / RATE as f64;
    let coefficient = 2.0 * omega.cos();
    let (mut s1, mut s2, mut total) = (0f64, 0f64, 0f64);
    for sample in pcm {
        let x = if sample.is_finite() {
            *sample as f64
        } else {
            0.0
        };
        let s0 = x + coefficient * s1 - s2;
        s2 = s1;
        s1 = s0;
        total += x * x;
    }
    if total < 1e-12 {
        return 0.0;
    }
    let power = s1 * s1 + s2 * s2 - coefficient * s1 * s2;
    (2.0 * power / (pcm.len() as f64 * total)).clamp(0.0, 1.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Tone, Voice, noise, rms};

    #[test]
    fn a_clean_sine_is_pure_and_silence_is_not() {
        let mut tone = Tone::new(440.0);
        let pcm: Vec<f32> = (0..25).flat_map(|_| tone.frame()).collect();
        assert!(purity(&pcm, 440.0) > 0.99, "{}", purity(&pcm, 440.0));
        assert!(purity(&pcm, 1000.0) < 0.01);
        assert_eq!(purity(&vec![0.0; 4800], 440.0), 0.0);
        assert_eq!(purity(&[], 440.0), 0.0);
        assert_eq!(purity(&pcm, f32::NAN), 0.0);
        assert_eq!(purity(&[f32::NAN, f32::INFINITY], 440.0), 0.0);
    }

    #[test]
    fn noise_is_not_pure() {
        let pcm: Vec<f32> = noise(48_000, 7)
            .iter()
            .map(|b| *b as f32 / 128.0 - 1.0)
            .collect();
        assert!(purity(&pcm, 440.0) < 0.05);
    }

    #[test]
    fn a_voice_survives_the_codec() {
        let mut voice = Voice::new(440.0);
        let mut decoder = MonoDecoder::new();
        let mut pcm = Vec::new();
        for _ in 0..50 {
            let opus = voice.frame();
            assert!(opus.len() < 400, "40 kbit/s is 100 bytes a frame");
            let frame = decode_mono(&mut decoder, &opus).expect("decodes");
            assert_eq!(frame.len(), FRAME);
            pcm.extend(frame);
        }
        let settled = &pcm[pcm.len() - 24_000..];
        assert!(purity(settled, 440.0) > 0.9, "{}", purity(settled, 440.0));
        let loudness = rms(settled);
        assert!((0.15..0.28).contains(&loudness), "{loudness}");
    }

    /// Lengths are not encrypted: a loud frame, a quiet one, a hiss and
    /// silence are all as long.
    #[test]
    fn a_frame_is_as_long_whatever_is_in_it() {
        let mut encoder = VoiceEncoder::new().unwrap();
        let mut tone = Tone::new(440.0);
        for n in 0..400u64 {
            let hiss = noise(FRAME, n + 1);
            let pcm: Vec<f32> = (tone.frame().iter().zip(hiss))
                .map(|(tone, hiss)| match n / 25 % 4 {
                    0 => *tone,
                    1 => 0.01 * tone,
                    2 => 0.3 * (hiss as f32 / 128.0 - 1.0),
                    _ => 0.0,
                })
                .collect();
            assert_eq!(encoder.encode(&pcm).unwrap().len(), 100, "frame {n}");
        }
    }

    #[test]
    fn the_encoder_takes_whole_frames_only() {
        let mut encoder = VoiceEncoder::new().unwrap();
        assert!(encoder.encode(&[]).is_err());
        assert!(encoder.encode(&[0.0; FRAME - 1]).is_err());
        assert!(encoder.encode(&[0.0; FRAME + 1]).is_err());
        assert!(encoder.encode(&[0.0; FRAME * 2]).is_err());
        assert!(encoder.encode(&vec![0.0; 1_000_000]).is_err());
        assert!(encoder.encode(&[0.0; FRAME]).is_ok());
    }

    #[test]
    fn the_encoder_takes_samples_that_are_not_sound() {
        let mut encoder = VoiceEncoder::new().unwrap();
        let mut decoder = MonoDecoder::new();
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30, -1e30] {
            let opus = encoder.encode(&[bad; FRAME]).expect("encodes");
            let pcm = decoder.decode(&opus).expect("decodes");
            assert!(pcm.iter().all(|s| s.is_finite()));
        }
    }

    #[test]
    fn the_decoder_drops_what_is_not_a_frame() {
        let mut decoder = MonoDecoder::new();
        assert_eq!(decoder.decode(&[]), None);
        assert_eq!(decoder.decode(&noise(1_000_000, 1)), None);
        for seed in 0..500 {
            let len = 1 + (seed as usize * 7) % 300;
            if let Some(pcm) = decoder.decode(&noise(len, seed)) {
                assert!(!pcm.is_empty() && pcm.len() <= MAX_PACKET_SAMPLES);
            }
        }
        // And it still works afterwards.
        let mut voice = Voice::new(440.0);
        assert_eq!(decoder.decode(&voice.frame()).map(|p| p.len()), Some(FRAME));
    }
}
