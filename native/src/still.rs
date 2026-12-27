//! A camera's still: the small JPEG everyone in a call is shown while they
//! do not watch (`client/src/lib/still.ts`). Ours is made here out of what
//! the camera shows; that of another is read here, and nothing but a small
//! picture ever is.

use schatter_proto::{MAX_STILL_SIDE, still_ok};
use schatter_video::Picture;

/// `picture` as a still that a server takes: at most 320×180, upright
/// 180×320.
pub fn encode(picture: &Picture) -> Option<Vec<u8>> {
    let (w, h) = if picture.height > picture.width {
        (180, MAX_STILL_SIDE)
    } else {
        (MAX_STILL_SIDE, 180)
    };
    let small = schatter_video::fit(picture, w, h);
    let rgb: Vec<u8> = small
        .bgra
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|px| [px[2], px[1], px[0]])
        .collect();
    [75, 50, 25].into_iter().find_map(|quality| {
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
            .encode(
                &rgb,
                small.width,
                small.height,
                image::ExtendedColorType::Rgb8,
            )
            .ok()?;
        still_ok(&out).then_some(out)
    })
}

/// Someone's still as a picture; `None` for what is none.
pub fn decode(jpeg: &[u8]) -> Option<Picture> {
    if !still_ok(jpeg) {
        return None;
    }
    schatter_video::camera::read_jpeg(jpeg).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(width: u32, height: u32) -> Picture {
        let mut n = 7u32;
        let bgra = (0..width * height * 4)
            .map(|_| {
                n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (n >> 24) as u8
            })
            .collect();
        Picture {
            width,
            height,
            bgra,
        }
    }

    #[test]
    fn a_still_goes_out_small_and_comes_back_the_same_way_up() {
        let mut half = noise(1280, 720);
        for (at, px) in half.bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *px = if at % 1280 < 640 {
                [0, 0, 255, 255]
            } else {
                [255, 0, 0, 255]
            };
        }
        let back = decode(&encode(&half).unwrap()).unwrap();
        assert_eq!((back.width, back.height), (320, 180));
        let at = |x: usize| back.bgra[(90 * 320 + x) * 4 + 2];
        assert!(at(20) > 230 && at(300) < 25);
        // Even what compresses worst fits, and an upright picture stays one.
        let upright = decode(&encode(&noise(720, 1280)).unwrap()).unwrap();
        assert_eq!((upright.width, upright.height), (180, 320));
    }

    #[test]
    fn what_is_no_still_is_no_picture() {
        let good = encode(&noise(320, 180)).unwrap();
        assert!(decode(&good).is_some());
        assert!(decode(b"").is_none());
        assert!(decode(b"\x89PNG\r\n\x1a\n").is_none());
        for at in 0..good.len() {
            // Cut off, it is a part of a picture or none, never a panic.
            let _ = decode(&good[..at]);
            let mut bad = good.clone();
            bad[at] ^= 0x55;
            if let Some(p) = decode(&bad) {
                assert_eq!(p.bgra.len(), (p.width * p.height * 4) as usize);
                assert!(p.width <= 320 && p.height <= 320);
            }
        }
    }
}
