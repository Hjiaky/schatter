//! How long each step of a share takes, a picture: reading the screen,
//! bringing it to size, the colours, the encoder. Printed, not judged: a
//! number here is a machine's, and is for comparing a change with what was
//! before it. `cargo test --release -p schatter-video --test speed --
//! --ignored --nocapture`, under a display for the reading.

use std::time::{Duration, Instant};

use schatter_video::{
    Decoder, Encode, Encoder, I420, Picture, Vp8Decoder, Vp8Encoder, bgra_to_i420, fit,
    hardware_encoder, threads_for, to_i420,
};

/// A desktop of sorts: lines of "text" on a ground, a part of which moves
/// from picture to picture like something scrolled, and a part like video.
fn desktop(width: u32, height: u32, n: u32) -> Picture {
    let (w, h) = (width as usize, height as usize);
    let mut bgra = vec![0u8; w * h * 4];
    let mut seed = 0x2545_f491u32 ^ n;
    for y in 0..h {
        let row = &mut bgra[y * w * 4..(y + 1) * w * 4];
        // The left two thirds scroll by four lines a picture.
        let line = (y + n as usize * 4) / 18;
        let text = (y + n as usize * 4) % 18 < 11;
        for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let v = if x < w * 2 / 3 {
                let glyph = (x / 9).wrapping_mul(2654435761).wrapping_add(line * 40503) >> 7 & 3;
                if text && glyph != 0 && x % 9 < 6 {
                    40
                } else {
                    236
                }
            } else if y < h / 2 {
                // Video: noise that changes whole.
                // Video: shapes that move, with a little grain.
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                (((x + n as usize * 6) / 3 + y / 2) as u8 & 0x7f) + (seed >> 29) as u8
            } else {
                30
            };
            *px = [v, v, v, 255];
        }
    }
    Picture {
        width,
        height,
        bgra,
    }
}

fn ms(d: Duration, n: u32) -> f64 {
    d.as_secs_f64() * 1000.0 / f64::from(n)
}

#[test]
#[ignore = "prints how long a share's steps take"]
fn the_steps_of_a_share() {
    const N: u32 = 60;
    for (width, height, mbit) in [(1920, 1080, 8), (2560, 1440, 12), (3840, 2160, 16)] {
        let pictures: Vec<Picture> = (0..8).map(|n| desktop(width, height, n)).collect();
        // To size: a 4K screen sent at 1080p.
        let began = Instant::now();
        for n in 0..N {
            std::hint::black_box(fit(&pictures[n as usize % 8], 1920, 1080));
        }
        let fitted = ms(began.elapsed(), N);
        let began = Instant::now();
        for n in 0..N {
            let p = &pictures[n as usize % 8];
            std::hint::black_box(bgra_to_i420(&p.bgra, width, height).unwrap());
        }
        let colours = ms(began.elapsed(), N);
        // Both in one pass, as a share does them.
        let mut frame = I420::default();
        let mut one_pass = Vec::new();
        for threads in [1, threads_for(width, height)] {
            for (max_w, max_h) in [(1920, 1080), (width, height)] {
                let began = Instant::now();
                for n in 0..N {
                    to_i420(&pictures[n as usize % 8], max_w, max_h, threads, &mut frame).unwrap();
                }
                one_pass.push(format!("{:.1}", ms(began.elapsed(), N)));
            }
        }
        println!(
            "{width}x{height}: in one pass to 1080p / as it is: on 1 thread {} / {} ms, on {} threads {} / {} ms",
            one_pass[0],
            one_pass[1],
            threads_for(width, height),
            one_pass[2],
            one_pass[3]
        );
        let mut encoder = Encoder::new(width, height, 60.0, mbit * 1_000_000).unwrap();
        let (mut bytes, mut skipped) = (0usize, 0u32);
        let began = Instant::now();
        for n in 0..N {
            let frame = encoder.encode(&pictures[n as usize % 8], n == 0).unwrap();
            bytes += frame.len();
            skipped += u32::from(frame.is_empty());
        }
        let encoded = ms(began.elapsed(), N);
        println!(
            "{width}x{height}: to 1080p {fitted:.1} ms, colours {colours:.1} ms, encoder with colours {encoded:.1} ms ({:.0} pictures a second), {:.1} Mbit/s at 60, {skipped} skipped",
            1000.0 / encoded,
            bytes as f64 * 8.0 / 1_000_000.0,
        );
        // The same on the graphics card, where there is one that encodes.
        match hardware_encoder(width, height, 60.0, mbit * 1_000_000) {
            Ok(mut card) => {
                let (mut bytes, mut skipped, mut failed) = (0usize, 0u32, None);
                let began = Instant::now();
                for n in 0..N {
                    match card.encode(&pictures[n as usize % 8], n == 0) {
                        Ok(frame) => {
                            bytes += frame.len();
                            skipped += u32::from(frame.is_empty());
                        }
                        Err(why) => {
                            failed = Some((n, why));
                            break;
                        }
                    }
                }
                let encoded = ms(began.elapsed(), N);
                match failed {
                    Some((n, why)) => println!(
                        "{width}x{height}: {} failed at picture {n}: {why}",
                        card.name()
                    ),
                    None => println!(
                        "{width}x{height}: {} with colours {encoded:.1} ms ({:.0} pictures a second), {:.1} Mbit/s at 60, {skipped} skipped",
                        card.name(),
                        1000.0 / encoded,
                        bytes as f64 * 8.0 / 1_000_000.0,
                    ),
                }
            }
            Err(why) => println!("{width}x{height}: no encoder on a graphics card ({why})"),
        }
    }
}

