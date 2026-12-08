//! The film bot, as its binary, against a real server, with a watcher on
//! the core in the voice channel (H.264 only, as the native client): a film
//! attached where the bot is named is shown there as a share with sound,
//! deafened; every picture decodes, in order; the film's flash and beep
//! arrive together; a pause is a pause in the sound's stamps; presses play
//! on and go back; its command `/stop` makes it leave, and no ffmpeg is
//! left running.
//!
//! Needs `ffmpeg` and `ffprobe` with libx264 (to make the test film).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use openh264::decoder::Decoder;
use openh264::formats::YUVSource;
use schatter_bot_media::testing::{self, channel, wait};
use schatter_core::panel::{Block, Status};
use schatter_core::voice::{Call, Source, TrackKind, VideoCodec, VoiceEvent};
use schatter_core::wire::{ChannelKind, Frame, Message};
use schatter_core::{Event, Identity, State};

const RATE: u32 = 48_000;
const FRAME: usize = 960;

struct Bot(Child, PathBuf);

impl Drop for Bot {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = std::fs::remove_dir_all(&self.1);
    }
}

/// A test film: `seconds` long, 320×240 at 15 fps, and every 2 s one white
/// picture with 40 ms of a 2 kHz beep, as the spike's.
fn film(dir: &Path, seconds: u32) -> Vec<u8> {
    let out = dir.join("film.mp4");
    let video = format!(
        "testsrc2=s=320x240:r=15:d={seconds},drawbox=x=0:y=0:w=iw:h=ih:color=white:t=fill:enable='lt(mod(t\\,2)\\,0.06)'"
    );
    let audio = format!(
        "aevalsrc='0.05*sin(2*PI*440*t)+if(lt(mod(t,2),0.04),0.8*sin(2*PI*2000*t),0)|0.05*sin(2*PI*660*t)+if(lt(mod(t,2),0.04),0.8*sin(2*PI*2000*t),0)':s=48000:d={seconds}"
    );
    let status = Command::new("ffmpeg")
        .args([
            "-y",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            &video,
            "-f",
            "lavfi",
            "-i",
            &audio,
        ])
        .args([
            "-c:v", "libx264", "-preset", "veryfast", "-g", "30", "-pix_fmt", "yuv420p",
        ])
        .args([
            "-c:a",
            "aac",
            "-b:a",
            "96k",
            "-shortest",
            "-movflags",
            "+faststart",
        ])
        .arg(&out)
        .status()
        .expect("ffmpeg, to make the test film");
    assert!(status.success());
    std::fs::read(out).unwrap()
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

/// The first of each run of moments closer than half a second.
fn onsets(times: &[Instant]) -> Vec<Instant> {
    let mut out: Vec<Instant> = Vec::new();
    for &t in times {
        if out
            .last()
            .is_none_or(|&l| t.duration_since(l) > Duration::from_millis(500))
        {
            out.push(t);
        }
    }
    out
}

/// Processes whose parent is `pid` and whose name is `name`.
fn children(pid: u32, name: &str) -> usize {
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return 0;
    };
    dir.flatten()
        .filter_map(|e| std::fs::read_to_string(e.path().join("stat")).ok())
        .filter(|stat| {
            // pid (comm) state ppid …
            let Some(close) = stat.rfind(')') else {
                return false;
            };
            let comm = stat
                .get(stat.find('(').unwrap_or(0) + 1..close)
                .unwrap_or("");
            let ppid = stat[close + 1..].split_whitespace().nth(1);
            comm == name && ppid == Some(&pid.to_string())
        })
        .count()
}

fn author_of(state: &State, channel: &str, id: &str) -> Option<Message> {
    state
        .log(channel)?
        .messages
        .iter()
        .find(|m| m.id == id)
        .cloned()
}

