//! Question 2 and 4: a bot on the core shares a film into a voice channel,
//! picture (H.264) and sound (Opus) as a screen share; a second program on
//! the core watches through the server. And a test of what a long stay in
//! a busy channel does to the bot's connection (`churn`).

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc as std_mpsc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use openh264::Timestamp;
use openh264::decoder::Decoder as H264Decoder;
use openh264::encoder::{
    BitRate, Complexity, Encoder as H264Encoder, EncoderConfig, FrameRate, FrameType,
    IntraFramePeriod, Profile, RateControlMode, SpsPpsStrategy, UsageType,
};
use openh264::formats::{YUVSlices, YUVSource};
use schatter_core::voice::{Call, Source, TrackId, TrackKind, VideoCodec, VoiceEvent};
use schatter_core::{Event, Session};
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::audio::{self, FRAME, RATE};
use crate::stats::{self, Got, Sent};

pub struct Opts {
    pub file: PathBuf,
    pub seconds: f64,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub kbit: u32,
    /// A keyframe every this many pictures; without, only first and on request.
    pub gop: Option<u32>,
    /// (when, for how long) in seconds: picture and sound stop, then go on.
    pub pause: Option<(f64, f64)>,
    /// During the pause, send encoded silence on the screen's sound (and no
    /// pictures) instead of nothing, so that its timestamps keep up with time.
    pub pause_silence: bool,
    pub browser: bool,
    pub server_args: Vec<String>,
}

struct Encoded {
    data: Vec<u8>,
    keyframe: bool,
    /// The picture's number in the film.
    index: usize,
}

/// The ffmpeg that decodes (a separate process, so its CPU is counted apart).
fn ffmpeg(args: &[&str]) -> Result<std::process::Child> {
    Command::new("ffmpeg")
        .args(["-nostdin", "-loglevel", "error"])
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .context("starting ffmpeg (is it installed?)")
}

/// Pictures from ffmpeg, encoded with OpenH264 as the core sends them:
/// constrained baseline, Annex B.
fn video_thread(
    mut out: std::process::ChildStdout,
    o: (u32, u32, u32, u32, Option<u32>),
    keyframe: Arc<AtomicBool>,
    tx: std_mpsc::SyncSender<Encoded>,
) -> Result<Value> {
    let (w, h, fps, kbit, gop) = o;
    let config = EncoderConfig::new()
        .usage_type(UsageType::CameraVideoRealTime)
        .profile(Profile::Baseline)
        .rate_control_mode(RateControlMode::Bitrate)
        .bitrate(BitRate::from_bps(kbit * 1000))
        .max_frame_rate(FrameRate::from_hz(fps as f32))
        .skip_frames(false)
        .sps_pps_strategy(SpsPpsStrategy::ConstantId)
        .intra_frame_period(IntraFramePeriod::from_num_frames(gop.unwrap_or(0)))
        .complexity(Complexity::Medium)
        .num_threads(1);
    let mut enc = H264Encoder::with_api_config(openh264::OpenH264API::from_source(), config)?;
    let (wu, hu) = (w as usize, h as usize);
    let size = wu * hu * 3 / 2;
    let mut frame = vec![0u8; size];
    let began = stats::thread_cpu();
    let (mut n, mut bytes, mut keyframes, mut skipped) = (0usize, 0usize, 0usize, 0usize);
    let mut biggest = 0usize;
    let mut encode_ms = Vec::new();
    while out.read_exact(&mut frame).is_ok() {
        let (y, chroma) = frame.split_at(wu * hu);
        let (u, v) = chroma.split_at((wu / 2) * (hu / 2));
        let source = YUVSlices::new((y, u, v), (wu, hu), (wu, wu / 2, wu / 2));
        let want = keyframe.swap(false, Ordering::AcqRel);
        if want && n > 0 {
            enc.force_intra_frame();
        }
        let t = Instant::now();
        let stream = enc.encode_at(
            &source,
            Timestamp::from_millis((n as u64 * 1000) / fps as u64),
        )?;
        encode_ms.push(t.elapsed().as_secs_f64() * 1000.0);
        let index = n;
        n += 1;
        if stream.frame_type() == FrameType::Skip {
            skipped += 1;
            continue;
        }
        let key = matches!(stream.frame_type(), FrameType::IDR | FrameType::I);
        let data = stream.to_vec();
        bytes += data.len();
        biggest = biggest.max(data.len());
        keyframes += key as usize;
        if tx
            .send(Encoded {
                data,
                keyframe: key,
                index,
            })
            .is_err()
        {
            break;
        }
    }
    let cpu = stats::thread_cpu() - began;
    Ok(json!({
        "pictures": n,
        "skipped": skipped,
        "keyframes": keyframes,
        "largest_frame_bytes": biggest,
        "kbit_per_s": if n > 0 { bytes as f64 * 8.0 / 1000.0 / (n as f64 / fps as f64) } else { 0.0 },
        "encode_cpu_s": cpu,
        "encode_cpu_percent_of_one_core": if n > 0 { 100.0 * cpu / (n as f64 / fps as f64) } else { 0.0 },
        "encode_ms_per_picture": stats::percentiles(encode_ms),
    }))
}

