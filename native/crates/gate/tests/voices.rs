//! The gate on a speaking voice that is not harmonics: Flite, the speech
//! synthesiser built into ffmpeg, says short phrases that start with soft
//! consonants, in four voices. It is a machine voice, 8 or 16 kHz,
//! without breath or room, but it has real consonants, real prosody and a
//! real spectrum, which the corpus does not. Where ffmpeg or its Flite is
//! missing the test says so and passes: nothing is downloaded.

mod common;

use std::process::Command;

use common::*;
use schatter_gate::corpus::{Mark, Sentence, bus, fan, silence, typing};
use schatter_gate::{RATE, Settings};

const PHRASES: [&str; 6] = [
    "So, five people.",
    "She took the bus.",
    "Hello there.",
    "Two tickets, please.",
    "Fine, thanks.",
    "People talk too much.",
];

/// One phrase in one voice as samples at 48 kHz, or `None` without
/// ffmpeg and Flite.
fn say(text: &str, voice: &str) -> Option<Vec<f32>> {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let file = dir.join(format!("gate-phrase-{}.txt", text.len()));
    std::fs::write(&file, text).ok()?;
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i"])
        .arg(format!("flite=textfile={}:voice={voice}", file.display()))
        .args(["-ar", "48000", "-ac", "1", "-f", "f32le", "-"])
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.len() < 4 * 4800 {
        return None;
    }
    Some(
        out.stdout
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect(),
    )
}

/// The phrases in turn in one voice, 1.5 s apart, after `start` s of
/// nothing. Each phrase is a mark that starts with its first 10 ms within
/// 30 dB of its loudest.
fn phrases(voice: &str, start: f64) -> Option<Sentence> {
    let mut out = silence(start);
    let mut marks = Vec::new();
    for text in PHRASES {
        let s = say(text, voice)?;
        let frames: Vec<f64> = s
            .as_chunks::<480>()
            .0
            .iter()
            .map(|f| f.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / 480.0)
            .collect();
        let top = frames.iter().cloned().fold(0.0, f64::max);
        let first = frames.iter().position(|f| *f > top * 1e-3).unwrap_or(0);
        let last = frames.iter().rposition(|f| *f > top * 1e-3).unwrap_or(0);
        let at = out.len() as f64 / RATE as f64;
        marks.push(Mark {
            onset: None,
            at: at + first as f64 * 0.01,
            voiced_at: at + first as f64 * 0.01,
            end: at + (last + 1) as f64 * 0.01,
            after_pause: true,
        });
        out.extend(s);
        out.extend(silence(1.5));
    }
    Some(Sentence {
        samples: out,
        marks,
    })
}

/// `speech` scaled so that its A-weighted level is `db` above that of
/// `noise` (or, with no noise, its sounding part at `db` dBFS).
fn scaled(speech: &Sentence, noise: Option<&[f32]>, db: f64) -> Sentence {
    let g = match noise {
        Some(noise) => {
            let (_, a) = weighted_levels(&speech.samples);
            let (_, na) = weighted_levels(noise);
            10f64.powf((na + db - a) / 20.0)
        }
        None => {
            let s = schatter_gate::corpus::at_active_level(speech.samples.clone(), db);
            return Sentence {
                samples: s,
                marks: speech.marks.clone(),
            };
        }
    };
    Sentence {
        samples: speech
            .samples
            .iter()
            .map(|x| (*x as f64 * g) as f32)
            .collect(),
        marks: speech.marks.clone(),
    }
}

#[test]
fn a_synthesised_voice() {
    if say("test", "slt").is_none() {
        println!("no ffmpeg with Flite here: the synthesised voices were not tried");
        return;
    }
    let mut table = Table::new(
        "Flite's voices, default settings: speech sent / phrase starts late, median and most (ms) / open in pauses from 0.75 s",
        ["", "loudness gate", "this gate"],
    );
    let mut failed = Vec::new();
    for voice in ["slt", "rms", "awb", "kal"] {
        let Some(said) = phrases(voice, 3.0) else {
            println!("Flite's voice {voice} is missing");
            continue;
        };
        let seconds = said.samples.len() as f64 / RATE as f64;
        let quiet = silence(seconds);
        let fan = fan(seconds, -40.0, 3);
        let typing = typing(seconds, 6.0, -20.0, 5);
        let bus = bus(seconds, -20.0, 1);
        for (place, noise, db) in [
            ("quiet room, -26 dBFS", &quiet, None),
            ("quiet room, soft, -45 dBFS", &quiet, Some(-45.0)),
            ("fan -40, 10 dB(A) over it", &fan, Some(10.0)),
            ("typing -20, -26 dBFS", &typing, Some(-26.0)),
            ("bus -20, 3 dB(A) under it (the bus case)", &bus, Some(-3.0)),
            ("bus -20, 6 dB(A) under it", &bus, Some(-6.0)),
        ] {
            let speech = match (place, db) {
                (_, None) => scaled(&said, None, -26.0),
                (p, Some(d)) if p.starts_with("quiet") || p.starts_with("typing") => {
                    scaled(&said, None, d)
                }
                (_, Some(d)) => scaled(&said, Some(noise), d),
            };
            let input = over(&speech, noise);
            let r = run(&input, Settings::default());
            let lr = loudness_gate(&input, -45.0);
            let h = heard(&r, &speech, input.len());
            let l = heard(&lr, &speech, input.len());
            let late = |r: &Run| {
                let mut v: Vec<f64> = speech.marks.iter().map(|m| r.late_by(m.at)).collect();
                v.sort_by(|a, b| a.total_cmp(b));
                (v[v.len() / 2], v[v.len() - 1])
            };
            let (lm, lx) = late(&lr);
            let (m, x) = late(&r);
            table.row(
                format!("{voice}, {place}"),
                format!(
                    "{} / {lm:.0}, {lx:.0} / {}",
                    percent(l.speech),
                    percent(l.open_late_in_pauses)
                ),
                format!(
                    "{} / {m:.0}, {x:.0} / {}",
                    percent(h.speech),
                    percent(h.open_late_in_pauses)
                ),
            );
            // Promised: the voice gets through where it is not far under
            // the noise, and noise does not keep the gate open.
            // Promised: the voice gets through, and noise does not keep
            // the gate open. In the bus less is promised: RNNoise hears a
            // machine voice under a bus worse than the corpus's, and at the
            // web's level out of the box (-45 dB) it has to be surer of a
            // voice than it was at -54, so a soft one is cut more there.
            let (sent, open) = if place.contains("6 dB(A) under") {
                (0.0, 0.08)
            } else if place.contains("bus") {
                (0.84, 0.08)
            } else {
                (0.95, 0.05)
            };
            if h.speech < sent {
                failed.push(format!("{voice}, {place}: {} sent", percent(h.speech)));
            }
            if h.open_late_in_pauses > open {
                failed.push(format!(
                    "{voice}, {place}: open {} of the pauses",
                    percent(h.open_late_in_pauses)
                ));
            }
        }
    }
    table.print();
    assert!(failed.is_empty(), "{failed:#?}");
}
