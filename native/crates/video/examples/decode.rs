//! What each step from a received frame to the pixels a window draws costs
//! on this machine: `cargo run --release -p schatter-video --example decode
//! -- 1920 1080 30` (width, height, pictures a second).
//!
//! The stream is made here, by this client's own encoder (cut into as many
//! slices as it cuts a shared screen into), from the same made-up page as
//! `measure` uses: "text" that scrolls now and then, a corner that moves in
//! every picture, and, as a still screen is sent once a second, the same
//! picture again now and then.
//!
//! Steps: "openh264" is OpenH264 alone; "decode" the whole of
//! `Decoder::decode` as it was (OpenH264, then pixels in a new buffer, blue
//! first); "swap" the pass that turned those into red first for the
//! window; "into" `Decoder::decode_into`, which gives red first straight
//! into a buffer used again. A fourth number times OpenH264 on that many
//! threads of its own as well, which it calls experimental (see `codec.rs`).

use std::time::{Duration, Instant};

use openh264::OpenH264API;
use openh264::decoder::{Decoder as H264Decoder, DecoderConfig};
use openh264::formats::YUVSource;
use schatter_video::{Content, Decoded, Decoder, Encoder, Order, Picture};

fn page(width: u32, height: u32, scroll: u32, tick: u32) -> Picture {
    let (w, h) = (width as usize, height as usize);
    let mut bgra = vec![255u8; w * h * 4];
    for (y, row) in bgra.chunks_exact_mut(w * 4).enumerate() {
        let line = (y + scroll as usize) / 18;
        let in_line = (y + scroll as usize) % 18;
        for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let hash = (x as u32 / 3)
                .wrapping_mul(2654435761)
                .wrapping_add((line as u32).wrapping_mul(40503))
                .wrapping_add((in_line as u32 / 2).wrapping_mul(977));
            let ink = in_line > 3 && in_line < 14 && (hash >> 13) & 3 == 0 && (x / 9) % 7 != 0;
            let v = if ink { 30 } else { 244 };
            *px = [v, v, v, 255];
        }
    }
    for y in 0..h / 4 {
        for x in 0..w / 4 {
            let at = (y * w + x) * 4;
            let v = ((x as u32 + tick * 5) ^ (y as u32 + tick * 3)) as u8;
            bgra[at..at + 4].copy_from_slice(&[v, v.wrapping_mul(3), 255 - v, 255]);
        }
    }
    Picture {
        width,
        height,
        bgra,
    }
}

