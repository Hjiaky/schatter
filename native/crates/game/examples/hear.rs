//! What pool sounds like, to a WAV file: each sound once, loud and soft,
//! then a break, frame by frame as the window would play it.
//!
//!   cargo run -p schatter-game --example hear -- pool.wav

use std::io::Write;

use schatter_game::sound::{Bank, Kind, RATE};
use schatter_game::{Ends, Game, POOL, input};

/// Milliseconds between frames, as the window draws them.
const FRAME_MS: usize = 16;

fn main() -> Result<(), String> {
    let path = std::env::args().nth(1).ok_or("usage: hear <file.wav>")?;
    let bank = Bank::new();
    let mut out = vec![0f32; RATE as usize / 4];
    let at = |out: &mut Vec<f32>, ms: usize, kind: Kind, n: usize, gain: f32| {
        let start = ms * RATE as usize / 1000;
        let clip = bank.clip(kind, n);
        if out.len() < start + clip.len() {
            out.resize(start + clip.len(), 0.0);
        }
        for (to, from) in out[start..].iter_mut().zip(clip.iter()) {
            *to += from * gain;
        }
    };

    // Each sound, at full volume and then soft.
    let mut ms = 250;
    for kind in Kind::ALL {
        for gain in [1.0, 0.35] {
            at(&mut out, ms, kind, 0, gain);
            ms += 450;
        }
    }

    // A break at full power, through the module and the host's limits.
    // (Only the rates are lifted: this runs faster than the clock.)
    let ends = Ends {
        sounds_burst: 1000,
        sounds_per_second: 1_000_000,
        ..Ends::default()
    };
    let mut game = Game::start_with(POOL, 2, Some(0), ends)?;
    let mut now = 0i64;
    game.frame(now);
    for _ in 0..8 {
        game.input(input::KEY, 0, 0, input::UP_KEY);
    }
    let shot = game.input(input::KEY, 0, 0, input::SPACE).messages;
    let start = ms + 500;
    let mut played = 0;
    let mut heard = 0;
    for message in shot {
        for sound in game.message(0, &message).sounds {
            played += 1;
            at(&mut out, start, sound.kind, played, sound.gain());
        }
    }
    for frame in 1..(8000 / FRAME_MS) {
        now += FRAME_MS as i64;
        for sound in game.frame(now).sounds {
            played += 1;
            heard = frame * FRAME_MS;
            at(&mut out, start + heard, sound.kind, played, sound.gain());
        }
    }
    if let Some(dead) = game.dead() {
        return Err(dead.into());
    }
    println!("{played} sounds; the last {heard} ms after the shot");
    write_wav(&path, &out).map_err(|e| e.to_string())
}

/// Mono, 16 bits, at [`RATE`].
fn write_wav(path: &str, pcm: &[f32]) -> std::io::Result<()> {
    let data = (pcm.len() * 2) as u32;
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?; // PCM
    f.write_all(&1u16.to_le_bytes())?; // mono
    f.write_all(&RATE.to_le_bytes())?;
    f.write_all(&(RATE * 2).to_le_bytes())?;
    f.write_all(&2u16.to_le_bytes())?;
    f.write_all(&16u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&data.to_le_bytes())?;
    for s in pcm {
        let s = (s.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16;
        f.write_all(&s.to_le_bytes())?;
    }
    f.flush()
}
