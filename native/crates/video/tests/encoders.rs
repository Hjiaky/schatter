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

mod contract;
use contract::*;

use schatter_video::{
    Content, Decoder, Encode, Encoder, I420, encode_or_fall_back, encoder, hardware_encoder,
    is_keyframe,
};

#[test]
fn the_software_encoder_holds_the_contract() {
    holds_the_contract(
        &|width, height, fps, bitrate| {
            let encoder = encoder(width, height, fps, bitrate, false, Content::Sharp).unwrap();
            assert!(!encoder.hardware());
            assert_eq!(encoder.name(), "OpenH264");
            encoder
        },
        true,
    );
}

/// Whether some picture may refer to this frame: the `nal_ref_idc` of its
/// slices, which are all the same.
fn referenced(frame: &[u8]) -> bool {
    let mut refs = Vec::new();
    let mut i = 0;
    while i + 3 < frame.len() {
        if frame[i..i + 3] == [0, 0, 1] {
            if matches!(frame[i + 3] & 0x1f, 1 | 5) {
                refs.push(frame[i + 3] >> 5 & 3 != 0);
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    assert!(!refs.is_empty() && refs.iter().all(|&r| r == refs[0]));
    refs[0]
}

/// Text goes out with every other picture one that no other refers to,
/// which spares the encoder half of its preparation for finding text that
/// moved; games and video do not. Either way it is one stream that
/// decodes: keyframes first and when asked for, a new bit rate without
/// one.
#[test]
fn text_alternates_with_pictures_nothing_refers_to() {
    for content in [Content::Sharp, Content::Motion] {
        let mut encoder = Encoder::with(1280, 720, 30.0, 3_000_000, content).unwrap();
        let mut decoder = Decoder::new().unwrap();
        let (mut sent, mut loose, mut due) = (0, 0, false);
        for step in 0..60 {
            if step == 20 {
                encoder.set_bitrate(1_500_000).unwrap();
            }
            let ask = step == 40;
            due |= ask;
            let picture = screen(1280, 720, step);
            let frame = encoder.encode(&picture, ask).unwrap();
            if frame.is_empty() {
                continue;
            }
            assert_eq!(is_keyframe(&frame), step == 0 || due, "{content:?} {step}");
            due = false;
            sent += 1;
            if !referenced(&frame) {
                loose += 1;
            }
            let shown = decoder
                .decode(&frame)
                .unwrap_or_else(|e| panic!("{content:?} step {step}: {e}"))
                .expect("a picture");
            let db = psnr(&picture, &shown);
            assert!(db > 30.0, "{content:?} step {step}: {db:.1} dB");
        }
        assert!(sent > 40, "{content:?}: {sent} sent");
        match content {
            Content::Sharp => assert!(loose * 2 + 3 >= sent, "{loose} of {sent}"),
            Content::Motion => assert_eq!(loose, 0),
        }
    }
}

/// A picture large enough to be cut into slices for several threads comes
/// out of the decoder as it went in, in both kinds of content, and the
/// stream is still one this client's own checks let through.
#[test]
fn a_picture_in_slices_survives_the_codec() {
    for content in [Content::Sharp, Content::Motion] {
        let mut encoder = Encoder::with(1920, 1080, 30.0, 6_000_000, content).unwrap();
        let mut decoder = Decoder::new().unwrap();
        for step in 0..6 {
            let picture = screen(1920, 1080, step);
            let frame = encoder.encode(&picture, false).unwrap();
            if frame.is_empty() {
                continue;
            }
            // As many as threads encode it, all slices of one picture.
            let slices = types(&frame).iter().filter(|&&k| k == 1 || k == 5).count();
            let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
            assert_eq!(slices, cores.min(4), "{content:?} step {step}");
            assert_eq!(is_keyframe(&frame), step == 0, "{content:?} step {step}");
            let shown = decoder
                .decode(&frame)
                .unwrap_or_else(|e| panic!("{content:?} step {step}: {e}"))
                .expect("a picture");
            assert_eq!((shown.width, shown.height), (1920, 1080));
            let db = psnr(&picture, &shown);
            assert!(db > 30.0, "{content:?} step {step}: {db:.1} dB");
        }
    }
}

/// The bit rate rises above the one an encoder was made with, as it has to
/// where a share began on a slow connection: without a keyframe, in both
/// kinds of content.
#[test]
fn the_bit_rate_rises_above_the_one_it_was_made_with() {
    for content in [Content::Sharp, Content::Motion] {
        let mut encoder = Encoder::with(640, 360, 30.0, 300_000, content).unwrap();
        let mut decoder = Decoder::new().unwrap();
        let mut run = |encoder: &mut Encoder, from: u32| {
            let mut bytes = 0;
            for step in from..from + 45 {
                let frame = encoder.encode(&busy(step), false).unwrap();
                if frame.is_empty() {
                    continue;
                }
                assert_eq!(is_keyframe(&frame), step == 0, "picture {step}");
                decoder.decode(&frame).unwrap().unwrap();
                if step >= from + 20 {
                    bytes += frame.len();
                }
            }
            bytes
        };
        let low = run(&mut encoder, 0);
        encoder.set_bitrate(3_000_000).unwrap();
        let high = run(&mut encoder, 45);
        assert!(
            low * 2 < high,
            "{low} bytes at 300 kbit/s, {high} at 3 Mbit/s"
        );
    }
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
    let mut encoder = encoder(320, 240, 30.0, 1_000_000, true, Content::Sharp).unwrap();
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
            assert!(
                schatter_video::encoder(width, height, 30.0, 1_000_000, card, Content::Sharp)
                    .is_err()
            );
        }
        assert!(hardware_encoder(width, height, 30.0, 1_000_000).is_err());
    }
    assert!(schatter_video::encoder(320, 240, f32::NAN, 1_000_000, true, Content::Sharp).is_err());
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
        let frame =
            encode_or_fall_back(&mut encoder, &i420(&picture), false, Content::Sharp).unwrap();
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
    assert!(encode_or_fall_back(&mut encoder, &wrong, false, Content::Sharp).is_err());
    assert_eq!(encoder.name(), "OpenH264");
    let picture = screen(320, 240, 12);
    let frame = encode_or_fall_back(&mut encoder, &i420(&picture), false, Content::Sharp).unwrap();
    assert!(decoder.decode(&frame).unwrap().is_some());
}

/// The code that drives Media Foundation's encoder (its events, the
/// thread it runs on, and the checks of what it gives back, which writes
/// its parameter sets again), run against a stand-in made of OpenH264
/// that behaves as an asynchronous hardware MFT. It proves nothing about
/// Windows or a driver: `windows_encoder.rs` holds a real one to this.
#[cfg(any(target_os = "linux", windows))]
mod media_foundation {
    use super::*;
    use schatter_video::stand_in;

    fn stand_in(script: &'static str) -> impl Fn(u32, u32, f32, u32) -> Box<dyn Encode + Send> {
        move |width, height, fps, bitrate| {
            let encoder = stand_in::media_foundation(width, height, fps, bitrate, script).unwrap();
            assert!(encoder.hardware());
            encoder
        }
    }

    #[test]
    fn the_contract_holds_through_the_pump() {
        holds_the_contract(&stand_in(""), false);
    }

    /// Another bit rate reaches the MFT with the next picture and takes
    /// hold without a keyframe. (Pictures that can be made with fewer bits:
    /// the stand-in leaves none out, as the contract's noise would need.)
    #[test]
    fn a_new_bit_rate_is_followed_through_the_pump() {
        for script in ["", "sync"] {
            let mut encoder = stand_in(script)(640, 360, 30.0, 6_000_000);
            let mut bytes = [0usize; 2];
            for step in 0..60 {
                if step == 30 {
                    encoder.set_bitrate(300_000).unwrap();
                }
                // Another picture altogether each time.
                let frame = encoder.encode(&screen(640, 360, step * 17), false).unwrap();
                assert_eq!(is_keyframe(&frame), step == 0, "{script} {step}");
                // The second half of each: the rate has taken hold.
                if step % 30 >= 15 {
                    bytes[step as usize / 30] += frame.len();
                }
            }
            println!("{script:?}: {bytes:?} bytes");
            assert!(bytes[1] * 2 < bytes[0], "{script:?}: {bytes:?}");
        }
    }

    /// It asks for the next picture before it gives back this one, writes
    /// its parameter sets once, and gives the pictures back with other
    /// times. (One that gives each back only after the next was handed in
    /// is followed too, see `mft.rs`; it would fail the comparison of
    /// each picture with what was made of it here, being one behind.)
    #[test]
    fn the_contract_holds_where_the_mft_is_slow_to_give_back() {
        holds_the_contract(&stand_in("need-first,sets-once,retime"), false);
    }

    #[test]
    fn the_contract_holds_for_a_synchronous_mft() {
        holds_the_contract(&stand_in("sync,change-first"), false);
    }

    #[test]
    fn sizes_and_rates_are_refused_as_everywhere() {
        for (width, height) in [(0, 0), (321, 240), (320, 241), (4098, 16), (3842, 2160)] {
            assert!(stand_in::media_foundation(width, height, 30.0, 1_000_000, "").is_err());
        }
        assert!(stand_in::media_foundation(320, 240, f32::NAN, 1_000_000, "").is_err());
    }

    /// A driver that fails, or that does not return, in the middle of a
    /// share: the share goes on in software at that picture.
    #[test]
    fn a_driver_that_fails_or_hangs_is_replaced_by_software() {
        for script in [
            "fail-after:4",
            "hang-after:4",
            "silent-after:4",
            "no-keyframes",
        ] {
            let mut encoder =
                stand_in::media_foundation(320, 240, 30.0, 1_000_000, script).unwrap();
            let mut decoder = Decoder::new().unwrap();
            let mut fell_back = None;
            for step in 0..10 {
                let picture = screen(320, 240, step);
                let ask = script == "no-keyframes" && step >= 2;
                let frame = encode_or_fall_back(&mut encoder, &i420(&picture), ask, Content::Sharp)
                    .unwrap();
                if !encoder.hardware() && fell_back.is_none() {
                    fell_back = Some(step);
                    assert!(
                        is_keyframe(&frame),
                        "{script}: the first in software is whole"
                    );
                }
                if !frame.is_empty() {
                    assert!(
                        decoder.decode(&frame).unwrap().is_some(),
                        "{script}: {step}"
                    );
                }
            }
            assert!(fell_back.is_some(), "{script}: the card was kept");
            assert_eq!(encoder.name(), "OpenH264");
        }
    }
}

/// The code that drives a graphics card, run against a stand-in for
/// libva. Each case is this test program started again with the stand-in
/// in the place of libva.
#[cfg(target_os = "linux")]
mod stand_in {
    use super::*;
    use schatter_video::untried_hardware_encoder;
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

    /// Encoders asked for in this program.
    static MADE: AtomicU32 = AtomicU32::new(0);

    /// Waits until every encoder made so far was let go of: that happens
    /// on its own thread, and the stand-in, unlike a driver, has room for
    /// one at a time.
    fn all_let_go() {
        let log = std::env::var("VA_STAND_IN_LOG").unwrap();
        let ended = || {
            let said = std::fs::read_to_string(&log).unwrap_or_default();
            said.matches("ended after").count()
        };
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while ended() < MADE.load(Ordering::SeqCst) as usize {
            assert!(std::time::Instant::now() < until, "an encoder is kept");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    fn card(width: u32, height: u32, fps: f32, bitrate: u32) -> Box<dyn Encode + Send> {
        all_let_go();
        MADE.fetch_add(1, Ordering::SeqCst);
        // Without the trial, whose pictures the stand-in would count.
        let encoder = untried_hardware_encoder(width, height, fps, bitrate).unwrap();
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
                    let frame =
                        encode_or_fall_back(&mut encoder, &i420(&picture), false, Content::Sharp)
                            .unwrap();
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
                    "nosets" => (320, 240, "without parameter sets"),
                    // Its own says 320×240, which this share is not.
                    "sets" => (640, 480, "macroblocks"),
                    other => panic!("{other}"),
                };
                let mut encoder = card(width, height, 15.0, 2_000_000);
                let picture = i420(&screen(width, height, 0));
                let why = encoder.encode_i420(&picture, false).unwrap_err();
                assert!(why.contains(word), "{why}");
                let frame =
                    encode_or_fall_back(&mut encoder, &picture, false, Content::Sharp).unwrap();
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
        // Each case has let go of its encoder: what the stand-in says of
        // that is part of what it is asked.
        all_let_go();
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
