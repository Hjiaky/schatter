//! What each step of a screen share costs on this machine, one line per
//! step: `cargo run --release -p schatter-video --example measure -- 1920 1080 60`
//! (width, height, pictures a second, then bits a second and `motion` for
//! games and video, if wanted). "encode" and "decode" are whole steps, each
//! with its conversion of colours; "to I420" is the encoder's alone. With an
//! X11 display, a look at the screen is timed first.
//!
//! The pictures are made up: a page of "text" (small dark marks on a light
//! ground) that scrolls now and then, with a part that changes in every
//! picture, as a screen with a video in a corner does.

use std::time::{Duration, Instant};

use schatter_video::{Content, Decoder, Encoder, Picture};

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
    // A quarter of the width, a quarter of the height: moving colour.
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
            "{:<10} mean {:6.2} ms  median {:6.2}  p95 {:6.2}  max {:6.2}",
            self.0,
            mean,
            at(50),
            at(95),
            at(100)
        );
    }
}

/// How long a look at the X11 screen takes, where there is one.
#[cfg(target_os = "linux")]
fn grabs() {
    let Ok(mut capturer) = schatter_video::capture::Capturer::new() else {
        return;
    };
    let mut grab = Step("grab", vec![]);
    for _ in 0..60 {
        let _ = grab.time(|| capturer.grab());
    }
    let (w, h) = capturer.size();
    println!(
        "the X11 screen, {w}x{h}{}",
        if capturer.shared() {
            ", shared memory"
        } else {
            ""
        }
    );
    grab.say();
}

fn main() {
    #[cfg(target_os = "linux")]
    grabs();
    let args: Vec<u32> = std::env::args()
        .skip(1)
        .filter_map(|a| a.parse().ok())
        .collect();
    let (width, height, fps) = (
        args.first().copied().unwrap_or(1920),
        args.get(1).copied().unwrap_or(1080),
        args.get(2).copied().unwrap_or(30),
    );
    let bitrate = args.get(3).copied().unwrap_or(8_000_000);
    let frames = fps * 5;
    let content = if std::env::args().any(|a| a == "motion") {
        Content::Motion
    } else {
        Content::Sharp
    };
    let mut encoder = Encoder::with(width, height, fps as f32, bitrate, content).expect("encoder");
    let mut convert = Step("to I420", vec![]);
    let mut planes = Vec::new();
    let mut decoder = Decoder::new().expect("decoder");
    let (mut encode, mut decode) = (Step("encode", vec![]), Step("decode", vec![]));
    let (mut bytes, mut skipped, mut largest) = (0usize, 0u32, 0usize);
    for n in 0..frames {
        // A scroll of 54 lines every half second; the corner always moves.
        let picture = page(width, height, (n / (fps / 2).max(1)) * 54, n);
        convert
            .time(|| schatter_video::bgra_to_i420_into(&picture.bgra, width, height, &mut planes))
            .expect("convert");
        let frame = encode
            .time(|| encoder.encode(&picture, false))
            .expect("encode");
        if frame.is_empty() {
            skipped += 1;
            continue;
        }
        bytes += frame.len();
        largest = largest.max(frame.len());
        let _ = decode.time(|| decoder.decode(&frame));
    }
    println!(
        "{width}x{height} at {fps}/s, {} kbit/s asked, {content:?}",
        bitrate / 1000
    );
    convert.say();
    encode.say();
    decode.say();
    println!(
        "sent {} kbit/s, largest picture {} kB, {skipped} of {frames} skipped",
        bytes * 8 / 5 / 1000,
        largest / 1000
    );
}
