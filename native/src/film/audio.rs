//! A film's sound, and a sound of the chat: AAC, MP3, Vorbis and FLAC by
//! symphonia, Opus by libopus (the decoders the program has for the
//! soundboard), PCM here, made into stereo at 48 kHz, what the mixer
//! plays. Packets come from anyone's file: a decoder's panic is caught and
//! ends the sound, never the program, and what a packet may make is
//! bounded. What a decoder would allocate by when it is made (Vorbis'
//! codebooks, FLAC's block size) is read and bounded here first, since an
//! allocation that fails ends the process where no panic is caught.

use std::panic::{AssertUnwindSafe, catch_unwind};

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{
    CODEC_TYPE_AAC, CODEC_TYPE_FLAC, CODEC_TYPE_MP3, CODEC_TYPE_VORBIS, CodecParameters,
    DecoderOptions,
};
use symphonia::core::formats::Packet;

use super::index::{Audio, Pcm, Read, Refused, Sound};

const RATE: u32 = 48_000;
/// The most frames one packet may decode to (AAC: 1024, MP3: 1152, Opus:
/// 5760 at 48 kHz).
const MAX_PACKET_FRAMES: usize = 1 << 16;
/// The most entries of all of a Vorbis stream's codebooks together, and
/// the most values of their lookup tables: far more than an encoder
/// writes (libvorbis' largest books have some thousands).
const MAX_VORBIS_ENTRIES: u64 = 1 << 20;
const MAX_VORBIS_VALUES: u64 = 1 << 22;

enum Inner {
    Symphonia {
        decoder: Box<dyn symphonia::core::codecs::Decoder>,
        buffer: Option<SampleBuffer<f32>>,
    },
    Opus {
        decoder: opus::Decoder,
        channels: usize,
        pcm: Vec<f32>,
    },
    Pcm(Pcm),
}

/// A film's sound, decoded packet by packet.
pub struct SoundDecoder {
    inner: Option<Inner>,
    /// Frames at the start not to be played (Opus' pre-skip), at the
    /// decoder's rate, still to drop.
    skip: usize,
    first_skip: usize,
    resampler: Resampler,
    /// The sound's own rate, as the decoder says it.
    rate: u32,
}

/// The AudioSpecificConfig of an AAC stream as the decoder here takes it:
/// AAC-LC of one or two channels. HE-AAC (SBR, PS) is decoded as the LC
/// core it carries, at half its rate and without its highs, as a decoder
/// without SBR does.
pub fn aac_core(asc: &[u8]) -> Read<Vec<u8>> {
    struct Bits<'a>(&'a [u8], usize);
    impl Bits<'_> {
        fn take(&mut self, n: usize) -> Option<u32> {
            let mut v = 0u32;
            for _ in 0..n {
                let byte = *self.0.get(self.1 / 8)?;
                v = (v << 1) | u32::from((byte >> (7 - self.1 % 8)) & 1);
                self.1 += 1;
            }
            Some(v)
        }
        fn object(&mut self) -> Option<u32> {
            let o = self.take(5)?;
            if o == 31 {
                Some(32 + self.take(6)?)
            } else {
                Some(o)
            }
        }
        fn rate(&mut self) -> Option<u32> {
            let i = self.take(4)?;
            // An explicit rate: said as one the decoder will correct.
            if i == 15 {
                self.take(24).map(|_| 15)
            } else {
                Some(i)
            }
        }
    }
    let bad = || Refused::damaged("AAC configuration that does not read");
    let mut b = Bits(asc, 0);
    let mut object = b.object().ok_or_else(bad)?;
    let mut rate = b.rate().ok_or_else(bad)?;
    let channels = b.take(4).ok_or_else(bad)?;
    if object == 5 || object == 29 {
        // The core's: the rate given first is the core's, then the
        // extension's rate, then the core's type.
        let _extension_rate = b.rate().ok_or_else(bad)?;
        object = b.object().ok_or_else(bad)?;
    }
    if object != 2 {
        return Err(Refused::Format(match object {
            1 => "AAC Main".into(),
            23 => "AAC-LD".into(),
            39 => "AAC-ELD".into(),
            o => format!("AAC of type {o}"),
        }));
    }
    if rate > 12 {
        // An explicit rate or a reserved one: 48 kHz is said instead.
        rate = 3;
    }
    if !(1..=2).contains(&channels) {
        return Err(Refused::Format("AAC of more than two channels".into()));
    }
    let v = (2u16 << 11) | ((rate as u16) << 7) | ((channels as u16) << 3);
    Ok(v.to_be_bytes().to_vec())
}

