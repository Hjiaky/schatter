//! What every encoder promises ([`schatter_video::Encode`]), as a test
//! holds an encoder to it: `encoders.rs` the software one, VA-API's and
//! the stand-ins, `windows_encoder.rs` Media Foundation's.
#![allow(dead_code)]

use schatter_video::{Decoder, Encode, I420, MAX_FRAME_BYTES, Picture, bgra_to_i420, is_keyframe};

/// A screen of sorts: flat areas, sharp edges, and a block that moves.
pub fn screen(width: u32, height: u32, step: u32) -> Picture {
    let (w, h) = (width as usize, height as usize);
    let mut bgra = vec![0u8; w * h * 4];
    let block = ((step as usize * 5) % w.max(1), h / 3);
    for (i, px) in bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (i % w, i / w);
        let text = y % 16 < 9 && (x / 7 + y / 16 * 3) % 4 != 0 && x % 7 < 5;
        *px = if x >= block.0 && x < block.0 + w / 6 && y >= block.1 && y < block.1 + h / 4 {
            [200, 90, 30, 255]
        } else if y < h / 2 && text {
            [30, 30, 30, 255]
        } else if y < h / 2 {
            [240, 240, 240, 255]
        } else {
            [(x * 255 / w) as u8, 120, (y * 255 / h) as u8, 255]
        };
    }
    Picture {
        width,
        height,
        bgra,
    }
}

/// Bars of full colours, which come out wrong when a decoder reads them
/// with another matrix than they were made with.
pub fn bars(width: u32, height: u32) -> Picture {
    const COLOURS: [[u8; 4]; 8] = [
        [255, 255, 255, 255],
        [0, 255, 255, 255],
        [255, 255, 0, 255],
        [0, 255, 0, 255],
        [255, 0, 255, 255],
        [0, 0, 255, 255],
        [255, 0, 0, 255],
        [0, 0, 0, 255],
    ];
    let bgra = (0..width * height)
        .flat_map(|i| COLOURS[(i % width * 8 / width) as usize])
        .collect();
    Picture {
        width,
        height,
        bgra,
    }
}

/// Pictures that cost bits at any rate: noise in a box, new at every step.
pub fn busy(step: u32) -> Picture {
    let (w, h) = (640usize, 360usize);
    let mut bgra = vec![0u8; w * h * 4];
    let mut seed = 0x9e37_79b9u32 ^ step.wrapping_mul(0x85eb_ca6b);
    for (i, px) in bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (i % w, i / w);
        let v = if (160..480).contains(&x) && (90..270).contains(&y) {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed >> 24) as u8
        } else {
            90
        };
        *px = [v, v, v, 255];
    }
    Picture {
        width: 640,
        height: 360,
        bgra,
    }
}

pub fn psnr(a: &Picture, b: &Picture) -> f64 {
    assert_eq!((a.width, a.height), (b.width, b.height));
    let mut sum = 0u64;
    let mut count = 0u64;
    for (pa, pb) in a
        .bgra
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.bgra.as_chunks::<4>().0)
    {
        for c in 0..3 {
            let d = pa[c] as i64 - pb[c] as i64;
            sum += (d * d) as u64;
            count += 1;
        }
    }
    if sum == 0 {
        return f64::INFINITY;
    }
    10.0 * (255.0f64 * 255.0 / (sum as f64 / count as f64)).log10()
}

