//! What comes in from a sound card or a driver is not trusted either:
//! numbers that are not numbers, values far out of range, frames of the
//! wrong length, endless silence, endless full-scale noise. None of it
//! may panic, hang, slow the gate down for good or come out as anything
//! but sound in -1..1; and after it, a voice still opens the gate.

use schatter_gate::corpus::{Random, sentence};
use schatter_gate::{FRAME, Gate, MAX_THRESHOLD_DB, MIN_THRESHOLD_DB, Mode, Settings, step_db};

fn all_settings() -> Vec<Settings> {
    let mut out = Vec::new();
    for mode in [Mode::Always, Mode::Voice] {
        for clean in [false, true] {
            for threshold_db in [
                MIN_THRESHOLD_DB,
                -47,
                step_db(0),
                step_db(6),
                MAX_THRESHOLD_DB,
            ] {
                out.push(Settings {
                    mode,
                    threshold_db,
                    clean,
                    level: clean,
                    hold_ms: schatter_gate::HOLD_MS,
                });
            }
        }
    }
    out
}

/// Feeds `frame` and checks what comes out.
fn feed(gate: &mut Gate, frame: &[f32]) -> bool {
    match gate.process(frame) {
        Some(out) => {
            assert_eq!(out.len(), FRAME);
            for s in out {
                assert!(s.is_finite() && s.abs() <= 1.0, "{s} came out");
            }
            true
        }
        None => false,
    }
}

/// Whether a voice, after whatever came before, still opens the gate.
fn still_hears(gate: &mut Gate) -> bool {
    let s = sentence(-26.0, 1.0, 1.0, 9);
    let mut opened = false;
    for f in s.samples.as_chunks::<FRAME>().0 {
        feed(gate, f);
        opened |= gate.speaking();
    }
    opened
}

#[test]
fn numbers_that_are_not_numbers() {
    let bad = [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::MAX,
        f32::MIN,
        1e30,
        -1e30,
        f32::MIN_POSITIVE,
        f32::MIN_POSITIVE / 8.0, // subnormal
        -0.0,
    ];
    for settings in all_settings() {
        let mut gate = Gate::new(settings);
        for value in bad {
            for _ in 0..20 {
                feed(&mut gate, &[value; FRAME]);
            }
        }
        // Mixed into speech, every few samples.
        let s = sentence(-20.0, 1.0, 1.0, 3);
        for (n, f) in s.samples.as_chunks::<FRAME>().0.iter().enumerate() {
            let mut f = f.to_vec();
            for i in (n % 7..FRAME).step_by(7) {
                f[i] = bad[(i + n) % bad.len()];
            }
            feed(&mut gate, &f);
        }
        if settings.threshold_db < step_db(0) {
            assert!(still_hears(&mut gate), "{settings:?}: deaf after garbage");
        }
    }
}

#[test]
fn random_bits() {
    let mut rnd = Random::new(77);
    let mut gate = Gate::new(Settings::default());
    for _ in 0..500 {
        let frame: Vec<f32> = (0..FRAME)
            .map(|_| f32::from_bits((rnd.float() * 2f64.powi(31)) as i64 as u32))
            .collect();
        feed(&mut gate, &frame);
    }
    assert!(still_hears(&mut gate));
}

#[test]
fn full_scale_noise_and_square_waves() {
    let mut rnd = Random::new(5);
    for settings in all_settings() {
        let mut gate = Gate::new(settings);
        for n in 0..250 {
            let frame: Vec<f32> = (0..FRAME)
                .map(|i| match n % 3 {
                    0 => rnd.float() as f32,
                    1 => {
                        if i % 2 == 0 {
                            1.0
                        } else {
                            -1.0
                        }
                    }
                    _ => {
                        if (i / 48) % 2 == 0 {
                            1.0
                        } else {
                            -1.0
                        }
                    }
                })
                .collect();
            feed(&mut gate, &frame);
        }
    }
}