async fn mention(session: &schatter_core::Session, channel: &str, bot: &str, words: &str) {
    let meta = serde_json::json!({"at": [bot]}).to_string();
    session
        .say(channel, &format!("@Reel {words}"), Some(&meta))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_film_is_shown_in_sync_paused_moved_and_stopped() {
    let server = testing::start(&[]).await;
    let (mut owner, ready) = testing::owner(&server).await;
    let lounge = channel(&ready, ChannelKind::Voice);
    let dir = std::env::temp_dir().join(format!("schatter-film-bot-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let data = film(&dir, 10);

    let code = testing::invite(&mut owner).await;
    let child = Command::new(env!("CARGO_BIN_EXE_schatter-film-bot"))
        .arg("--server")
        .arg(server.url())
        .arg("--key")
        .arg(dir.join("film.key"))
        .arg("--invite")
        .arg(&code)
        .arg("--name")
        .arg("Reel")
        .arg("--cache")
        .arg(dir.join("cache"))
        .args([
            "--width", "320", "--height", "240", "--fps", "15", "--kbit", "500",
        ])
        .spawn()
        .unwrap();
    let bot_pid = child.id();
    let _bot = Bot(child, dir.clone());
    let bot_id = wait(&mut owner, |f| match f {
        Frame::Member { member } if member.name == "Reel" => Some(member.id.clone()),
        _ => None,
    })
    .await;
    testing::mark_bot(&mut owner, &bot_id).await;
    let mo_id = Identity::generate("Mo").unwrap();
    let (mut mo, mo_ready) = testing::member(&server, &mut owner, &mo_id).await;
    let owner_task = tokio::spawn(async move { while owner.next().await.is_some() {} });
    let mut mo_state = State::new(mo_ready);
    let mut call = Call::join_with_video(&mo.handle(), &lounge, &[VideoCodec::H264])
        .await
        .unwrap();
    let screen = Source::Screen(bot_id.clone());

    let entry = testing::upload(
        &server,
        &mut mo,
        &lounge,
        "Test film.mp4",
        "video/mp4",
        &data,
    )
    .await;
    let meta = serde_json::json!({"at": [bot_id], "files": [entry]}).to_string();

    let mut decoder = Decoder::new().unwrap();
    let mut opus = opus::Decoder::new(RATE, opus::Channels::Stereo).unwrap();
    let mut pcm = vec![0f32; FRAME * 2];
    let (mut video, mut audio) = (None, None);
    let mut pictures: Vec<Instant> = Vec::new();
    // Before the first keyframe a watcher gets the pictures that depend on
    // one it never had; after it, none may fail.
    let mut undecodable = 0usize;
    let mut before_keyframe = 0usize;
    let mut decoded = 0usize;
    let mut not_contiguous = 0usize;
    let mut sizes = Vec::new();
    let mut flashes: Vec<Instant> = Vec::new();
    let mut beeps: Vec<Instant> = Vec::new();
    let mut sound: Vec<(Instant, u64)> = Vec::new();
    let mut statuses: Vec<(Status, String)> = Vec::new();
    let mut panel_id: Option<String> = None;
    let (mut mo_up, mut asked, mut watching, mut deafened) = (false, false, false, false);
    let mut paused_at: Option<Instant> = None;
    let (mut played_on, mut went_back, mut stopped, mut left) = (false, false, false, false);
    let mut back_at: Option<Instant> = None;
    let mut told_stop = false;
    let deadline = Instant::now() + Duration::from_secs(90);
    while !(left && told_stop) {
        assert!(
            Instant::now() < deadline,
            "pictures {}, sound {}, watching {watching}, statuses {statuses:?}",
            pictures.len(),
            sound.len()
        );
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(50)) => {}
            e = mo.next() => match e {
                Some(Event::Frame(f)) => {
                    mo_state.apply(&f);
                    match &f {
                        Frame::VoiceState { state } if state.user == bot_id => {
                            deafened |= state.deafened && state.channel.is_some();
                            if state.screen && !watching {
                                watching = true;
                                call.watch(&bot_id, true).await.unwrap();
                            }
                            if stopped && state.channel.is_none() {
                                left = true;
                            }
                        }
                        Frame::Message { m: Message { id, channel, .. } }
                        | Frame::Edited { id, channel, .. } => {
                            if let Some(m) = author_of(&mo_state, channel, id).filter(|m| m.author == bot_id)
                                && let Some(panel) = mo_state.panel(&m)
                            {
                                panel_id = Some(m.id.clone());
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
                Some(VoiceEvent::Track { track, kind, source }) if source == screen => match kind {
                    TrackKind::Video => video = Some(track),
                    TrackKind::Audio => audio = Some(track),
                },
                Some(VoiceEvent::Video { track, data, contiguous, .. }) if Some(track) == video => {
                    let at = Instant::now();
                    pictures.push(at);
                    not_contiguous += usize::from(!contiguous);
                    match decoder.decode(&data) {
                        Ok(Some(yuv)) => {
                            decoded += 1;
                            let (w, h) = yuv.dimensions();
                            if sizes.last() != Some(&(w, h)) {
                                sizes.push((w, h));
                            }
                            let stride = yuv.strides().0;
                            let y = yuv.y();
                            let (mut sum, mut n) = (0u64, 0u64);
                            for row in (0..h).step_by(8) {
                                for col in (0..w).step_by(8) {
                                    sum += u64::from(y[row * stride + col]);
                                    n += 1;
                                }
                            }
                            if n > 0 && sum / n > 200 {
                                flashes.push(at);
                            }
                        }
                        Ok(None) => {}
                        Err(_) if decoded == 0 => before_keyframe += 1,
                        Err(_) => {
                            undecodable += 1;
                            call.request_keyframe(track);
                        }
                    }
                }
                Some(VoiceEvent::Audio { track, data, time, .. }) if Some(track) == audio => {
                    let at = Instant::now();
                    sound.push((at, time));
                    if let Ok(n) = opus.decode_float(&data, &mut pcm, false) {
                        let left: Vec<f32> = pcm[..n * 2].chunks_exact(2).map(|c| c[0]).collect();
                        let energy: f32 = left.iter().map(|x| x * x).sum::<f32>() / left.len().max(1) as f32;
                        if energy > 0.05 && purity(&left, 2000.0) > 0.5 {
                            beeps.push(at);
                        }
                    }
                }
                Some(VoiceEvent::Closed(why)) => panic!("mo's call: {why}"),
                _ => {}
            },
        }
        if mo_up && !asked {
            asked = true;
            mo.say(&lounge, "@Reel", Some(&meta)).await.unwrap();
        }
        // Five seconds of sound in: pause by words; after three, play on
        // by a press; a second later, back 30 s by a press (to the start).
        if sound.len() >= 250 && paused_at.is_none() {
            paused_at = Some(Instant::now());
            mention(&mo, &lounge, &bot_id, "pause").await;
        }
        if !played_on && paused_at.is_some_and(|t| t.elapsed() > Duration::from_secs(3)) {
            played_on = true;
            let id = panel_id.clone().expect("a panel to press");
            mo.handle().press(&lounge, &id, "play").await.unwrap();
        }
        if played_on && !went_back && sound.len() >= 300 {
            went_back = true;
            back_at = Some(Instant::now());
            let id = panel_id.clone().unwrap();
            mo.handle().press(&lounge, &id, "back").await.unwrap();
        }
        // Four more seconds after going back: stop.
        if back_at.is_some_and(|t| t.elapsed() > Duration::from_secs(4)) && !stopped {
            stopped = true;
            assert_eq!(
                children(bot_pid, "ffmpeg"),
                2,
                "two decoders while it plays"
            );
            // Stopped by its command, declared once it was marked.
            let run = schatter_core::command::Run::new(bot_id.clone(), "stop");
            mo.say(&lounge, "/stop", Some(&run.to_meta().unwrap()))
                .await
                .unwrap();
        }
    }
    owner_task.abort();

    assert!(deafened, "it joined deafened");
    assert_eq!(sizes, [(320, 240)], "the picture as asked");
    assert_eq!(undecodable, 0, "every picture after the first decodes");
    assert!(
        before_keyframe <= 15,
        "{before_keyframe} pictures before the first keyframe"
    );
    assert_eq!(not_contiguous, 0, "nothing lost");
    // 5 + 1 + 4 seconds at 15 a second, give or take the starts.
    assert!(pictures.len() >= 130, "{} pictures", pictures.len());

    // Picture and sound together: each flash with the nearest beep.
    let flashes = onsets(&flashes);
    let beeps = onsets(&beeps);
    let mut apart: Vec<f64> = flashes
        .iter()
        .filter_map(|f| {
            let b = beeps
                .iter()
                .min_by_key(|b| if **b > *f { **b - *f } else { *f - **b })?;
            let d = if *b > *f {
                -(*b - *f).as_secs_f64()
            } else {
                (*f - *b).as_secs_f64()
            };
            (d.abs() < 0.5).then_some(d * 1000.0)
        })
        .collect();
    apart.sort_by(f64::total_cmp);
    assert!(
        apart.len() >= 4,
        "flashes {}, beeps {}, paired {apart:?}",
        flashes.len(),
        beeps.len()
    );
    let median = apart[apart.len() / 2];
    assert!(
        median.abs() < 40.0,
        "flash and beep {median} ms apart: {apart:?}"
    );
    eprintln!(
        "MEASURED pictures {} (before the first keyframe {before_keyframe}), sound frames {}, flash minus beep ms {apart:?}",
        pictures.len(),
        sound.len()
    );

    // The sound's stamps: one frame apart, but for the pause (at least its
    // three seconds) and the jump back (a new start, never back in time).
    let steps: Vec<u64> = sound
        .windows(2)
        .map(|w| w[1].1.wrapping_sub(w[0].1))
        .collect();
    let odd: Vec<u64> = steps
        .iter()
        .copied()
        .filter(|s| s.abs_diff(FRAME as u64) > 1)
        .collect();
    assert!(
        odd.iter().any(|s| *s >= 3 * RATE as u64),
        "the pause is stamped as one: {odd:?}"
    );
    assert!(
        odd.iter().all(|s| *s < u64::MAX / 2),
        "never back in time: {odd:?}"
    );
    assert!(odd.len() <= 4, "few breaks in the stamps: {odd:?}");
    // Nothing came during the pause.
    let paused_at = paused_at.unwrap();
    let quiet = sound
        .iter()
        .filter(|s| {
            s.0 > paused_at + Duration::from_millis(500)
                && s.0 < paused_at + Duration::from_millis(2900)
        })
        .count();
    assert_eq!(quiet, 0, "sound while paused");

    let said = |s: Status, part: &str| statuses.iter().any(|(st, t)| *st == s && t.contains(part));
    assert!(said(Status::Busy, "Showing in"), "{statuses:?}");
    assert!(said(Status::Idle, "Paused"), "{statuses:?}");
    assert!(said(Status::Done, "Stopped"), "{statuses:?}");

    // The decoders went with the film.
    let end = Instant::now() + Duration::from_secs(5);
    while children(bot_pid, "ffmpeg") > 0 && Instant::now() < end {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(children(bot_pid, "ffmpeg"), 0, "ffmpeg left running");
    call.leave().await;
}
