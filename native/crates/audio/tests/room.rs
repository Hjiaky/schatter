//! Echo in a room: the sound card's speakers play into the microphone. Run
//! by `native/share-sound.sh`, in a PipeWire session where the default
//! sink is a virtual one and the default source is what it plays (its
//! monitor): the real devices, through ALSA and PipeWire, with the echo
//! a room would make.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use schatter_audio::{Backend, Devices, FRAME, Mixer, Status};

/// What the microphone captured, and when.
type Captured = Arc<Mutex<Vec<(Instant, Vec<f32>)>>>;

fn noise(seed: &mut u32, n: usize) -> Vec<f32> {
    (0..n)
        .map(|_| {
            *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((*seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.4
        })
        .collect()
}

/// The power of what was captured from `from` to `to` after `start`.
fn power(frames: &[(Instant, Vec<f32>)], start: Instant, from: f32, to: f32) -> f32 {
    let (from, to) = (
        start + Duration::from_secs_f32(from),
        start + Duration::from_secs_f32(to),
    );
    let picked: Vec<f32> = frames
        .iter()
        .filter(|(at, _)| *at >= from && *at < to)
        .flat_map(|(_, f)| f.iter().copied())
        .collect();
    picked.iter().map(|s| s * s).sum::<f32>() / picked.len().max(1) as f32
}

#[test]
#[ignore]
fn what_the_speakers_play_is_not_sent_back() {
    let mixer = Mixer::new();
    let captured: Captured = Arc::default();
    let into = captured.clone();
    let devices = Devices::open(
        mixer.clone(),
        Box::new(move |pcm: &[f32]| {
            into.lock().unwrap().push((Instant::now(), pcm.to_vec()));
        }),
        Backend::System,
    );
    std::thread::sleep(Duration::from_secs(1));
    assert!(
        matches!(devices.input(), Status::Ok(_)),
        "{:?}",
        devices.input()
    );
    assert!(
        matches!(devices.output(), Status::Ok(_)),
        "{:?}",
        devices.output()
    );
    // Eight seconds of noise from the speakers: the first four without
    // echo cancellation, the rest with it. Then someone in the room speaks
    // (another program plays 700 Hz into it): that is kept.
    let mut seed = 7;
    mixer.play_local(&noise(&mut seed, 48_000 * 8));
    let start = Instant::now();
    std::thread::sleep(Duration::from_secs(4));
    devices.set_echo_cancellation(true, &mixer);
    std::thread::sleep(Duration::from_secs_f32(4.5));
    // The voice in the room is played by PipeWire's own player, which a
    // Windows program under Wine cannot start.
    let near_voice = cfg!(not(windows));
    if near_voice {
        let wav = std::env::temp_dir().join(format!("schatter-room-{}.wav", std::process::id()));
        std::fs::write(&wav, wav_of(700.0, 3)).unwrap();
        let mut voice = std::process::Command::new("pw-play")
            .arg(&wav)
            .spawn()
            .expect("pw-play");
        std::thread::sleep(Duration::from_secs_f32(3.5));
        let _ = voice.kill();
        let _ = voice.wait();
        let _ = std::fs::remove_file(&wav);
    }
    drop(devices);
    let frames = captured.lock().unwrap();
    assert!(frames.iter().all(|(_, f)| f.len() == FRAME));
    let without = power(&frames, start, 1.0, 4.0);
    let with = power(&frames, start, 6.0, 8.0);
    let near = power(&frames, start, 9.5, 11.5);
    let db = |p: f32| 10.0 * p.max(1e-12).log10();
    println!(
        "the room: {:.1} dBFS without echo cancellation, {:.1} dBFS with it",
        db(without),
        db(with)
    );
    if near_voice {
        println!("someone in the room, with it: {:.1} dBFS", db(near));
    }
    if near_voice {
        assert!(db(near) > -20.0, "the voice in the room was taken out too");
    }
    assert!(
        db(without) > -30.0,
        "the speakers did not reach the microphone"
    );
    assert!(
        db(without) - db(with) > 15.0,
        "echo cancellation took out {:.1} dB",
        db(without) - db(with)
    );
}

/// `seconds` of a tone of `hz` as a WAV: 48 kHz, mono, 16 bits.
fn wav_of(hz: f32, seconds: u32) -> Vec<u8> {
    let pcm: Vec<u8> = (0..48_000 * seconds)
        .flat_map(|i| {
            (((i as f32 * hz * std::f32::consts::TAU / 48_000.0).sin() * 16_000.0) as i16)
                .to_le_bytes()
        })
        .collect();
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&48_000u32.to_le_bytes());
    out.extend_from_slice(&96_000u32.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(&pcm);
    out
}
