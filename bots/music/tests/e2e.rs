//! The music bot, as its binary, against a real server, with a listener on
//! the core in the voice channel: a file attached where the bot is named
//! is played there, deafened, in order and in time, and it is the file's
//! sound; a pause (by words) is a pause in the stamps, and a press of the
//! panel's button plays on; someone who is not in the call cannot pause
//! it; the panel says what happens and how far along; "stop" makes it
//! leave when given as its command.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use schatter_bot_media::testing::{self, channel, wait};
use schatter_core::panel::{Block, Progress, Status};
use schatter_core::voice::{Call, Source, VoiceEvent};
use schatter_core::wire::{ChannelKind, Frame, Message};
use schatter_core::{Event, Identity, Session, State};

const RATE: u32 = 48_000;
const FRAME: usize = 960;
const TONE: f32 = 660.0;

struct Bot(Child, PathBuf);

impl Drop for Bot {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = std::fs::remove_dir_all(&self.1);
    }
}

/// A WAV file of a tone, mono, 44.1 kHz (so it is resampled).
fn wav(seconds: f32) -> Vec<u8> {
    let rate = 44_100u32;
    let n = (rate as f32 * seconds) as u32;
    let mut out = Vec::new();
    out.extend(b"RIFF");
    out.extend((36 + n * 2).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.extend((rate * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend((n * 2).to_le_bytes());
    for i in 0..n {
        let s = 0.4 * (std::f32::consts::TAU * TONE * i as f32 / rate as f32).sin();
        out.extend(((s * 32767.0) as i16).to_le_bytes());
    }
    out
}

/// Power of `freq` against all the power there is (Goertzel).
fn purity(pcm: &[f32], freq: f32) -> f32 {
    let coeff = 2.0 * (std::f32::consts::TAU * freq / RATE as f32).cos();
    let (mut s1, mut s2) = (0.0f32, 0.0f32);
    for &x in pcm {
        let s = x + coeff * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    let energy: f32 = pcm.iter().map(|x| x * x).sum();
    if energy == 0.0 {
        return 0.0;
    }
    2.0 * (s1 * s1 + s2 * s2 - coeff * s1 * s2) / (pcm.len() as f32 * energy)
}

async fn mention(session: &Session, channel: &str, bot: &str, words: &str) {
    let meta = serde_json::json!({"at": [bot]}).to_string();
    session
        .say(channel, &format!("@Tuner {words}"), Some(&meta))
        .await
        .unwrap();
}

fn author_of(state: &State, channel: &str, id: &str) -> Option<String> {
    state
        .log(channel)?
        .messages
        .iter()
        .find(|m| m.id == id)
        .map(|m| m.author.clone())
}

struct Heard {
    /// Arrival, stamp, bytes.
    frames: Vec<(Instant, u64, Vec<u8>)>,
    all_contiguous: bool,
}

#[tokio::test]
async fn music_is_played_paused_by_who_may_and_stopped() {
    let server = testing::start(&[]).await;
    let (mut owner, ready) = testing::owner(&server).await;
    let lounge = channel(&ready, ChannelKind::Voice);
    let dir = std::env::temp_dir().join(format!(
        "schatter-music-bot-{}",
        std::process::id() ^ Instant::now().elapsed().subsec_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let key = dir.join("music.key");
    let code = testing::invite(&mut owner).await;
    let child = Command::new(env!("CARGO_BIN_EXE_schatter-music-bot"))
        .arg("--server")
        .arg(server.url())
        .arg("--key")
        .arg(&key)
        .arg("--invite")
        .arg(&code)
        .arg("--name")
        .arg("Tuner")
        .arg("--idle-secs")
        .arg("60")
        .spawn()
        .unwrap();
    let _bot = Bot(child, dir);
    let bot_id = wait(&mut owner, |f| match f {
        Frame::Member { member } if member.name == "Tuner" => Some(member.id.clone()),
        _ => None,
    })
    .await;
    testing::mark_bot(&mut owner, &bot_id).await;

    let mo_id = Identity::generate("Mo").unwrap();
    let (mut mo, mo_ready) = testing::member(&server, &mut owner, &mo_id).await;
    let mut mo_state = State::new(mo_ready);
    let mut call = Call::join(&mo.handle(), &lounge).await.unwrap();
    let voice = Source::Voice(bot_id.clone());

    // Four seconds of a tone, attached where Mo names the bot.
    let entry = testing::upload(
        &server,
        &mut mo,
        &lounge,
        "A tone.wav",
        "audio/wav",
        &wav(4.0),
    )
    .await;
    let meta = serde_json::json!({"at": [bot_id], "files": [entry]}).to_string();

    let mut heard = Heard {
        frames: Vec::new(),
        all_contiguous: true,
    };
    let mut track = None;
    let mut asked = false;
    let mut deafened = false;
    let mut owner_tried = false;
    let mut paused_at: Option<Instant> = None;
    let mut played_on = false;
    let mut stopped = false;
    let mut left = false;
    let mut refused_owner = false;
    let mut statuses: Vec<(Status, String)> = Vec::new();
    // How far along, with the status beside it, in the order shown.
    let mut progress: Vec<(Status, Progress)> = Vec::new();
    let mut panel_id: Option<String> = None;
    let mut mo_up = false;
    let deadline = Instant::now() + Duration::from_secs(45);
    let mut told_stop = false;
    while !(left && told_stop) {
        assert!(
            Instant::now() < deadline,
            "frames {}, paused {paused_at:?}, played on {played_on}, stopped {stopped}, statuses {statuses:?}",
            heard.frames.len()
        );
        let n = heard.frames.len();
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(50)) => {}
            e = owner.next() => match e {
                Some(Event::Frame(Frame::Message { m })) if m.author == bot_id && m.content.contains("Only someone") => {
                    refused_owner = true;
                }
                Some(Event::Closed(why)) => panic!("{why:?}"),
                _ => {}
            },
            e = mo.next() => match e {
                Some(Event::Frame(f)) => {
                    mo_state.apply(&f);
                    match &f {
                        Frame::VoiceState { state } if state.user == bot_id => {
                            deafened |= state.deafened && state.channel.is_some();
                            if stopped && state.channel.is_none() {
                                left = true;
                            }
                        }
                        Frame::Message { m: Message { id, channel, .. } }
                        | Frame::Edited { id, channel, .. }
                            if author_of(&mo_state, channel, id).as_deref() == Some(bot_id.as_str()) =>
                        {
                            let m = mo_state.log(channel).and_then(|l| l.messages.iter().find(|m| m.id == *id)).cloned();
                            if let Some(panel) = m.and_then(|m| mo_state.panel(&m)) {
                                panel_id = Some(id.clone());
                                let status = panel.blocks.iter().find_map(|b| match b {
                                    Block::Status { state, .. } => Some(*state),
                                    _ => None,
                                });
                                if let (Some(status), Some(p)) = (status, panel.progress_block()) {
                                    progress.push((status, *p));
                                }
                                for block in &panel.blocks {
                                    if let Block::Status { state, text } = block {
                                        told_stop |= *state == Status::Done && text.contains("Stopped");
                                        statuses.push((*state, text.clone()));
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                    call.signal(&f);
                }
                Some(Event::Closed(why)) => panic!("{why:?}"),
                _ => {}
            },
            e = call.next() => match e {
                Some(VoiceEvent::Connected) => mo_up = true,
                Some(VoiceEvent::Track { track: t, source, .. }) if source == voice => track = Some(t),
                Some(VoiceEvent::Audio { track: t, data, time, contiguous }) if Some(t) == track => {
                    heard.all_contiguous &= contiguous || heard.frames.is_empty();
                    heard.frames.push((Instant::now(), time, data.to_vec()));
                }
                Some(VoiceEvent::Closed(why)) => panic!("mo's call: {why}"),
                _ => {}
            },
        }
        if mo_up && !asked {
            asked = true;
            mo.say(&lounge, "@Tuner", Some(&meta)).await.unwrap();
        }
        // A second in: the owner, who is not in the call, may not pause.
        if n >= 50 && !owner_tried {
            owner_tried = true;
            mention(&owner, &lounge, &bot_id, "pause").await;
        }
        // Two seconds in: Mo pauses by words, and plays on after more than the two
        // seconds the panel waits between edits, so the pause is shown.
        if n >= 100 && paused_at.is_none() {
            paused_at = Some(Instant::now());
            mention(&mo, &lounge, &bot_id, "pause").await;
        }
        if !played_on && paused_at.is_some_and(|t| t.elapsed() > Duration::from_millis(2500)) {
            played_on = true;
            // Played on by a press of the panel's button, not by words.
            let id = panel_id.clone().expect("a panel to press");
            mo.handle().press(&lounge, &id, "play").await.unwrap();
        }
        // The tone is over (four seconds): stop.
        if played_on
            && !stopped
            && heard.frames.len() >= 195
            && heard
                .frames
                .last()
                .is_some_and(|f| f.0.elapsed() > Duration::from_millis(500))
        {
            stopped = true;
            // Stopped by its command, declared once it was marked.
            let run = schatter_core::command::Run::new(bot_id.clone(), "stop");
            mo.say(&lounge, "/stop", Some(&run.to_meta().unwrap()))
                .await
                .unwrap();
        }
    }

    assert!(deafened, "it joined deafened");
    assert!(refused_owner, "the owner, not in the call, was told no");
    assert!(heard.all_contiguous, "nothing lost");
    let frames = &heard.frames;
    // Four seconds, give or take the resampler's edge.
    assert!(
        (195..=205).contains(&frames.len()),
        "{} frames",
        frames.len()
    );

    // Stamps: one frame apart, but for one pause of at least a second.
    let steps: Vec<u64> = frames
        .windows(2)
        .map(|w| w[1].1.wrapping_sub(w[0].1))
        .collect();
    let odd: Vec<u64> = steps
        .iter()
        .copied()
        .filter(|s| s.abs_diff(FRAME as u64) > 1)
        .collect();
    assert_eq!(odd.len(), 1, "one pause, the rest one frame apart: {odd:?}");
    assert!(
        odd[0] >= RATE as u64,
        "the pause is stamped as one: {odd:?}"
    );

    // In time: every run between pauses arrives at 50 frames a second.
    let pause_at = steps
        .iter()
        .position(|s| s.abs_diff(FRAME as u64) > 1)
        .unwrap();
    for run in [&frames[..=pause_at], &frames[pause_at + 1..]] {
        let span = run.last().unwrap().0 - run.first().unwrap().0;
        let expected = Duration::from_millis(20 * (run.len() as u64 - 1));
        let off = span.as_secs_f64() - expected.as_secs_f64();
        assert!(
            off.abs() < 0.12,
            "{} frames in {span:?}, not {expected:?}",
            run.len()
        );
        // And none held back long: no gap between arrivals over 100 ms.
        let worst = run.windows(2).map(|w| w[1].0 - w[0].0).max().unwrap();
        assert!(worst < Duration::from_millis(100), "a gap of {worst:?}");
    }

    // It is the tone, in stereo.
    let mut decoder = opus::Decoder::new(RATE, opus::Channels::Stereo).unwrap();
    let mut pcm = vec![0f32; FRAME * 2];
    let mut clean = 0;
    for (_, _, data) in &frames[10..frames.len() - 10] {
        assert_eq!(decoder.decode_float(data, &mut pcm, false).unwrap(), FRAME);
        let left: Vec<f32> = pcm.chunks_exact(2).map(|c| c[0]).collect();
        if purity(&left, TONE) > 0.8 {
            clean += 1;
        }
    }
    assert!(
        clean * 10 >= (frames.len() - 20) * 9,
        "{clean} clean of {}",
        frames.len() - 20
    );

    // The panel said it played, that it was paused, and that it stopped.
    let said = |s: Status, part: &str| statuses.iter().any(|(st, t)| *st == s && t.contains(part));
    assert!(said(Status::Busy, "Playing in"), "{statuses:?}");
    assert!(said(Status::Idle, "Paused"), "{statuses:?}");
    assert!(said(Status::Done, "Stopped"), "{statuses:?}");
    // How far along: of the track's four seconds, counted on by the
    // clients while it plays, standing while it is paused.
    assert!(
        progress
            .iter()
            .any(|(s, p)| *s == Status::Busy && p.of == 4 && p.since.is_some()),
        "{progress:?}"
    );
    assert!(
        progress
            .iter()
            .any(|(s, p)| *s == Status::Idle && p.since.is_none() && p.at >= 1),
        "{progress:?}"
    );
    call.leave().await;
}
