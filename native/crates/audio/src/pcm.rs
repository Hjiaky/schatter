//! What WASAPI's process loopback (`process_loopback.rs`) is asked for and
//! hands back, apart from Windows, so that it is tested everywhere: the
//! formats tried, in the order they are tried, what a `WAVEFORMATEX` says
//! of each, and the bytes of a packet made samples.

/// How a sample is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sample {
    /// 32-bit float (`WAVE_FORMAT_IEEE_FLOAT`).
    F32,
    /// 16-bit signed integer (`WAVE_FORMAT_PCM`).
    I16,
}

/// A format to ask the process loopback for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    pub rate: u32,
    pub channels: u16,
    pub sample: Sample,
}

/// What is asked for, in this order. The process loopback has no format of
/// its own to tell (it is not a device); the system converts to what is
/// asked, and these are what it is known to take.
pub const FORMATS: [Format; 3] = [
    Format {
        rate: 48_000,
        channels: 2,
        sample: Sample::F32,
    },
    Format {
        rate: 48_000,
        channels: 2,
        sample: Sample::I16,
    },
    Format {
        rate: 44_100,
        channels: 2,
        sample: Sample::I16,
    },
];

/// The fields of a `WAVEFORMATEX` for a format: the tag, bits per sample,
/// bytes per frame (all channels), bytes per second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wave {
    pub tag: u16,
    pub bits: u16,
    pub block_align: u16,
    pub bytes_per_second: u32,
}

impl Format {
    pub fn wave(&self) -> Wave {
        let (tag, bits) = match self.sample {
            Sample::F32 => (3, 32),
            Sample::I16 => (1, 16),
        };
        let block_align = self.channels.max(1).saturating_mul(bits / 8);
        Wave {
            tag,
            bits,
            block_align,
            bytes_per_second: self.rate.saturating_mul(u32::from(block_align)),
        }
    }
}

/// The most frames one packet is taken with: two seconds at 48 kHz. A
/// packet the system says is larger is not read.
pub const MAX_PACKET_FRAMES: u32 = 96_000;

/// The bytes of a packet of `frames` frames, if it is one this reads.
pub fn packet_bytes(frames: u32, block_align: u16) -> Option<usize> {
    if frames > MAX_PACKET_FRAMES || block_align == 0 {
        return None;
    }
    (frames as usize).checked_mul(usize::from(block_align))
}

/// Appends the samples in `bytes` to `out` as floats in -1..1. A sample
/// cut off at the end is left out; numbers that are not numbers are
/// silence.
pub fn to_f32(sample: Sample, bytes: &[u8], out: &mut Vec<f32>) {
    match sample {
        Sample::F32 => out.extend(bytes.as_chunks::<4>().0.iter().map(|b| {
            let s = f32::from_le_bytes(*b);
            if s.is_finite() {
                s.clamp(-1.0, 1.0)
            } else {
                0.0
            }
        })),
        Sample::I16 => out.extend(
            bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| f32::from(i16::from_le_bytes(*b)) / 32_768.0),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_say_what_a_waveformatex_says() {
        assert_eq!(
            FORMATS[0].wave(),
            Wave {
                tag: 3,
                bits: 32,
                block_align: 8,
                bytes_per_second: 384_000
            }
        );
        assert_eq!(
            FORMATS[2].wave(),
            Wave {
                tag: 1,
                bits: 16,
                block_align: 4,
                bytes_per_second: 176_400
            }
        );
        // Float first: no conversion lost in between.
        assert_eq!(FORMATS[0].sample, Sample::F32);
    }

    #[test]
    fn packets_are_held_to_their_end() {
        assert_eq!(packet_bytes(480, 8), Some(3840));
        assert_eq!(packet_bytes(0, 8), Some(0));
        assert_eq!(packet_bytes(MAX_PACKET_FRAMES + 1, 8), None);
        assert_eq!(packet_bytes(u32::MAX, u16::MAX), None);
        assert_eq!(packet_bytes(10, 0), None);
    }

    #[test]
    fn bytes_become_samples() {
        let mut out = Vec::new();
        let mut bytes = Vec::new();
        for s in [0.5f32, -1.5, f32::NAN, f32::INFINITY, -0.25] {
            bytes.extend_from_slice(&s.to_le_bytes());
        }
        bytes.push(7); // a sample cut off
        to_f32(Sample::F32, &bytes, &mut out);
        assert_eq!(out, vec![0.5, -1.0, 0.0, 0.0, -0.25]);
        out.clear();
        let bytes: Vec<u8> = [i16::MIN, 0, 16_384, i16::MAX]
            .iter()
            .flat_map(|s| s.to_le_bytes())
            .chain([1])
            .collect();
        to_f32(Sample::I16, &bytes, &mut out);
        assert_eq!(out.len(), 4);
        assert_eq!(out[0], -1.0);
        assert_eq!(out[1], 0.0);
        assert_eq!(out[2], 0.5);
        assert!(out[3] < 1.0 && out[3] > 0.999);
    }
}