/// Sound from ffmpeg, as stereo Opus frames of 20 ms.
fn audio_thread(
    mut out: std::process::ChildStdout,
    tx: std_mpsc::SyncSender<Vec<u8>>,
) -> Result<Value> {
    let mut enc = audio::music_encoder(128_000)?;
    let mut raw = vec![0u8; FRAME * 2 * 4];
    let mut pcm = vec![0f32; FRAME * 2];
    let mut buf = vec![0u8; 4000];
    let began = stats::thread_cpu();
    let mut n = 0usize;
    while out.read_exact(&mut raw).is_ok() {
        for (s, b) in pcm.iter_mut().zip(raw.chunks_exact(4)) {
            *s = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        }
        let len = enc.encode_float(&pcm, &mut buf)?;
        n += 1;
        if tx.send(buf[..len].to_vec()).is_err() {
            break;
        }
    }
    let cpu = stats::thread_cpu() - began;
    Ok(json!({ "frames": n, "encode_cpu_s": cpu }))
}

/// What the watcher saw and heard of the bot's screen.
struct Watched {
    video: Vec<(Instant, usize, bool)>,
    /// When a picture that is mostly white was decoded (the film's flash).
    flashes: Vec<Instant>,
    /// When a frame of sound that is mostly the 2 kHz beep came.
    beeps: Vec<Instant>,
    audio: Vec<Got>,
    decoded: usize,
    undecodable: usize,
    keyframes_asked: usize,
    sizes: Vec<(usize, usize)>,
}

