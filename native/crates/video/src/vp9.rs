//! VP9 out of a film's container (WebM, Matroska, MP4), decoded by the
//! `fabric_vp9` crate: safe Rust without dependencies, bit-exact with
//! libvpx, profiles 0 to 3.
//!
//! What it is fed comes from a file someone attached and is hostile. The
//! decoder takes frames up to 16 384 pixels a side, each sample kept in 16
//! bits, eight of them for reference: far more than a film is given here.
//! So every frame's size is read here first, the packet split into its
//! frames as the decoder splits it, and a frame that names more than
//! [`MAX_DIMENSION`] a side or [`MAX_FILM_PIXELS`] in all is refused before
//! the decoder sees it. A frame that takes its size from a reference
//! frame needs no look: every reference was held to the same bound when it
//! was made. The decoder does not panic on damage (tried here); should it
//! all the same, that ends the film, not the program.

use std::panic::{AssertUnwindSafe, catch_unwind};

use fabric_vp9::{Decoder, Samples};

use crate::film::MAX_FILM_PIXELS;
use crate::{Colour, MAX_DIMENSION, MAX_FRAME_BYTES, Picture, i420_to_bgra_as};

/// The colour space VP9 names RGB (its planes G, B, R).
const CS_RGB: u32 = 7;
const CS_BT709: u8 = 2;

/// A film's VP9 track.
pub(crate) struct Vp9Film {
    inner: Decoder,
    /// The next picture has to start from a keyframe: at the start, after
    /// a seek and after a frame that did not decode.
    need_keyframe: bool,
}

impl Vp9Film {
    pub fn new() -> Self {
        Self {
            inner: Decoder::new(),
            need_keyframe: true,
        }
    }

    /// Forgets what was decoded: the next picture comes from a keyframe.
    pub fn reset(&mut self) {
        self.inner = Decoder::new();
        self.need_keyframe = true;
    }

    /// One packet as the container holds it. `Ok(None)` for a frame that
    /// is not shown and for one skipped while waiting for a keyframe;
    /// `Err` for one that does not decode or is too large (those up to
    /// the next keyframe are then skipped).
    pub fn decode(&mut self, packet: &[u8]) -> Result<Option<Picture>, String> {
        let result = self.decode_checked(packet);
        if result.is_err() {
            self.reset();
        }
        result
    }

    fn decode_checked(&mut self, packet: &[u8]) -> Result<Option<Picture>, String> {
        if packet.len() > MAX_FRAME_BYTES {
            return Err(format!("a sample of {} bytes is too large", packet.len()));
        }
        let key = check(packet)?;
        if self.need_keyframe && !key {
            return Ok(None);
        }
        let pictures = catch_unwind(AssertUnwindSafe(|| self.inner.decode(packet)))
            .map_err(|_| "the VP9 decoder failed".to_string())?
            .map_err(|e| e.to_string())?;
        self.need_keyframe = false;
        // A packet shows one picture, or none (a frame kept for reference
        // only); a superframe that shows more is shown by its last.
        match pictures.last() {
            Some(p) => convert(p).map(Some),
            None => Ok(None),
        }
    }
}

/// The frames of a packet as the decoder splits it: those a superframe's
/// index lists (as far as their sizes fit), or the packet itself.
fn split(packet: &[u8]) -> Vec<&[u8]> {
    let Some(&last) = packet.last() else {
        return Vec::new();
    };
    if last & 0xe0 == 0xc0 {
        let size_bytes = usize::from((last >> 3) & 3) + 1;
        let frames = usize::from(last & 7) + 1;
        let index_len = 2 + size_bytes * frames;
        if packet.len() >= index_len && packet[packet.len() - index_len] == last {
            let index = &packet[packet.len() - index_len + 1..packet.len() - 1];
            let data = &packet[..packet.len() - index_len];
            let mut out = Vec::with_capacity(frames);
            let mut at = 0usize;
            for size in index.chunks_exact(size_bytes) {
                let size = size
                    .iter()
                    .rev()
                    .fold(0usize, |v, &b| (v << 8) | usize::from(b));
                if size > data.len() - at {
                    break;
                }
                out.push(&data[at..at + size]);
                at += size;
            }
            return out;
        }
    }
    vec![packet]
}

