//! Question 1 and 4: a bot on the core plays a music file into a voice
//! channel; a second program on the core listens through the server.

use std::path::PathBuf;
use std::sync::mpsc as std_mpsc;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use schatter_core::Event;
use schatter_core::Session;
use schatter_core::voice::{Call, Source, TrackId, VoiceEvent};
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::audio::{self, FRAME, RATE};
use crate::stats::{self, Got, Sent};

pub struct Opts {
    pub file: PathBuf,
    pub seconds: f64,
    pub bitrate: i32,
    /// (when, for how long), seconds of play.
    pub pauses: Vec<(f64, f64)>,
    /// After a pause, stamp the next frame with the time that passed
    /// (`Call::send_voice_at`) instead of straight after the last one.
    pub stamp_gaps: bool,
    pub browser: bool,
    pub wav: Option<PathBuf>,
    pub server_args: Vec<String>,
}

/// What the listener heard of the bot.
pub struct Heard {
    pub got: Vec<Got>,
    pub pcm: Vec<f32>,
    pub tracks: Vec<String>,
}

/// Pumps a session into its call until told to stop; keeps the bot's voice.
pub async fn listen(
    mut session: Session,
    mut call: Call,
    bot: String,
    want_screen: bool,
    mut stop: watch::Receiver<bool>,
) -> Result<(Heard, Session, Call)> {
    let mut decoder = opus::Decoder::new(RATE, opus::Channels::Stereo)?;
    let mut heard = Heard {
        got: Vec::new(),
        pcm: Vec::new(),
        tracks: Vec::new(),
    };
    let mut voice: Option<TrackId> = None;
    let mut buf = vec![0f32; 5760 * 2];
    loop {
        tokio::select! {
            _ = stop.changed() => break,
            event = session.next() => match event {
                Some(Event::Frame(frame)) => { call.signal(&frame); }
                Some(Event::Closed(why)) => return Err(anyhow!("listener closed: {why:?}")),
                None => return Err(anyhow!("listener session ended")),
                _ => {}
            },
            event = call.next() => match event {
                Some(VoiceEvent::Track { track, kind, source }) => {
                    heard.tracks.push(format!("{track} {kind:?} {source:?}"));
                    let wanted = match &source {
                        Source::Voice(u) => !want_screen && *u == bot,
                        Source::Screen(u) => want_screen && *u == bot && kind == schatter_core::voice::TrackKind::Audio,
                    };
                    if wanted { voice = Some(track); }
                }
                Some(VoiceEvent::Audio { track, data, contiguous, time }) if Some(track) == voice => {
                    let at = Instant::now();
                    heard.got.push(Got { at, time, hash: stats::hash(&data), contiguous });
                    if let Ok(n) = decoder.decode_float(&data, &mut buf, false) {
                        heard.pcm.extend_from_slice(&buf[..n * 2]);
                    }
                }
                Some(VoiceEvent::Closed(why)) => return Err(anyhow!("listener call closed: {why}")),
                None => return Err(anyhow!("listener call ended")),
                _ => {}
            },
        }
    }
    Ok((heard, session, call))
}

/// The encoder's thread: the file, round and round, as Opus frames.
fn encoder(pcm: Vec<f32>, bitrate: i32, tx: std_mpsc::SyncSender<Vec<u8>>) -> Result<(f64, usize)> {
    let mut enc = audio::music_encoder(bitrate)?;
    let mut out = vec![0u8; 4000];
    let began = stats::thread_cpu();
    let mut n = 0;
    'outer: loop {
        for chunk in pcm.chunks_exact(FRAME * 2) {
            let len = enc.encode_float(chunk, &mut out)?;
            n += 1;
            if tx.send(out[..len].to_vec()).is_err() {
                break 'outer;
            }
        }
    }
    Ok((stats::thread_cpu() - began, n))
}

