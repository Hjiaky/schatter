//! The gate measured on made-up sound (`schatter_gate::corpus`): how much
//! of the speech gets through, how much of each noise, the bus, word
//! starts, chatter, delay, noise suppression, level, and what it costs.
//! Every measure is also taken of a gate that goes by loudness alone, on
//! the same sound, so that the difference is shown and not claimed.
//!
//! The speech is a stand-in (see the corpus): it shows that the gate
//! opens for harmonics under formants and closes for noises, not that it
//! does so for every real voice. `cargo test --release -p schatter-gate
//! -- --nocapture` prints the tables; `docs/testing.md` holds what was
//! printed when the gate was made.

mod common;

use common::*;
use schatter_gate::corpus::*;
use schatter_gate::{
    DEFAULT_THRESHOLD_DB, DELAY, FRAME, Gate, MAX_THRESHOLD_DB, Mode, RATE, Settings, step_db,
};

fn default() -> Settings {
    Settings::default()
}

/// Speech over noise: a case of the table.
struct Case {
    name: &'static str,
    /// Active level of the speech, dBFS.
    speech: f64,
    noise: Vec<f32>,
    /// When the speech starts, s.
    start: f64,
}

fn cases() -> Vec<Case> {
    let case = |name, speech, noise, start| Case {
        name,
        speech,
        noise,
        start,
    };
    vec![
        case("quiet room, voice -26 dBFS", -26.0, silence(16.0), 0.5),
        case("quiet room, soft voice -45", -45.0, silence(16.0), 0.5),
        case("fan -45, voice -26", -26.0, fan(16.0, -45.0, 3), 0.5),
        case("fan -35, voice -35", -35.0, fan(16.0, -35.0, 3), 0.5),
        case(
            "typing -20, voice -26",
            -26.0,
            typing(16.0, 6.0, -20.0, 7),
            0.5,
        ),
        case("hiss -35, voice -30", -30.0, pink(16.0, -35.0, 3), 0.5),
        case("hiss -30, voice -35", -35.0, pink(16.0, -30.0, 3), 0.5),
        case("music -35, voice -26", -26.0, music(16.0, -35.0, 1), 0.5),
        case("bus -20, voice -26", -26.0, bus(18.0, -20.0, 1), 2.0),
        case(
            "bus -20, voice -35 (the bus case)",
            -35.0,
            bus(18.0, -20.0, 1),
            2.0,
        ),
        case(
            "bus -20, voice -35, at once",
            -35.0,
            bus(16.0, -20.0, 1),
            0.5,
        ),
        case("bus -20, voice -38", -38.0, bus(18.0, -20.0, 1), 2.0),
        case(
            "crowd -35, voice -26",
            -26.0,
            babble(16.0, 6, -35.0, 1),
            0.5,
        ),
    ]
}