/// Bits, the most significant first.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn f(&mut self, n: usize) -> Result<u32, String> {
        let mut v = 0u32;
        for _ in 0..n {
            let byte = self
                .data
                .get(self.at / 8)
                .ok_or("a VP9 frame ends in its header")?;
            v = (v << 1) | u32::from((byte >> (7 - self.at % 8)) & 1);
            self.at += 1;
        }
        Ok(v)
    }
}

/// What the start of a frame says.
enum Head {
    /// A frame shown again: the bytes its header took; another frame may
    /// follow in the same bytes.
    Again(usize),
    Frame {
        key: bool,
    },
}

/// Reads a frame's uncompressed header as far as its size, and refuses a
/// size beyond the bounds. Bit for bit as the decoder reads it.
fn head(frame: &[u8]) -> Result<Head, String> {
    let mut r = Bits { data: frame, at: 0 };
    if r.f(2)? != 2 {
        return Err("a VP9 frame lacks its marker".into());
    }
    let low = r.f(1)?;
    let high = r.f(1)?;
    let profile = (high << 1) + low;
    if profile == 3 && r.f(1)? == 1 {
        return Err("a VP9 profile above 3".into());
    }
    if r.f(1)? == 1 {
        r.f(3)?;
        return Ok(Head::Again(r.at.div_ceil(8)));
    }
    let key = r.f(1)? == 0;
    let show = r.f(1)? == 1;
    let error_resilient = r.f(1)? == 1;
    let explicit = if key {
        sync(&mut r)?;
        colour(&mut r, profile)?;
        true
    } else {
        let intra_only = if show { false } else { r.f(1)? == 1 };
        if !error_resilient {
            r.f(2)?;
        }
        if intra_only {
            sync(&mut r)?;
            if profile > 0 {
                colour(&mut r, profile)?;
            }
            r.f(8)?;
            true
        } else {
            r.f(8)?;
            r.f(3 * 4)?;
            // A size taken from a reference frame was held to the bound
            // when that frame was made.
            let mut found = false;
            for _ in 0..3 {
                if r.f(1)? == 1 {
                    found = true;
                    break;
                }
            }
            !found
        }
    };
    if explicit {
        let width = r.f(16)? + 1;
        let height = r.f(16)? + 1;
        if width > MAX_DIMENSION
            || height > MAX_DIMENSION
            || u64::from(width) * u64::from(height) > MAX_FILM_PIXELS
        {
            return Err(format!("a picture of {width}x{height} is too large"));
        }
    }
    Ok(Head::Frame { key })
}

fn sync(r: &mut Bits<'_>) -> Result<(), String> {
    if r.f(24)? != 0x49_83_42 {
        return Err("a VP9 frame lacks its sync code".into());
    }
    Ok(())
}

fn colour(r: &mut Bits<'_>, profile: u32) -> Result<(), String> {
    if profile >= 2 {
        r.f(1)?;
    }
    let space = r.f(3)?;
    if space != CS_RGB {
        r.f(1)?;
        if profile == 1 || profile == 3 {
            r.f(3)?;
        }
    } else if profile == 1 || profile == 3 {
        r.f(1)?;
    } else {
        return Err("RGB in a VP9 profile without it".into());
    }
    Ok(())
}

/// Holds every frame of a packet to the bounds; says whether one of them is
/// a keyframe.
fn check(packet: &[u8]) -> Result<bool, String> {
    let mut key = false;
    for frame in split(packet) {
        let mut data = frame;
        while !data.is_empty() {
            match head(data)? {
                Head::Again(used) => {
                    data = data.get(used..).unwrap_or_default();
                    while data.first() == Some(&0) {
                        data = &data[1..];
                    }
                }
                Head::Frame { key: k } => {
                    key |= k;
                    break;
                }
            }
        }
    }
    Ok(key)
}