/// The NAL unit types in a frame, in order.
pub fn types(frame: &[u8]) -> Vec<u8> {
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

/// What one frame of a stream has to be, whoever made it.
pub fn is_a_frame_of_the_stream(frame: &[u8]) {
    assert!(frame.starts_with(&[0, 0, 0, 1]) || frame.starts_with(&[0, 0, 1]));
    assert!(frame.len() <= MAX_FRAME_BYTES, "{} bytes", frame.len());
    let kinds = types(frame);
    if is_keyframe(frame) {
        // The parameter sets in front of the picture, and nothing else.
        assert_eq!(kinds[..2], [7, 8], "{kinds:?}");
        assert!(
            kinds.len() > 2 && kinds[2..].iter().all(|&k| k == 5),
            "{kinds:?}"
        );
        // Constrained baseline: profile 66 with constraint_set1.
        let sps = frame
            .windows(4)
            .position(|w| w[..3] == [0, 0, 1] && w[3] & 0x1f == 7)
            .unwrap();
        assert_eq!(frame[sps + 4], 66, "profile_idc");
        assert_eq!(frame[sps + 5] & 0x40, 0x40, "constraint_set1_flag");
    } else {
        assert!(
            !kinds.is_empty() && kinds.iter().all(|&k| k == 1),
            "{kinds:?}"
        );
    }
}

pub type Make<'a> = &'a dyn Fn(u32, u32, f32, u32) -> Box<dyn Encode + Send>;

/// The contract. `holds_rates`: whether the encoder is one that makes
/// its pictures smaller to hold a bit rate (the stand-in does not).
pub fn holds_the_contract(make: Make, holds_rates: bool) {
    // Pictures of whole macroblocks and pictures that are cropped.
    for (width, height) in [(640, 360), (322, 182)] {
        let mut encoder = make(width, height, 15.0, 2_000_000);
        assert_eq!(encoder.size(), (width, height));
        assert_eq!(encoder.fps(), 15.0);
        assert_eq!(encoder.bitrate(), 2_000_000);
        let mut decoder = Decoder::new().unwrap();
        let (mut made, mut keyframes, mut asked_came) = (0, 0, false);
        let mut worst = f64::INFINITY;
        for step in 0..30 {
            let picture = screen(width, height, step);
            let frame = encoder.encode(&picture, step == 20).unwrap();
            if frame.is_empty() {
                continue;
            }
            is_a_frame_of_the_stream(&frame);
            if is_keyframe(&frame) {
                keyframes += 1;
                // The first, and the one asked for (or, where that was
                // left out, the next that was not).
                assert!(made == 0 || (step >= 20 && !asked_came), "picture {step}");
                asked_came = step >= 20;
            } else {
                assert!(made > 0, "the first picture is a keyframe");
            }
            made += 1;
            let decoded = decoder.decode(&frame).unwrap().expect("a picture a frame");
            assert_eq!((decoded.width, decoded.height), (width, height));
            worst = worst.min(psnr(&picture, &decoded));
        }
        assert!(made >= 25, "only {made} of 30 pictures were encoded");
        assert_eq!(keyframes, 2, "the first and the one asked for");
        assert!(worst > 30.0, "worst PSNR {worst:.1} dB at {width}x{height}");
        println!(
            "{}: {width}x{height}, {made} pictures, worst PSNR {worst:.1} dB",
            encoder.name()
        );
    }

    // The colours: a decoder reads them from the stream, which above 720
    // lines has to say that they are BT.601.
    {
        let mut encoder = make(1280, 720, 15.0, 8_000_000);
        let picture = bars(1280, 720);
        let frame = encoder.encode(&picture, false).unwrap();
        is_a_frame_of_the_stream(&frame);
        let decoded = Decoder::new().unwrap().decode(&frame).unwrap().unwrap();
        let close = psnr(&picture, &decoded);
        assert!(close > 28.0, "colours are {close:.1} dB off");
    }

    // The rates are held to their range, and changed while it runs.
    // (Not smaller: a Radeon RX 9070 encodes nothing 80 wide.)
    {
        let mut encoder = make(128, 128, 15.0, 2_000_000);
        encoder.set_bitrate(1).unwrap();
        assert_eq!(encoder.bitrate(), 50_000);
        encoder.set_bitrate(u32::MAX).unwrap();
        assert_eq!(encoder.bitrate(), 50_000_000);
        assert!(encoder.set_fps(f32::NAN).is_err());
        assert!(encoder.set_fps(f32::INFINITY).is_err());
        encoder.set_fps(1000.0).unwrap();
        assert_eq!(encoder.fps(), 60.0);
        encoder.set_fps(0.0).unwrap();
        assert_eq!(encoder.fps(), 1.0);

        // A long run, the rates changed in it: one keyframe, and every
        // picture decodes. (More pictures than `frame_num` counts.)
        let mut decoder = Decoder::new().unwrap();
        let (mut made, mut keyframes) = (0, 0);
        encoder.set_bitrate(400_000).unwrap();
        encoder.set_fps(30.0).unwrap();
        for step in 0..300 {
            if step == 100 {
                encoder.set_bitrate(900_000).unwrap();
            }
            if step == 200 {
                encoder.set_fps(20.0).unwrap();
            }
            let frame = encoder.encode(&screen(128, 128, step), false).unwrap();
            if frame.is_empty() {
                continue;
            }
            is_a_frame_of_the_stream(&frame);
            keyframes += u32::from(is_keyframe(&frame));
            let decoded = decoder
                .decode(&frame)
                .unwrap_or_else(|e| panic!("picture {step}: {e}"));
            assert!(decoded.is_some(), "picture {step}");
            made += 1;
        }
        assert!(made >= 250, "only {made} of 300 pictures were encoded");
        assert_eq!(keyframes, 1, "no keyframe but the first");
        assert_eq!((encoder.bitrate(), encoder.fps()), (900_000, 20.0));

        // A picture of another size is refused, and the stream goes on.
        assert!(encoder.encode(&screen(32, 32, 0), false).is_err());
        let wrong = I420 {
            width: 128,
            height: 128,
            data: vec![0; 10],
        };
        assert!(encoder.encode_i420(&wrong, false).is_err());
        let frame = encoder.encode(&screen(128, 128, 300), false).unwrap();
        if !frame.is_empty() {
            is_a_frame_of_the_stream(&frame);
            assert!(decoder.decode(&frame).unwrap().is_some());
        }
    }

    if holds_rates {
        // A lower rate is followed, without a keyframe.
        let mut encoder = make(640, 360, 30.0, 2_000_000);
        let mut decoder = Decoder::new().unwrap();
        let mut run = |encoder: &mut Box<dyn Encode + Send>, from: u32| {
            let mut bytes = 0usize;
            for step in from..from + 45 {
                let frame = encoder.encode(&busy(step), false).unwrap();
                if frame.is_empty() {
                    continue;
                }
                assert_eq!(is_keyframe(&frame), step == 0, "picture {step}");
                decoder.decode(&frame).unwrap().unwrap();
                // The second half: the rate has taken hold by then.
                if step >= from + 20 {
                    bytes += frame.len();
                }
            }
            bytes
        };
        let high = run(&mut encoder, 0);
        encoder.set_bitrate(300_000).unwrap();
        let low = run(&mut encoder, 45);
        println!(
            "{}: {high} bytes at 2 Mbit/s, {low} at 300 kbit/s",
            encoder.name()
        );
        assert!(
            low * 2 < high,
            "{low} bytes at 300 kbit/s, {high} at 2 Mbit/s"
        );
    }
}

pub fn i420(picture: &Picture) -> I420 {
    I420 {
        width: picture.width,
        height: picture.height,
        data: bgra_to_i420(&picture.bgra, picture.width, picture.height).unwrap(),
    }
}