impl SoundDecoder {
    pub fn new(audio: &Audio) -> Read<Self> {
        let (inner, skip, rate) = match &audio.sound {
            Sound::Opus { channels, skip } => {
                let n = usize::from(*channels);
                let decoder = opus::Decoder::new(
                    RATE,
                    if n == 2 {
                        opus::Channels::Stereo
                    } else {
                        opus::Channels::Mono
                    },
                )
                .map_err(|_| Refused::damaged("Opus that does not start"))?;
                let inner = Inner::Opus {
                    decoder,
                    channels: n,
                    pcm: vec![0.0; 5760 * n],
                };
                (inner, *skip as usize, RATE)
            }
            Sound::Aac(asc) => {
                let core = aac_core(asc)?;
                let mut params = CodecParameters::new();
                params
                    .for_codec(CODEC_TYPE_AAC)
                    .with_extra_data(core.into_boxed_slice());
                (symphonia_of(&params, "AAC")?, 0, audio.rate)
            }
            Sound::Mp3 => {
                let mut params = CodecParameters::new();
                params.for_codec(CODEC_TYPE_MP3);
                (symphonia_of(&params, "MP3")?, 0, audio.rate)
            }
            Sound::Vorbis(headers) => {
                // Checked when they were read (`ogg::vorbis`).
                let mut params = CodecParameters::new();
                params
                    .for_codec(CODEC_TYPE_VORBIS)
                    .with_extra_data(headers.clone().into_boxed_slice());
                (symphonia_of(&params, "Vorbis")?, 0, audio.rate)
            }
            Sound::Flac(info) => {
                let (rate, _) = flac_info(info)?;
                let mut params = CodecParameters::new();
                params
                    .for_codec(CODEC_TYPE_FLAC)
                    .with_extra_data(info.clone().into_boxed_slice());
                (symphonia_of(&params, "FLAC")?, 0, rate)
            }
            Sound::Pcm(p) => (Inner::Pcm(*p), 0, audio.rate),
        };
        Ok(Self {
            inner: Some(inner),
            skip,
            first_skip: skip,
            resampler: Resampler::new(rate),
            rate,
        })
    }

    /// Forgets what was decoded, for a seek.
    pub fn reset(&mut self) {
        match &mut self.inner {
            Some(Inner::Symphonia { decoder, .. }) => {
                if catch_unwind(AssertUnwindSafe(|| decoder.reset())).is_err() {
                    self.inner = None;
                }
            }
            Some(Inner::Opus { decoder, .. }) => {
                let _ = decoder.reset_state();
            }
            Some(Inner::Pcm(_)) | None => {}
        }
        self.resampler = Resampler::new(self.rate);
        self.skip = 0;
    }

    /// Back to the very start: the start's frames are dropped again.
    pub fn rewind(&mut self) {
        self.reset();
        self.skip = self.first_skip;
    }

    /// Whether the sound still decodes: a decoder that panicked is gone.
    pub fn alive(&self) -> bool {
        self.inner.is_some()
    }