pub async fn run(opts: Opts) -> Result<Value> {
    let read_cpu = stats::thread_cpu();
    let read_wall = Instant::now();
    let pcm = audio::read(&opts.file)?;
    let read = json!({
        "file": opts.file.display().to_string(),
        "seconds_of_sound": pcm.len() as f64 / 2.0 / RATE as f64,
        "decode_and_resample_cpu_s": stats::thread_cpu() - read_cpu,
        "wall_s": read_wall.elapsed().as_secs_f64(),
    });
    if pcm.len() < FRAME * 2 {
        return Err(anyhow!("the file holds no sound"));
    }
    let p = crate::server::people(&opts.server_args).await?;
    let bot_id = p.bot.user_id().to_owned();

    let (stop_tx, stop_rx) = watch::channel(false);
    let listener_call = Call::join(&p.listener.handle(), &p.lounge).await?;
    let listener = tokio::spawn(listen(
        p.listener,
        listener_call,
        bot_id.clone(),
        false,
        stop_rx,
    ));
    let mut owner = p.owner;
    if opts.browser {
        let code = crate::server::invite(&mut owner).await?;
        println!("BROWSER {}/#invite={code} BOT {bot_id}", p.server.url);
    }
    // Keep the owner's session read, or the core stops reading it.
    let owner_task = tokio::spawn(async move { while owner.next().await.is_some() {} });

    let mut bot = p.bot;
    let mut call = Call::join(&bot.handle(), &p.lounge).await?;
    // Wait until media flows.
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        tokio::select! {
            e = bot.next() => if let Some(Event::Frame(f)) = e { call.signal(&f); },
            e = call.next() => match e {
                Some(VoiceEvent::Connected) => break,
                Some(VoiceEvent::Closed(why)) => return Err(anyhow!("bot call closed: {why}")),
                _ => {}
            },
            _ = tokio::time::sleep(Duration::from_millis(100)) => {
                if Instant::now() > deadline { return Err(anyhow!("bot never connected")); }
            }
        }
    }
    if opts.browser {
        crate::browser_gate(&mut bot, &mut call).await?;
    }
    // Give the listener's connection the same moment.
    let settle = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < settle {
        tokio::select! {
            e = bot.next() => if let Some(Event::Frame(f)) = e { call.signal(&f); },
            _ = call.next() => {},
            _ = tokio::time::sleep_until(settle.into()) => {},
        }
    }

    let (tx, rx) = std_mpsc::sync_channel::<Vec<u8>>(50);
    let bitrate = opts.bitrate;
    let enc = std::thread::Builder::new()
        .name("encode".into())
        .spawn(move || encoder(pcm, bitrate, tx))?;

    let frames = (opts.seconds * 50.0) as usize;
    let mut sent = Vec::with_capacity(frames);
    let mut pauses = opts.pauses.clone();
    pauses.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut pauses = pauses.into_iter().peekable();
    let t0 = Instant::now();
    let mut shift = Duration::ZERO;
    let mut samples: u64 = 0;
    let mut pause_log = Vec::new();
    let mut events = Vec::new();
    for n in 0..frames {
        let played = n as f64 * 0.02;
        if let Some(&(at, len)) = pauses.peek()
            && played >= at
        {
            pauses.next();
            let from = Instant::now();
            shift += Duration::from_secs_f64(len);
            if opts.stamp_gaps {
                samples += (len * RATE as f64) as u64;
            }
            pause_log.push(
                json!({"at_s": at, "for_s": len, "from_ms": from.duration_since(t0).as_millis()}),
            );
        }
        let due = t0 + Duration::from_millis(20 * n as u64) + shift;
        while Instant::now() < due {
            tokio::select! {
                e = bot.next() => if let Some(Event::Frame(f)) = e { call.signal(&f); },
                e = call.next() => match e {
                    Some(VoiceEvent::Closed(why)) => return Err(anyhow!("bot call closed: {why}")),
                    Some(VoiceEvent::Audio { .. }) | Some(VoiceEvent::Video { .. }) => {}
                    Some(other) => events.push(format!("{:.1}s {other:?}", t0.elapsed().as_secs_f64())),
                    None => return Err(anyhow!("bot call ended")),
                },
                _ = tokio::time::sleep_until(due.into()) => {},
            }
        }
        let Ok(frame) = rx.recv() else { break };
        if opts.stamp_gaps {
            call.send_voice_at(&frame, FRAME as u32, samples);
        } else {
            call.send_voice(&frame, FRAME as u32);
        }
        sent.push(Sent {
            at: Instant::now(),
            due,
            time: samples,
            hash: stats::hash(&frame),
        });
        samples += FRAME as u64;
    }
    // Let the last frames arrive.
    let tail = Instant::now() + Duration::from_millis(500);
    while Instant::now() < tail {
        tokio::select! {
            e = bot.next() => if let Some(Event::Frame(f)) = e { call.signal(&f); },
            _ = call.next() => {},
            _ = tokio::time::sleep_until(tail.into()) => {},
        }
    }
    drop(rx);
    let (enc_cpu, enc_frames) = enc.join().map_err(|_| anyhow!("encoder panicked"))??;
    let _ = stop_tx.send(true);
    let (heard, _ls, lcall) = listener.await??;
    lcall.leave().await;
    call.leave().await;
    owner_task.abort();

    if let Some(path) = &opts.wav {
        audio::write_wav(path, &heard.pcm)?;
    }
    let server_cpu = stats::process_cpu(p.server.child.id().unwrap_or(0));
    Ok(json!({
        "what": "music",
        "stamp_gaps": opts.stamp_gaps,
        "bitrate": opts.bitrate,
        "read": read,
        "encode": {
            "frames": enc_frames,
            "cpu_s": enc_cpu,
            "cpu_percent_of_one_core": 100.0 * enc_cpu / (enc_frames as f64 * 0.02),
        },
        "pauses": pause_log,
        "bot_events": events,
        "listener_tracks": heard.tracks,
        "through_server": stats::report(&sent, &heard.got, FRAME as u64),
        "native_model": stats::native_model(&heard.got, 20.0),
        "server_cpu_s_total": server_cpu,
    }))
}
