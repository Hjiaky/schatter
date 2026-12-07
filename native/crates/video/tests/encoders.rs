//! What every encoder promises ([`schatter_video::Encode`]), held against
//! each of them: the software encoder always, the graphics card's when
//! there is one (`/dev/dri/renderD*` with a driver that encodes H.264),
//! and the code that drives the card against a stand-in for libva that
//! needs no card (`libva_stand_in.c`; it needs a C compiler and libva's
//! headers, and says so when they are not there).
//!
//! The stand-in proves that libva is called as its headers say and that
//! what comes back is read rightly. It proves nothing about a driver.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use schatter_video::{
    Decoder, Encode, Encoder, I420, MAX_FRAME_BYTES, Picture, bgra_to_i420, encode_or_fall_back,
    encoder, hardware_encoder, is_keyframe,
};

/// A screen of sorts: flat areas, sharp edges, and a block that moves.
fn screen(width: u32, height: u32, step: u32) -> Picture {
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
fn bars(width: u32, height: u32) -> Picture {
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
fn busy(step: u32) -> Picture {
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

fn psnr(a: &Picture, b: &Picture) -> f64 {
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

/// What one frame of a stream has to be, whoever made it.
fn is_a_frame_of_the_stream(frame: &[u8]) {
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

type Make<'a> = &'a dyn Fn(u32, u32, f32, u32) -> Box<dyn Encode + Send>;

/// The contract. `holds_rates`: whether the encoder is one that makes
/// its pictures smaller to hold a bit rate (the stand-in does not).
fn holds_the_contract(make: Make, holds_rates: bool) {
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
    {
        let mut encoder = make(64, 64, 15.0, 2_000_000);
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
            let frame = encoder.encode(&screen(64, 64, step), false).unwrap();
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
            width: 64,
            height: 64,
            data: vec![0; 10],
        };
        assert!(encoder.encode_i420(&wrong, false).is_err());
        let frame = encoder.encode(&screen(64, 64, 300), false).unwrap();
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

#[test]
fn the_software_encoder_holds_the_contract() {
    holds_the_contract(
        &|width, height, fps, bitrate| {
            let encoder = encoder(width, height, fps, bitrate, false).unwrap();
            assert!(!encoder.hardware());
            assert_eq!(encoder.name(), "OpenH264");
            encoder
        },
        true,
    );
}

/// On a machine with a graphics card that encodes; elsewhere it says that
/// it did not run.
#[test]
fn the_graphics_card_holds_the_contract() {
    if let Err(why) = hardware_encoder(640, 360, 15.0, 2_000_000) {
        println!(
            "SKIPPED: no encoder on a graphics card here ({why}); the contract was not held against one"
        );
        return;
    }
    holds_the_contract(
        &|width, height, fps, bitrate| {
            let encoder = hardware_encoder(width, height, fps, bitrate).unwrap();
            assert!(encoder.hardware());
            encoder
        },
        true,
    );
}

/// Asking for the card gives an encoder with or without one, and sizes
/// no encoder takes are refused either way.
#[test]
fn asking_for_the_card_always_gives_an_encoder() {
    let mut encoder = encoder(320, 240, 30.0, 1_000_000, true).unwrap();
    println!("asked for the card, got {}", encoder.name());
    let frame = encoder.encode(&screen(320, 240, 0), false).unwrap();
    is_a_frame_of_the_stream(&frame);
    assert!(is_keyframe(&frame));
    drop(encoder);
    for (width, height) in [
        (0, 0),
        (321, 240),
        (320, 241),
        (4098, 16),
        (3842, 2160),
        (2162, 2162),
    ] {
        for card in [false, true] {
            assert!(schatter_video::encoder(width, height, 30.0, 1_000_000, card).is_err());
        }
        assert!(hardware_encoder(width, height, 30.0, 1_000_000).is_err());
    }
    assert!(schatter_video::encoder(320, 240, f32::NAN, 1_000_000, true).is_err());
    assert!(hardware_encoder(320, 240, f32::NAN, 1_000_000).is_err());
}

/// An encoder that says it is the graphics card's and stops after some
/// pictures, as a driver may.
struct Flaky {
    inner: Encoder,
    left: u32,
    asked: Arc<AtomicU32>,
}

impl Encode for Flaky {
    fn size(&self) -> (u32, u32) {
        self.inner.size()
    }
    fn bitrate(&self) -> u32 {
        self.inner.bitrate()
    }
    fn fps(&self) -> f32 {
        self.inner.fps()
    }
    fn set_bitrate(&mut self, bitrate_bps: u32) -> Result<(), String> {
        self.inner.set_bitrate(bitrate_bps)
    }
    fn set_fps(&mut self, fps: f32) -> Result<(), String> {
        self.inner.set_fps(fps)
    }
    fn encode_i420(&mut self, frame: &I420, keyframe: bool) -> Result<Vec<u8>, String> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        if self.left == 0 {
            return Err("the driver went away".into());
        }
        self.left -= 1;
        self.inner.encode_i420(frame, keyframe)
    }
    fn hardware(&self) -> bool {
        true
    }
    fn name(&self) -> &'static str {
        "a card that stops"
    }
}

fn i420(picture: &Picture) -> I420 {
    I420 {
        width: picture.width,
        height: picture.height,
        data: bgra_to_i420(&picture.bgra, picture.width, picture.height).unwrap(),
    }
}

#[test]
fn a_card_that_stops_in_a_share_is_replaced_by_software() {
    let asked = Arc::new(AtomicU32::new(0));
    let mut encoder: Box<dyn Encode + Send> = Box::new(Flaky {
        inner: Encoder::new(320, 240, 30.0, 2_000_000).unwrap(),
        left: 5,
        asked: asked.clone(),
    });
    encoder.set_bitrate(700_000).unwrap();
    encoder.set_fps(20.0).unwrap();
    let mut decoder = Decoder::new().unwrap();
    for step in 0..12 {
        let picture = screen(320, 240, step);
        let frame = encode_or_fall_back(&mut encoder, &i420(&picture), false).unwrap();
        assert!(!frame.is_empty(), "picture {step}");
        // The picture the card failed at comes all the same, whole.
        assert_eq!(
            is_keyframe(&frame),
            step == 0 || step == 5,
            "picture {step}"
        );
        let decoded = decoder.decode(&frame).unwrap().unwrap();
        assert!(psnr(&picture, &decoded) > 28.0, "picture {step}");
        assert_eq!(encoder.hardware(), step < 5, "picture {step}");
    }
    // The card was asked for six pictures and never again; what took
    // its place has its size and rates.
    assert_eq!(asked.load(Ordering::SeqCst), 6);
    assert_eq!(encoder.name(), "OpenH264");
    assert_eq!(encoder.size(), (320, 240));
    assert_eq!((encoder.bitrate(), encoder.fps()), (700_000, 20.0));

    // What the software encoder refuses is an error as before, and it
    // stays the encoder.
    let wrong = i420(&screen(64, 64, 0));
    assert!(encode_or_fall_back(&mut encoder, &wrong, false).is_err());
    assert_eq!(encoder.name(), "OpenH264");
    let picture = screen(320, 240, 12);
    let frame = encode_or_fall_back(&mut encoder, &i420(&picture), false).unwrap();
    assert!(decoder.decode(&frame).unwrap().is_some());
}

/// The code that drives a graphics card, run against a stand-in for
/// libva. Each case is this test program started again with the stand-in
/// in the place of libva.
#[cfg(target_os = "linux")]
mod stand_in {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::OnceLock;

    /// The directory with the stand-in as `libva.so.2` and
    /// `libva-drm.so.2`, or `None` (and a line that says why) where it
    /// cannot be built.
    fn built() -> Option<&'static Path> {
        static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
        DIR.get_or_init(|| {
            let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("libva-stand-in");
            std::fs::create_dir_all(&dir).unwrap();
            let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/libva_stand_in.c");
            let library = dir.join("libva.so.2");
            let compiled = Command::new("cc")
                .args(["-shared", "-fPIC", "-Wall", "-Werror", "-o"])
                .arg(&library)
                .arg(&source)
                .output();
            let headers = Path::new("/usr/include/va/va_enc_h264.h").exists();
            match compiled {
                Ok(output) if output.status.success() => {
                    std::fs::copy(&library, dir.join("libva-drm.so.2")).unwrap();
                    Some(dir)
                }
                Ok(output) if headers => panic!(
                    "the stand-in for libva does not compile:\n{}",
                    String::from_utf8_lossy(&output.stderr)
                ),
                Ok(_) => {
                    println!("SKIPPED: libva's headers are not installed (libva-dev); the stand-in for libva was not built");
                    None
                }
                Err(e) => {
                    println!("SKIPPED: no C compiler ({e}); the stand-in for libva was not built");
                    None
                }
            }
        })
        .as_deref()
    }

    /// Runs `case` in a program of its own, with the stand-in behaving as
    /// `mode` says, and returns what the stand-in wrote down. `None`
    /// where there is no stand-in.
    fn run(case: &str, mode: &str) -> Option<String> {
        let dir = built()?;
        let log = dir.join(format!("{case}-{mode}.log"));
        let _ = std::fs::remove_file(&log);
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "stand_in::inside", "--nocapture"])
            .env("LD_LIBRARY_PATH", dir)
            .env("SCHATTER_RENDER_NODE", "/dev/null")
            .env("VA_STAND_IN", mode)
            .env("VA_STAND_IN_LOG", &log)
            .env("VA_STAND_IN_CASE", case)
            .output()
            .unwrap();
        let said = std::fs::read_to_string(&log).unwrap_or_default();
        assert!(
            output.status.success(),
            "{case} ({mode}) failed:\n{}\n{}\nthe stand-in:\n{said}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
        let out = String::from_utf8_lossy(&output.stdout);
        assert!(out.contains("1 passed"), "{case} did not run:\n{out}");
        // Nothing it was handed was wrong, and nothing was left behind.
        assert!(!said.contains("wrong:"), "{case} ({mode}):\n{said}");
        assert!(said.contains("ended after"), "{case} ({mode}):\n{said}");
        Some(said)
    }

    fn card(width: u32, height: u32, fps: f32, bitrate: u32) -> Box<dyn Encode + Send> {
        let encoder = hardware_encoder(width, height, fps, bitrate).unwrap();
        assert!(encoder.hardware());
        assert_eq!(encoder.name(), "VA-API");
        encoder
    }

    /// The cases, in the program started for one of them.
    #[test]
    #[ignore = "started by the tests beside it, with the stand-in for libva"]
    fn inside() {
        let Ok(case) = std::env::var("VA_STAND_IN_CASE") else {
            return;
        };
        match case.as_str() {
            "contract" => holds_the_contract(&card, false),
            "rates" => {
                let mut encoder = card(320, 240, 15.0, 2_000_000);
                for step in 0..12 {
                    if step == 5 {
                        encoder.set_bitrate(300_000).unwrap();
                        encoder.set_fps(30.0).unwrap();
                    }
                    if step == 8 {
                        // What it has already changes nothing.
                        encoder.set_bitrate(300_000).unwrap();
                    }
                    let frame = encoder.encode(&screen(320, 240, step), step == 10).unwrap();
                    assert_eq!(is_keyframe(&frame), step == 0 || step == 10);
                }
            }
            "stops" => {
                let mut encoder = card(320, 240, 15.0, 2_000_000);
                let mut decoder = Decoder::new().unwrap();
                for step in 0..8 {
                    let picture = screen(320, 240, step);
                    let frame = encode_or_fall_back(&mut encoder, &i420(&picture), false).unwrap();
                    assert_eq!(
                        is_keyframe(&frame),
                        step == 0 || step == 3,
                        "picture {step}"
                    );
                    assert_eq!(encoder.hardware(), step < 3, "picture {step}");
                    let decoded = decoder.decode(&frame).unwrap().unwrap();
                    assert!(psnr(&picture, &decoded) > 28.0, "picture {step}");
                }
                assert_eq!(encoder.name(), "OpenH264");
            }
            "refused" => {
                // What the driver hands back is not the stream: an error
                // that says what, and then software.
                let (width, height, word) = match std::env::var("VA_STAND_IN").unwrap().as_str() {
                    "huge" => (1920, 1080, "too large"),
                    "nosets" => (320, 240, "without its parameter sets"),
                    // Its own says 320×240, which this share is not.
                    "sets" => (640, 480, "its own parameter set"),
                    other => panic!("{other}"),
                };
                let mut encoder = card(width, height, 15.0, 2_000_000);
                let picture = i420(&screen(width, height, 0));
                let why = encoder.encode_i420(&picture, false).unwrap_err();
                assert!(why.contains(word), "{why}");
                let frame = encode_or_fall_back(&mut encoder, &picture, false).unwrap();
                assert!(!encoder.hardware());
                is_a_frame_of_the_stream(&frame);
            }
            "left-out" => {
                let mut encoder = card(320, 240, 15.0, 2_000_000);
                let mut decoder = Decoder::new().unwrap();
                for step in 0..6 {
                    let picture = screen(320, 240, step);
                    let frame = encoder.encode(&picture, false).unwrap();
                    // The third is left out, and the one after it whole.
                    assert_eq!(frame.is_empty(), step == 2, "picture {step}");
                    if frame.is_empty() {
                        continue;
                    }
                    assert_eq!(
                        is_keyframe(&frame),
                        step == 0 || step == 3,
                        "picture {step}"
                    );
                    // Nothing is lost on the way through the stand-in:
                    // what was put into the surface is what comes out.
                    let sent = i420(&picture);
                    let (y, u, v) = sent.planes();
                    let exact =
                        schatter_video::i420_to_bgra(y, u, v, (320, 160, 160), 320, 240).unwrap();
                    assert_eq!(decoder.decode(&frame).unwrap().unwrap(), exact);
                }
            }
            other => panic!("no case {other}"),
        }
    }

    #[test]
    fn the_contract_holds_through_libva() {
        // Surfaces handed out, and surfaces filled through an image.
        for mode in ["", "put", "filler"] {
            let Some(said) = run("contract", mode) else {
                return;
            };
            // The driver has `vaSyncBuffer`, with its end, and is not
            // waited for the old way.
            assert!(!said.contains("synced by surface"), "{said}");
        }
        // One that has none.
        let said = run("contract", "nosync").unwrap();
        assert!(said.contains("synced by surface"), "{said}");
    }

    #[test]
    fn rates_are_told_the_driver_when_they_change() {
        let Some(said) = run("rates", "") else {
            return;
        };
        let rates: Vec<&str> = said.lines().filter(|l| l.starts_with("rates")).collect();
        assert_eq!(
            rates,
            [
                "rates 2000000 bits at 1500/100 a second, picture 0",
                "rates 300000 bits at 3000/100 a second, picture 5",
                // With a keyframe they are said again.
                "rates 300000 bits at 3000/100 a second, picture 10",
            ]
        );
    }

    #[test]
    fn a_driver_that_stops_is_replaced_by_software() {
        let Some(said) = run("stops", "fail3") else {
            return;
        };
        assert!(said.contains("ended after 3 pictures"), "{said}");
    }

    #[test]
    fn what_a_driver_hands_back_is_not_trusted() {
        for mode in ["huge", "nosets", "sets"] {
            if run("refused", mode).is_none() {
                return;
            }
        }
    }

    #[test]
    fn a_picture_the_driver_leaves_out_is_followed_by_a_keyframe() {
        let _ = run("left-out", "skip2");
    }
}