/// A picture of the decoder's as one of this crate's: BGRA, at 8 bits, its
/// colours as the stream names them.
fn convert(p: &fabric_vp9::Picture) -> Result<Picture, String> {
    let (width, height) = (p.width, p.height);
    if width == 0
        || height == 0
        || width > MAX_DIMENSION as usize
        || height > MAX_DIMENSION as usize
        || (width as u64) * (height as u64) > MAX_FILM_PIXELS
    {
        return Err(format!("a picture of {width}x{height} is not accepted"));
    }
    if u32::from(p.color_space) == CS_RGB {
        let mut bgra = p.to_rgba();
        for px in bgra.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        if bgra.len() != width * height * 4 {
            return Err("a picture of the wrong size".into());
        }
        return Ok(Picture {
            width: width as u32,
            height: height as u32,
            bgra,
        });
    }
    let colour = Colour {
        full_range: p.full_range,
        bt709: p.color_space == CS_BT709,
    };
    let [y, u, v] = &p.planes;
    if let (Samples::Eight(ys), Samples::Eight(us), Samples::Eight(vs), 1, 1) = (
        &y.samples,
        &u.samples,
        &v.samples,
        p.subsampling_x,
        p.subsampling_y,
    ) {
        return i420_to_bgra_as(
            ys,
            us,
            vs,
            (y.stride, u.stride, v.stride),
            width as u32,
            height as u32,
            colour,
        );
    }
    // Deeper samples or fuller chroma: made 4:2:0 at 8 bits first.
    let shift = p.bit_depth.saturating_sub(8);
    let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
    let (sx, sy) = (usize::from(p.subsampling_x), usize::from(p.subsampling_y));
    let eight = |s: u16| (s >> shift).min(255) as u8;
    let mut ys = Vec::with_capacity(width * height);
    for row in 0..height {
        ys.extend((0..width).map(|x| eight(y.sample(x, row))));
    }
    let chroma = |plane: &fabric_vp9::Plane| {
        let mut out = Vec::with_capacity(cw * ch);
        for row in 0..ch {
            out.extend((0..cw).map(|x| eight(plane.sample((2 * x) >> sx, (2 * row) >> sy))));
        }
        out
    };
    let (us, vs) = (chroma(u), chroma(v));
    i420_to_bgra_as(
        &ys,
        &us,
        &vs,
        (width, cw, cw),
        width as u32,
        height as u32,
        colour,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The start of a keyframe of profile 0 that names its size.
    fn keyframe(width: u32, height: u32) -> Vec<u8> {
        let mut bits: Vec<u8> = Vec::new();
        let mut put = |v: u32, n: usize| {
            for i in (0..n).rev() {
                bits.push(((v >> i) & 1) as u8);
            }
        };
        put(2, 2); // marker
        put(0, 2); // profile 0
        put(0, 1); // not shown again
        put(0, 1); // a keyframe
        put(1, 1); // shown
        put(0, 1); // not error resilient
        put(0x49_83_42, 24);
        put(1, 3); // BT.601
        put(0, 1); // limited range
        put(width - 1, 16);
        put(height - 1, 16);
        put(0, 1); // no render size
        bits.resize(bits.len().div_ceil(8) * 8 + 64, 0);
        bits.chunks(8)
            .map(|b| b.iter().fold(0u8, |v, &bit| (v << 1) | bit))
            .collect()
    }

    #[test]
    fn a_frame_larger_than_a_film_is_refused_before_the_decoder_sees_it() {
        assert!(matches!(check(&keyframe(640, 360)), Ok(true)));
        assert!(check(&keyframe(4096, 2304)).is_ok());
        // Each side within, the whole not; and a side beyond.
        assert!(check(&keyframe(4096, 4096)).is_err());
        assert!(check(&keyframe(16_384, 16)).is_err());
        // The same inside a superframe, behind a small one.
        let small = keyframe(64, 64);
        let huge = keyframe(16_000, 16_000);
        let mut packet = small.clone();
        packet.extend_from_slice(&huge);
        let marker = 0b1100_1001u8;
        packet.push(marker);
        packet.extend_from_slice(&(small.len() as u16).to_le_bytes());
        packet.extend_from_slice(&(huge.len() as u16).to_le_bytes());
        packet.push(marker);
        assert!(check(&packet).is_err());
        let mut d = Vp9Film::new();
        assert!(d.decode(&packet).is_err());
        // A frame shown again, then a huge one in the same bytes.
        let mut again = vec![0b1000_1000u8, 0, 0];
        again.extend_from_slice(&huge);
        assert!(check(&again).is_err());
    }

    #[test]
    fn whatever_the_bytes_nothing_panics() {
        let mut d = Vp9Film::new();
        for bad in [
            &[][..],
            &[0][..],
            &[0xff; 3][..],
            &[0x82, 0x49, 0x83, 0x42][..],
            &[0xc0][..],
            &[0xc8, 0xff, 0xff, 0xc8][..],
        ] {
            let _ = d.decode(bad);
        }
        assert!(d.decode(&vec![0; MAX_FRAME_BYTES + 1]).is_err());
        let mut k = keyframe(64, 64);
        k.truncate(12);
        assert!(d.decode(&k).is_err());
    }
}
