//! What the crate promises, tried from outside: colours, sizes, a round trip
//! through the encoder and the decoder, and a decoder fed with rubbish.
//!
//! The tests marked `#[ignore]` need more than `cargo test` gives them; each
//! says how it is run.

use schatter_video::capture::Capturer;
use schatter_video::{
    Content, Decoded, Decoder, Encoder, Order, Picture, bgra_to_i420, fit, fit_owned, i420_to_bgra,
    is_keyframe,
};

/// A small generator of the same numbers every run (xorshift64*).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    /// Up to `max` bytes.
    fn some(&mut self, max: usize) -> Vec<u8> {
        let len = self.below(max);
        self.bytes(len)
    }

    fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| self.next() as u8).collect()
    }
}

/// Something like a screen: a soft gradient, a window with "lines of text",
/// and a coloured box that moves with `step`.
fn screen(width: u32, height: u32, step: u32) -> Picture {
    let (w, h) = (width as usize, height as usize);
    let mut bgra = vec![255u8; w * h * 4];
    let (bx, by) = (
        (step as usize * 7) % (w - w / 8),
        (step as usize * 3) % (h - h / 8),
    );
    for y in 0..h {
        for x in 0..w {
            let px = &mut bgra[(y * w + x) * 4..][..3];
            let window = x > w / 6 && x < w * 5 / 6 && y > h / 6 && y < h * 5 / 6;
            if x >= bx && x < bx + w / 8 && y >= by && y < by + h / 8 {
                px.copy_from_slice(&[40, 90, 220]);
            } else if window {
                let text = y % 12 >= 4 && y % 12 < 7 && (x / 5 + y / 12) % 4 != 0;
                px.copy_from_slice(if text {
                    &[40, 40, 40]
                } else {
                    &[240, 240, 236]
                });
            } else {
                px.copy_from_slice(&[
                    (60 + x * 100 / w) as u8,
                    (80 + y * 100 / h) as u8,
                    (120 - x * 60 / w) as u8,
                ]);
            }
        }
    }
    Picture {
        width,
        height,
        bgra,
    }
}

/// Peak signal to noise ratio of the colours of two pictures, in dB.
fn psnr(a: &Picture, b: &Picture) -> f64 {
    assert_eq!((a.width, a.height), (b.width, b.height));
    assert_eq!(a.bgra.len(), b.bgra.len());
    let mut sum = 0f64;
    for (p, q) in a
        .bgra
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.bgra.as_chunks::<4>().0.iter())
    {
        for c in 0..3 {
            let d = p[c] as f64 - q[c] as f64;
            sum += d * d;
        }
    }
    let mse = sum / (a.bgra.len() as f64 * 0.75);
    if mse == 0.0 {
        return f64::INFINITY;
    }
    10.0 * (255.0f64 * 255.0 / mse).log10()
}

/// Encodes `count` moving pictures; frame `keyframe_at` is asked to be a
/// keyframe. Skipped frames are left out.
fn encoded(width: u32, height: u32, count: u32, keyframe_at: u32) -> Vec<(Picture, Vec<u8>)> {
    let mut encoder = Encoder::new(width, height, 15.0, 2_000_000).unwrap();
    let mut out = Vec::new();
    for step in 0..count {
        let picture = screen(width, height, step);
        let frame = encoder.encode(&picture, step == keyframe_at).unwrap();
        if !frame.is_empty() {
            out.push((picture, frame));
        }
    }
    out
}

