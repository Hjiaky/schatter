//! VP8, tried from outside as `video.rs` tries H.264: the stream the
//! encoder makes (keyframes first and when asked, none else, the rates
//! followed), the pictures it brings across, and a decoder fed with
//! truncated frames, frames that lie about their size and random damage.

use schatter_video::{
    Encode, I420, MAX_DIMENSION, MAX_FRAME_BYTES, Picture, Vp8Decoder, Vp8Encoder, bgra_to_i420,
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

    fn some(&mut self, max: usize) -> Vec<u8> {
        let len = self.below(max);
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

/// Whether a VP8 frame is a keyframe: the lowest bit of its tag is 0.
fn keyframe(frame: &[u8]) -> bool {
    frame.first().is_some_and(|tag| tag & 1 == 0)
}

/// Encodes `count` moving pictures; picture `keyframe_at` is asked to be a
/// keyframe. Pictures left out are left out here too.
fn encoded(width: u32, height: u32, count: u32, keyframe_at: u32) -> Vec<(Picture, Vec<u8>)> {
    let mut encoder = Vp8Encoder::new(width, height, 15.0, 2_000_000).unwrap();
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
fn pictures_survive_the_codec() {
    for (w, h) in [(320, 180), (642, 362), (1280, 720)] {
        let frames = encoded(w, h, 12, 99);
        assert!(frames.len() >= 10, "{w}x{h}: {} frames", frames.len());
        assert!(keyframe(&frames[0].1));
        let mut decoder = Vp8Decoder::new();
        for (picture, frame) in &frames {
            let decoded = decoder.decode(frame).unwrap().unwrap();
            assert_eq!((decoded.width, decoded.height), (w, h));
            assert_eq!(decoded.bgra.len(), (w * h * 4) as usize);
            let quality = psnr(picture, &decoded);
            assert!(quality > 30.0, "{w}x{h}: {quality:.1} dB");
        }
    }
}

#[test]
fn colours_survive_the_round_trip() {
    // Flat colours, as a browser's own VP8 brings them: BT.601, limited.
    for bgr in [
        [40u8, 90, 220],
        [236, 240, 240],
        [30, 200, 60],
        [128, 128, 128],
    ] {
        let mut bgra = Vec::with_capacity(64 * 64 * 4);
        for _ in 0..64 * 64 {
            bgra.extend_from_slice(&[bgr[0], bgr[1], bgr[2], 255]);
        }
        let picture = Picture {
            width: 64,
            height: 64,
            bgra,
        };
        let mut encoder = Vp8Encoder::new(64, 64, 30.0, 1_000_000).unwrap();
        let frame = encoder.encode(&picture, false).unwrap();
        let decoded = Vp8Decoder::new().decode(&frame).unwrap().unwrap();
        let centre = &decoded.bgra[(32 * 64 + 32) * 4..][..3];
        for c in 0..3 {
            assert!(
                (centre[c] as i32 - bgr[c] as i32).abs() <= 4,
                "{bgr:?} came back as {centre:?}"
            );
        }
    }
}

#[test]
fn keyframes_come_first_when_asked_and_never_else() {
    let mut encoder = Vp8Encoder::new(320, 180, 30.0, 600_000).unwrap();
    let mut keys = Vec::new();
    for step in 0..300u32 {
        let frame = encoder
            .encode(&screen(320, 180, step), step == 150 || step == 151)
            .unwrap();
        if !frame.is_empty() && keyframe(&frame) {
            keys.push(step);
        }
    }
    // The first, and the one asked for (twice in a row is two).
    assert_eq!(keys, vec![0, 150, 151]);
}

#[test]
fn the_rates_change_while_encoding() {
    let mut encoder = Vp8Encoder::new(640, 360, 30.0, 4_000_000).unwrap();
    let run = |encoder: &mut Vp8Encoder, from: u32| -> (usize, bool) {
        let mut bytes = 0;
        let mut key = false;
        for step in from..from + 60 {
            // Busy pictures: noise that changes, so that every bit is used.
            let mut rng = Rng(u64::from(step) + 1);
            let mut picture = screen(640, 360, step);
            for px in picture.bgra.as_chunks_mut::<4>().0 {
                let n = rng.next() as u8 & 0x3f;
                px[0] = px[0].wrapping_add(n);
                px[1] = px[1].wrapping_add(n);
            }
            let frame = encoder.encode(&picture, false).unwrap();
            key |= step > 0 && !frame.is_empty() && keyframe(&frame);
            bytes += frame.len();
        }
        (bytes, key)
    };
    let (high, key) = run(&mut encoder, 0);
    assert!(!key);
    encoder.set_bitrate(500_000).unwrap();
    assert_eq!(encoder.bitrate(), 500_000);
    let (low, key) = run(&mut encoder, 60);
    assert!(!key, "a change of rate is no keyframe");
    println!("two seconds at 4 Mbit/s: {high} bytes; at 0.5 Mbit/s: {low} bytes");
    assert!(low * 3 < high, "{low} is not well below {high}");

    // The frame rate and the ends of both.
    encoder.set_fps(15.0).unwrap();
    assert_eq!(encoder.fps(), 15.0);
    assert!(encoder.set_fps(f32::NAN).is_err());
    encoder.set_fps(500.0).unwrap();
    assert_eq!(encoder.fps(), 60.0);
    encoder.set_bitrate(1).unwrap();
    assert_eq!(encoder.bitrate(), 50_000);
    encoder.set_bitrate(u32::MAX).unwrap();
    assert_eq!(encoder.bitrate(), 50_000_000);
    assert_eq!((encoder.hardware(), encoder.name()), (false, "VP8"));
}

#[test]
fn the_encoder_refuses_what_it_cannot_do() {
    for (w, h) in [(0, 180), (321, 180), (320, 181), (4096, 2160), (5000, 2)] {
        assert!(Vp8Encoder::new(w, h, 30.0, 1_000_000).is_err(), "{w}x{h}");
    }
    assert!(Vp8Encoder::new(320, 180, f32::INFINITY, 1_000_000).is_err());
    let mut encoder = Vp8Encoder::new(320, 180, 30.0, 1_000_000).unwrap();
    assert!(encoder.encode(&screen(322, 180, 0), false).is_err());
    let short = I420 {
        width: 320,
        height: 180,
        data: vec![0; 100],
    };
    assert!(encoder.encode_i420(&short, false).is_err());
    // And it goes on afterwards, from a keyframe.
    let picture = screen(320, 180, 1);
    let data = bgra_to_i420(&picture.bgra, 320, 180).unwrap();
    let frame = encoder
        .encode_i420(
            &I420 {
                width: 320,
                height: 180,
                data,
            },
            false,
        )
        .unwrap();
    assert!(keyframe(&frame));
}

#[test]
fn a_stream_joined_late_waits_for_a_keyframe() {
    let frames = encoded(320, 180, 24, 12);
    let key = frames
        .iter()
        .skip(1)
        .position(|(_, f)| keyframe(f))
        .unwrap()
        + 1;
    assert!(key > 3 && key + 3 < frames.len());

    // Joined after the first keyframe: nothing, then pictures.
    let mut decoder = Vp8Decoder::new();
    for (_, frame) in &frames[1..key] {
        assert_eq!(decoder.decode(frame), Ok(None));
    }
    for (picture, frame) in &frames[key..] {
        let decoded = decoder.decode(frame).unwrap().unwrap();
        assert!(psnr(picture, &decoded) > 30.0);
    }

    // A frame cut inside its first partition (its length is in the frame's
    // tag): an error for it and for what follows, until a keyframe.
    let mut decoder = Vp8Decoder::new();
    assert!(decoder.decode(&frames[0].1).unwrap().is_some());
    assert!(decoder.decode(&frames[1].1).unwrap().is_some());
    let cut = &frames[2].1[..5];
    assert!(decoder.decode(cut).is_err());
    for (_, frame) in &frames[3..key] {
        assert!(decoder.decode(frame).is_err());
    }
    for (picture, frame) in &frames[key..] {
        let decoded = decoder.decode(frame).unwrap().unwrap();
        assert!(psnr(picture, &decoded) > 30.0);
    }
    // Cut in its last partition, whose length the format does not give: it
    // may decode, wrongly, as a lost packet would (the caller learns of
    // that from the packets' numbers, and asks for a keyframe); it may be
    // an error. Either way the keyframe puts it right.
    let mut decoder = Vp8Decoder::new();
    assert!(decoder.decode(&frames[0].1).unwrap().is_some());
    let outcome = decoder.decode(&frames[1].1[..frames[1].1.len() * 2 / 3]);
    println!("two thirds of a frame: {:?}", outcome.map(|p| p.is_some()));
    for (picture, frame) in &frames[key..] {
        let decoded = decoder.decode(frame).unwrap().unwrap();
        assert!(psnr(picture, &decoded) > 30.0);
    }

    // Every length of a keyframe and of an interframe: never a panic, and
    // a keyframe cut anywhere is never a picture of the wrong size.
    for frame in [&frames[0].1, &frames[1].1] {
        for len in 0..frame.len() {
            let mut decoder = Vp8Decoder::new();
            decoder.decode(&frames[0].1).unwrap();
            if let Ok(Some(picture)) = decoder.decode(&frame[..len]) {
                assert_eq!((picture.width, picture.height), (320, 180));
            }
        }
    }
}

#[test]
fn after_a_lost_frame_only_a_keyframe_is_drawn() {
    let frames = encoded(320, 180, 24, 12);
    let key = frames
        .iter()
        .skip(1)
        .position(|(_, f)| keyframe(f))
        .unwrap()
        + 1;
    // Frame 2 never came. Without being told, the decoder draws frame 3
    // on frame 1, wrongly; told, it waits for the keyframe.
    let mut unaware = Vp8Decoder::new();
    let mut told = Vp8Decoder::new();
    for decoder in [&mut unaware, &mut told] {
        decoder.decode(&frames[0].1).unwrap().unwrap();
        decoder.decode(&frames[1].1).unwrap().unwrap();
    }
    told.lost();
    let wrong = unaware.decode(&frames[3].1).unwrap().unwrap();
    println!(
        "frame 3 drawn on frame 1: {:.1} dB",
        psnr(&frames[3].0, &wrong)
    );
    for (_, frame) in &frames[3..key] {
        assert!(told.decode(frame).is_err());
    }
    for (picture, frame) in &frames[key..] {
        let decoded = told.decode(frame).unwrap().unwrap();
        assert!(psnr(picture, &decoded) > 30.0);
    }
}

/// A keyframe's uncompressed header that says the picture is `width` ×
/// `height`, before `rest`.
fn keyframe_of(width: u16, height: u16, rest: &[u8]) -> Vec<u8> {
    // Version 0, shown, a first partition as long as `rest`.
    let size = rest.len() as u32;
    let tag = (size << 5) | 1 << 4;
    let mut out = vec![tag as u8, (tag >> 8) as u8, (tag >> 16) as u8];
    out.extend_from_slice(&[0x9d, 0x01, 0x2a]);
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(rest);
    out
}

#[test]
fn lying_dimensions_are_refused_before_anything_is_made() {
    let mut decoder = Vp8Decoder::new();
    let mut rng = Rng(7);
    let max = MAX_DIMENSION as u16;
    for (w, h) in [
        (max + 1, 16),
        (16, max + 1),
        (16383, 16383),
        (0x3fff, 1),
        (0xffff, 0xffff),
    ] {
        let rest = rng.some(400);
        let outcome = decoder.decode(&keyframe_of(w, h, &rest));
        assert!(outcome.is_err(), "{w}x{h}: {outcome:?}");
    }
    // Sizes it does take, with rubbish behind them: an error or a picture
    // of exactly that size, nothing else.
    for (w, h) in [(1, 1), (17, 9), (max, 16), (16, max)] {
        for _ in 0..20 {
            let rest = rng.some(300);
            if let Ok(Some(picture)) = decoder.decode(&keyframe_of(w, h, &rest)) {
                assert_eq!((picture.width, picture.height), (w as u32, h as u32));
            }
        }
    }
    // A frame too long to look at.
    let long = keyframe_of(320, 180, &vec![0x55; MAX_FRAME_BYTES]);
    assert!(decoder.decode(&long).is_err());
    // A size that changes from keyframe to keyframe is followed.
    for (w, h) in [(320, 180), (642, 362), (320, 180)] {
        let frames = encoded(w, h, 2, 99);
        let decoded = decoder.decode(&frames[0].1).unwrap().unwrap();
        assert_eq!((decoded.width, decoded.height), (w, h));
    }
}

#[test]
fn hostile_frames_do_not_panic() {
    let frames = encoded(320, 180, 12, 6);
    let real: Vec<&Vec<u8>> = frames.iter().map(|(_, f)| f).collect();
    // SCHATTER_VIDEO_ROUNDS=200000 SCHATTER_VIDEO_SEED=3 for a longer search.
    let number = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    let rounds = number("SCHATTER_VIDEO_ROUNDS").unwrap_or(4000);
    let mut rng = Rng(number("SCHATTER_VIDEO_SEED").unwrap_or(0x7f8a_0001_0000_0003) | 1 << 40);
    let mut decoder = Vp8Decoder::new();
    let (mut pictures, mut errors, mut nothing) = (0u32, 0u32, 0u32);
    let mut count = |outcome: Result<Option<Picture>, String>| match outcome {
        Ok(Some(picture)) => {
            assert!(picture.width <= MAX_DIMENSION && picture.height <= MAX_DIMENSION);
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
    for fixed in [
        &[][..],
        &[0u8],
        &[0, 0, 0],
        &[0x10, 0, 0, 0x9d, 0x01, 0x2a],
        &[0x10, 0, 0, 0x9d, 0x01, 0x2a, 1, 0, 1, 0],
        &[0xff; 64],
        &[0; 64],
    ] {
        count(decoder.decode(fixed));
    }
    for round in 0..rounds {
        // Good frames now and then, so that rubbish meets a decoder in
        // every state, not only one that waits for a keyframe.
        if round % 8 == 0 {
            let from = if rng.below(2) == 0 { 0 } else { 6 };
            for frame in &real[from..from + 1 + rng.below(3)] {
                count(decoder.decode(frame));
            }
        }
        let frame = real[rng.below(real.len())];
        let bad = match round % 8 {
            // Random bytes.
            0 => rng.some(600),
            // Random bytes behind a keyframe's header of a sane size.
            1 => keyframe_of(320, 180, &rng.some(400)),
            // Random bytes behind a real frame's first ten bytes.
            2 => {
                let mut bytes = frame[..frame.len().min(10)].to_vec();
                bytes.extend(rng.some(400));
                bytes
            }
            // A real frame, cut short.
            3 => frame[..rng.below(frame.len())].to_vec(),
            // A real frame without its beginning.
            4 => frame[rng.below(frame.len())..].to_vec(),
            // A real frame with a few bytes flipped, or many.
            5 | 6 => {
                let mut bytes = frame.clone();
                for _ in 0..1 + rng.below(if round % 8 == 5 { 2 } else { 20 }) {
                    let at = rng.below(bytes.len());
                    bytes[at] ^= 1 << rng.below(8);
                }
                bytes
            }
            // Two frames glued together, the second cut.
            _ => {
                let mut bytes = real[0].clone();
                bytes.extend_from_slice(&frame[..rng.below(frame.len())]);
                bytes
            }
        };
        count(decoder.decode(&bad));
    }
    // After all that, a keyframe is still decoded properly.
    let decoded = decoder.decode(real[0]).unwrap().unwrap();
    assert!(psnr(&frames[0].0, &decoded) > 30.0);
    println!("hostile frames: {pictures} pictures, {errors} errors, {nothing} times nothing");
    assert!(errors > 1000);

    // The same rubbish to decoders that have seen nothing else.
    let mut rng = Rng(99);
    for _ in 0..200 {
        let mut fresh = Vp8Decoder::new();
        for _ in 0..3 {
            let _ = fresh.decode(&keyframe_of(
                1 + rng.below(64) as u16,
                1 + rng.below(64) as u16,
                &rng.some(300),
            ));
        }
    }
}