#[test]
fn speech_gets_through_and_noise_does_not() {
    let mut speech_table = Table::new(
        "Speech over noise, default settings: speech sent (by energy) / vowel starts cut by more than 20 ms",
        ["", "loudness gate", "this gate"],
    );
    let mut pause_table = Table::new(
        "Same: gate open in the pauses, from 0.45 s / 0.75 s after a syllable",
        ["", "loudness gate", "this gate"],
    );
    let mut hiss_table = Table::new(
        "Same: of the hiss before a vowel after a pause (50 to 120 ms), cut: median / most",
        ["", "loudness gate", "this gate"],
    );
    for c in cases() {
        let speech = three_voices(c.speech, c.start);
        let input = over(&speech, &c.noise);
        let r = run(&input, default());
        let h = heard(&r, &speech, input.len());
        let lr = loudness_gate(&input, -45.0);
        let l = heard(&lr, &speech, input.len());
        speech_table.row(
            c.name,
            format!("{} / {}", percent(l.speech), l.vowels_cut),
            format!("{} / {}", percent(h.speech), h.vowels_cut),
        );
        pause_table.row(
            c.name,
            format!(
                "{} / {}",
                percent(l.open_in_pauses),
                percent(l.open_late_in_pauses)
            ),
            format!(
                "{} / {}",
                percent(h.open_in_pauses),
                percent(h.open_late_in_pauses)
            ),
        );
        hiss_table.row(
            c.name,
            format!("{:.0} / {:.0} ms", l.hiss_cut_median, l.hiss_cut_max),
            format!("{:.0} / {:.0} ms", h.hiss_cut_median, h.hiss_cut_max),
        );

        // What is promised. Where the loudness gate does no worse, the
        // case is there to show it.
        let name = c.name;
        match name {
            "quiet room, voice -26 dBFS" | "fan -45, voice -26" => {
                assert!(h.speech > 0.99, "{name}: {}", percent(h.speech));
                assert_eq!(h.vowels_cut, 0, "{name}");
                assert_eq!(h.open_in_pauses, 0.0, "{name}");
            }
            // As soft as the threshold out of the box (-45 dB, the web
            // client's): the start of a vowel or two is cut, as the web's
            // own gate at -45 cuts one; a lower threshold lets all of it
            // through.
            "quiet room, soft voice -45" => {
                assert!(h.speech > 0.98, "{name}: {}", percent(h.speech));
                assert!(h.vowels_cut <= 2, "{name}: {}", h.vowels_cut);
                assert_eq!(h.open_in_pauses, 0.0, "{name}");
            }
            "typing -20, voice -26" | "hiss -35, voice -30" => {
                assert!(h.speech > 0.98, "{name}: {}", percent(h.speech));
                assert_eq!(h.vowels_cut, 0, "{name}");
                assert!(
                    h.open_in_pauses < 0.03,
                    "{name}: {}",
                    percent(h.open_in_pauses)
                );
                assert!(
                    l.open_in_pauses > 0.95,
                    "{name}: the loudness gate kept out the noise"
                );
            }
            "fan -35, voice -35" => {
                assert!(h.speech > 0.97, "{name}: {}", percent(h.speech));
                assert!(h.vowels_cut <= 3, "{name}: {}", h.vowels_cut);
                assert!(h.open_late_in_pauses < 0.03, "{name}");
            }
            "bus -20, voice -26" | "bus -20, voice -35 (the bus case)" => {
                // The bus: quiet speech far under the roar opens the gate,
                // and between sentences the roar does not keep it open.
                assert!(h.speech > 0.95, "{name}: {}", percent(h.speech));
                assert!(h.vowels_cut <= 5, "{name}: {} vowels cut", h.vowels_cut);
                assert!(
                    h.open_late_in_pauses < 0.05,
                    "{name}: open {} of the pauses",
                    percent(h.open_late_in_pauses)
                );
                assert!(
                    l.open_in_pauses > 0.99,
                    "{name}: the loudness gate closed on the bus"
                );
            }
            _ => {}
        }
    }
    speech_table.print();
    pause_table.print();
    hiss_table.print();
}

#[test]
fn noise_alone_does_not_open_it() {
    let mut table = Table::new(
        "Noise alone, default settings: gate open (time) / openings a minute",
        ["", "loudness gate", "this gate"],
    );
    let noises: Vec<(&str, Vec<f32>, f64)> = vec![
        ("bus -20 dBFS (2 minutes)", bus(120.0, -20.0, 2), 0.01),
        ("bus -30", bus(60.0, -30.0, 4), 0.01),
        ("fan -35", fan(60.0, -35.0, 3), 0.01),
        ("fan -25", fan(60.0, -25.0, 5), 0.01),
        ("hiss -35", pink(60.0, -35.0, 3), 0.01),
        ("hiss -25", pink(60.0, -25.0, 6), 0.01),
        ("typing -15, 6 keys/s", typing(60.0, 6.0, -15.0, 7), 0.02),
        ("typing -30, 10 keys/s", typing(60.0, 10.0, -30.0, 8), 0.02),
        // Not promised: music has a pitch and changes, which is what a
        // voice detector listens for. Printed so that it is known.
        ("music -30", music(60.0, -30.0, 1), 1.0),
        // A crowd is voices: the gate is meant to open for it.
        ("crowd of six -35", babble(30.0, 6, -35.0, 2), 1.0),
    ];
    for (name, noise, most) in noises {
        let r = run(&noise, default());
        let l = loudness_gate(&noise, -45.0);
        let minutes = noise.len() as f64 / RATE as f64 / 60.0;
        table.row(
            name,
            format!(
                "{} / {:.0}",
                percent(l.open_time()),
                l.openings as f64 / minutes
            ),
            format!(
                "{} / {:.0}",
                percent(r.open_time()),
                r.openings as f64 / minutes
            ),
        );
        assert!(
            r.open_time() <= most,
            "{name}: open {} of the time",
            percent(r.open_time())
        );
    }
    table.print();
}

