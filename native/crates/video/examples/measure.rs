//! What each step of a screen share costs on this machine, one line per
//! step: `cargo run --release -p schatter-video --example measure -- 1920 1080 60`
//! (width, height, pictures a second, then bits a second and `motion` for
//! games and video, if wanted). "encode" and "decode" are whole steps, each
//! with its conversion of colours; "to I420" is a share's alone (`to_i420`). With an
//! X11 display, a look at the screen is timed first.
//!
//! The pictures are made up: a page of "text" (small dark marks on a light
//! ground) that scrolls now and then, with a part that changes in every
//! picture, as a screen with a video in a corner does.
//!
//! With `scenes` it then encodes each of six made-up screens for five
//! seconds (or only those named) and prints, per scene, the time a picture
//! took to encode (mean and 95th percentile), the processor time it took on
//! all of the encoder's threads (on Linux), the bits sent and how close what
//! the decoder shows is to what went in (PSNR of the colours, in dB; higher
//! is closer):
//!
//! - `typing`: a page of text on which one more letter appears per picture;
//! - `scroll`: a page of text scrolled by 6 rows every picture;
//! - `lines`: a page of text scrolled by a line every picture, as a
//!   terminal does that prints;
//! - `pagedown`: a page of text that jumps by three lines every half second
//!   and stands still in between, as an editor does under the mouse wheel;
//! - `jump`: the picture above (`pagedown` with a moving corner);
//! - `video`: the whole picture moving, as a game or a film does.
//!
//! The PSNR is that of the pictures sent; a picture the encoder skipped is
//! counted under "skipped", not in it. Timings vary by some 10% from run to
//! run on a machine that is doing other things; compare runs made one after
//! the other, more than once.

use std::time::{Duration, Instant};

use schatter_video::{Content, Decoder, Encoder, I420, Picture, is_keyframe, threads_for, to_i420};

/// Ink of the made-up text: whether the pixel at (x, row of the page) is a
/// dark mark. Lines of 18 rows, marks of 3 columns in words of 9.
fn ink(x: usize, row: usize) -> bool {
    let line = row / 18;
    let in_line = row % 18;
    let hash = (x as u32 / 3)
        .wrapping_mul(2654435761)
        .wrapping_add((line as u32).wrapping_mul(40503))
        .wrapping_add((in_line as u32 / 2).wrapping_mul(977));
    in_line > 3 && in_line < 14 && (hash >> 13) & 3 == 0 && !(x / 9).is_multiple_of(7)
}

fn page(width: u32, height: u32, scroll: u32, tick: u32) -> Picture {
    let mut picture = text(width, height, scroll);
    let (w, h) = (width as usize, height as usize);
    // A quarter of the width, a quarter of the height: moving colour.
    for y in 0..h / 4 {
        for x in 0..w / 4 {
            let at = (y * w + x) * 4;
            let v = ((x as u32 + tick * 5) ^ (y as u32 + tick * 3)) as u8;
            picture.bgra[at..at + 4].copy_from_slice(&[v, v.wrapping_mul(3), 255 - v, 255]);
        }
    }
    picture
}

/// A page of text, scrolled down by `scroll` rows.
fn text(width: u32, height: u32, scroll: u32) -> Picture {
    let (w, h) = (width as usize, height as usize);
    let mut bgra = vec![255u8; w * h * 4];
    for (y, row) in bgra.chunks_exact_mut(w * 4).enumerate() {
        for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let v = if ink(x, y + scroll as usize) { 30 } else { 244 };
            *px = [v, v, v, 255];
        }
    }
    Picture {
        width,
        height,
        bgra,
    }
}

/// A page of text being typed: the lower half is empty but for the
/// letters typed so far, one more a picture.
fn typing(width: u32, height: u32, tick: u32) -> Picture {
    let mut picture = text(width, height, 0);
    let (w, h) = (width as usize, height as usize);
    let (top, typed) = (h / 2 / 18 * 18, tick as usize * 9);
    for y in top..h {
        let line = (y - top) / 18;
        for x in 0..w {
            let at = line * w + x;
            let v = if at < typed && ink(x, y) { 30 } else { 244 };
            picture.bgra[(y * w + x) * 4..][..4].copy_from_slice(&[v, v, v, 255]);
        }
    }
    picture
}

