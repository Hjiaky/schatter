//! What this machine does for a shared screen, said in a few lines to
//! copy: how the screen is read and how long a look takes, whether a
//! graphics card encodes and how long a picture takes there and on the
//! processor, and whether this client's decoder shows what came out.
//!
//! `cargo run --release -p schatter-video --example probe`; the Windows job
//! of `native.yml` builds it as `schatter-probe.exe`, to run on a machine
//! with a graphics card. It sends nothing anywhere.

use std::time::Instant;

use schatter_video::{
    Content, Decoder, Encoder, I420, Picture, bgra_to_i420, encode_or_fall_back, is_keyframe,
    untried_hardware_encoder,
};

fn page(width: u32, height: u32, tick: u32) -> Picture {
    let (w, h) = (width as usize, height as usize);
    let mut bgra = vec![255u8; w * h * 4];
    for (i, px) in bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (i % w, i / w + (tick as usize / 15) * 54);
        let hash = (x as u32 / 3)
            .wrapping_mul(2654435761)
            .wrapping_add((y as u32 / 18).wrapping_mul(40503));
        let v = if y % 18 > 3 && y % 18 < 14 && (hash >> 13) & 3 == 0 {
            30
        } else {
            244
        };
        *px = [v, v, v, 255];
        if x < w / 4 && i / w < h / 4 {
            let v = ((x as u32 + tick * 5) ^ ((i / w) as u32 + tick * 3)) as u8;
            *px = [v, v.wrapping_mul(3), 255 - v, 255];
        }
    }
    Picture {
        width,
        height,
        bgra,
    }
}

/// Runs 120 pictures through `encode` and this client's decoder.
fn stream(name: &str, mut encode: impl FnMut(&Picture, bool) -> Result<Vec<u8>, String>) {
    let mut decoder = Decoder::new().expect("decoder");
    let (mut frames, mut keyframes, mut bytes, mut shown, mut spent) = (0, 0, 0usize, 0, 0.0f64);
    let mut profile = String::new();
    for tick in 0..120 {
        let picture = page(1920, 1080, tick);
        let at = Instant::now();
        let frame = match encode(&picture, tick == 80) {
            Ok(frame) => frame,
            Err(why) => return println!("{name}: FAILED at picture {tick}: {why}"),
        };
        spent += at.elapsed().as_secs_f64() * 1000.0;
        if frame.is_empty() {
            continue;
        }
        frames += 1;
        bytes += frame.len();
        if is_keyframe(&frame) {
            keyframes += 1;
            // The three bytes after the SPS's first: profile, flags, level.
            if let Some(at) = frame
                .windows(4)
                .position(|w| w[..3] == [0, 0, 1] && w[3] & 0x1f == 7)
                && let Some(sps) = frame.get(at + 4..at + 7)
            {
                profile = format!("{:02x}{:02x}{:02x}", sps[0], sps[1], sps[2]);
            }
        }
        match decoder.decode(&frame) {
            Ok(Some(_)) => shown += 1,
            Ok(None) => {}
            Err(why) => {
                return println!("{name}: this client's decoder REFUSED frame {frames}: {why}");
            }
        }
    }
    println!(
        "{name}: {frames} frames of 120, {keyframes} keyframes (2 expected), profile {profile}, \
         {shown} shown by the decoder, {} kbit/s, {:.1} ms a picture",
        bytes * 8 / 4 / 1000,
        spent / 120.0
    );
}

/// How the screen is read.
#[cfg(windows)]
fn way(capturer: &schatter_video::capture::Capturer) -> &'static str {
    capturer.way().map_or("nothing yet", |way| way.name())
}

#[cfg(not(windows))]
fn way(_: &schatter_video::capture::Capturer) -> &'static str {
    "X11"
}

/// Prints what the crate logs: which encoder a share is encoded on, and
/// why not the graphics card's.
struct Said;

impl log::Log for Said {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Info
    }
    fn log(&self, r: &log::Record) {
        println!("  log: {}", r.args());
    }
    fn flush(&self) {}
}

fn main() {
    log::set_logger(&Said).ok();
    log::set_max_level(log::LevelFilter::Info);
    println!(
        "schatter probe {}, {} cores",
        env!("CARGO_PKG_VERSION"),
        std::thread::available_parallelism().map_or(1, |n| n.get())
    );
    match schatter_video::capture::Capturer::new() {
        Ok(mut capturer) => {
            let at = Instant::now();
            let mut failed = None;
            for _ in 0..60 {
                if let Err(why) = capturer.grab() {
                    failed = Some(why);
                    break;
                }
            }
            let (w, h) = capturer.size();
            match failed {
                Some(why) => println!("screen: FAILED: {why}"),
                None => println!(
                    "screen: {w}x{h}, read by {}, {:.1} ms a look",
                    way(&capturer),
                    at.elapsed().as_secs_f64() * 1000.0 / 60.0
                ),
            }
        }
        Err(why) => println!("screen: cannot be read: {why}"),
    }
    // What the card's encoder hands back, without a trial first (its frames
    // are checked and decoded all the same).
    match untried_hardware_encoder(1920, 1080, 30.0, 6_000_000) {
        Ok(mut card) => {
            let name = format!("graphics card ({}), untried", card.name());
            stream(&name, |p, k| card.encode(p, k));
        }
        Err(why) => println!("graphics card: no encoder ({why})"),
    }
    // And as a share that asks for the card uses it: tried first, left for
    // the processor at the first thing wrong. The lines in between are what
    // the program's log would say of it.
    match schatter_video::encoder(1920, 1080, 30.0, 6_000_000, true, Content::Sharp) {
        Ok(mut shared) => {
            let on = |hardware| {
                if hardware {
                    "graphics card"
                } else {
                    "processor"
                }
            };
            let began = shared.hardware();
            stream("as a share encodes", |p, k| {
                let data = bgra_to_i420(&p.bgra, p.width, p.height)?;
                let frame = I420 {
                    width: p.width,
                    height: p.height,
                    data,
                };
                encode_or_fall_back(&mut shared, &frame, k, Content::Sharp)
            });
            println!(
                "a share: began on the {}, ended on the {}",
                on(began),
                on(shared.hardware())
            );
        }
        Err(why) => println!("a share: no encoder ({why})"),
    }
    for (name, content) in [
        ("processor, text", Content::Sharp),
        ("processor, video", Content::Motion),
    ] {
        match Encoder::with(1920, 1080, 30.0, 6_000_000, content) {
            Ok(mut software) => stream(name, |p, k| software.encode(p, k)),
            Err(why) => println!("{name}: no encoder ({why})"),
        }
    }
}