#[test]
fn it_does_not_chatter() {
    // In a quiet room every group of syllables opens the gate once, and
    // inside a syllable it never closes.
    for start_pitch in [1.0, 1.8] {
        let s = talk(
            vec![
                sentence(-26.0, start_pitch, 1.0, 1),
                sentence(-30.0, start_pitch, 1.5, 2),
            ],
            0.5,
        );
        let r = run(&s.samples, default());
        let groups = s.marks.iter().filter(|m| m.after_pause).count() + 1;
        assert!(
            r.openings <= groups,
            "{} openings for {groups} groups of syllables",
            r.openings
        );
        for m in &s.marks {
            let (a, b) = (samples(m.voiced_at + 0.01), samples(m.end - 0.01));
            let closed = r.gains[a..b].iter().filter(|g| **g < 0.99).count();
            assert_eq!(
                closed, 0,
                "the gate moved inside a syllable at {:.2} s",
                m.at
            );
        }
    }
    // In the bus, the gate does not flicker with the roar either: at most
    // one opening a group, and none between.
    let speech = three_voices(-35.0, 2.0);
    let input = over(&speech, &bus(18.0, -20.0, 1));
    let r = run(&input, default());
    let groups = speech.marks.iter().filter(|m| m.after_pause).count() + 1;
    println!(
        "\nbus case: {} openings for {groups} groups of syllables",
        r.openings
    );
    assert!(r.openings <= groups, "{} openings in the bus", r.openings);
}

#[test]
fn the_delay_is_30_ms_and_the_sound_is_the_sound() {
    assert_eq!(DELAY, 30 * RATE as usize / 1000);
    // Sent always, not cleaned: what comes out is what went in, high-passed,
    // exactly DELAY samples later.
    let s = sentence(-20.0, 1.0, 1.0, 4);
    let settings = Settings {
        mode: Mode::Always,
        threshold_db: DEFAULT_THRESHOLD_DB,
        clean: false,
        level: false,
        hold_ms: schatter_gate::HOLD_MS,
    };
    let r = run(&s.samples, settings);
    let expected = high_passed(&s.samples);
    // The gate opens within its first 5 ms.
    for i in (DELAY + 240)..s.samples.len() {
        let (got, want) = (r.output[i], expected[i - DELAY]);
        assert!((got - want).abs() < 1e-4, "sample {i}: {got} for {want}");
    }
    // Cleaned, the speech is where it was: the best match with what went
    // in lies at the same delay.
    let cleaned = run(
        &s.samples,
        Settings {
            clean: true,
            level: true,
            ..settings
        },
    );
    let best = (DELAY - 200..DELAY + 200)
        .max_by(|a, b| {
            let c = |lag: usize| -> f64 {
                expected
                    .iter()
                    .zip(&cleaned.output[lag..])
                    .map(|(x, y)| (*x as f64) * (*y as f64))
                    .sum()
            };
            c(*a).total_cmp(&c(*b))
        })
        .unwrap();
    assert_eq!(best, DELAY);
    println!(
        "\ndelay: {} samples, {} ms",
        DELAY,
        DELAY * 1000 / RATE as usize
    );
}