#[test]
fn colours_survive_the_round_trip() {
    // Smooth colours, so that halving the chroma loses little.
    let (w, h) = (64u32, 48u32);
    let mut bgra = Vec::new();
    for y in 0..h {
        for x in 0..w {
            bgra.extend_from_slice(&[(x * 4) as u8, (y * 5) as u8, ((x + y) * 2) as u8, 255]);
        }
    }
    let i420 = bgra_to_i420(&bgra, w, h).unwrap();
    assert_eq!(i420.len(), (w * h * 3 / 2) as usize);
    let (y, chroma) = i420.split_at((w * h) as usize);
    let (u, v) = chroma.split_at((w * h / 4) as usize);
    let strides = (w as usize, w as usize / 2, w as usize / 2);
    let back = i420_to_bgra(y, u, v, strides, w, h).unwrap();
    assert_eq!((back.width, back.height), (w, h));
    let worst = bgra
        .iter()
        .zip(&back.bgra)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap();
    assert!(worst <= 12, "worst error {worst}");
    assert!(back.bgra.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
    let original = Picture {
        width: w,
        height: h,
        bgra,
    };
    assert!(psnr(&original, &back) > 38.0, "{}", psnr(&original, &back));

    // Flat colours come back almost exactly, whatever the colour.
    for colour in [
        [0, 0, 0],
        [255, 255, 255],
        [255, 0, 0],
        [0, 255, 0],
        [0, 0, 255],
        [0x99, 0x66, 0x33],
    ] {
        let flat: Vec<u8> = (0..16)
            .flat_map(|_| [colour[0], colour[1], colour[2], 7])
            .collect();
        let i420 = bgra_to_i420(&flat, 4, 4).unwrap();
        let back = i420_to_bgra(&i420[..16], &i420[16..20], &i420[20..], (4, 2, 2), 4, 4).unwrap();
        for p in back.bgra.as_chunks::<4>().0 {
            for c in 0..3 {
                assert!(
                    p[c].abs_diff(colour[c]) <= 3,
                    "{colour:?} came back as {p:?}"
                );
            }
            assert_eq!(p[3], 255);
        }
    }
}

#[test]
fn wrong_sizes_are_refused() {
    let bgra = vec![0u8; 16 * 16 * 4];
    assert!(bgra_to_i420(&bgra, 16, 16).is_ok());
    assert!(bgra_to_i420(&bgra, 16, 18).is_err());
    assert!(bgra_to_i420(&bgra[..bgra.len() - 1], 16, 16).is_err());
    assert!(bgra_to_i420(&vec![0u8; 15 * 16 * 4], 15, 16).is_err());
    assert!(bgra_to_i420(&vec![0u8; 16 * 15 * 4], 16, 15).is_err());
    assert!(bgra_to_i420(&[], 0, 0).is_err());
    assert!(bgra_to_i420(&[], 0, 16).is_err());
    assert!(bgra_to_i420(&bgra, u32::MAX, u32::MAX).is_err());
    assert!(bgra_to_i420(&bgra, 65536, 65536).is_err());
    assert!(bgra_to_i420(&bgra, 8192, 2).is_err());

    let (y, u, v) = (vec![0u8; 16 * 16], vec![0u8; 8 * 8], vec![0u8; 8 * 8]);
    assert!(i420_to_bgra(&y, &u, &v, (16, 8, 8), 16, 16).is_ok());
    assert!(i420_to_bgra(&y[..255], &u, &v, (16, 8, 8), 16, 16).is_err());
    assert!(i420_to_bgra(&y, &u[..63], &v, (16, 8, 8), 16, 16).is_err());
    assert!(i420_to_bgra(&y, &u, &v[..63], (16, 8, 8), 16, 16).is_err());
    assert!(i420_to_bgra(&y, &u, &v, (15, 8, 8), 16, 16).is_err());
    assert!(i420_to_bgra(&y, &u, &v, (16, 7, 8), 16, 16).is_err());
    assert!(i420_to_bgra(&y, &u, &v, (16, 8, 0), 16, 16).is_err());
    assert!(i420_to_bgra(&y, &u, &v, (usize::MAX, usize::MAX, usize::MAX), 16, 16).is_err());
    assert!(i420_to_bgra(&y, &u, &v, (16, 8, 8), 16, 18).is_err());
    assert!(i420_to_bgra(&y, &u, &v, (16, 8, 8), 0, 0).is_err());
    assert!(i420_to_bgra(&y, &u, &v, (16, 8, 8), u32::MAX, u32::MAX).is_err());
    assert!(i420_to_bgra(&[], &[], &[], (0, 0, 0), 2, 2).is_err());
    // Strides wider than the picture, and an odd size.
    let (y, u, v) = (vec![0u8; 20 * 5], vec![0u8; 12 * 3], vec![0u8; 12 * 3]);
    let odd = i420_to_bgra(&y, &u, &v, (20, 12, 12), 5, 5).unwrap();
    assert_eq!(odd.bgra.len(), 5 * 5 * 4);
    assert!(i420_to_bgra(&y, &u, &v, (20, 12, 12), 5, 7).is_err());
}

#[test]
fn fit_makes_smaller_even_pictures() {
    let source = screen(1280, 720, 0);
    for (max, want) in [
        ((1280, 720), (1280, 720)),
        ((4000, 4000), (1280, 720)),
        ((640, 360), (640, 360)),
        ((640, 4000), (640, 360)),
        ((4000, 360), (640, 360)),
        ((641, 361), (640, 360)),
        ((100, 100), (100, 56)),
        ((300, 100), (176, 100)),
        ((1, 1), (2, 2)),
        ((0, 0), (2, 2)),
    ] {
        let fitted = fit(&source, max.0, max.1);
        assert_eq!((fitted.width, fitted.height), want, "limit {max:?}");
        assert_eq!(fitted.bgra.len(), (want.0 * want.1 * 4) as usize);
        assert!(fitted.bgra.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
    }
    assert!(fit(&source, 1280, 720) == source);
    assert!(fit(&source, u32::MAX, u32::MAX) == source);

    // Odd sizes become even without growing.
    let odd = Picture {
        width: 101,
        height: 77,
        bgra: vec![200; 101 * 77 * 4],
    };
    let fitted = fit(&odd, 1000, 1000);
    assert_eq!((fitted.width, fitted.height), (100, 76));
    assert!(fitted.bgra.iter().all(|&b| b == 200 || b == 255));
    let fitted = fit(&odd, 51, 1000);
    assert_eq!((fitted.width, fitted.height), (50, 38));

    // Whatever the sizes: even, inside the limits, not larger, same shape.
    let mut rng = Rng(7);
    for _ in 0..300 {
        let (w, h) = (2 + rng.below(300) as u32, 2 + rng.below(300) as u32);
        let (mw, mh) = (2 + rng.below(400) as u32, 2 + rng.below(400) as u32);
        let picture = Picture {
            width: w,
            height: h,
            bgra: rng.bytes((w * h * 4) as usize),
        };
        let fitted = fit(&picture, mw, mh);
        let (fw, fh) = (fitted.width, fitted.height);
        assert!(fw % 2 == 0 && fh % 2 == 0 && fw >= 2 && fh >= 2);
        assert!(
            fw <= mw.max(2) && fh <= mh.max(2),
            "{w}x{h} in {mw}x{mh}: {fw}x{fh}"
        );
        assert!(fw <= w.max(2) && fh <= h.max(2));
        assert_eq!(fitted.bgra.len(), (fw * fh * 4) as usize);
        // Evenness may cost up to two pixels on the side that was computed.
        let (across, down) = (fw as i64 * h as i64, fh as i64 * w as i64);
        assert!(
            (across - down).abs() <= 2 * (w.max(h) as i64) + across.max(down) / 50,
            "{w}x{h} in {mw}x{mh}: {fw}x{fh}"
        );
    }

    // The picture is averaged, not sampled: a fine checkerboard turns grey.
    let mut bgra = Vec::new();
    for y in 0..64 {
        for x in 0..64 {
            let c = if (x + y) % 2 == 0 { 0 } else { 255 };
            bgra.extend_from_slice(&[c, c, c, 255]);
        }
    }
    let board = Picture {
        width: 64,
        height: 64,
        bgra,
    };
    let grey = fit(&board, 32, 32);
    assert!(
        grey.bgra
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[0] == 128 && p[1] == 128 && p[2] == 128)
    );

    // Pictures that are not what they say come back as they are.
    let broken = Picture {
        width: 100,
        height: 100,
        bgra: vec![0; 10],
    };
    assert!(fit(&broken, 10, 10) == broken);
    let empty = Picture {
        width: 0,
        height: 0,
        bgra: Vec::new(),
    };
    assert!(fit(&empty, 10, 10) == empty);
    let thin = Picture {
        width: 1,
        height: 9,
        bgra: vec![9; 36],
    };
    let fitted = fit(&thin, 4, 4);
    assert_eq!((fitted.width, fitted.height), (2, 4));
}

#[test]
fn encoder_refuses_what_it_cannot_do() {
    assert!(Encoder::new(0, 0, 15.0, 1_000_000).is_err());
    assert!(Encoder::new(641, 360, 15.0, 1_000_000).is_err());
    assert!(Encoder::new(640, 361, 15.0, 1_000_000).is_err());
    assert!(Encoder::new(4098, 2160, 15.0, 1_000_000).is_err());
    assert!(Encoder::new(8192, 8192, 15.0, 1_000_000).is_err());
    assert!(Encoder::new(u32::MAX - 1, 2, 15.0, 1_000_000).is_err());
    assert!(Encoder::new(640, 360, f32::NAN, 1_000_000).is_err());
    let mut encoder = Encoder::new(640, 360, 15.0, 1_000_000).unwrap();
    assert_eq!(encoder.size(), (640, 360));
    assert!(encoder.encode(&screen(320, 180, 0), false).is_err());
    let lying = Picture {
        width: 640,
        height: 360,
        bgra: vec![0; 100],
    };
    assert!(encoder.encode(&lying, false).is_err());
    // And it still works after that.
    assert!(is_keyframe(
        &encoder.encode(&screen(640, 360, 0), false).unwrap()
    ));
    // Odd rates are held to something sane.
    for (fps, bitrate) in [
        (0.0, 0),
        (-5.0, 1),
        (1e9, u32::MAX),
        (f32::MIN_POSITIVE, 10),
    ] {
        let mut encoder = Encoder::new(64, 64, fps, bitrate).unwrap();
        assert!(is_keyframe(
            &encoder.encode(&screen(64, 64, 0), false).unwrap()
        ));
    }
}

/// The NAL unit types in a frame, in order.
fn types(frame: &[u8]) -> Vec<u8> {
    let mut found = Vec::new();
    let mut i = 0;
    while i + 3 < frame.len() {
        if frame[i..i + 3] == [0, 0, 1] {
            found.push(frame[i + 3] & 0x1f);
            i += 3;
        } else {
            i += 1;
        }
    }
    found
}

/// Whether some picture may refer to this frame: the `nal_ref_idc` of its
/// slices, which are all the same.
fn referenced(frame: &[u8]) -> bool {
    let mut refs = Vec::new();
    let mut i = 0;
    while i + 3 < frame.len() {
        if frame[i..i + 3] == [0, 0, 1] {
            if matches!(frame[i + 3] & 0x1f, 1 | 5) {
                refs.push(frame[i + 3] >> 5 & 3 != 0);
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    assert!(!refs.is_empty() && refs.iter().all(|&r| r == refs[0]));
    refs[0]
}

/// Text goes out with every other picture one that no other refers to,
/// which spares the encoder half of its preparation for finding text that
/// moved; games and video do not. Either way it is one stream that
/// decodes: keyframes first and when asked for, a new bit rate without
/// one.
#[test]
fn text_alternates_with_pictures_nothing_refers_to() {
    for content in [Content::Sharp, Content::Motion] {
        let mut encoder = Encoder::with(1280, 720, 30.0, 3_000_000, content).unwrap();
        let mut decoder = Decoder::new().unwrap();
        let (mut sent, mut loose, mut due) = (0, 0, false);
        for step in 0..60 {
            if step == 20 {
                encoder.set_bitrate(1_500_000);
            }
            let ask = step == 40;
            due |= ask;
            let picture = screen(1280, 720, step);
            let frame = encoder.encode(&picture, ask).unwrap();
            if frame.is_empty() {
                continue;
            }
            assert_eq!(is_keyframe(&frame), step == 0 || due, "{content:?} {step}");
            due = false;
            sent += 1;
            if !referenced(&frame) {
                loose += 1;
            }
            let shown = decoder
                .decode(&frame)
                .unwrap_or_else(|e| panic!("{content:?} step {step}: {e}"))
                .expect("a picture");
            let db = psnr(&picture, &shown);
            assert!(db > 30.0, "{content:?} step {step}: {db:.1} dB");
        }
        assert!(sent > 40, "{content:?}: {sent} sent");
        match content {
            Content::Sharp => assert!(loose * 2 + 3 >= sent, "{loose} of {sent}"),
            Content::Motion => assert_eq!(loose, 0),
        }
    }
}

/// Text, which alternates between two kinds of pictures, follows a new bit
/// rate too, without a keyframe: fewer bytes or fewer pictures.
#[test]
fn text_follows_the_bit_rate() {
    let mut rng = Rng(11);
    let mut encoder = Encoder::with(640, 360, 30.0, 4_000_000, Content::Sharp).unwrap();
    let mut decoder = Decoder::new().unwrap();
    let mut picture = screen(640, 360, 0);
    let mut sent = |encoder: &mut Encoder, decoder: &mut Decoder, first: bool| {
        let mut bytes = 0;
        for n in 0..60 {
            // A band of noise that is new in every picture.
            let fresh = rng.bytes(640 * 60 * 4);
            picture.bgra[..fresh.len()].copy_from_slice(&fresh);
            let frame = encoder.encode(&picture, false).unwrap();
            if frame.is_empty() {
                continue;
            }
            assert_eq!(is_keyframe(&frame), first && n == 0);
            decoder.decode(&frame).unwrap();
            if n >= 20 {
                bytes += frame.len();
            }
        }
        bytes
    };
    let high = sent(&mut encoder, &mut decoder, true);
    encoder.set_bitrate(500_000);
    let low = sent(&mut encoder, &mut decoder, false);
    assert!(low * 3 < high, "{high} bytes at 4 Mbit/s, {low} at 0.5");
    encoder.set_bitrate(4_000_000);
    let again = sent(&mut encoder, &mut decoder, false);
    assert!(again > low * 3, "{low} bytes at 0.5 Mbit/s, {again} at 4");
}

#[test]
fn pictures_survive_the_codec() {
    let frames = encoded(640, 360, 30, 20);
    assert!(
        frames.len() >= 25,
        "only {} of 30 frames were encoded",
        frames.len()
    );

    let mut decoder = Decoder::new().unwrap();
    let mut keyframes = 0;
    let mut worst = f64::INFINITY;
    for (i, (picture, frame)) in frames.iter().enumerate() {
        // Annex B: every frame begins with a start code.
        assert!(frame.starts_with(&[0, 0, 0, 1]) || frame.starts_with(&[0, 0, 1]));
        let kinds = types(frame);
        if is_keyframe(frame) {
            keyframes += 1;
            // Parameter sets travel with every keyframe.
            assert!(
                kinds.contains(&7) && kinds.contains(&8) && kinds.contains(&5),
                "{kinds:?}"
            );
        } else {
            assert!(kinds.iter().all(|&k| k == 1), "{kinds:?}");
        }
        assert_eq!(i == 0, is_keyframe(frame) && keyframes == 1, "frame {i}");
        let decoded = decoder.decode(frame).unwrap().expect("a picture per frame");
        assert_eq!((decoded.width, decoded.height), (640, 360));
        assert!(decoded.bgra.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        worst = worst.min(psnr(picture, &decoded));
    }
    assert_eq!(keyframes, 2, "the first frame and the one asked for");
    assert!(worst > 30.0, "worst PSNR {worst:.1} dB");
    println!("worst PSNR over {} frames: {worst:.1} dB", frames.len());

    // The stream is constrained baseline: profile 66 with constraint_set1.
    let first = &frames[0].1;
    let sps = first
        .windows(4)
        .position(|w| w[..3] == [0, 0, 1] && w[3] & 0x1f == 7)
        .unwrap();
    assert_eq!(first[sps + 4], 66, "profile_idc");
    assert_eq!(first[sps + 5] & 0x40, 0x40, "constraint_set1_flag");
}

/// A picture large enough to be cut into slices for several threads comes
/// out of the decoder as it went in, in both kinds of content, and the
/// stream is still one this client's own checks let through.
#[test]
fn a_picture_in_slices_survives_the_codec() {
    for content in [Content::Sharp, Content::Motion] {
        let mut encoder = Encoder::with(1920, 1080, 30.0, 6_000_000, content).unwrap();
        let mut decoder = Decoder::new().unwrap();
        for step in 0..6 {
            let picture = screen(1920, 1080, step);
            let frame = encoder.encode(&picture, false).unwrap();
            if frame.is_empty() {
                continue;
            }
            assert_eq!(is_keyframe(&frame), step == 0, "{content:?} step {step}");
            let shown = decoder
                .decode(&frame)
                .unwrap_or_else(|e| panic!("{content:?} step {step}: {e}"))
                .expect("a picture");
            assert_eq!((shown.width, shown.height), (1920, 1080));
            let db = psnr(&picture, &shown);
            assert!(db > 30.0, "{content:?} step {step}: {db:.1} dB");
        }
    }
}

/// The bit rate follows what is asked for while the stream runs, without a
/// keyframe and without a new stream: the same decoder goes on.
#[test]
fn the_bit_rate_changes_while_it_runs() {
    let mut rng = Rng(7);
    let mut encoder = Encoder::with(640, 360, 30.0, 4_000_000, Content::Motion).unwrap();
    let mut decoder = Decoder::new().unwrap();
    // Noise, a quarter of it new in every picture: it takes whatever bits
    // it gets. (All of it new would be a change of scene to the encoder,
    // which answers those with a keyframe of its own.)
    let mut picture = Picture {
        width: 640,
        height: 360,
        bgra: rng.bytes(640 * 360 * 4),
    };
    let mut sent = |encoder: &mut Encoder, decoder: &mut Decoder, first: bool| {
        let mut bytes = 0;
        for n in 0..45 {
            let fresh = rng.bytes(640 * 90 * 4);
            picture.bgra[..fresh.len()].copy_from_slice(&fresh);
            let frame = encoder.encode(&picture, false).unwrap();
            if frame.is_empty() {
                continue;
            }
            assert_eq!(is_keyframe(&frame), first && n == 0);
            decoder.decode(&frame).unwrap();
            // The first pictures are the rate control finding its way.
            if n >= 15 {
                bytes += frame.len();
            }
        }
        bytes
    };
    let high = sent(&mut encoder, &mut decoder, true);
    encoder.set_bitrate(500_000);
    assert_eq!(encoder.bitrate(), 500_000);
    let low = sent(&mut encoder, &mut decoder, false);
    assert!(low * 3 < high, "{high} bytes at 4 Mbit/s, {low} at 0.5");
    encoder.set_bitrate(4_000_000);
    let again = sent(&mut encoder, &mut decoder, false);
    assert!(again > low * 3, "{low} bytes at 0.5 Mbit/s, {again} at 4");
    // Out of range is held to the range: the least there is, and what the
    // encoder was made with.
    encoder.set_bitrate(0);
    assert_eq!(encoder.bitrate(), schatter_video::BITRATE.0);
    encoder.set_bitrate(u32::MAX);
    assert_eq!(encoder.bitrate(), 4_000_000);
}

/// A picture that fits is handed back as it is; one that does not is made
/// what `fit` makes of it.
#[test]
fn a_picture_that_fits_is_not_copied() {
    let picture = screen(64, 48, 0);
    let at = picture.bgra.as_ptr();
    let same = fit_owned(picture, 64, 48);
    assert_eq!(same.bgra.as_ptr(), at);
    let smaller = fit_owned(same.clone(), 32, 32);
    assert_eq!(smaller, fit(&same, 32, 32));
    assert_eq!((smaller.width, smaller.height), (32, 24));
}

/// The sizes screens are shared at come out the size they did, and a line
/// one pixel thin, across or down, is still there after scaling: each
/// target pixel is the average of the source pixels under it, so none is
/// skipped.
#[test]
fn thin_lines_survive_the_usual_sizes() {
    for ((w, h), (mw, mh), want) in [
        ((3840, 2160), (1920, 1080), (1920, 1080)),
        ((2560, 1440), (1920, 1080), (1920, 1080)),
        ((3440, 1440), (1920, 1080), (1920, 802)),
        ((1920, 1200), (1920, 1080), (1728, 1080)),
        ((1366, 768), (1280, 720), (1280, 718)),
        ((3840, 2160), (1280, 720), (1280, 720)),
    ] {
        // White, with a black line every 7 pixels across and down.
        let mut bgra = vec![255u8; w * h * 4];
        for (y, row) in bgra.chunks_exact_mut(w * 4).enumerate() {
            for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                if x % 7 == 3 || y % 7 == 3 {
                    *px = [0, 0, 0, 255];
                }
            }
        }
        let source = Picture {
            width: w as u32,
            height: h as u32,
            bgra,
        };
        let small = fit(&source, mw, mh);
        assert_eq!((small.width, small.height), want);
        let (tw, th) = (want.0 as usize, want.1 as usize);
        let at = |x: usize, y: usize| small.bgra[(y * tw + x) * 4];
        // The darkest a line can be after scaling is when it shares its
        // target pixel with the most white: one in three here.
        let dark = 255 - 255 / w.div_ceil(tw).max(h.div_ceil(th)) as u8;
        // The target column or row whose source columns or rows hold `line`.
        let under = |line: usize, source: usize, target: usize| {
            (0..target)
                .rev()
                .find(|&i| i * source / target <= line)
                .unwrap()
        };
        for line in (3..w).step_by(7) {
            let x = under(line, w, tw);
            assert!((0..th).all(|y| at(x, y) <= dark), "{w}x{h}: column {line}");
        }
        for line in (3..h).step_by(7) {
            let y = under(line, h, th);
            assert!((0..tw).all(|x| at(x, y) <= dark), "{w}x{h}: row {line}");
        }
    }
}

#[test]
fn a_keyframe_on_request_is_one() {
    let mut encoder = Encoder::new(320, 180, 15.0, 1_000_000).unwrap();
    let mut asked = 0;
    let mut got = 0;
    for step in 0..40 {
        let ask = step % 9 == 5;
        let frame = encoder.encode(&screen(320, 180, step), ask).unwrap();
        if frame.is_empty() {
            continue;
        }
        if ask {
            asked += 1;
            assert!(
                is_keyframe(&frame),
                "frame {step} was asked to be a keyframe"
            );
        }
        if is_keyframe(&frame) {
            got += 1;
        }
    }
    assert!(asked >= 3);
    assert_eq!(got, asked + 1);
    assert!(!is_keyframe(&[]));
    assert!(!is_keyframe(&[0, 0, 1]));
    assert!(!is_keyframe(&[0x65, 0x65, 0x65]));
    assert!(is_keyframe(&[0, 0, 1, 0x65, 0x80]));
    assert!(is_keyframe(&[0, 0, 0, 1, 0x25, 0x80]));
    assert!(!is_keyframe(&[0, 0, 0, 1, 0x41, 0x80]));
}

#[test]
fn a_stream_joined_late_waits_for_a_keyframe() {
    let frames = encoded(320, 180, 24, 12);
    let key = frames
        .iter()
        .skip(1)
        .position(|(_, f)| is_keyframe(f))
        .unwrap()
        + 1;
    assert!(key > 3 && key + 3 < frames.len());

    // Joined after the first keyframe: nothing, then pictures.
    let mut decoder = Decoder::new().unwrap();
    for (_, frame) in &frames[1..key] {
        assert_eq!(decoder.decode(frame), Ok(None));
    }
    for (picture, frame) in &frames[key..] {
        let decoded = decoder.decode(frame).unwrap().unwrap();
        assert!(psnr(picture, &decoded) > 30.0);
    }

    // A damaged frame: an error for it and for what follows, until a keyframe.
    let mut decoder = Decoder::new().unwrap();
    assert!(decoder.decode(&frames[0].1).unwrap().is_some());
    assert!(decoder.decode(&frames[1].1).unwrap().is_some());
    let cut = &frames[2].1[..frames[2].1.len() / 2];
    let outcome = decoder.decode(cut);
    println!("half a frame: {:?}", outcome.as_ref().map(|p| p.is_some()));
    if outcome.is_err() {
        for (_, frame) in &frames[3..key] {
            assert!(decoder.decode(frame).is_err());
        }
    }
    for (picture, frame) in &frames[key..] {
        let decoded = decoder.decode(frame).unwrap().unwrap();
        assert!(psnr(picture, &decoded) > 30.0);
    }

    // A frame that never arrived: no panic, and right again at the keyframe.
    let mut decoder = Decoder::new().unwrap();
    assert!(decoder.decode(&frames[0].1).unwrap().is_some());
    let mut noticed = 0;
    for (_, frame) in &frames[2..key] {
        if decoder.decode(frame).is_err() {
            noticed += 1;
        }
    }
    println!(
        "after a lost frame, {noticed} of {} frames were errors",
        key - 2
    );
    for (picture, frame) in &frames[key..] {
        let decoded = decoder.decode(frame).unwrap().unwrap();
        assert!(psnr(picture, &decoded) > 30.0);
    }
}

/// Blue first to red first.
fn red_first(bgra: &[u8]) -> Vec<u8> {
    bgra.as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[2], p[1], p[0], p[3]])
        .collect()
}

/// Pictures that move, then one that stands still for a while (sent again
/// and again, as a still screen is), then one that moves again. (At some
/// sizes, and as moving pictures, the encoder never leaves a still picture
/// alone: one block of it changes a little with every frame. At this one,
/// as screen content, it settles after a few.)
fn moving_then_still() -> Vec<Vec<u8>> {
    let (width, height) = (640, 360);
    let mut encoder = Encoder::with(width, height, 15.0, 2_000_000, Content::Sharp).unwrap();
    let mut frames = Vec::new();
    for step in [
        0, 1, 2, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 4, 5, 5, 5, 5, 5, 5, 5, 5,
    ] {
        let frame = encoder.encode(&flat(width, height, step), false).unwrap();
        if !frame.is_empty() {
            frames.push(frame);
        }
    }
    frames
}

/// [`screen`] on a ground of one colour. On the gradient of `screen` the
/// encoder never leaves a still picture alone since every other picture
/// of text is one nothing refers to (those are coded a little coarser, and
/// the gradient shows it); on one colour it does at once.
fn flat(width: u32, height: u32, step: u32) -> Picture {
    let (w, h) = (width as usize, height as usize);
    let mut picture = screen(width, height, step);
    let (bx, by) = (
        (step as usize * 7) % (w - w / 8),
        (step as usize * 3) % (h - h / 8),
    );
    for y in 0..h {
        for x in 0..w {
            let window = x > w / 6 && x < w * 5 / 6 && y > h / 6 && y < h * 5 / 6;
            let block = x >= bx && x < bx + w / 8 && y >= by && y < by + h / 8;
            if !window && !block {
                picture.bgra[(y * w + x) * 4..][..3].copy_from_slice(&[96, 110, 90]);
            }
        }
    }
    picture
}

#[test]
fn pixels_into_a_kept_buffer_are_those_of_decode() {
    let frames = moving_then_still();
    let (mut plain, mut into) = (Decoder::new().unwrap(), Decoder::new().unwrap());
    let mut buffer = Vec::new();
    let (mut pictures, mut unchanged) = (0, 0);
    // Pictures the encoder left exactly as the one before.
    let mut same = 0;
    let mut before: Option<Vec<u8>> = None;
    for frame in &frames {
        let want = plain.decode(frame).unwrap().unwrap();
        let rgba = red_first(&want.bgra);
        same += usize::from(before.as_ref() == Some(&rgba));
        before = Some(rgba.clone());
        match into.decode_into(frame, Order::Rgba, &mut buffer).unwrap() {
            Decoded::Picture { width, height } => {
                assert_eq!((width, height), (want.width, want.height));
                pictures += 1;
            }
            // Not touched, and still the right picture.
            Decoded::Unchanged => unchanged += 1,
            other => panic!("{other:?}"),
        }
        assert!(buffer == rgba);
    }
    println!("{pictures} pictures, {unchanged} unchanged, {same} the same as the one before");
    // The still picture is seen to stand still (once the encoder has
    // refined it), and the picture after it is not missed.
    assert!(unchanged <= same, "{unchanged} {same}");
    assert!(unchanged >= 4 && pictures >= 5, "{pictures} {unchanged}");

    // Blue first into a buffer of the wrong size and content: the same
    // bytes as `decode`.
    let mut decoder = Decoder::new().unwrap();
    let mut plain = Decoder::new().unwrap();
    let mut buffer = vec![7u8; 13];
    let first = decoder
        .decode_into(&frames[0], Order::Bgra, &mut buffer)
        .unwrap();
    assert_eq!(
        first,
        Decoded::Picture {
            width: 640,
            height: 360
        }
    );
    assert!(buffer == plain.decode(&frames[0]).unwrap().unwrap().bgra);

    // A picture that was not shown after all comes again, unchanged or not.
    let mut decoder = Decoder::new().unwrap();
    let mut seen = Vec::new();
    for frame in &frames {
        seen.push(
            decoder
                .decode_into(frame, Order::Rgba, &mut buffer)
                .unwrap(),
        );
        decoder.forget_shown();
    }
    assert!(seen.iter().all(|d| matches!(d, Decoded::Picture { .. })));
}

#[test]
fn a_lost_frame_shows_nothing_until_a_keyframe() {
    let frames = encoded(320, 180, 24, 12);
    let key = frames
        .iter()
        .skip(1)
        .position(|(_, f)| is_keyframe(f))
        .unwrap()
        + 1;
    let mut decoder = Decoder::new().unwrap();
    let mut buffer = Vec::new();
    assert!(matches!(
        decoder.decode_into(&frames[0].1, Order::Rgba, &mut buffer),
        Ok(Decoded::Picture { .. })
    ));
    let shown = buffer.clone();
    // Frame 1 is lost: 2 and the rest up to the keyframe are not shown,
    // and the buffer keeps the last good picture.
    decoder.lost();
    for (_, frame) in &frames[2..key] {
        assert!(
            decoder
                .decode_into(frame, Order::Rgba, &mut buffer)
                .is_err()
        );
        assert!(decoder.decode_unseen(frame).is_err());
    }
    assert!(buffer == shown);
    for (picture, frame) in &frames[key..] {
        let decoded = decoder
            .decode_into(frame, Order::Bgra, &mut buffer)
            .unwrap();
        assert!(matches!(decoded, Decoded::Picture { .. }));
        let got = Picture {
            width: 320,
            height: 180,
            bgra: buffer.clone(),
        };
        assert!(psnr(picture, &got) > 30.0);
    }
    // Told of a loss with a keyframe next: the keyframe is shown.
    decoder.lost();
    let mut fresh = Decoder::new().unwrap();
    fresh.lost();
    assert!(matches!(
        fresh.decode_into(&frames[0].1, Order::Rgba, &mut buffer),
        Ok(Decoded::Picture { .. })
    ));
}

#[test]
fn pictures_not_turned_into_pixels_are_built_on_all_the_same() {
    let frames = encoded(320, 180, 12, 0);
    let mut plain = Decoder::new().unwrap();
    let mut skipping = Decoder::new().unwrap();
    let mut buffer = Vec::new();
    for (n, (_, frame)) in frames.iter().enumerate() {
        let want = plain.decode(frame).unwrap().unwrap();
        if n % 3 != 2 {
            assert_eq!(skipping.decode_unseen(frame), Ok(Decoded::Unseen));
        } else {
            assert!(matches!(
                skipping.decode_into(frame, Order::Bgra, &mut buffer),
                Ok(Decoded::Picture { .. })
            ));
            assert!(buffer == want.bgra, "frame {n}");
        }
    }
}

/// A baseline sequence parameter set for pictures of this many macroblocks.
fn sps(width_mbs: u32, height_mbs: u32) -> Vec<u8> {
    fn ue(bits: &mut Vec<bool>, value: u32) {
        let v = value as u64 + 1;
        let len = 64 - v.leading_zeros();
        bits.extend(std::iter::repeat_n(false, len as usize - 1));
        bits.extend((0..len).rev().map(|i| (v >> i) & 1 == 1));
    }
    let mut bits = Vec::new();
    ue(&mut bits, 0); // seq_parameter_set_id
    ue(&mut bits, 0); // log2_max_frame_num_minus4
    ue(&mut bits, 2); // pic_order_cnt_type
    ue(&mut bits, 1); // max_num_ref_frames
    bits.push(false); // gaps_in_frame_num_value_allowed_flag
    ue(&mut bits, width_mbs - 1);
    ue(&mut bits, height_mbs - 1);
    bits.extend([true, false, false, false, true]); // frames only, ..., no VUI, stop
    let mut out = vec![0, 0, 0, 1, 0x67, 66, 0xc0, 51];
    for chunk in bits.chunks(8) {
        let mut byte = 0u8;
        for (i, &bit) in chunk.iter().enumerate() {
            byte |= (bit as u8) << (7 - i);
        }
        out.push(byte);
    }
    out
}

#[test]
fn huge_pictures_are_refused() {
    let mut decoder = Decoder::new().unwrap();
    // A parameter set of a sane size is taken (and shows nothing).
    assert_eq!(decoder.decode(&sps(40, 30)), Ok(None));
    for (w, h) in [
        (257, 16),
        (16, 257),
        (1024, 1024),
        (65536, 65536),
        (1 << 30, 1),
    ] {
        let outcome = decoder.decode(&sps(w, h));
        assert!(outcome.is_err(), "{w}x{h} macroblocks: {outcome:?}");
    }
    // A frame too long to look at.
    let mut long = vec![0, 0, 1, 0x41];
    long.resize(schatter_video::MAX_FRAME_BYTES + 1, 0x55);
    assert!(decoder.decode(&long).is_err());
    // And the decoder still works.
    let frames = encoded(320, 180, 3, 99);
    for (_, frame) in &frames {
        assert!(decoder.decode(frame).unwrap().is_some());
    }
}

#[test]
fn hostile_frames_do_not_panic() {
    let frames = encoded(320, 180, 12, 6);
    let real: Vec<&Vec<u8>> = frames.iter().map(|(_, f)| f).collect();
    // More rounds or other numbers for a longer search:
    // SCHATTER_VIDEO_ROUNDS=200000 SCHATTER_VIDEO_SEED=3 cargo test ...
    let number = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    let rounds = number("SCHATTER_VIDEO_ROUNDS").unwrap_or(4000);
    let mut rng = Rng(number("SCHATTER_VIDEO_SEED").unwrap_or(0x5c4a_77e2_0000_0001) | 1 << 40);
    let mut decoder = Decoder::new().unwrap();
    // A second decoder is given the same, by the other ways in: into a
    // buffer it keeps, red first or blue first, without pixels, and told
    // now and then that a frame was lost.
    let mut other = Decoder::new().unwrap();
    let mut buffer = Vec::new();
    let mut way = 0usize;
    let mut other_way = |frame: &[u8]| {
        way += 1;
        if way.is_multiple_of(11) {
            other.lost();
        }
        if way.is_multiple_of(13) {
            other.forget_shown();
        }
        let before = buffer.len();
        let outcome = match way % 3 {
            0 => other.decode_unseen(frame),
            1 => other.decode_into(frame, Order::Rgba, &mut buffer),
            _ => other.decode_into(frame, Order::Bgra, &mut buffer),
        };
        match outcome {
            Ok(Decoded::Picture { width, height }) => {
                assert!(width <= 4096 && height <= 4096);
                assert_eq!(buffer.len(), (width * height * 4) as usize);
            }
            Ok(_) => assert_eq!(buffer.len(), before),
            Err(reason) => {
                assert!(!reason.is_empty() && reason.len() < 200);
                assert_eq!(buffer.len(), before);
            }
        }
    };
    let (mut pictures, mut errors, mut nothing) = (0u32, 0u32, 0u32);
    let mut count = |outcome: Result<Option<Picture>, String>| match outcome {
        Ok(Some(picture)) => {
            assert!(picture.width <= 4096 && picture.height <= 4096);
            assert_eq!(
                picture.bgra.len(),
                (picture.width * picture.height * 4) as usize
            );
            pictures += 1;
        }
        Ok(None) => nothing += 1,
        Err(reason) => {
            assert!(!reason.is_empty() && reason.len() < 200);
            errors += 1;
        }
    };

    count(decoder.decode(&[]));
    for fixed in [
        &[0u8][..],
        &[0, 0, 1],
        &[0, 0, 0, 1],
        &[0, 0, 1, 0x65],
        &[0, 0, 1, 0x67],
        &[0, 0, 1, 0x68],
        &[0, 0, 1, 0x41],
        &[0, 0, 1, 0xff, 0xff],
        &[0, 0, 1, 0x67, 0, 0, 1, 0x68, 0, 0, 1, 0x65, 0, 0, 1, 0x41],
        &[0xff; 64],
        &[0; 64],
    ] {
        count(decoder.decode(fixed));
        other_way(fixed);
    }

    for round in 0..rounds {
        // Every so often the decoder is given good frames again, so that the
        // rubbish meets a decoder in every state, not only one that waits.
        if round % 8 == 0 {
            let from = if rng.below(2) == 0 { 0 } else { 6 };
            for frame in &real[from..from + 1 + rng.below(3)] {
                count(decoder.decode(frame));
                other_way(frame);
            }
        }
        let frame = real[rng.below(real.len())];
        let bad = match round % 8 {
            // Random bytes.
            0 => rng.some(600),
            // Random bytes that look like a NAL unit of some type.
            1 => {
                let mut bytes = vec![0, 0, 0, 1, rng.next() as u8 & 0x7f];
                bytes.extend(rng.some(400));
                bytes
            }
            // Random bytes behind the header of a slice or a parameter set.
            2 => {
                let mut bytes = Vec::new();
                for _ in 0..1 + rng.below(4) {
                    bytes.extend([0, 0, 1, [0x65, 0x41, 0x67, 0x68, 0x61, 0x25][rng.below(6)]]);
                    bytes.extend(rng.some(200));
                }
                bytes
            }
            // A real frame, cut short.
            3 => frame[..rng.below(frame.len())].to_vec(),
            // A real frame without its beginning.
            4 => frame[rng.below(frame.len())..].to_vec(),
            // A real frame with a few bytes flipped.
            5 | 6 => {
                let mut bytes = frame.clone();
                for _ in 0..1 + rng.below(if round % 8 == 5 { 2 } else { 20 }) {
                    let at = rng.below(bytes.len());
                    bytes[at] ^= 1 << rng.below(8);
                }
                bytes
            }
            // Real parameter sets in front of rubbish, and frames glued together.
            _ => {
                let mut bytes = real[0][..real[0].len().min(40)].to_vec();
                bytes.extend(rng.some(300));
                bytes.extend_from_slice(&frame[..rng.below(frame.len())]);
                bytes
            }
        };
        count(decoder.decode(&bad));
        other_way(&bad);
    }

    // After all that, a keyframe is still decoded properly.
    let decoded = decoder.decode(real[0]).unwrap().unwrap();
    assert!(psnr(&frames[0].0, &decoded) > 30.0);
    println!("hostile frames: {pictures} pictures, {errors} errors, {nothing} times nothing");
    assert!(errors > 1000);

    // The same rubbish to decoders that have seen nothing else.
    let mut rng = Rng(99);
    for _ in 0..200 {
        let mut fresh = Decoder::new().unwrap();
        for _ in 0..3 {
            let mut bytes = vec![0, 0, 1, [0x65, 0x67, 0x68][rng.below(3)]];
            bytes.extend(rng.some(300));
            let _ = fresh.decode(&bytes);
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn no_display_is_a_plain_error() {
    // Only this test touches the environment, and only when there is no
    // display anyway (under xvfb-run the capture test below does the work).
    if std::env::var_os("DISPLAY").is_some() {
        return;
    }
    let reason = Capturer::new().err().expect("no display, no capturer");
    assert!(reason.contains("DISPLAY"), "{reason}");
}

/// The tests that paint the X display, one at a time. A connection is held
/// open meanwhile: a server that `xvfb-run` starts resets when its last
/// client leaves, and one that resets turns away whoever comes next.
fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    static X_DISPLAY: std::sync::Mutex<()> = std::sync::Mutex::new(());
    #[cfg(target_os = "linux")]
    {
        static KEPT: std::sync::OnceLock<Option<x11rb::rust_connection::RustConnection>> =
            std::sync::OnceLock::new();
        KEPT.get_or_init(|| x11rb::connect(None).ok().map(|(c, _)| c));
    }
    X_DISPLAY.lock().unwrap_or_else(|e| e.into_inner())
}

/// Needs an X display to paint on and read back, and `xsetroot`:
///
/// ```text
/// xvfb-run -a -s "-screen 0 1280x720x24" cargo test -p schatter-video -- --ignored
/// ```
#[test]
#[ignore = "needs an X display: xvfb-run -a -s \"-screen 0 1280x720x24\" cargo test -p schatter-video -- --ignored"]
fn the_screen_is_captured() {
    let _display = one_at_a_time();
    let mut capturer = Capturer::new().unwrap();
    let (width, height) = capturer.size();
    assert!(width >= 16 && height >= 16, "{width}x{height}");

    for (colour, bgr) in [
        ("#336699", [0x99, 0x66, 0x33]),
        ("#e01020", [0x20, 0x10, 0xe0]),
    ] {
        let status = std::process::Command::new("xsetroot")
            .args(["-solid", colour])
            .status()
            .expect("xsetroot is needed for this test");
        assert!(status.success());
        let picture = capturer.grab().unwrap();
        assert_eq!((picture.width, picture.height), (width, height));
        assert_eq!(picture.bgra.len(), (width * height * 4) as usize);
        // Everything but the mouse pointer, which is not part of the image
        // anyway, has the colour of the root window.
        let wrong = picture
            .bgra
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[..3] != bgr || p[3] != 255)
            .count();
        assert_eq!(
            wrong,
            0,
            "{colour}: {wrong} pixels differ, first is {:?}",
            &picture.bgra[..4]
        );
    }

    // What is captured goes through the codec like anything else.
    let picture = fit(&capturer.grab().unwrap(), 640, 360);
    let mut encoder = Encoder::new(picture.width, picture.height, 15.0, 1_000_000).unwrap();
    let frame = encoder.encode(&picture, false).unwrap();
    let decoded = Decoder::new().unwrap().decode(&frame).unwrap().unwrap();
    assert!(psnr(&picture, &decoded) > 30.0);
}

/// A look reads only what the server says was drawn (Damage), and what it
/// keeps is still what a look of its own sees: after a part of the screen
/// is painted, a window comes, moves and goes, and the pointer moves. A
/// screen that did not change is not a change. Needs an X display:
///
/// ```text
/// xvfb-run -a -s "-screen 0 1280x720x24" cargo test -p schatter-video -- --ignored
/// ```
#[cfg(target_os = "linux")]
#[test]
#[ignore = "needs an X display: xvfb-run -a -s \"-screen 0 1280x720x24\" cargo test -p schatter-video -- --ignored"]
fn the_screen_is_captured_where_it_changes() {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{
        ChangeGCAux, ConfigureWindowAux, ConnectionExt, CreateGCAux, CreateWindowAux, Rectangle,
        SubwindowMode, WindowClass,
    };

    let _display = one_at_a_time();
    let (painter, number) = x11rb::connect(None).unwrap();
    let root = painter.setup().roots[number].root;
    let gc = painter.generate_id().unwrap();
    painter
        .create_gc(
            gc,
            root,
            &CreateGCAux::new().subwindow_mode(SubwindowMode::INCLUDE_INFERIORS),
        )
        .unwrap();
    // Waits until the server has done what was asked, and a little for what
    // it tells others about it.
    let done = || {
        painter.get_input_focus().unwrap().reply().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
    };
    let paint = |on: u32, colour: u32, rect: Rectangle| {
        painter
            .change_gc(gc, &ChangeGCAux::new().foreground(colour))
            .unwrap();
        painter.poly_fill_rectangle(on, gc, &[rect]).unwrap();
        done();
    };
    let rect = |x, y, width, height| Rectangle {
        x,
        y,
        width,
        height,
    };
    paint(root, 0x336699, rect(0, 0, 4000, 4000));

    for pointer in [false, true] {
        let mut capturer = Capturer::new().unwrap();
        capturer.aim("screen", pointer).unwrap();
        // What a capturer of its own sees now.
        let fresh = || {
            let mut capturer = Capturer::new().unwrap();
            capturer.aim("screen", pointer).unwrap();
            capturer.grab().unwrap()
        };
        let same = |what: &str, capturer: &mut Capturer, changed: bool| {
            let (picture, differs) = capturer.look().unwrap();
            let picture = picture.clone();
            let fresh = fresh();
            let wrong = picture
                .bgra
                .as_chunks::<4>()
                .0
                .iter()
                .zip(fresh.bgra.as_chunks::<4>().0)
                .filter(|(a, b)| a != b)
                .count();
            assert_eq!(picture.bgra.len(), fresh.bgra.len(), "{what}");
            assert_eq!(wrong, 0, "{what} (pointer {pointer}): pixels differ");
            assert_eq!(differs, changed, "{what} (pointer {pointer})");
        };
        capturer.look().unwrap();
        same("a screen that did not change", &mut capturer, false);

        paint(root, 0xe01020, rect(100, 80, 64, 64));
        same("a small part painted", &mut capturer, true);
        same("then nothing", &mut capturer, false);

        let window = painter.generate_id().unwrap();
        painter
            .create_window(
                0,
                window,
                root,
                300,
                200,
                200,
                100,
                0,
                WindowClass::INPUT_OUTPUT,
                0,
                &CreateWindowAux::new().background_pixel(0x20e010),
            )
            .unwrap();
        painter.map_window(window).unwrap();
        done();
        same("a window mapped", &mut capturer, true);
        paint(window, 0x101080, rect(10, 10, 20, 20));
        same("drawn into the window", &mut capturer, true);
        painter
            .configure_window(window, &ConfigureWindowAux::new().x(40).y(30))
            .unwrap();
        done();
        same("the window moved", &mut capturer, true);
        painter.destroy_window(window).unwrap();
        done();
        same("the window gone", &mut capturer, true);

        if pointer {
            painter
                .warp_pointer(x11rb::NONE, root, 0, 0, 0, 0, 120, 90)
                .unwrap();
            done();
            same("the pointer moved", &mut capturer, true);
            painter
                .warp_pointer(x11rb::NONE, root, 0, 0, 0, 0, 120, 90)
                .unwrap();
            done();
            same("the pointer moved where it was", &mut capturer, false);
            painter
                .warp_pointer(x11rb::NONE, root, 0, 0, 0, 0, 600, 400)
                .unwrap();
            done();
            same(
                "the pointer moved off what was painted",
                &mut capturer,
                true,
            );
        }
        paint(root, 0x336699, rect(0, 0, 4000, 4000));
    }
}

/// How long a 1280×720 frame takes. Only means something optimised:
///
/// ```text
/// cargo test -p schatter-video --release -- --ignored speed --nocapture
/// ```
#[test]
#[ignore = "a measurement: cargo test -p schatter-video --release -- --ignored speed --nocapture"]
fn speed() {
    use std::time::Instant;
    let pictures: Vec<Picture> = (0..60).map(|step| screen(1280, 720, step)).collect();
    let mut encoder = Encoder::new(1280, 720, 15.0, 2_500_000).unwrap();
    let start = Instant::now();
    let frames: Vec<Vec<u8>> = pictures
        .iter()
        .map(|p| encoder.encode(p, false).unwrap())
        .collect();
    let encode = start.elapsed().as_secs_f64() * 1000.0 / pictures.len() as f64;
    let bytes: usize = frames.iter().map(Vec::len).sum();
    let skipped = frames.iter().filter(|f| f.is_empty()).count();

    let mut decoder = Decoder::new().unwrap();
    let start = Instant::now();
    let mut shown = 0;
    for frame in frames.iter().filter(|f| !f.is_empty()) {
        decoder.decode(frame).unwrap().unwrap();
        shown += 1;
    }
    let decode = start.elapsed().as_secs_f64() * 1000.0 / shown as f64;

    let start = Instant::now();
    for picture in &pictures {
        bgra_to_i420(&picture.bgra, 1280, 720).unwrap();
    }
    let convert = start.elapsed().as_secs_f64() * 1000.0 / pictures.len() as f64;
    let start = Instant::now();
    for picture in &pictures {
        fit(picture, 960, 540);
    }
    let scale = start.elapsed().as_secs_f64() * 1000.0 / pictures.len() as f64;

    println!(
        "1280x720: encode {encode:.1} ms/frame (of which BGRA to I420 {convert:.1} ms), decode \
         {decode:.1} ms/frame (to BGRA), fit to 960x540 {scale:.1} ms; {} bytes/frame, {skipped} of \
         {} skipped",
        bytes / shown.max(1),
        pictures.len()
    );
}

/// The Windows capturer (GDI): a window of one colour over the whole
/// screen is what the screen, and that window, are captured as. Run under
/// Wine on a virtual X display by `native/windows.sh`, or on Windows.
#[cfg(windows)]
#[test]
#[ignore = "needs a desktop to put a window on"]
fn a_painted_window_is_captured() {
    use schatter_video::capture::{Capturer, Target, targets};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{CreateSolidBrush, UpdateWindow};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    unsafe extern "system" fn proc_(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe { DefWindowProcW(h, m, w, l) }
    }
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (class, title) = (wide("schatter-test"), wide("painted for the test"));
    // #336699, as Windows has colours: 0x00bbggrr.
    let colour = 0x0099_6633u32;
    // SAFETY: a window of this test's own, made and shown on this thread.
    let window = unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc_),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            hbrBackground: CreateSolidBrush(colour),
            ..std::mem::zeroed()
        };
        assert!(RegisterClassW(&wc) != 0);
        let (w, h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let window = CreateWindowExW(
            WS_EX_TOPMOST,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP | WS_VISIBLE,
            0,
            0,
            w,
            h,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        );
        assert!(!window.is_null());
        UpdateWindow(window);
        window
    };
    // Its painting, through the messages that ask for it.
    let until = std::time::Instant::now() + std::time::Duration::from_millis(800);
    while std::time::Instant::now() < until {
        // SAFETY: the usual message loop of this thread.
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let share = |picture: &schatter_video::Picture| {
        let painted = picture
            .bgra
            .chunks_exact(4)
            .filter(|p| (p[2], p[1], p[0], p[3]) == (0x33, 0x66, 0x99, 255))
            .count();
        painted as f32 / (picture.width * picture.height).max(1) as f32
    };
    let mut capturer = Capturer::new().unwrap();
    let screen = capturer.grab().unwrap();
    println!(
        "the screen: {}x{}, {:.0} % painted, read {}",
        screen.width,
        screen.height,
        share(&screen) * 100.0,
        if capturer.shared() {
            "from the graphics card (Desktop Duplication)"
        } else {
            "with GDI"
        }
    );
    // How long a look takes, so that the two ways can be told apart.
    let at = std::time::Instant::now();
    for _ in 0..30 {
        capturer.grab().unwrap();
    }
    println!(
        "a look: {:.1} ms",
        at.elapsed().as_secs_f64() * 1000.0 / 30.0
    );
    assert!(share(&screen) > 0.9);
    // The window is offered by its title, and captured alone.
    let offered = targets().into_iter().find_map(|t| match t {
        Target::Window { id, title } if title == "painted for the test" => Some(id),
        _ => None,
    });
    let id = offered.expect("the window is offered");
    capturer.aim(&format!("window:{id}"), false).unwrap();
    let alone = capturer.grab().unwrap();
    println!(
        "the window: {}x{}, {:.0} % painted",
        alone.width,
        alone.height,
        share(&alone) * 100.0
    );
    assert!(share(&alone) > 0.9);
    // SAFETY: the window made above.
    unsafe { DestroyWindow(window) };
}

/// Media Foundation's encoders, where Windows has them: the system's own,
/// which needs no graphics card, and a card's if there is one. Each is
/// held to what OpenH264's is held to: the first frame is a keyframe with
/// its parameter sets, one asked for comes, and this client's own decoder
/// shows what went in. Where there is none (Wine), it says so and passes.
#[cfg(windows)]
#[test]
fn media_foundation_encodes_what_the_decoder_shows() {
    use schatter_video::MfEncoder;
    type Make = fn(u32, u32, f32, u32) -> Result<MfEncoder, String>;
    let kinds: [(&str, Make); 2] = [
        ("the system's encoder", MfEncoder::system),
        ("a graphics card's encoder", MfEncoder::new),
    ];
    for (name, make) in kinds {
        let mut encoder = match make(1280, 720, 30.0, 4_000_000) {
            Ok(encoder) => encoder,
            Err(why) => {
                // In CI the system's encoder has to be there
                // (`native.yml` installs Media Foundation for it).
                assert!(
                    name != "the system's encoder"
                        || std::env::var_os("SCHATTER_MF_MUST_RUN").is_none(),
                    "{name}: not here ({why})"
                );
                println!("{name}: not here ({why})");
                continue;
            }
        };
        let mut decoder = Decoder::new().unwrap();
        let at = std::time::Instant::now();
        let (mut frames, mut keyframes, mut worst, mut bytes) = (0, 0, f64::INFINITY, 0);
        let mut sent = std::collections::VecDeque::new();
        for step in 0..60 {
            let picture = screen(1280, 720, step);
            let frame = encoder.encode(&picture, step == 40).unwrap();
            sent.push_back(picture);
            if frame.is_empty() {
                continue;
            }
            bytes += frame.len();
            if is_keyframe(&frame) {
                keyframes += 1;
                assert!(
                    types(&frame).contains(&7),
                    "{name}: a keyframe without its sets"
                );
            }
            assert_eq!(
                frames == 0,
                is_keyframe(&frame) && keyframes == 1,
                "{name}: frame {frames}"
            );
            let shown = decoder
                .decode(&frame)
                .unwrap_or_else(|e| panic!("{name}: frame {frames}: {e}"))
                .expect("a picture per frame");
            assert_eq!((shown.width, shown.height), (1280, 720));
            // Frames come in the order the pictures went in.
            let was = sent.pop_front().unwrap();
            worst = worst.min(psnr(&was, &shown));
            frames += 1;
        }
        println!(
            "{name}: {frames} frames of 60, {keyframes} keyframes, worst {worst:.1} dB, {} kbit/s, \
             {:.1} ms a picture",
            bytes * 8 / 2 / 1000,
            at.elapsed().as_secs_f64() * 1000.0 / 60.0
        );
        assert!(frames >= 50, "{name}: {frames} frames of 60");
        assert_eq!(
            keyframes, 2,
            "{name}: the first frame and the one asked for"
        );
        assert!(worst > 28.0, "{name}: worst {worst:.1} dB");
        encoder.set_bitrate(1_000_000);
        assert!(encoder.bitrate() <= 4_000_000);
    }
}