    /// Decodes one packet and adds it to `out`, stereo at 48 kHz. A packet
    /// that does not decode adds nothing (`false`); a panic ends the sound.
    pub fn decode(&mut self, packet: &[u8], out: &mut Vec<f32>) -> bool {
        let mut stereo: Vec<[f32; 2]> = Vec::new();
        let ok = match &mut self.inner {
            None => return false,
            Some(Inner::Pcm(p)) => {
                pcm_frames(p, packet, &mut stereo);
                true
            }
            Some(Inner::Opus {
                decoder,
                channels,
                pcm,
            }) => match decoder.decode_float(packet, pcm, false) {
                Ok(frames) => {
                    let n = *channels;
                    for f in pcm[..frames.min(pcm.len() / n) * n].chunks_exact(n) {
                        stereo.push(if n == 2 { [f[0], f[1]] } else { [f[0], f[0]] });
                    }
                    true
                }
                Err(_) => false,
            },
            Some(Inner::Symphonia { decoder, buffer }) => {
                let p = Packet::new_from_slice(0, 0, 0, packet);
                let got = catch_unwind(AssertUnwindSafe(|| -> Option<(u32, Vec<[f32; 2]>)> {
                    let decoded = decoder.decode(&p).ok()?;
                    let spec = *decoded.spec();
                    let n = spec.channels.count().max(1);
                    if decoded.capacity() > MAX_PACKET_FRAMES
                        || decoded.frames() > MAX_PACKET_FRAMES
                    {
                        return None;
                    }
                    let fits = buffer
                        .as_ref()
                        .is_some_and(|b| b.capacity() >= decoded.capacity() * n);
                    if !fits {
                        *buffer = Some(SampleBuffer::<f32>::new(decoded.capacity() as u64, spec));
                    }
                    let b = buffer.as_mut()?;
                    b.copy_interleaved_ref(decoded);
                    let frames = b
                        .samples()
                        .chunks_exact(n)
                        .map(|f| if n >= 2 { [f[0], f[1]] } else { [f[0], f[0]] })
                        .collect();
                    Some((spec.rate, frames))
                }));
                match got {
                    Ok(Some((rate, frames))) => {
                        if rate != self.rate && (8_000..=192_000).contains(&rate) {
                            self.rate = rate;
                            self.resampler = Resampler::new(rate);
                        }
                        stereo = frames;
                        true
                    }
                    Ok(None) => false,
                    Err(_) => {
                        self.inner = None;
                        false
                    }
                }
            }
        };
        let drop = self.skip.min(stereo.len());
        self.skip -= drop;
        self.resampler.push(&stereo[drop..], out);
        ok
    }
}

/// Interleaved PCM as stereo frames (the first two channels; one is
/// played on both sides). What does not fill a whole frame is left out.
fn pcm_frames(p: &Pcm, bytes: &[u8], out: &mut Vec<[f32; 2]>) {
    let width = usize::from(p.bits / 8);
    let frame = p.frame_bytes();
    if frame == 0 {
        return;
    }
    let sample = |b: &[u8]| -> f32 {
        let mut v = [0u8; 8];
        if p.big_endian {
            v[8 - width..].copy_from_slice(b);
            v.reverse();
        } else {
            v[..width].copy_from_slice(b);
        }
        let le = u64::from_le_bytes(v);
        match (p.float, width) {
            (true, 4) => f32::from_bits(le as u32),
            (true, _) => f64::from_bits(le) as f32,
            (false, 1) if p.unsigned => (f32::from(le as u8) - 128.0) / 128.0,
            (false, 1) => f32::from(le as u8 as i8) / 128.0,
            (false, _) => {
                // Sign-extended from its own width.
                let shift = 64 - 8 * width as u32;
                (((le << shift) as i64) >> shift) as f32 / (1u64 << (8 * width - 1)) as f32
            }
        }
    };
    out.reserve(bytes.len() / frame);
    for f in bytes.chunks_exact(frame) {
        let left = sample(&f[..width]);
        let right = if p.channels >= 2 {
            sample(&f[width..2 * width])
        } else {
            left
        };
        out.push([left, right]);
    }
}