#[test]
fn noise_suppression_and_level() {
    let always = |clean| Settings {
        mode: Mode::Always,
        threshold_db: DEFAULT_THRESHOLD_DB,
        clean,
        level: clean,
        hold_ms: schatter_gate::HOLD_MS,
    };
    let db = |x: f64| 20.0 * x.max(1e-12).log10();
    let mut table = Table::new(
        "Noise alone, sent always: level sent (dBFS)",
        ["", "not cleaned", "cleaned"],
    );
    for (name, noise) in [
        ("bus -20", bus(20.0, -20.0, 2)),
        ("fan -35", fan(20.0, -35.0, 3)),
        ("hiss -35", pink(20.0, -35.0, 3)),
    ] {
        let raw = run(&noise, always(false));
        let clean = run(&noise, always(true));
        let (a, b) = (db(rms(&raw.output)), db(rms(&clean.output)));
        table.row(name, format!("{a:.1}"), format!("{b:.1}"));
        // Taken out, but never more than the limit (20 dB) plus a little
        // for what the high-pass alone took.
        assert!(b < a - 10.0, "{name}: {a:.1} to {b:.1} dB");
        assert!(
            b > a - 21.0,
            "{name}: {a:.1} to {b:.1} dB, more than the limit"
        );
    }
    table.print();

    // Speech in a quiet room comes through cleaning nearly as it was: the
    // part of it that is not the original (scaled by the level control)
    // is far below it.
    let s = sentence(-26.0, 1.0, 1.0, 5);
    let raw = run(&s.samples, always(false));
    let clean = run(&s.samples, always(true));
    let num: f64 = raw
        .output
        .iter()
        .zip(&clean.output)
        .map(|(a, b)| (*a as f64) * (*b as f64))
        .sum();
    let den: f64 = raw.output.iter().map(|a| (*a as f64).powi(2)).sum();
    let g = num / den;
    let err: f64 = raw
        .output
        .iter()
        .zip(&clean.output)
        .map(|(a, b)| (*b as f64 - g * *a as f64).powi(2))
        .sum();
    let sdr = 10.0 * (g * g * den / err.max(1e-30)).log10();
    println!("\nspeech in a quiet room, cleaned: {sdr:.1} dB of it is the original");
    assert!(sdr > 15.0, "cleaning changed speech: {sdr:.1} dB");

    // The level control brings a quiet voice up, slowly, and only while
    // someone speaks.
    let quiet = talk((0..6).map(|i| sentence(-45.0, 1.0, 1.0, i)).collect(), 0.3);
    let mut gate = Gate::new(default());
    let mut levels = Vec::new();
    for f in quiet.samples.as_chunks::<FRAME>().0 {
        gate.process(f);
        levels.push(gate.level_db());
    }
    let last = *levels.last().unwrap();
    println!(
        "level control after {:.0} s of a voice at -45 dBFS: +{last:.1} dB",
        quiet.samples.len() as f64 / RATE as f64
    );
    assert!(last > 8.0, "a quiet voice was raised by only {last:.1} dB");
    for w in levels.windows(2) {
        assert!((w[1] - w[0]).abs() <= 0.2 + 1e-4, "the level jumped");
    }
    // Noise alone never moves it.
    let mut gate = Gate::new(default());
    for f in bus(20.0, -20.0, 3).as_chunks::<FRAME>().0 {
        gate.process(f);
    }
    assert_eq!(gate.level_db(), 0.0);

    // A loud voice is not clipped by the gain: peaks stay at full scale.
    let loud = sentence(-8.0, 1.0, 1.0, 6);
    let r = run(&loud.samples, default());
    let peak = r.output.iter().fold(0f32, |m, x| m.max(x.abs()));
    let over = r.output.iter().filter(|x| x.abs() > 0.95).count();
    println!("loud voice: peak {peak:.3}, {over} samples above 0.95");
    assert!(peak <= 1.0);
    assert!(over < 20, "{over} samples near full scale");
}

/// How much of the time the gate was open between two times, in seconds.
fn open_between(r: &Run, from: f64, to: f64) -> f64 {
    let at = |s: f64| (s * f64::from(RATE)) as usize + DELAY;
    let part = &r.gains[at(from)..at(to).min(r.gains.len())];
    part.iter().filter(|g| **g > 0.5).count() as f64 / part.len() as f64
}