async fn watch_screen(
    mut session: Session,
    mut call: Call,
    bot: String,
    mut stop: watch::Receiver<bool>,
) -> Result<(Watched, Session, Call)> {
    let mut decoder = H264Decoder::new()?;
    let mut opus = opus::Decoder::new(RATE, opus::Channels::Stereo)?;
    let mut pcm = vec![0f32; 5760 * 2];
    let mut w = Watched {
        video: Vec::new(),
        flashes: Vec::new(),
        beeps: Vec::new(),
        audio: Vec::new(),
        decoded: 0,
        undecodable: 0,
        keyframes_asked: 0,
        sizes: Vec::new(),
    };
    let (mut video_track, mut audio_track): (Option<TrackId>, Option<TrackId>) = (None, None);
    let mut asked = false;
    let mut last_ask = Instant::now() - Duration::from_secs(5);
    loop {
        tokio::select! {
            _ = stop.changed() => break,
            event = session.next() => match event {
                Some(Event::Frame(frame)) => {
                    // The bot's share is listed in its voice state: watch it.
                    if !asked && format!("{frame:?}").contains("screen: true") && format!("{frame:?}").contains(&bot) {
                        asked = true;
                        call.watch(&bot, true).await?;
                    }
                    call.signal(&frame);
                }
                Some(Event::Closed(why)) => return Err(anyhow!("watcher closed: {why:?}")),
                None => return Err(anyhow!("watcher session ended")),
                _ => {}
            },
            event = call.next() => match event {
                Some(VoiceEvent::Track { track, kind, source: Source::Screen(u) }) if u == bot => {
                    match kind { TrackKind::Video => video_track = Some(track), TrackKind::Audio => audio_track = Some(track) }
                }
                Some(VoiceEvent::Video { track, data, contiguous, .. }) if Some(track) == video_track => {
                    let at = Instant::now();
                    w.video.push((at, data.len(), contiguous));
                    match decoder.decode(&data) {
                        Ok(Some(yuv)) => {
                            w.decoded += 1;
                            let (dw, dh) = yuv.dimensions();
                            if w.sizes.last() != Some(&(dw, dh)) { w.sizes.push((dw, dh)); }
                            let stride = yuv.strides().0;
                            let y = yuv.y();
                            let (mut sum, mut count) = (0u64, 0u64);
                            for row in (0..dh).step_by(8) {
                                for col in (0..dw).step_by(8) {
                                    sum += u64::from(y[row * stride + col]);
                                    count += 1;
                                }
                            }
                            if count > 0 && sum / count > 200 { w.flashes.push(at); }
                        }
                        Ok(None) => {}
                        Err(_) => {
                            w.undecodable += 1;
                            if last_ask.elapsed() > Duration::from_secs(1) {
                                last_ask = Instant::now();
                                w.keyframes_asked += 1;
                                call.request_keyframe(track);
                            }
                        }
                    }
                }
                Some(VoiceEvent::Audio { track, data, contiguous, time }) if Some(track) == audio_track => {
                    let at = Instant::now();
                    w.audio.push(Got { at, time, hash: stats::hash(&data), contiguous });
                    if let Ok(n) = opus.decode_float(&data, &mut pcm, false) {
                        let mono: Vec<f32> = pcm[..n * 2].chunks_exact(2).map(|c| c[0]).collect();
                        let energy: f32 = mono.iter().map(|x| x * x).sum::<f32>() / mono.len().max(1) as f32;
                        if energy > 0.05 && audio::purity(&mono, 2000.0) > 0.5 { w.beeps.push(at); }
                    }
                }
                Some(VoiceEvent::Closed(why)) => return Err(anyhow!("watcher call closed: {why}")),
                None => return Err(anyhow!("watcher call ended")),
                _ => {}
            },
        }
    }
    Ok((w, session, call))
}

/// The first of each run of events closer than `gap` together.
fn onsets(times: &[Instant], gap: Duration) -> Vec<Instant> {
    let mut out: Vec<Instant> = Vec::new();
    for &t in times {
        if out.last().is_none_or(|&l| t.duration_since(l) > gap) {
            out.push(t);
        }
    }
    out
}

