//! What making a captured screen smaller costs on this machine, one line per
//! pair of sizes: `cargo run --release -p schatter-video --example scale`
//! (and a number of rounds, if wanted; 60 by default). Each line gives the
//! fastest call to `to_i420` (which makes it smaller and turns its colours
//! into the encoder's in one pass, on as many threads as a share does), the
//! median and the slowest tenth, and a hash of what came
//! out, so that two versions can be held to giving the same pictures.
//!
//! The picture is made up: a page of "text" with a corner of moving colour,
//! as `measure` draws it, and a little noise so that no two pixels are
//! alike by chance. The time does not depend on what the pixels are.

use std::time::{Duration, Instant};

use schatter_video::{I420, Picture, threads_for, to_i420};

fn page(width: u32, height: u32) -> Picture {
    let (w, h) = (width as usize, height as usize);
    let mut bgra = vec![255u8; w * h * 4];
    let mut seed = 0x9e37_79b9_u32;
    for (y, row) in bgra.chunks_exact_mut(w * 4).enumerate() {
        let (line, in_line) = (y / 18, y % 18);
        for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let hash = (x as u32 / 3)
                .wrapping_mul(2654435761)
                .wrapping_add((line as u32).wrapping_mul(40503));
            let ink = in_line > 3 && in_line < 14 && (hash >> 13) & 3 == 0;
            let v = if ink { 30 } else { 240 } + (seed & 7) as u8;
            *px = if x < w / 4 && y < h / 4 {
                let c = (x ^ y) as u8;
                [c, c.wrapping_mul(3), 255 - c, 255]
            } else {
                [v, v, v, 255]
            };
        }
    }
    Picture {
        width,
        height,
        bgra,
    }
}

/// FNV-1a: enough to tell two outputs apart.
fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
    })
}

fn main() {
    let rounds: usize = std::env::args()
        .nth(1)
        .and_then(|n| n.parse().ok())
        .unwrap_or(60);
    let pairs = [
        ((3840, 2160), (1920, 1080)),
        ((2560, 1440), (1920, 1080)),
        ((3440, 1440), (1920, 1080)),
        ((1920, 1200), (1920, 1080)),
        ((1366, 768), (1280, 720)),
        ((3840, 2160), (1280, 720)),
        ((3840, 2160), (640, 360)),
    ];
    for ((w, h), (mw, mh)) in pairs {
        let source = page(w, h);
        let mut times: Vec<Duration> = Vec::with_capacity(rounds);
        let threads = threads_for(w, h);
        let mut out = I420::default();
        for _ in 0..rounds {
            let at = Instant::now();
            to_i420(&source, mw, mh, threads, &mut out).expect("a picture");
            times.push(at.elapsed());
        }
        times.sort();
        let mut floor = Duration::MAX;
        for _ in 0..rounds.min(20) {
            let at = Instant::now();
            let sum = source
                .bgra
                .as_chunks::<64>()
                .0
                .iter()
                .fold([0u8; 64], |mut a, c| {
                    for (a, &c) in a.iter_mut().zip(c) {
                        *a ^= c;
                    }
                    a
                });
            std::hint::black_box(sum);
            floor = floor.min(at.elapsed());
        }
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        println!(
            "{w}x{h} -> {}x{}: fastest {:.2} ms, median {:.2} ms, 90% {:.2} ms, \
             (reading {:.2} ms), hash {:016x}",
            out.width,
            out.height,
            ms(times[0]),
            ms(times[times.len() / 2]),
            ms(times[times.len() * 9 / 10]),
            ms(floor),
            hash(&out.data),
        );
    }
}
