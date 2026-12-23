//! Media Foundation's encoder on the graphics card, held to the contract
//! of `tests/encoders.rs`: run by the Windows job of
//! `.github/workflows/native.yml` and on a real machine with
//! `cargo test -p schatter-video --test windows_encoder -- --ignored --nocapture`.
//! Where Windows lists no hardware encoder of H.264 (a runner without a
//! graphics card, a virtual machine) each test says `SKIPPED` and why, and
//! passes: then nothing of the card was tried. What they print (which
//! encoders there are, what each makes, how long a picture takes) is the
//! point on a real machine.
//!
//! With `SCHATTER_MF_ANY=1` Media Foundation's software encoders are
//! listed too, after any card's: the same code then runs on a machine
//! without a card (Microsoft's own encoder, where Windows has it).
#![cfg(windows)]

use std::time::{Duration, Instant};

use schatter_video::{
    Content, Decoder, Encode, encode_or_fall_back, hardware_encoder, is_keyframe,
    media_foundation_encoders,
};

mod contract;
use contract::*;

/// The card's encoder, or why there is none (printed as `SKIPPED`).
fn card(width: u32, height: u32) -> Option<Box<dyn Encode + Send>> {
    match hardware_encoder(width, height, 30.0, 4_000_000) {
        Ok(encoder) => Some(encoder),
        Err(why) => {
            println!("SKIPPED: no encoder on the graphics card through Media Foundation ({why})");
            None
        }
    }
}

#[test]
#[ignore = "on Windows, with --ignored: the graphics card through Media Foundation"]
fn the_encoders_windows_lists() {
    match media_foundation_encoders() {
        Ok(found) if found.is_empty() => {
            println!("Media Foundation lists no hardware encoder of H.264")
        }
        Ok(found) => {
            for (name, asynchronous) in found {
                let how = if asynchronous {
                    "asynchronous"
                } else {
                    "synchronous"
                };
                println!("hardware encoder of H.264: {name} ({how})");
            }
        }
        Err(why) => println!("Media Foundation cannot be asked: {why}"),
    }
}

#[test]
#[ignore = "on Windows, with --ignored: the graphics card through Media Foundation"]
fn the_graphics_card_holds_the_contract() {
    if card(640, 360).is_none() {
        return;
    }
    holds_the_contract(
        &|width, height, fps, bitrate| {
            let encoder = hardware_encoder(width, height, fps, bitrate).unwrap();
            assert!(encoder.hardware());
            assert_eq!(encoder.name(), "Media Foundation");
            encoder
        },
        true,
    );
}

/// A share of 1080p at sixty pictures a second, as the share's thread
/// hands them over: how long each takes, and that every one decodes.
#[test]
#[ignore = "on Windows, with --ignored: the graphics card through Media Foundation"]
fn a_share_of_1080p_at_60() {
    let Some(mut encoder) = card(1920, 1080) else {
        return;
    };
    encoder.set_fps(60.0).unwrap();
    encoder.set_bitrate(8_000_000).unwrap();
    let mut decoder = Decoder::new().unwrap();
    let pictures: Vec<_> = (0..8).map(|step| i420(&screen(1920, 1080, step))).collect();
    let (mut total, mut worst, mut made, mut bytes) = (Duration::ZERO, Duration::ZERO, 0, 0);
    for step in 0..240u32 {
        let began = Instant::now();
        let frame = encode_or_fall_back(
            &mut encoder,
            &pictures[step as usize % 8],
            step == 120,
            Content::Sharp,
        )
        .unwrap();
        let took = began.elapsed();
        assert!(encoder.hardware(), "the card gave up at picture {step}");
        if step >= 10 {
            total += took;
            worst = worst.max(took);
        }
        if !frame.is_empty() {
            is_a_frame_of_the_stream(&frame);
            assert!(decoder.decode(&frame).unwrap().is_some(), "picture {step}");
            made += 1;
            bytes += frame.len();
        }
    }
    println!(
        "1920x1080 at 60: {made} of 240 pictures, {:.2} ms each, {:.2} ms at worst, {:.1} Mbit/s",
        total.as_secs_f64() * 1000.0 / 230.0,
        worst.as_secs_f64() * 1000.0,
        bytes as f64 * 8.0 / 4.0 / 1e6
    );
    assert!(made >= 230, "only {made} of 240 pictures were encoded");
}

/// Encoders made and let go of one after another, as a share whose size
/// changes does: the driver lets each go, and the threads end.
#[test]
#[ignore = "on Windows, with --ignored: the graphics card through Media Foundation"]
fn encoders_come_and_go() {
    if card(640, 360).is_none() {
        return;
    }
    let began = Instant::now();
    for round in 0..20u32 {
        let (width, height) = if round % 2 == 0 {
            (640, 360)
        } else {
            (1280, 720)
        };
        let mut encoder = hardware_encoder(width, height, 30.0, 2_000_000)
            .unwrap_or_else(|e| panic!("round {round}: {e}"));
        let frame = encoder
            .encode_i420(&i420(&screen(width, height, round)), false)
            .unwrap_or_else(|e| panic!("round {round}: {e}"));
        if !frame.is_empty() {
            assert!(is_keyframe(&frame), "round {round}");
        }
        drop(encoder);
        // The thread of the last one ends without being waited for; give
        // it the moment it needs, as a share would.
        std::thread::sleep(Duration::from_millis(50));
    }
    println!(
        "20 encoders opened and closed in {:.1} s",
        began.elapsed().as_secs_f64()
    );
}