/// Somebody three rooms away, above the threshold and much quieter than the
/// person at the microphone, is not heard once the person has spoken; the
/// person is, also after having been loud for once, and with a microphone
/// that is quiet.
#[test]
fn only_the_person_at_the_microphone_is_heard() {
    let seconds = |x: &[f32]| x.len() as f64 / f64::from(RATE);
    let far = sentence(-40.0, 1.8, 1.0, 2).samples;
    let near = sentence(-20.0, 1.0, 1.0, 3).samples;
    let alone = run(&far, default());
    assert!(open_between(&alone, 0.5, seconds(&far)) > 0.5);
    let all = [&near[..], &far[..], &near[..]].concat();
    let r = run(&all, default());
    let (a, b) = (seconds(&near), seconds(&near) + seconds(&far));
    let open = open_between(&r, a + 0.5, b);
    println!("a voice 20 dB quieter than one's own: gate open {open:.3}");
    assert!(open < 0.03, "{open}");
    let own = open_between(&run(&near, default()), 0.0, a);
    assert!(open_between(&r, b, b + a - 0.1) > 0.9 * own);

    let usual = sentence(-32.0, 1.0, 1.0, 4).samples;
    let loud = sentence(-12.0, 1.0, 1.0, 5).samples;
    let all = [&loud[..], &usual[..], &usual[..]].concat();
    let from = seconds(&loud) + seconds(&usual);
    let own = open_between(&run(&usual, default()), 0.0, seconds(&usual));
    let after = open_between(&run(&all, default()), from, from + seconds(&usual) - 0.1);
    assert!(after > 0.85 * own, "{after} of {own}");
}

/// Nobody stays unheard for having been loud: after `before`, a voice at
/// `db` is sent nearly as well from `wait` seconds on as if it came first.
fn heard_after(what: &str, before: &[f32], db: f64, wait: f64) {
    let said = sentence(db, 1.0, 1.0, 4).samples;
    let voice = [&said[..]; 4].concat();
    let (start, end) = (before.len() as f64 / 48e3, voice.len() as f64 / 48e3);
    let alone = open_between(&run(&voice, default()), wait, end - 0.1);
    let all = [before, &voice[..]].concat();
    let after = open_between(&run(&all, default()), start + wait, start + end - 0.1);
    println!("{what}: gate open {after:.3}, {alone:.3} without it");
    assert!(alone > 0.3, "{what}: {alone}");
    assert!(after > 0.9 * alone, "{what}: {after} of {alone}");
}

#[test]
fn whoever_was_loud_before_is_heard() {
    let hello = sentence(-15.0, 1.0, 1.0, 5).samples;
    let second = RATE as usize;
    // As short as a cough: of this the whole of the person was made.
    heard_after("a cough", &hello[second / 2..second], -43.0, 0.0);
    heard_after("a loud hello", &hello[..2 * second], -43.0, 4.0);
    let long = [&hello[..]; 4].concat();
    heard_after("25 dB quieter in mid-call", &long, -40.0, 8.0);
    heard_after("the microphone turned down by 25 dB", &long, -44.0, 8.0);
}

/// Another microphone is another loudness: nothing of the old one counts.
#[test]
fn on_another_microphone_the_person_is_learnt_anew() {
    fn sent(gate: &mut Gate, x: &[f32]) -> usize {
        let (frames, _) = x.as_chunks::<FRAME>();
        frames
            .iter()
            .filter(|f| gate.process(&f[..]).is_some())
            .count()
    }
    let quiet = sentence(-43.0, 1.0, 1.0, 4).samples;
    let loud = sentence(-15.0, 1.0, 1.0, 5).samples;
    let mut gate = Gate::new(default());
    let first = sent(&mut gate, &quiet);
    for _ in 0..4 {
        sent(&mut gate, &loud);
    }
    gate.reset();
    gate.forget();
    let after = sent(&mut gate, &quiet);
    assert!(after * 10 > first * 9, "{after} of {first} frames");
}

/// Who only listens does not let the next room in: a voice under the
/// threshold opens nothing however long it goes on.
#[test]
fn neighbours_open_nothing_while_one_listens() {
    let said = sentence(-51.0, 1.8, 1.0, 2).samples;
    let room = [&said[..]; 12].concat();
    let open = open_between(&run(&room, default()), 0.5, room.len() as f64 / 48e3);
    println!("neighbours at -51 dBFS: gate open {open:.3}");
    assert!(open < 0.1, "{open}");
}