/// The rate and channels of FLAC's STREAMINFO, held to what is played: a
/// block of at most 65 535 frames, one to eight channels, 4 to 32 bits.
pub fn flac_info(info: &[u8]) -> Read<(u32, u8)> {
    let bad = || Refused::damaged("FLAC's stream information does not read");
    let info: &[u8; 34] = info.try_into().map_err(|_| bad())?;
    let min_block = u16::from_be_bytes([info[0], info[1]]);
    let max_block = u16::from_be_bytes([info[2], info[3]]);
    let rate = (u32::from(info[10]) << 12) | (u32::from(info[11]) << 4) | u32::from(info[12] >> 4);
    let channels = ((info[12] >> 1) & 7) + 1;
    let bits = (((info[12] & 1) << 4) | (info[13] >> 4)) + 1;
    if min_block < 16 || max_block < min_block || bits < 4 {
        return Err(bad());
    }
    if !(8_000..=192_000).contains(&rate) {
        return Err(Refused::Format(format!("FLAC at {rate} Hz")));
    }
    Ok((rate, channels))
}

/// Reads LSB first, as Vorbis packs its bits.
struct Lsb<'a> {
    data: &'a [u8],
    at: u64,
}

impl Lsb<'_> {
    fn take(&mut self, n: u32) -> Read<u64> {
        let mut v = 0u64;
        for i in 0..n {
            let byte = self
                .data
                .get((self.at / 8) as usize)
                .ok_or_else(|| Refused::damaged("Vorbis' setup ends early"))?;
            v |= u64::from((byte >> (self.at % 8)) & 1) << i;
            self.at += 1;
        }
        Ok(v)
    }

    fn skip(&mut self, bits: u64) -> Read<()> {
        self.at = self.at.saturating_add(bits);
        if self.at > self.data.len() as u64 * 8 {
            return Err(Refused::damaged("Vorbis' setup ends early"));
        }
        Ok(())
    }
}

/// The largest `v` with `v^dims <= entries`, as Vorbis counts the values
/// of a lookup table of type 1.
fn lookup1(entries: u64, dims: u64) -> u64 {
    let fits = |v: u64| {
        u32::try_from(dims)
            .ok()
            .and_then(|d| v.checked_pow(d))
            .is_some_and(|p| p <= entries)
    };
    let mut v = (entries as f64).powf(1.0 / dims as f64).floor() as u64;
    while v > 0 && !fits(v) {
        v -= 1;
    }
    while fits(v + 1) {
        v += 1;
    }
    v
}

/// Checks the codebooks of a Vorbis setup header before the decoder makes
/// them: it allocates a table of entries times dimensions for each, and a
/// list of its entries, by what the header says, before it reads them, so
/// a header of a few bytes could ask for terabytes. The rest of the setup
/// (floors, residues, mappings) the decoder bounds by the block size.
pub fn vorbis_setup(setup: &[u8], _channels: u8) -> Read<()> {
    let bad = |why: &str| Refused::damaged(format!("Vorbis' setup: {why}"));
    let mut b = Lsb {
        data: setup,
        at: 7 * 8,
    };
    let books = b.take(8)? + 1;
    let (mut entries_all, mut values_all) = (0u64, 0u64);
    for _ in 0..books {
        if b.take(24)? != 0x56_4342 {
            return Err(bad("a codebook lacks its mark"));
        }
        let dims = b.take(16)?;
        let entries = b.take(24)?;
        entries_all += entries;
        if entries_all > MAX_VORBIS_ENTRIES {
            return Err(bad("too many entries"));
        }
        if b.take(1)? == 0 {
            let sparse = b.take(1)? == 1;
            for _ in 0..entries {
                if !sparse || b.take(1)? == 1 {
                    b.take(5)?;
                }
            }
        } else {
            b.take(5)?;
            let mut done = 0u64;
            while done < entries {
                let bits = 64 - (entries - done).leading_zeros();
                done += b.take(bits)?;
            }
            if done > entries {
                return Err(bad("lengths beyond the entries"));
            }
        }
        match b.take(4)? {
            0 => {}
            kind @ (1 | 2) => {
                if dims == 0 {
                    return Err(bad("a lookup table without dimensions"));
                }
                b.take(32)?;
                b.take(32)?;
                let value_bits = b.take(4)? + 1;
                b.take(1)?;
                values_all = values_all.saturating_add(entries.saturating_mul(dims));
                if values_all > MAX_VORBIS_VALUES {
                    return Err(bad("lookup tables too large"));
                }
                let values = if kind == 1 {
                    lookup1(entries, dims)
                } else {
                    entries * dims
                };
                b.skip(values.saturating_mul(value_bits))?;
            }
            _ => return Err(bad("a lookup of an unknown type")),
        }
    }
    Ok(())
}