pub async fn run(opts: Opts) -> Result<Value> {
    let p = crate::server::people(&opts.server_args).await?;
    let bot_id = p.bot.user_id().to_owned();
    let mut owner = p.owner;
    if opts.browser {
        let code = crate::server::invite(&mut owner).await?;
        println!("BROWSER {}/#invite={code} BOT {bot_id}", p.server.url);
    }
    let owner_task = tokio::spawn(async move { while owner.next().await.is_some() {} });

    let (stop_tx, stop_rx) = watch::channel(false);
    // The watcher takes H.264 only, as the native client does.
    let wcall = Call::join_with_video(&p.listener.handle(), &p.lounge, &[VideoCodec::H264]).await?;
    let watcher = tokio::spawn(watch_screen(p.listener, wcall, bot_id.clone(), stop_rx));

    let mut bot = p.bot;
    let mut call = Call::join_with_video(&bot.handle(), &p.lounge, &[VideoCodec::H264]).await?;
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut ready = None;
    let mut started = false;
    while ready.is_none() {
        tokio::select! {
            e = bot.next() => if let Some(Event::Frame(f)) = e { call.signal(&f); },
            e = call.next() => match e {
                Some(VoiceEvent::Connected) => {
                    if !started { started = true; call.start_screen(true).await?; }
                }
                Some(VoiceEvent::ScreenReady { audio }) => ready = Some(audio),
                Some(VoiceEvent::Closed(why)) => return Err(anyhow!("bot call closed: {why}")),
                _ => {}
            },
            _ = tokio::time::sleep(Duration::from_millis(100)) => {
                if Instant::now() > deadline { return Err(anyhow!("the share never came up")); }
            }
        }
    }
    if opts.browser {
        crate::browser_gate(&mut bot, &mut call).await?;
    }

    let file = opts.file.display().to_string();
    let scale = format!("scale={}:{}", opts.width, opts.height);
    let fps = opts.fps.to_string();
    let mut vproc = ffmpeg(&[
        "-i", &file, "-an", "-vf", &scale, "-r", &fps, "-pix_fmt", "yuv420p", "-f", "rawvideo",
        "pipe:1",
    ])?;
    let mut aproc = ffmpeg(&[
        "-i", &file, "-vn", "-ac", "2", "-ar", "48000", "-f", "f32le", "pipe:1",
    ])?;
    let (vpid, apid) = (vproc.id(), aproc.id());
    let keyframe = Arc::new(AtomicBool::new(false));
    // A few pictures ahead at most, so that a keyframe asked for comes soon.
    let (vtx, vrx) = std_mpsc::sync_channel::<Encoded>(3);
    let (atx, arx) = std_mpsc::sync_channel::<Vec<u8>>(10);
    let vout = vproc.stdout.take().ok_or(anyhow!("no ffmpeg output"))?;
    let aout = aproc.stdout.take().ok_or(anyhow!("no ffmpeg output"))?;
    let o = (opts.width, opts.height, opts.fps, opts.kbit, opts.gop);
    let kf = keyframe.clone();
    let vthread = std::thread::Builder::new()
        .name("h264".into())
        .spawn(move || video_thread(vout, o, kf, vtx))?;
    let athread = std::thread::Builder::new()
        .name("opus".into())
        .spawn(move || audio_thread(aout, atx))?;

    let keyframes_wanted = Arc::new(AtomicUsize::new(0));
    let t0 = Instant::now() + Duration::from_millis(300);
    let picture = Duration::from_secs_f64(1.0 / opts.fps as f64);
    let end = t0 + Duration::from_secs_f64(opts.seconds);
    let (mut vi, mut ai) = (0u64, 0u64);
    let mut shift = Duration::ZERO;
    let mut paused = false;
    let mut sent_audio: Vec<Sent> = Vec::new();
    let mut sent_video: Vec<(Instant, usize, bool, usize)> = Vec::new();
    let mut flash_sent = Vec::new();
    let mut beep_sent = Vec::new();
    let mut events = Vec::new();
    let mut samples = 0u64;
    let mut content_audio = 0u64;
    let silence = {
        let mut e = audio::music_encoder(128_000)?;
        let mut b = vec![0u8; 4000];
        let n = e.encode_float(&[0f32; FRAME * 2], &mut b)?;
        b.truncate(n);
        b
    };
    let window = opts.pause.filter(|_| opts.pause_silence).map(|(at, len)| {
        (
            t0 + Duration::from_secs_f64(at),
            t0 + Duration::from_secs_f64(at + len),
        )
    });
    if window.is_some() {
        paused = true;
        events.push("pause sent as silence".into());
    }
    loop {
        let vdue = t0 + picture * vi as u32 + shift;
        let adue = t0 + Duration::from_millis(20 * ai) + shift;
        let due = vdue.min(adue);
        if due >= end + shift {
            break;
        }
        if let Some((at, len)) = opts.pause
            && !paused
            && due >= t0 + Duration::from_secs_f64(at)
        {
            paused = true;
            shift += Duration::from_secs_f64(len);
            events.push(format!("pause at {at}s for {len}s"));
            continue;
        }
        while Instant::now() < due {
            tokio::select! {
                e = bot.next() => if let Some(Event::Frame(f)) = e { call.signal(&f); },
                e = call.next() => match e {
                    Some(VoiceEvent::KeyframeWanted) => {
                        keyframes_wanted.fetch_add(1, Ordering::Relaxed);
                        keyframe.store(true, Ordering::Release);
                    }
                    Some(VoiceEvent::Closed(why)) => return Err(anyhow!("bot call closed: {why}")),
                    Some(VoiceEvent::Audio { .. } | VoiceEvent::Video { .. }) => {}
                    Some(other) => events.push(format!("{:.1}s {other:?}", t0.elapsed().as_secs_f64())),
                    None => return Err(anyhow!("bot call ended")),
                },
                _ = tokio::time::sleep_until(due.into()) => {},
            }
        }
        let quiet = window.is_some_and(|(a, b)| due >= a && due < b);
        if vdue <= adue && quiet {
            vi += 1;
        } else if quiet {
            call.send_screen_audio(&silence, FRAME as u32);
            sent_audio.push(Sent {
                at: Instant::now(),
                due: adue,
                time: samples,
                hash: stats::hash(&silence),
            });
            samples += FRAME as u64;
            ai += 1;
        } else if vdue <= adue {
            let Ok(frame) = vrx.recv() else { break };
            call.send_screen_video(VideoCodec::H264, &frame.data);
            let now = Instant::now();
            // The film's flash: every 2 s, at its first picture.
            if frame.index.is_multiple_of(2 * opts.fps as usize) {
                flash_sent.push(now);
            }
            sent_video.push((now, frame.data.len(), frame.keyframe, frame.index));
            vi += 1;
        } else {
            let Ok(frame) = arx.recv() else { break };
            call.send_screen_audio(&frame, FRAME as u32);
            let now = Instant::now();
            if content_audio.is_multiple_of(100) {
                beep_sent.push(now);
            }
            content_audio += 1;
            sent_audio.push(Sent {
                at: now,
                due: adue,
                time: samples,
                hash: stats::hash(&frame),
            });
            samples += FRAME as u64;
            ai += 1;
        }
    }
    let decode_cpu =
        stats::process_cpu(vpid).unwrap_or(0.0) + stats::process_cpu(apid).unwrap_or(0.0);
    let tail = Instant::now() + Duration::from_millis(800);
    while Instant::now() < tail {
        tokio::select! {
            e = bot.next() => if let Some(Event::Frame(f)) = e { call.signal(&f); },
            _ = call.next() => {},
            _ = tokio::time::sleep_until(tail.into()) => {},
        }
    }
    drop(vrx);
    drop(arx);
    let _ = vproc.kill();
    let _ = aproc.kill();
    let video = vthread.join().map_err(|_| anyhow!("h264 panicked"))??;
    let audio_enc = athread.join().map_err(|_| anyhow!("opus panicked"))??;
    let _ = stop_tx.send(true);
    let (w, _s, wcall) = watcher.await??;
    wcall.leave().await;
    call.leave().await;
    owner_task.abort();

    // Picture and sound together: the flash and the beep are at the same
    // moment of the film. Pair each flash decoded with the nearest beep.
    let flashes = onsets(&w.flashes, Duration::from_millis(500));
    let beeps = onsets(&w.beeps, Duration::from_millis(500));
    let mut av = Vec::new();
    for f in &flashes {
        if let Some(b) = beeps.iter().min_by_key(|b| {
            if **b > *f {
                b.duration_since(*f)
            } else {
                f.duration_since(**b)
            }
        }) {
            let d = if *b > *f {
                -(b.duration_since(*f).as_secs_f64())
            } else {
                f.duration_since(*b).as_secs_f64()
            };
            if d.abs() < 0.5 {
                av.push(d * 1000.0);
            }
        }
    }
    let sent_av: Vec<f64> = flash_sent
        .iter()
        .zip(&beep_sent)
        .map(|(f, b)| {
            if f > b {
                f.duration_since(*b).as_secs_f64() * 1000.0
            } else {
                -(b.duration_since(*f).as_secs_f64() * 1000.0)
            }
        })
        .collect();
    // Picture latency: pair each picture sent with its arrival, in order
    // (the watcher gets them in order or the report says not).
    let first_video = w.video.first().map(|v| v.0);
    let vlat: Vec<f64> = match first_video {
        Some(first) => {
            let skip = sent_video
                .iter()
                .position(|s| s.0 + Duration::from_millis(200) >= first)
                .unwrap_or(0);
            sent_video[skip..]
                .iter()
                .zip(&w.video)
                .filter(|(s, g)| s.1 == g.1)
                .map(|(s, g)| g.0.saturating_duration_since(s.0).as_secs_f64() * 1000.0)
                .collect()
        }
        None => Vec::new(),
    };
    let vbytes: usize = sent_video.iter().map(|v| v.1).sum();
    let server_cpu = stats::process_cpu(p.server.child.id().unwrap_or(0));
    Ok(json!({
        "what": "film",
        "file": file,
        "size": format!("{}x{}@{}", opts.width, opts.height, opts.fps),
        "kbit_asked": opts.kbit,
        "gop": opts.gop,
        "pause": opts.pause,
        "pause_silence": opts.pause_silence,
        "screen_audio_slot": ready,
        "decode_cpu_s_ffmpeg": decode_cpu,
        "video_encode": video,
        "audio_encode": audio_enc,
        "sent": {
            "pictures": sent_video.len(),
            "keyframes": sent_video.iter().filter(|v| v.2).count(),
            "kbit_per_s": vbytes as f64 * 8.0 / 1000.0 / opts.seconds,
            "keyframes_wanted_by_server": keyframes_wanted.load(Ordering::Relaxed),
        },
        "bot_events": events,
        "watcher": {
            "pictures_got": w.video.len(),
            "not_contiguous": w.video.iter().filter(|v| !v.2).count(),
            "decoded": w.decoded,
            "undecodable": w.undecodable,
            "keyframes_asked": w.keyframes_asked,
            "sizes": w.sizes,
            "picture_latency_ms": stats::percentiles(vlat),
            "flashes_seen": flashes.len(),
            "beeps_heard": beeps.len(),
            "flash_minus_beep_on_arrival_ms": stats::percentiles(av),
            "flash_minus_beep_when_sent_ms": stats::percentiles(sent_av),
        },
        "sound_through_server": stats::report(&sent_audio, &w.audio, FRAME as u64),
        "sound_native_model": stats::native_model(&w.audio, 20.0),
        "server_cpu_s_total": server_cpu,
    }))
}