/// The whole picture moving, as in a game or a film: the camera pans over
/// a landscape of soft shapes and fine grain, a ball crosses it the other
/// way, and the light changes slowly.
fn video(width: u32, height: u32, tick: u32) -> Picture {
    let (w, h) = (width as usize, height as usize);
    let mut bgra = vec![255u8; w * h * 4];
    let t = tick as f32;
    let light = 1.0 + 0.15 * (t * 0.04).sin();
    let (bx, by) = (
        w as f32 * (0.9 - (t * 0.006) % 0.8),
        h as f32 * (0.5 + 0.3 * (t * 0.05).sin()),
    );
    let r = h as f32 / 8.0;
    for (y, row) in bgra.chunks_exact_mut(w * 4).enumerate() {
        for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            // Where on the landscape this pixel is: the camera moves right
            // by 3 pixels a picture and down by 1.
            let (wx, wy) = (x as f32 + t * 3.0, y as f32 + t);
            let grain =
                ((wx as u32).wrapping_mul(2654435761) ^ (wy as u32).wrapping_mul(40503)) >> 29;
            let soft = |phase: f32| {
                ((wx * 0.004 + phase).sin() * 60.0 + (wy * 0.007 - phase).cos() * 40.0 + 128.0)
                    * light
                    + grain as f32
            };
            let (dx, dy) = (x as f32 - bx, y as f32 - by);
            let colour = if dx * dx + dy * dy < r * r {
                let stripe = ((dx + dy) / 12.0).floor() as i32 & 1;
                [40.0, 60.0 + stripe as f32 * 120.0, 220.0]
            } else {
                [soft(0.0), soft(1.7), soft(3.1)]
            };
            let [b, g, r] = colour.map(|c| c.clamp(0.0, 255.0) as u8);
            *px = [b, g, r, 255];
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
    let mut sum = 0u64;
    for (p, q) in a
        .bgra
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.bgra.as_chunks::<4>().0.iter())
    {
        for c in 0..3 {
            let d = p[c] as i64 - q[c] as i64;
            sum += (d * d) as u64;
        }
    }
    let mse = sum as f64 / (a.bgra.len() as f64 * 0.75);
    if mse == 0.0 {
        return 99.0;
    }
    10.0 * (255.0f64 * 255.0 / mse).log10()
}

/// The processor time this process has used so far, on all its threads:
/// what an encoder costs the machine, beside how long it takes.
#[cfg(target_os = "linux")]
fn cpu() -> Option<Duration> {
    let mut at = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: the call writes the clock into `at` and nothing else.
    let done = unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &raw mut at) };
    (done == 0).then(|| Duration::new(at.tv_sec as u64, at.tv_nsec as u32))
}

#[cfg(not(target_os = "linux"))]
fn cpu() -> Option<Duration> {
    None
}

/// A scene by name, and how its picture number `n` looks.
type Scene<'a> = (&'static str, Box<dyn Fn(u32) -> Picture + 'a>);