struct Step(&'static str, Vec<Duration>);

impl Step {
    fn time<T>(&mut self, f: impl FnOnce() -> T) -> T {
        let at = Instant::now();
        let out = f();
        self.1.push(at.elapsed());
        out
    }
    fn say(&mut self) {
        self.1.sort();
        let n = self.1.len().max(1);
        let mean = self.1.iter().sum::<Duration>().as_secs_f64() * 1000.0 / n as f64;
        let at = |q: usize| {
            self.1
                .get((n * q / 100).min(n - 1))
                .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
        };
        println!(
            "{:<10} mean {:6.2} ms  median {:6.2}  p95 {:6.2}  max {:6.2}  ({} times)",
            self.0,
            mean,
            at(50),
            at(95),
            at(100),
            self.1.len()
        );
    }
}

/// OpenH264 alone, on `threads` of its own (0: on the caller's).
fn openh264(frames: &[Vec<u8>], threads: u32) -> Step {
    let config = DecoderConfig::new();
    // SAFETY: only measured here, on this client's own stream.
    let config = unsafe { config.num_threads(threads) };
    let mut raw =
        H264Decoder::with_api_config(OpenH264API::from_source(), config).expect("decoder");
    let mut step = Step(if threads == 0 { "openh264" } else { "threaded" }, vec![]);
    let mut pictures = 0;
    for frame in frames {
        if step
            .time(|| raw.decode(frame).map(|p| p.map(|p| p.dimensions())))
            .ok()
            .flatten()
            .is_some()
        {
            pictures += 1;
        }
    }
    if threads != 0 {
        println!(
            "{threads} threads gave {pictures} pictures of {}",
            frames.len()
        );
    }
    step
}

fn main() {
    let args: Vec<u32> = std::env::args()
        .skip(1)
        .filter_map(|a| a.parse().ok())
        .collect();
    let (width, height, fps) = (
        args.first().copied().unwrap_or(1920),
        args.get(1).copied().unwrap_or(1080),
        args.get(2).copied().unwrap_or(30),
    );
    let mut encoder =
        Encoder::with(width, height, fps as f32, 8_000_000, Content::Sharp).expect("encoder");
    // Ten seconds: a picture in every five the same as the one before, or
    // with `still`, the same picture for a second at a time.
    let still = std::env::args().any(|a| a == "still");
    let mut frames = Vec::new();
    for n in 0..fps * 10 {
        let tick = if still { n / fps } else { n - n / 5 };
        let picture = page(width, height, (tick / (fps / 2).max(1)) * 54, tick);
        let frame = encoder.encode(&picture, n == 0).expect("encode");
        if !frame.is_empty() {
            frames.push(frame);
        }
    }
    println!(
        "{width}x{height}, {} frames, {} kB in all",
        frames.len(),
        frames.iter().map(Vec::len).sum::<usize>() / 1000
    );

    openh264(&frames, 0).say();

    let mut decoder = Decoder::new().expect("decoder");
    let (mut decode, mut swap) = (Step("decode", vec![]), Step("swap", vec![]));
    for frame in &frames {
        if let Ok(Some(picture)) = decode.time(|| decoder.decode(frame)) {
            let mut rgba = picture.bgra;
            swap.time(|| {
                for px in rgba.as_chunks_mut::<4>().0 {
                    px.swap(0, 2);
                    px[3] = 255;
                }
            });
        }
    }
    decode.say();
    swap.say();

    let mut decoder = Decoder::new().expect("decoder");
    let (mut into, mut same) = (Step("into", vec![]), 0);
    let mut buffer = Vec::new();
    let (mut same_largest, mut changed_smallest) = (0, usize::MAX);
    for frame in &frames {
        match into.time(|| decoder.decode_into(frame, Order::Rgba, &mut buffer)) {
            Ok(Decoded::Unchanged) => {
                same += 1;
                same_largest = same_largest.max(frame.len());
            }
            Ok(Decoded::Picture { .. }) => changed_smallest = changed_smallest.min(frame.len()),
            Ok(_) => {}
            Err(why) => panic!("{why}"),
        }
    }
    into.say();
    println!(
        "{same} pictures the same as the one before, of at most {same_largest} bytes; \
         the smallest that changed had {changed_smallest}"
    );

    let mut decoder = Decoder::new().expect("decoder");
    let mut unseen = Step("unseen", vec![]);
    for frame in &frames {
        unseen
            .time(|| decoder.decode_unseen(frame))
            .expect("decode");
    }
    unseen.say();

    // The conversion alone, on planes of the size: into a new buffer blue
    // first, as before, and into one used again, red first.
    let (w, h) = (width as usize, height as usize);
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let (y, u, v) = (
        vec![90u8; w * h],
        vec![100u8; cw * ch],
        vec![160u8; cw * ch],
    );
    let colour = schatter_video::Colour::default();
    let (mut fresh, mut reused) = (Step("new BGRA", vec![]), Step("used RGBA", vec![]));
    let mut buffer = Vec::new();
    for _ in 0..100 {
        let picture = fresh.time(|| {
            schatter_video::i420_to_bgra_as(&y, &u, &v, (w, cw, cw), width, height, colour)
        });
        drop(picture);
        reused
            .time(|| {
                schatter_video::i420_to_pixels_into(
                    &y,
                    &u,
                    &v,
                    (w, cw, cw),
                    width,
                    height,
                    colour,
                    Order::Rgba,
                    &mut buffer,
                )
            })
            .expect("convert");
    }
    fresh.say();
    reused.say();

    if let Some(&threads) = args.get(3) {
        openh264(&frames, threads).say();
    }
}
