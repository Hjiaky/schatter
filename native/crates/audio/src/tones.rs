//! The tones of voice, as the web client plays them (`lib/tones.ts`, which
//! says what each family sounds like and why), for the desktop client and
//! the Android app. What they are made of is read from the same file, and
//! all make the same samples of it.

use std::collections::BTreeMap;
use std::sync::LazyLock;

/// One tone, by its name in lower case where it is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    Join,
    Leave,
    /// Someone starts to share their screen.
    Stream,
    /// Someone asks for attention: a bell struck twice.
    Poke,
    /// One's own microphone goes off (falling) and on again (rising), and
    /// the same for the headphones, so that a key pressed without looking
    /// is answered.
    Mute,
    Unmute,
    Deafen,
    Undeafen,
}

const RATE: f64 = 48_000.0;
/// The gain of a tone at full volume (the web client's `TONE_PEAK`).
const PEAK: f64 = 0.5;
/// A note is faded out over its last so many seconds, so that it does not
/// end in a click.
const FADE: f64 = 0.01;

#[derive(serde::Deserialize)]
struct Made {
    /// The overtones of a sound: how many times the pitch, and how loud.
    colours: BTreeMap<String, Vec<(f64, f64)>>,
    tones: BTreeMap<String, Notes>,
}

#[derive(serde::Deserialize)]
struct Notes {
    level: f64,
    notes: Vec<Note>,
}

/// See `Note` in `lib/tones.ts`.
#[derive(serde::Deserialize)]
struct Note {
    at: f64,
    colour: String,
    from: f64,
    to: f64,
    glide: f64,
    rise: f64,
    decay: f64,
    length: f64,
    amp: f64,
}

/// Part of the program, not of what anyone sends: the tests read all of it.
static MADE: LazyLock<Made> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../client/src/data/tones.json"))
        .expect("the program's own tones")
});

impl Tone {
    fn name(self) -> &'static str {
        match self {
            Tone::Join => "join",
            Tone::Leave => "leave",
            Tone::Stream => "stream",
            Tone::Poke => "poke",
            Tone::Mute => "mute",
            Tone::Unmute => "unmute",
            Tone::Deafen => "deafen",
            Tone::Undeafen => "undeafen",
        }
    }

    /// The tone at 48 kHz, at `volume` of 0 to 1.
    pub fn samples(self, volume: f32) -> Vec<f32> {
        let volume = if volume.is_finite() {
            f64::from(volume.clamp(0.0, 1.0))
        } else {
            0.0
        };
        let Some(tone) = MADE.tones.get(self.name()) else {
            return Vec::new();
        };
        let seconds = tone
            .notes
            .iter()
            .map(|n| n.at + n.length)
            .fold(0.0, f64::max);
        let mut sum = vec![0.0f64; (seconds * RATE).ceil() as usize];
        for note in &tone.notes {
            let Some(colour) = MADE.colours.get(&note.colour) else {
                continue;
            };
            let start = (note.at * RATE).round() as usize;
            let count = (note.length * RATE).round() as usize;
            let mut turns = 0.0f64;
            for (i, out) in sum.iter_mut().skip(start).take(count).enumerate() {
                let t = i as f64 / RATE;
                let envelope = if t < note.rise {
                    t / note.rise
                } else {
                    ((note.rise - t) / note.decay).exp()
                } * ((note.length - t) / FADE).min(1.0);
                let s: f64 = colour
                    .iter()
                    .map(|(ratio, amp)| amp * (std::f64::consts::TAU * ratio * turns).sin())
                    .sum();
                *out += note.amp * envelope * s;
                turns += if t < note.glide {
                    note.from * (note.to / note.from).powf(t / note.glide)
                } else {
                    note.to
                } / RATE;
            }
        }
        let loudest = sum.iter().fold(0.0f64, |max, s| max.max(s.abs()));
        let gain = if loudest > 0.0 {
            PEAK * volume * tone.level / loudest
        } else {
            0.0
        };
        sum.iter().map(|s| (s * gain) as f32).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each with how many samples it has, how loud it is (RMS at full
    /// volume, before `PEAK`) and its sample 4000. `client/scripts/
    /// tones.check.mjs` has the same numbers for the web client.
    const ALL: [(Tone, usize, f64, f64); 8] = [
        (Tone::Join, 19680, 0.11415, -0.05506),
        (Tone::Leave, 24480, 0.18846, -0.16833),
        (Tone::Stream, 40320, 0.15432, -0.03025),
        (Tone::Poke, 27841, 0.14980, -0.14844),
        (Tone::Mute, 7440, 0.15775, -0.31212),
        (Tone::Unmute, 7440, 0.16527, -0.18170),
        (Tone::Deafen, 17280, 0.18980, 0.29578),
        (Tone::Undeafen, 17280, 0.21827, 0.30717),
    ];

    #[test]
    fn every_tone_is_the_webs() {
        assert_eq!(MADE.tones.len(), ALL.len());
        for (tone, count, rms, at_4000) in ALL {
            let samples = tone.samples(1.0);
            assert_eq!(samples.len(), count, "{tone:?}");
            let sum: f64 = samples.iter().map(|s| f64::from(*s).powi(2)).sum();
            let loud = (sum / count as f64).sqrt() / PEAK;
            assert!((loud - rms).abs() < 2e-5, "{tone:?}: {loud}");
            let one = f64::from(samples[4000]) / PEAK;
            assert!((one - at_4000).abs() < 2e-5, "{tone:?}: {one}");
        }
    }

    #[test]
    fn a_tone_begins_and_ends_quietly_and_has_no_more_than_its_volume() {
        for (tone, ..) in ALL {
            let samples = tone.samples(1.0);
            assert!(samples.iter().all(|s| s.is_finite() && s.abs() <= 0.5));
            assert!(samples[0].abs() < 0.01 && samples[samples.len() - 1].abs() < 0.01);
            let half = tone.samples(0.5);
            assert!((half[4000] * 2.0 - samples[4000]).abs() < 1e-6);
            for volume in [0.0, f32::NAN, f32::INFINITY, -1.0] {
                assert!(
                    tone.samples(volume).iter().all(|s| *s == 0.0),
                    "{tone:?} {volume}"
                );
            }
        }
    }
}