struct Step(&'static str, Vec<Duration>);

impl Step {
    fn time<T>(&mut self, f: impl FnOnce() -> T) -> T {
        let at = Instant::now();
        let out = f();
        self.1.push(at.elapsed());
        out
    }
    /// Mean, median, 95th percentile and most, in milliseconds.
    fn stats(&mut self) -> [f64; 4] {
        self.1.sort();
        let n = self.1.len().max(1);
        let mean = self.1.iter().sum::<Duration>().as_secs_f64() * 1000.0 / n as f64;
        let at = |q: usize| {
            self.1
                .get((n * q / 100).min(n - 1))
                .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
        };
        [mean, at(50), at(95), at(100)]
    }
    fn say(&mut self) {
        let [mean, median, p95, max] = self.stats();
        println!(
            "{:<10} mean {mean:6.2} ms  median {median:6.2}  p95 {p95:6.2}  max {max:6.2}",
            self.0,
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
    println!("the X11 screen, {w}x{h}");
    grab.say();
}

/// Five seconds of one scene: encode time, bits a second, PSNR of what
/// was sent (mean and least) and pictures skipped.
fn scene(
    name: &str,
    make: impl Fn(u32) -> Picture,
    (width, height, fps, bitrate): (u32, u32, u32, u32),
    content: Content,
) {
    let mut encoder = Encoder::with(width, height, fps as f32, bitrate, content).expect("encoder");
    let mut decoder = Decoder::new().expect("decoder");
    let mut encode = Step("encode", vec![]);
    let mut busy = Duration::ZERO;
    let (frames, mut bytes, mut skipped) = (fps * 5, 0usize, 0u32);
    let mut keyframes = 0u32;
    let mut quality = Vec::new();
    for n in 0..frames {
        let picture = make(n);
        let before = cpu();
        let frame = encode
            .time(|| encoder.encode(&picture, false))
            .expect("encode");
        if let (Some(before), Some(after)) = (before, cpu()) {
            busy += after.saturating_sub(before);
        }
        if frame.is_empty() {
            skipped += 1;
            continue;
        }
        bytes += frame.len();
        keyframes += u32::from(is_keyframe(&frame));
        if let Ok(Some(shown)) = decoder.decode(&frame) {
            quality.push(psnr(&picture, &shown));
        }
    }
    let [mean, _, p95, _] = encode.stats();
    let db = quality.iter().sum::<f64>() / quality.len().max(1) as f64;
    let least = quality.iter().copied().fold(f64::INFINITY, f64::min);
    let busy = busy.as_secs_f64() * 1000.0 / frames.max(1) as f64;
    println!(
        "{name:<8} encode mean {mean:6.2} ms  p95 {p95:6.2}  cpu {busy:6.2} ms  {:6} kbit/s  PSNR {db:5.2} dB, least {least:5.2}  {skipped:3} of {frames} skipped, {keyframes} keyframes",
        bytes * 8 / 5 / 1000,
    );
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
    let mut planes = I420::default();
    let threads = threads_for(width, height);
    let mut decoder = Decoder::new().expect("decoder");
    let mut shower = Decoder::new().expect("decoder");
    let mut shown_at = Vec::new();
    let (mut encode, mut decode) = (Step("encode", vec![]), Step("decode", vec![]));
    let (mut bytes, mut skipped, mut largest) = (0usize, 0u32, 0usize);
    let mut quality = Vec::new();
    for n in 0..frames {
        // A scroll of 54 lines every half second; the corner always moves.
        let picture = page(width, height, (n / (fps / 2).max(1)) * 54, n);
        convert
            .time(|| to_i420(&picture, width, height, threads, &mut planes))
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
        // As a window takes it: into a buffer used again.
        let _ = decode
            .time(|| shower.decode_with(&frame, |yuv| yuv.to_rgba(width, height, &mut shown_at)));
        if let Ok(Some(shown)) = decoder.decode(&frame) {
            quality.push(psnr(&picture, &shown));
        }
    }
    println!(
        "{width}x{height} at {fps}/s, {} kbit/s asked, {content:?}",
        bitrate / 1000
    );
    convert.say();
    encode.say();
    decode.say();
    println!(
        "sent {} kbit/s, largest picture {} kB, {skipped} of {frames} skipped, PSNR {:.2} dB",
        bytes * 8 / 5 / 1000,
        largest / 1000,
        quality.iter().sum::<f64>() / quality.len().max(1) as f64,
    );
    // `scenes` runs them all; a scene's name runs that one.
    let words: Vec<String> = std::env::args().skip(1).collect();
    let jump = |n: u32| (n / (fps / 2).max(1)) * 54;
    let scenes: [Scene; 6] = [
        ("typing", Box::new(|n| typing(width, height, n))),
        ("scroll", Box::new(|n| text(width, height, n * 6))),
        ("lines", Box::new(|n| text(width, height, n * 18))),
        ("pagedown", Box::new(|n| text(width, height, jump(n)))),
        ("jump", Box::new(|n| page(width, height, jump(n), n))),
        ("video", Box::new(|n| video(width, height, n))),
    ];
    for (name, make) in scenes {
        if words.iter().any(|w| w == name || w == "scenes") {
            scene(name, make, (width, height, fps, bitrate), content);
        }
    }
}