/// The two encoders of the processor side by side, at the sizes a share
/// is sent at most often, 30 pictures a second, from the pictures a share
/// hands them (I420, the colours made): OpenH264 and VP8, how long a
/// picture takes and what comes out, and how long a viewer takes to
/// decode it (into the picture drawn). Ten seconds of each.
#[test]
#[ignore = "prints how long H.264 and VP8 take a picture"]
fn h264_and_vp8_at_30() {
    const N: u32 = 300;
    for (width, height, mbit) in [(1280, 720, 3), (1920, 1080, 6)] {
        let frames: Vec<I420> = (0..8)
            .map(|n| {
                let p = desktop(width, height, n);
                I420 {
                    width,
                    height,
                    data: bgra_to_i420(&p.bgra, width, height).unwrap(),
                }
            })
            .collect();
        let encoders: [Box<dyn Encode>; 2] = [
            Box::new(Encoder::new(width, height, 30.0, mbit * 1_000_000).unwrap()),
            Box::new(Vp8Encoder::new(width, height, 30.0, mbit * 1_000_000).unwrap()),
        ];
        for mut encoder in encoders {
            let (mut bytes, mut skipped, mut slowest) = (0usize, 0u32, Duration::ZERO);
            let mut stream = Vec::new();
            let began = Instant::now();
            for n in 0..N {
                let one = Instant::now();
                let frame = encoder
                    .encode_i420(&frames[n as usize % 8], n == 0)
                    .unwrap();
                slowest = slowest.max(one.elapsed());
                bytes += frame.len();
                skipped += u32::from(frame.is_empty());
                if !frame.is_empty() {
                    stream.push(frame);
                }
            }
            let each = ms(began.elapsed(), N);
            let vp8 = encoder.name() == "VP8";
            let (mut h264, mut vp8_decoder) = (Decoder::new().unwrap(), Vp8Decoder::new());
            let began = Instant::now();
            for frame in &stream {
                let picture = if vp8 {
                    vp8_decoder.decode(frame)
                } else {
                    h264.decode(frame)
                };
                std::hint::black_box(picture.unwrap().unwrap());
            }
            let decoded = ms(began.elapsed(), stream.len() as u32);
            println!(
                "{width}x{height} at 30, {mbit} Mbit/s: {} {each:.1} ms a picture (slowest {:.1} ms; {:.0} pictures a second on one thread), {:.2} Mbit/s out, {skipped} skipped; decoded in {decoded:.1} ms",
                encoder.name(),
                slowest.as_secs_f64() * 1000.0,
                1000.0 / each,
                bytes as f64 * 8.0 * 30.0 / f64::from(N) / 1_000_000.0,
            );
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "prints how long reading the screen takes; needs a display"]
fn reading_the_screen() {
    let mut capturer = schatter_video::capture::Capturer::new().unwrap();
    capturer.aim("screen", true).unwrap();
    let first = capturer.grab().unwrap();
    const N: u32 = 60;
    let began = Instant::now();
    for _ in 0..N {
        std::hint::black_box(capturer.grab().unwrap());
    }
    println!(
        "{}x{}: read in {:.1} ms",
        first.width,
        first.height,
        ms(began.elapsed(), N)
    );
}