#[test]
fn frames_of_the_wrong_length_change_nothing() {
    let s = sentence(-26.0, 1.0, 1.0, 1);
    let mut honest = Gate::new(Settings::default());
    let mut pestered = Gate::new(Settings::default());
    let lengths = [0, 1, 2, 479, 480, 959, 961, 1920, 100_000];
    for (n, f) in s.samples.as_chunks::<FRAME>().0.iter().enumerate() {
        let wrong = vec![0.5f32; lengths[n % lengths.len()]];
        assert!(pestered.process(&wrong).is_none());
        let a = honest.process(f).map(|o| o.to_vec());
        let b = pestered.process(f).map(|o| o.to_vec());
        assert_eq!(a, b, "a wrong frame changed what came after it");
    }
}

#[test]
fn ten_minutes_of_silence_stay_cheap() {
    // A microphone muted by its own switch sends zeros. Filters that decay
    // into subnormal numbers would get slower and slower; nothing here may.
    let mut gate = Gate::new(Settings::default());
    let s = sentence(-10.0, 1.0, 1.0, 2);
    for f in s.samples.as_chunks::<FRAME>().0 {
        feed(&mut gate, f);
    }
    let zeros = [0f32; FRAME];
    let time = |gate: &mut Gate, frames: u32| {
        let t = std::time::Instant::now();
        for _ in 0..frames {
            feed(gate, &zeros);
        }
        t.elapsed() / frames
    };
    let early = time(&mut gate, 500);
    // Ten minutes of 20 ms frames.
    time(&mut gate, 30_000 - 1000);
    let late = time(&mut gate, 500);
    println!("silence: {early:?} a frame at first, {late:?} after ten minutes");
    assert!(
        late < early * 3 + std::time::Duration::from_micros(50),
        "silence got slower: {early:?} then {late:?}"
    );
    assert!(!gate.speaking());
    assert!(still_hears(&mut gate));
}

#[test]
fn settings_change_at_any_moment() {
    let s = sentence(-26.0, 1.0, 1.0, 1);
    let mut gate = Gate::new(Settings::default());
    let mut rnd = Random::new(3);
    for f in s.samples.as_chunks::<FRAME>().0 {
        let packed = (rnd.float() * 2f64.powi(31)) as i64 as u32;
        gate.set(Settings::unpack(packed));
        feed(&mut gate, f);
        gate.set(Settings {
            threshold_db: i8::MAX,
            ..Settings::unpack(packed)
        });
        feed(&mut gate, f);
    }
}

#[test]
fn the_gain_never_jumps() {
    // Opening takes 5 ms, closing 100 ms: no click from the gate itself.
    let s = sentence(-26.0, 1.0, 1.0, 1);
    let mut gate = Gate::new(Settings::default());
    let mut last = 0f32;
    let mut worst = 0f32;
    for f in s.samples.as_chunks::<FRAME>().0 {
        gate.process(f);
        for g in gate.gains() {
            worst = worst.max((g - last).abs());
            last = *g;
        }
    }
    // Smoothstep over 240 samples: at most 1.5 / 240 a sample.
    assert!(
        worst <= 1.5 / 240.0 + 1e-6,
        "the gain moved {worst} in one sample"
    );
}

#[test]
fn after_a_reset_nothing_of_before_is_sent() {
    // Loud sound, then a reset (the person muted): the next frames hold
    // nothing of the loud sound, and a voice opens the gate again.
    let mut gate = Gate::new(Settings {
        mode: Mode::Always,
        ..Settings::default()
    });
    let s = sentence(-10.0, 1.0, 1.0, 1);
    for f in s.samples.as_chunks::<FRAME>().0.iter().take(60) {
        feed(&mut gate, f);
    }
    gate.reset();
    assert!(!gate.speaking());
    for _ in 0..3 {
        if let Some(out) = gate.process(&[0.0; FRAME]) {
            assert!(
                out.iter().all(|x| x.abs() < 1e-3),
                "sound from before the reset"
            );
        }
    }
    let mut gate = Gate::new(Settings::default());
    for f in s.samples.as_chunks::<FRAME>().0.iter().take(60) {
        feed(&mut gate, f);
    }
    gate.reset();
    assert!(still_hears(&mut gate));
}