#[test]
fn settings_do_what_they_say() {
    // Always: typing and a fan are sent, all of them, after the first
    // few milliseconds.
    let noise = mix(&typing(6.0, 6.0, -20.0, 3), &fan(6.0, -40.0, 3), 0.0);
    let always = Settings {
        mode: Mode::Always,
        ..default()
    };
    let r = run(&noise, always);
    assert_eq!(r.frames_sent, r.frames);
    assert!(r.gains[480..noise.len()].iter().all(|g| *g == 1.0));
    // When I speak: almost none of it.
    let r = run(&noise, default());
    assert!(
        r.frames_sent * 20 < r.frames,
        "{} of {} frames sent",
        r.frames_sent,
        r.frames
    );

    // Sensitivity: a faint voice opens the most sensitive gate and not the
    // least; a voice at an ordinary level opens every one.
    let faint = three_voices(-58.0, 0.5);
    let sent = |s: i8, x: &[f32]| {
        run(
            x,
            Settings {
                threshold_db: step_db(s),
                ..default()
            },
        )
        .through(x)
    };
    assert!(sent(10, &faint.samples) > 0.9);
    assert!(sent(0, &faint.samples) < 0.1);
    let normal = three_voices(-26.0, 0.5);
    for s in 0..=10 {
        assert!(sent(s, &normal.samples) > 0.97, "sensitivity {s}");
    }
    // In the bus, more sensitivity lets more of a quiet voice through.
    let speech = three_voices(-38.0, 2.0);
    let input = over(&speech, &bus(18.0, -20.0, 1));
    let low = run(
        &input,
        Settings {
            threshold_db: step_db(2),
            ..default()
        },
    )
    .through(&speech.samples);
    let high = run(
        &input,
        Settings {
            threshold_db: step_db(10),
            ..default()
        },
    )
    .through(&speech.samples);
    println!(
        "\nbus, voice -38: sent at sensitivity 2: {}, at 10: {}",
        percent(low),
        percent(high)
    );
    assert!(high > low + 0.2);

    // Settings travel as one number; every number is valid settings.
    for s in [
        default(),
        always,
        Settings {
            mode: Mode::Voice,
            threshold_db: step_db(0),
            clean: false,
            level: false,
            hold_ms: schatter_gate::HOLD_MS,
        },
        Settings {
            mode: Mode::Always,
            threshold_db: step_db(10),
            clean: true,
            level: true,
            hold_ms: schatter_gate::HOLD_MS,
        },
    ] {
        assert_eq!(Settings::unpack(s.pack()), s);
    }
    for n in [0, 1, 2, 3, u32::MAX, 0xdead_beef, 0xff00, 255 << 8] {
        assert!(
            (schatter_gate::MIN_THRESHOLD_DB..=MAX_THRESHOLD_DB)
                .contains(&Settings::unpack(n).threshold_db)
        );
    }
    // A sensitivity out of range is held to the range.
    let mut gate = Gate::new(default());
    gate.set(Settings {
        threshold_db: 127,
        ..default()
    });
    assert_eq!(gate.settings().threshold_db, MAX_THRESHOLD_DB);
}

#[test]
fn what_it_costs() {
    let speech = three_voices(-30.0, 1.0);
    let input = over(&speech, &bus(18.0, -20.0, 1));
    let mut gate = Gate::new(default());
    // Once, so that RNNoise and the FFT have made what they keep.
    gate.process(&input[..FRAME]);
    let mut worst = std::time::Duration::ZERO;
    let started = std::time::Instant::now();
    let mut frames = 0u32;
    for f in input.as_chunks::<FRAME>().0 {
        let t = std::time::Instant::now();
        std::hint::black_box(gate.process(std::hint::black_box(f)));
        worst = worst.max(t.elapsed());
        frames += 1;
    }
    let mean = started.elapsed() / frames;
    let build = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!(
        "\ncost ({build} build): {} µs a frame of 20 ms on average, {} µs at worst, {:.2} % of one core",
        mean.as_micros(),
        worst.as_micros(),
        mean.as_secs_f64() / 0.02 * 100.0
    );
    // Real time with a wide margin, also in a debug build.
    let limit = if cfg!(debug_assertions) {
        10_000
    } else {
        2_000
    };
    assert!(mean.as_micros() < limit, "{} µs a frame", mean.as_micros());
}