fn symphonia_of(params: &CodecParameters, name: &str) -> Read<Inner> {
    let made =
        catch_unwind(|| symphonia::default::get_codecs().make(params, &DecoderOptions::default()));
    match made {
        Ok(Ok(decoder)) => Ok(Inner::Symphonia {
            decoder,
            buffer: None,
        }),
        _ => Err(Refused::Format(name.into())),
    }
}

/// From any rate to 48 kHz, by straight lines between frames, across
/// packets.
struct Resampler {
    step: f64,
    /// Where the next frame out lies, in frames in, from `last` (0).
    t: f64,
    last: [f32; 2],
}

impl Resampler {
    fn new(rate: u32) -> Self {
        Self {
            step: f64::from(rate.clamp(8_000, 192_000)) / f64::from(RATE),
            t: 1.0,
            last: [0.0; 2],
        }
    }

    fn push(&mut self, input: &[[f32; 2]], out: &mut Vec<f32>) {
        if input.is_empty() {
            return;
        }
        let clean = |s: f32| {
            if s.is_finite() {
                s.clamp(-1.0, 1.0)
            } else {
                0.0
            }
        };
        let n = input.len() as f64;
        let at = |i: usize| if i == 0 { self.last } else { input[i - 1] };
        while self.t < n {
            let i = self.t as usize;
            let f = (self.t - i as f64) as f32;
            let (a, b) = (at(i), at(i + 1));
            out.push(clean(a[0] + (b[0] - a[0]) * f));
            out.push(clean(a[1] + (b[1] - a[1]) * f));
            self.t += self.step;
        }
        self.t -= n;
        self.last = input[input.len() - 1];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn he_aac_is_played_as_its_core_and_others_are_named() {
        // AAC-LC, 44.1 kHz, stereo.
        assert_eq!(aac_core(&[0x12, 0x10]).unwrap(), vec![0x12, 0x10]);
        // HE-AAC: SBR, 24 kHz core, stereo, 48 kHz extension, LC core.
        let he = [0x2b, 0x11, 0x88, 0x00];
        let core = aac_core(&he).unwrap();
        assert_eq!(core[0] >> 3, 2);
        assert!(matches!(aac_core(&[0x0a, 0x10]), Err(Refused::Format(_))));
        assert!(aac_core(&[]).is_err());
        // Six channels.
        assert!(matches!(aac_core(&[0x11, 0xb0]), Err(Refused::Format(_))));
    }

    #[test]
    fn pcm_of_every_kind_reads_as_its_value() {
        let mut out = Vec::new();
        let p = Pcm::new(16, false, false, 2).unwrap();
        pcm_frames(&p, &[0x00, 0x40, 0x00, 0xc0, 0x00], &mut out);
        assert_eq!(out, vec![[0.5, -0.5]]);
        out.clear();
        let mut p = Pcm::new(8, false, false, 1).unwrap();
        pcm_frames(&p, &[128, 0, 192], &mut out);
        assert_eq!(out, vec![[0.0, 0.0], [-1.0, -1.0], [0.5, 0.5]]);
        out.clear();
        p.unsigned = false;
        pcm_frames(&p, &[0x40], &mut out);
        assert_eq!(out, vec![[0.5, 0.5]]);
        out.clear();
        let p = Pcm::new(24, false, true, 1).unwrap();
        pcm_frames(&p, &[0xc0, 0, 0], &mut out);
        assert_eq!(out, vec![[-0.5, -0.5]]);
        out.clear();
        let p = Pcm::new(32, true, false, 1).unwrap();
        pcm_frames(&p, &0.25f32.to_le_bytes(), &mut out);
        let p = Pcm::new(64, true, true, 1).unwrap();
        pcm_frames(&p, &(-0.75f64).to_be_bytes(), &mut out);
        assert_eq!(out, vec![[0.25, 0.25], [-0.75, -0.75]]);
        assert!(Pcm::new(12, false, false, 1).is_err());
        assert!(Pcm::new(16, false, false, 9).is_err());
        assert!(Pcm::new(16, true, false, 1).is_err());
    }

    /// A setup header of one codebook, as `bits` (value, count) pack it.
    fn setup(fields: &[(u64, u32)]) -> Vec<u8> {
        let mut out = b"\x05vorbis".to_vec();
        let (mut byte, mut used) = (0u8, 0u32);
        for &(v, n) in fields {
            for i in 0..n {
                byte |= (((v >> i) & 1) as u8) << used;
                used += 1;
                if used == 8 {
                    out.push(byte);
                    (byte, used) = (0, 0);
                }
            }
        }
        out.push(byte);
        out.extend_from_slice(&[0; 16]);
        out
    }

    #[test]
    fn a_vorbis_setup_that_asks_for_terabytes_is_refused_before_the_decoder_sees_it() {
        // One book of 2^24 - 1 entries of 65 535 dimensions, its lengths
        // in a few bits ("ordered"), a lookup table of type 1: the decoder
        // would make 2^40 values of it at once.
        let huge = setup(&[
            (0, 8),
            (0x56_4342, 24),
            (65_535, 16),
            ((1 << 24) - 1, 24),
            (1, 1),
            (0, 5),
            ((1 << 24) - 1, 24),
            (1, 4),
        ]);
        assert!(vorbis_setup(&huge, 2).is_err());
        // A small book is taken: 16 entries of 2 dimensions, type 1.
        let mut fields = vec![(0, 8), (0x56_4342, 24), (2, 16), (16, 24), (0, 1), (0, 1)];
        fields.extend(std::iter::repeat_n((3, 5), 16));
        fields.extend([(1, 4), (0, 32), (0, 32), (3, 4), (0, 1)]);
        fields.extend(std::iter::repeat_n((1, 4), 4));
        assert!(vorbis_setup(&setup(&fields), 2).is_ok());
        assert_eq!(lookup1(16, 2), 4);
        assert_eq!(lookup1(17, 2), 4);
        assert_eq!(lookup1(15, 2), 3);
        assert_eq!(lookup1((1 << 24) - 1, 65_535), 1);
        // Cut anywhere, it is refused, never a panic.
        let small = setup(&fields);
        for cut in 0..small.len() {
            let _ = vorbis_setup(&small[..cut], 2);
        }
    }

    #[test]
    fn the_resampler_keeps_the_length_and_the_shape() {
        let mut r = Resampler::new(24_000);
        let mut out = Vec::new();
        let input: Vec<[f32; 2]> = (0..2400).map(|i| [i as f32 / 2400.0, 0.5]).collect();
        for part in input.chunks(100) {
            r.push(part, &mut out);
        }
        assert!((out.len() / 2).abs_diff(4800) <= 2, "{}", out.len());
        assert!(out.chunks(2).all(|f| f[1] == 0.5));
        let mut r = Resampler::new(48_000);
        let mut same = Vec::new();
        r.push(&[[f32::NAN, 2.0], [0.25, -3.0]], &mut same);
        // One frame is held back, to draw the line to the next.
        assert_eq!(same, vec![0.0, 1.0]);
        r.push(&[[0.5, 0.5]], &mut same);
        assert_eq!(same, vec![0.0, 1.0, 0.25, -1.0]);
    }
}
