//! Whether a share keeps its pace on this machine: pictures of a moving
//! 2560x1440 screen brought to size and encoded in real time, as a share
//! does it, on the processor and on the graphics card.
//!
//! `cargo run --release -p schatter-video --example steady -- [seconds]
//! [cpu|card] [height] [pictures a second] [Mbit/s]`; without the last four, both
//! encoders at 720p30 and 1080p60 and 16 Mbit/s. A picture is late when it took longer than the
//! time until the next. The rate changes in the middle and a whole picture
//! is asked for every five seconds, as viewers and the network do.

use std::time::{Duration, Instant};

use schatter_video::{
    Content, Decoder, I420, Picture, encode_or_fall_back, encoder, is_keyframe, threads_for,
    to_i420,
};

/// A scene that pans, with grain: a game, to an encoder.
fn scene(tick: usize) -> Picture {
    let (w, h) = (2560usize, 1440usize);
    let mut bgra = vec![255u8; w * h * 4];
    for (i, px) in bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (i % w + tick * 12, i / w + tick * 4);
        let block = ((x / 40) as u32)
            .wrapping_mul(2654435761)
            .wrapping_add(((y / 40) as u32).wrapping_mul(40503));
        let grain = ((x as u32).wrapping_mul(7919) ^ (y as u32).wrapping_mul(104729)) >> 3 & 15;
        let v = (block >> 24) as u8 / 2 + grain as u8 + ((x + y) / 16 % 64) as u8;
        *px = [v, v.wrapping_add(20), 220 - v, 255];
    }
    Picture {
        width: w as u32,
        height: h as u32,
        bgra,
    }
}

fn run(scenes: &[Picture], card: bool, height: u32, fps: u32, mbit: u32, seconds: u32) {
    let (w, h) = (height * 16 / 9, height);
    let mut enc = encoder(w, h, fps as f32, mbit * 1_000_000, card, Content::Motion).unwrap();
    let asked = enc.name();
    let mut decoder = Decoder::new().unwrap();
    let mut picture = I420::default();
    let slot = Duration::from_micros(1_000_000 / u64::from(fps));
    let (mut took, mut late, mut empty, mut broken, mut whole) = (Vec::new(), 0, 0, 0, 0);
    let (mut largest, mut a_second, mut per_second) = (0, 0usize, Vec::new());
    let mut due = Instant::now();
    for n in 0..seconds * fps {
        if n == seconds * fps / 2 {
            enc.set_bitrate(mbit * 500_000).unwrap();
        }
        let began = Instant::now();
        // There and back: a jump at the end would be a cut in the film.
        let turn = 2 * (scenes.len() - 1);
        let at = n as usize % turn;
        let seen = &scenes[at.min(turn - at)];
        to_i420(seen, w, h, threads_for(2560, 1440), &mut picture).unwrap();
        let key = n % (fps * 5) == 0;
        let frame = encode_or_fall_back(&mut enc, &picture, key, Content::Motion).unwrap();
        let t = began.elapsed();
        late += u32::from(t > slot);
        took.push(t);
        // Not counted: the viewer's part.
        if frame.is_empty() {
            empty += 1;
        } else {
            whole += u32::from(is_keyframe(&frame));
            broken += u32::from(!matches!(decoder.decode(&frame), Ok(Some(_))));
        }
        largest = largest.max(frame.len());
        a_second += frame.len();
        if (n + 1) % fps == 0 {
            per_second.push(a_second as f64 * 8.0 / 1e6);
            a_second = 0;
        }
        due = (due + slot).max(Instant::now());
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
    }
    took.sort();
    let at = |p: usize| took[(took.len() - 1) * p / 1000].as_secs_f64() * 1000.0;
    let half = per_second.len() / 2;
    let most = |s: &[f64]| s.iter().copied().fold(0.0, f64::max);
    println!(
        "{height}p{fps} {asked}->{}: median {:.1}, 95% {:.1}, 99% {:.1}, longest {:.1} ms of {:.1}; late {late}, left out {empty}, broken {broken} of {}; whole {whole}; Mbit/s at most {:.1} of {mbit}, then {:.1} of {:.1}; largest {} KB",
        enc.name(),
        at(500),
        at(950),
        at(990),
        at(1000),
        slot.as_secs_f64() * 1000.0,
        took.len(),
        most(&per_second[..half]),
        most(&per_second[half + 1..]),
        f64::from(mbit) / 2.0,
        largest / 1000
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |i: usize, or: u32| args.get(i).and_then(|a| a.parse().ok()).unwrap_or(or);
    let seconds = number(0, 12).max(4);
    let scenes: Vec<_> = (0..16).map(scene).collect();
    if let Some(on) = args.get(1) {
        run(
            &scenes,
            on == "card",
            number(2, 720),
            number(3, 30),
            number(4, 16),
            seconds,
        );
        return;
    }
    for (height, fps) in [(720, 30), (1080, 60)] {
        for card in [false, true] {
            run(&scenes, card, height, fps, 16, seconds);
        }
    }
}