/// The bot sits in the channel while people come and go. Each arrival
/// costs every connection in the channel a line that is never taken back;
/// how many does the bot's call take before the server starts it over?
pub async fn churn(joins: usize, server_args: Vec<String>) -> Result<Value> {
    let p = crate::server::people(&server_args).await?;
    let mut owner = p.owner;
    let mut bot = p.bot;
    let mut call = Call::join(&bot.handle(), &p.lounge).await?;
    let mut people = vec![p.listener];
    // Each member may join voice 10 times at once (budget `voice`).
    for i in 0..joins.div_ceil(10) {
        let code = crate::server::invite(&mut owner).await?;
        let id = schatter_core::Identity::generate(&format!("Guest{i}"))?;
        let mut o = schatter_core::Options::new(&p.server.url);
        o.invite = Some(code);
        let (s, _) = Session::connect(&id, &o).await?;
        people.push(s);
    }
    let owner_task = tokio::spawn(async move { while owner.next().await.is_some() {} });
    let t0 = Instant::now();
    let mut closed = None;
    let mut done = 0usize;
    let mut tracks = 0usize;
    'all: for person in people.iter_mut() {
        for _ in 0..10 {
            if done >= joins {
                break 'all;
            }
            let c = Call::join(&person.handle(), &p.lounge).await?;
            // Let the server offer the bot the new line, and the bot answer.
            let until = Instant::now() + Duration::from_millis(400);
            while Instant::now() < until {
                tokio::select! {
                    e = bot.next() => if let Some(Event::Frame(f)) = e { call.signal(&f); },
                    e = person.next() => if let Some(Event::Frame(f)) = e { c.signal(&f); },
                    e = call.next() => match e {
                        Some(VoiceEvent::Track { .. }) => tracks += 1,
                        Some(VoiceEvent::Closed(why)) => { closed = Some((done, why)); break 'all; }
                        _ => {}
                    },
                    _ = tokio::time::sleep_until(until.into()) => {},
                }
            }
            c.leave().await;
            done += 1;
            // And the leave's offer, before the next join.
            let until = Instant::now() + Duration::from_millis(400);
            while Instant::now() < until {
                tokio::select! {
                    e = bot.next() => if let Some(Event::Frame(f)) = e { call.signal(&f); },
                    e = call.next() => if let Some(VoiceEvent::Closed(why)) = e { closed = Some((done, why)); break 'all; },
                    _ = tokio::time::sleep_until(until.into()) => {},
                }
            }
        }
    }
    owner_task.abort();
    Ok(json!({
        "what": "churn",
        "joins_done": done,
        "tracks_told_to_bot": tracks,
        "bot_call_closed_after_joins": closed.as_ref().map(|c| c.0),
        "closed_because": closed.map(|c| c.1),
        "seconds": t0.elapsed().as_secs_f64(),
    }))
}
