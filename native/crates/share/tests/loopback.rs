//! The screen's sound on Windows: what is played comes back by WASAPI's
//! loopback. The program plays a tone itself (its own sound is in the
//! loopback, as in the desktop app's). For a real Windows: Wine refuses
//! the loopback (`native/windows.sh` says how).
#![cfg(windows)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use schatter_audio::{Backend, Devices, Mixer};
use schatter_share::ShareSound;

#[test]
#[ignore = "needs a sound device to play on and read back"]
fn what_is_played_comes_back_as_the_screens_sound() {
    let got: Arc<Mutex<Vec<f32>>> = Arc::default();
    let into = got.clone();
    let sound = ShareSound::start(move |pcm| {
        assert_eq!(pcm.len(), 960 * 2);
        let mut got = into.lock().unwrap();
        if got.len() < 48_000 * 2 * 6 {
            got.extend_from_slice(pcm);
        }
    })
    .expect("loopback");
    let mixer = Mixer::new();
    let devices = Devices::open_playback(mixer.clone(), Backend::System);
    let tone: Vec<f32> = (0..48_000 * 3)
        .map(|i| (i as f32 * 700.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5)
        .collect();
    mixer.play_local(&tone);
    std::thread::sleep(Duration::from_secs(4));
    drop(devices);
    drop(sound);
    let got = got.lock().unwrap();
    let left: Vec<f32> = got.chunks_exact(2).map(|f| f[0]).collect();
    let first = left
        .iter()
        .position(|s| s.abs() > 0.05)
        .expect("nothing came back");
    let from = (first + 4_800).min(left.len());
    let second = &left[from..(from + 48_000).min(left.len())];
    let crossings = second
        .windows(2)
        .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
        .count();
    println!(
        "{} samples came back, the tone from {first}; {crossings} crossings in {} samples",
        left.len(),
        second.len()
    );
    assert!(
        second.len() == 48_000,
        "{} samples of the tone",
        second.len()
    );
    assert!(
        (1300..1500).contains(&crossings),
        "{crossings} crossings: not 700 Hz"
    );
}
