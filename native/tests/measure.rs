//! What the program costs, measured from the outside, and the web client
//! in Chromium beside it as a stand-in for the desktop app: the time from
//! start to a window with messages in it, memory after start, after
//! scrolling a long history to its beginning and after an hour's worth of
//! traffic, and the processor when idle, when a channel is busy, in a
//! call, while watching a screen and while sharing one.
//!
//! Three real servers on localhost, filled the same way for both: one with
//! a hundred members who are connected, a channel of thousands of messages
//! (some with pictures), a busy channel and a call of four who take turns
//! speaking; two smaller ones beside it. The members are made of the core.
//! A second Chromium shares a screen into the call for both to watch
//! (`measure.mjs`); then members share screens of their own, encoded
//! once beforehand, for the program to watch: larger, faster, two and six
//! at once, and one filling the screen. The program is the release build in a window on a
//! virtual display, driven with keys; it says once a second how often it
//! built its window and its rows (`TRACE drawn`).
//!
//! Memory is PSS from `/proc/<pid>/smaps_rollup`, summed over a client's
//! processes; the processor is the time those processes ran, in per cent of
//! one core. Both draw without a graphics card here (Vulkan and Chromium's
//! renderer on the CPU), which is most of what either costs while it
//! draws: the numbers compare the two and one build with the next, and say
//! little about a desktop with a GPU.
//!
//! Needs a display with a window manager, `xdotool`, and for the web
//! client a built `../client/dist` and Playwright: run `./measure.sh`.
//! `MEASURE_DISPLAY=wayland` runs the program as a Wayland client of a
//! headless Sway, not of Xvfb (see `measure.sh`).
//! `MEASURE_QUICK=1` runs a tenth of everything, to try the script itself;
//! `MEASURE_WEB=0` leaves the web client out, `MEASURE_NATIVE=0` the
//! program, `MEASURE_ONLY=watch` all but the program watching screens (`watch+quiet` with idle and the busy channel); `MEASURE_APP=FILE` measures another build of the program; `MEASURE_JSON=FILE` writes
//! every number there.

use std::collections::VecDeque;
use std::io::{BufRead, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use clap::Parser;
use schatter_audio::{FRAME, VoiceEncoder};
use schatter_core::http::{self, Limits};
use schatter_core::voice::{Call, VideoCodec, VoiceEvent};
use schatter_core::wire::{Action, ChannelKind, Frame, Request};
use schatter_core::{Event, Identity, Options, Session};
use schatter_server::Server;
use schatter_server::config::Config;
use sha2::{Digest, Sha256};
use tokio::sync::{mpsc, oneshot};

/// How much of everything: the whole, or a tenth to try the script.
struct Scale {
    members: usize,
    side_members: usize,
    long: usize,
    side: usize,
    busy: usize,
    pictures: usize,
    /// Messages to the watched channel in each third of the hour.
    third: usize,
    /// Seconds each third is played in.
    third_secs: u64,
    /// Seconds a state is held while the processor is measured.
    dwell: u64,
}

impl Scale {
    fn chosen() -> Self {
        if std::env::var_os("MEASURE_QUICK").is_some() {
            Self {
                members: 12,
                side_members: 4,
                long: 300,
                side: 100,
                busy: 60,
                pictures: 8,
                third: 100,
                third_secs: 10,
                dwell: 5,
            }
        } else {
            Self {
                members: 100,
                side_members: 20,
                long: 3000,
                side: 1000,
                busy: 200,
                pictures: 40,
                third: 1000,
                third_secs: 60,
                dwell: 20,
            }
        }
    }
}

// ---------------------------------------------------------------- servers

/// A server without its limits per address: every member comes from here.
async fn serve(dir: &Path, name: &str) -> (SocketAddr, String, oneshot::Sender<()>) {
    // A port for the calls that a browser can be told: free now.
    let voice = std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let args = vec![
        "schatter".to_owned(),
        "--listen=127.0.0.1:0".to_owned(),
        format!("--voice-port={voice}"),
        // A browser with a window sends its media from the machine's own
        // address, not from the loopback one: the server is reached on both.
        // Nothing leaves the machine either way.
        format!(
            "--voice-ip=127.0.0.1{}",
            own_address().map_or_else(String::new, |a| format!(",{a}"))
        ),
        format!("--data-dir={}", dir.display()),
        "--guest-mode=off".to_owned(),
        format!("--name={name}"),
        "--max-connects-per-minute=0".to_owned(),
        "--max-connections-per-ip=0".to_owned(),
    ];
    let server = Server::bind(Config::parse_from(args)).await.unwrap();
    let addr = server.addr;
    let claim = server
        .claim_token
        .clone()
        .expect("a new server has a claim");
    let (stop, stopped) = oneshot::channel::<()>();
    tokio::spawn(async move {
        let _ = server
            .serve(async {
                let _ = stopped.await;
            })
            .await;
    });
    (addr, claim, stop)
}

/// The address this machine has on its network, if it has one: what a
/// socket would send from. Asking sends nothing.
fn own_address() -> Option<std::net::IpAddr> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("198.51.100.1:9").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

// ---------------------------------------------------------------- members

/// What a member is asked to do.
enum Do {
    Say {
        channel: String,
        text: String,
        meta: Option<String>,
        said: Option<oneshot::Sender<String>>,
    },
    React {
        channel: String,
        id: String,
        emoji: &'static str,
    },
    Edit {
        channel: String,
        id: String,
        text: String,
    },
    Delete {
        channel: String,
        id: String,
    },
    /// Joins the call and speaks in turns of two seconds, `turn` of four.
    Voice {
        channel: String,
        turn: u64,
    },
    /// Watches whoever shares.
    Watch(String),
    /// Joins the call and says nothing.
    Join {
        channel: String,
    },
    /// Shares a screen: this one, round and round.
    Share(Arc<Stream>),
    Unshare,
    Leave,
}

/// A screen as a member shares it: H.264 encoded once, before it is
/// measured, and sent round and round at its rate. Each round begins with
/// a whole picture, and so does the next frame when a viewer asks for one.
struct Stream {
    frames: Vec<Vec<u8>>,
    fps: f64,
}

/// What a shared screen shows, as the browser's stand-in does
/// (`measure.mjs`): a dark ground, a disc that goes round, and beside it
/// lines of something like text and a bar that grows with each picture.
fn screen_picture(width: u32, height: u32, n: u32) -> schatter_video::Picture {
    let (w, h) = (width as usize, height as usize);
    let mut bgra = vec![0u8; w * h * 4];
    let (t, wf, hf) = (n as f32 / 40.0, w as f32, h as f32);
    let (cx, cy, r) = (
        wf / 2.0 + 0.2 * wf * t.cos(),
        0.46 * hf + 0.125 * hf * t.sin(),
        0.055 * wf,
    );
    let line = (h / 60).max(2);
    for (y, row) in bgra.chunks_exact_mut(w * 4).enumerate() {
        let yf = y as f32 + 0.5;
        let text = y < h / 3 && (y / line) % 2 == 1;
        let bar = y > h * 9 / 10 && y < h * 9 / 10 + line;
        for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (dx, dy) = (x as f32 + 0.5 - cx, yf - cy);
            let lit = dx * dx + dy * dy < r * r
                || (text && x > w / 10 && x < w * 9 / 10 && (x / (line * 3) + y / line) % 5 != 0)
                || (bar && x < (n as usize % 100) * w / 100);
            *px = if lit {
                [0xbf, 0xd2, 0xd9, 255]
            } else {
                [0x36, 0x3a, 0x2b, 255]
            };
        }
    }
    schatter_video::Picture {
        width,
        height,
        bgra,
    }
}

/// `seconds` of a screen of `width`×`height` at `fps`, encoded.
fn stream(width: u32, height: u32, fps: f64, seconds: f64) -> Stream {
    let bits = (u64::from(width) * u64::from(height) * fps as u64 / 12) as u32;
    let mut encoder = schatter_video::Encoder::new(width, height, fps as f32, bits).unwrap();
    let frames = (0..(fps * seconds) as u32)
        .map(|n| {
            encoder
                .encode(&screen_picture(width, height, n), n == 0)
                .unwrap()
        })
        .filter(|f| !f.is_empty())
        .collect();
    Stream { frames, fps }
}

#[derive(Clone)]
struct Member {
    todo: mpsc::UnboundedSender<Do>,
}

impl Member {
    fn say(&self, channel: &str, text: String, meta: Option<String>) {
        let _ = self.todo.send(Do::Say {
            channel: channel.to_owned(),
            text,
            meta,
            said: None,
        });
    }

    async fn say_for_id(&self, channel: &str, text: String) -> Option<String> {
        let (said, id) = oneshot::channel();
        let _ = self.todo.send(Do::Say {
            channel: channel.to_owned(),
            text,
            meta: None,
            said: Some(said),
        });
        id.await.ok()
    }
}

async fn next_voice(call: &mut Option<Call>) -> Option<VoiceEvent> {
    match call {
        Some(call) => call.next().await,
        None => std::future::pending().await,
    }
}

/// One member: does what it is asked, and reads what the server sends so
/// that its connection never backs up.
async fn member(mut session: Session, mut todo: mpsc::UnboundedReceiver<Do>, tone: f32) {
    let mut call: Option<Call> = None;
    let mut connected = false;
    let mut turn = 0u64;
    let mut encoder = VoiceEncoder::new().unwrap();
    let mut phase = 0f32;
    let mut spoken = 0u64;
    let mut ticks = 0u64;
    let mut quiet = false;
    // The screen shared, the frame it is at, and whether the slots came.
    let mut share: Option<(Arc<Stream>, usize)> = None;
    let mut ready = false;
    let mut video = tokio::time::interval(Duration::from_secs(3600));
    let mut tick = tokio::time::interval(Duration::from_millis(20));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            asked = todo.recv() => match asked {
                None => break,
                Some(Do::Say { channel, text, meta, said }) => {
                    if let Ok(id) = session.say(&channel, &text, meta.as_deref()).await
                        && let Some(said) = said
                    {
                        let _ = said.send(id);
                    }
                }
                Some(Do::React { channel, id, emoji }) => {
                    let _ = session.react(&channel, &id, emoji, true).await;
                }
                Some(Do::Edit { channel, id, text }) => {
                    let _ = session.edit(&channel, &id, &text, None).await;
                }
                Some(Do::Delete { channel, id }) => {
                    let _ = session.delete(&channel, &id).await;
                }
                Some(Do::Voice { channel, turn: mine }) => {
                    turn = mine;
                    call = Call::join(&session.handle(), &channel).await.ok();
                }
                Some(Do::Join { channel }) => {
                    quiet = true;
                    call = Call::join(&session.handle(), &channel).await.ok();
                }
                Some(Do::Share(stream)) => {
                    if let Some(call) = &call {
                        let _ = call.start_screen(false).await;
                        call.want_bitrate(50_000_000);
                    }
                    video = tokio::time::interval(Duration::from_secs_f64(1.0 / stream.fps));
                    video.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                    share = Some((stream, 0));
                }
                Some(Do::Unshare) => {
                    if let Some(call) = &call {
                        let _ = call.stop_screen().await;
                    }
                    share = None;
                    ready = false;
                }
                Some(Do::Watch(user)) => {
                    if let Some(call) = &call {
                        let _ = call.watch(&user, true).await;
                    }
                }
                Some(Do::Leave) => {
                    if let Some(call) = call.take() {
                        call.leave().await;
                    }
                    connected = false;
                }
            },
            event = session.next() => match event {
                Some(Event::Frame(frame)) => {
                    if let Some(call) = &call {
                        call.signal(&frame);
                    }
                }
                Some(Event::Closed(_)) | None => break,
                Some(_) => {}
            },
            event = next_voice(&mut call) => match event {
                Some(VoiceEvent::Connected) => connected = true,
                Some(VoiceEvent::ScreenReady { .. }) => ready = true,
                Some(VoiceEvent::KeyframeWanted) => {
                    if let Some((_, at)) = &mut share {
                        *at = 0;
                    }
                }
                Some(VoiceEvent::Closed(_)) | None => {
                    call = None;
                    connected = false;
                }
                Some(_) => {}
            },
            _ = video.tick(), if ready && share.is_some() => {
                if let (Some(call), Some((stream, at))) = (&call, &mut share)
                    && let Some(frame) = stream.frames.get(*at)
                {
                    call.send_screen_video(VideoCodec::H264, frame);
                    *at = (*at + 1) % stream.frames.len();
                }
            }
            _ = tick.tick(), if connected && !quiet => {
                ticks += 1;
                // Two seconds of four speak, each in turn: who speaks
                // changes, as it does in a call.
                let speaking = (ticks / 100) % 4 == turn % 4 || (ticks / 100) % 4 == (turn + 1) % 4;
                if speaking && let Some(call) = &call {
                    let step = std::f32::consts::TAU * tone / 48_000.0;
                    let pcm: Vec<f32> = (0..FRAME)
                        .map(|_| {
                            let s = 0.3 * phase.sin();
                            phase = (phase + step) % std::f32::consts::TAU;
                            s
                        })
                        .collect();
                    if let Ok(frame) = encoder.encode(&pcm) {
                        call.send_voice_at(&frame, FRAME as u32, spoken);
                    }
                }
                spoken += FRAME as u64;
            }
        }
    }
}

const WORDS: &str = "the water was still that morning and nobody on the pier said much about the boat that had not come back yet though everyone kept looking";

/// A message as people write them: a line or three, now and then with
/// formatting, a link, an emoji or code.
fn sentence(i: usize) -> String {
    let words: Vec<&str> = WORDS.split(' ').collect();
    let n = 6 + (i * 7) % 30;
    let mut out: Vec<String> = (0..n)
        .map(|k| words[(i * 13 + k * 5) % words.len()].to_owned())
        .collect();
    if i.is_multiple_of(9) {
        out.push("🌊".into());
    }
    if i.is_multiple_of(14) {
        out.push(format!("https://example.org/harbour/{i}"));
    }
    if i.is_multiple_of(11) {
        out[2] = format!("**{}**", out[2]);
    }
    if i.is_multiple_of(17) {
        out.push("\n```\nlet boat = harbour.wait();\n```".into());
    }
    if i.is_multiple_of(23) {
        out.insert(n / 2, "\n".into());
    }
    format!("{i}: {}", out.join(" "))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A picture that does not compress to nothing: a gradient with noise in
/// it, `grain` levels of it.
fn picture(n: u32, width: u32, height: u32, grain: u32) -> Vec<u8> {
    let mut x = n.wrapping_mul(2_654_435_761);
    let image = image::RgbaImage::from_fn(width, height, |col, row| {
        x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let noise = (x >> 16) % grain;
        image::Rgba([
            ((col * 255 / width + noise) & 255) as u8,
            ((row * 255 / height + noise + n * 40) & 255) as u8,
            ((n * 30 + noise) & 255) as u8,
            255,
        ])
    });
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    png
}

async fn upload(session: &mut Session, address: &str, channel: &str, data: &[u8]) -> String {
    let id = schatter_core::new_id().unwrap();
    let hash = hex(&Sha256::digest(data));
    session
        .request(Request::FileBegin {
            id: id.clone(),
            channel: channel.to_owned(),
            size: data.len() as u64,
            sha256: hash.clone(),
        })
        .await
        .unwrap();
    let url = loop {
        match tokio::time::timeout(Duration::from_secs(30), session.next()).await {
            Ok(Some(Event::Frame(Frame::FileTicket { id: got, url }))) if got == id => break url,
            Ok(Some(Event::Frame(Frame::Error { message, .. }))) => {
                panic!("upload refused: {message}")
            }
            Ok(Some(Event::Closed(c))) => panic!("closed: {c:?}"),
            Ok(Some(_)) => {}
            _ => panic!("no ticket"),
        }
    };
    let path = &url[url.find("/api/upload/").unwrap()..];
    // In pieces no larger than the server takes at once.
    let mut at = 0;
    for piece in data.chunks(256 * 1024) {
        let answer = http::put(
            address,
            &format!("{path}?at={at}"),
            "application/octet-stream",
            piece,
            &Limits::new(4096, Duration::from_secs(60)),
        )
        .await
        .unwrap();
        assert!(
            (200..300).contains(&answer.status),
            "a piece of the upload was refused: {}",
            answer.status
        );
        at += piece.len();
    }
    hash
}

/// A server with its people and what they wrote.
struct Filled {
    url: String,
    invite: String,
    members: Vec<Member>,
    general: (String, String),
    long: String,
    busy: String,
    voice: (String, String),
    _stop: oneshot::Sender<()>,
}

/// Starts a server and fills it: `members` people, connected for as long
/// as the test runs, a channel `long` of `long` messages (with
/// `pictures` pictures among them) and one `busy` of `busy`.
async fn fill(
    dir: PathBuf,
    name: &str,
    members: usize,
    long: usize,
    busy: usize,
    pictures: usize,
) -> Filled {
    let (addr, claim, stop) = serve(&dir, name).await;
    let url = format!("http://{addr}");
    let olivia = Identity::generate("Olivia").unwrap();
    let mut options = Options::new(&url);
    options.claim = Some(claim);
    let (mut owner, ready) = Session::connect(&olivia, &options).await.unwrap();
    let of = |kind: ChannelKind| {
        ready
            .channels
            .iter()
            .find(|c| c.kind == kind)
            .map(|c| (c.id.clone(), c.name.clone()))
            .unwrap()
    };
    let general = of(ChannelKind::Text);
    let voice = of(ChannelKind::Voice);
    for name in ["long", "busy"] {
        owner
            .act(&Action::ChannelCreate {
                name: name.to_owned(),
                kind: ChannelKind::Text,
                view: None,
            })
            .await
            .unwrap();
    }
    owner
        .act(&Action::InviteCreate {
            max_uses: None,
            expires_in: None,
        })
        .await
        .unwrap();
    let (mut invite, mut long_id, mut busy_id) = (None, None, None);
    while invite.is_none() || long_id.is_none() || busy_id.is_none() {
        match tokio::time::timeout(Duration::from_secs(20), owner.next()).await {
            Ok(Some(Event::Frame(Frame::Invite { code }))) => invite = Some(code),
            Ok(Some(Event::Frame(Frame::Channel { channel }))) => match channel.name.as_str() {
                "long" => long_id = Some(channel.id.clone()),
                "busy" => busy_id = Some(channel.id.clone()),
                _ => {}
            },
            Ok(Some(_)) => {}
            _ => panic!("the server did not make its channels and invite"),
        }
    }
    let (invite, long_id, busy_id) = (invite.unwrap(), long_id.unwrap(), busy_id.unwrap());

    // The people. A few of them post the pictures before they go on.
    let mut joined = Vec::new();
    for n in 0..members {
        let me =
            Identity::generate(&format!("{}{n}", ["Ada", "Ben", "Cleo", "Dov"][n % 4])).unwrap();
        let mut options = Options::new(&url);
        options.invite = Some(invite.clone());
        let (session, _) = Session::connect(&me, &options).await.unwrap();
        joined.push((me.id().to_owned(), session));
    }
    let posters = joined.len().clamp(1, 8);
    for n in 0..pictures {
        let (_, session) = &mut joined[n % posters];
        let data = picture(n as u32, 1280, 720, 32);
        // A thumbnail is 64 kB at most.
        let small = picture(n as u32, 240, 135, 2);
        let h = upload(session, &url, &long_id, &data).await;
        let t = upload(session, &url, &long_id, &small).await;
        let meta = serde_json::json!({ "files": [{
            "h": h, "n": format!("harbour-{n}.png"), "s": data.len(),
            "m": "image/png", "w": 1280, "ht": 720, "t": t,
        }] })
        .to_string();
        let id = session
            .say(&long_id, &format!("picture {n}"), Some(&meta))
            .await
            .unwrap();
        // Until it is there: a picture the server refused would be missed
        // by everything measured after.
        loop {
            match tokio::time::timeout(Duration::from_secs(20), session.next()).await {
                Ok(Some(Event::Frame(Frame::Message { m }))) if m.id == id => break,
                Ok(Some(Event::Frame(Frame::Error { message, .. }))) => {
                    panic!("a picture was refused: {message}")
                }
                Ok(Some(_)) => {}
                _ => panic!("a picture did not arrive"),
            }
        }
    }
    let people: Vec<Member> = joined
        .into_iter()
        .enumerate()
        .map(|(n, (_, session))| {
            let (todo, asked) = mpsc::unbounded_channel();
            tokio::spawn(member(session, asked, 300.0 + 80.0 * (n % 8) as f32));
            Member { todo }
        })
        .collect();
    // The owner reads what comes, and is otherwise quiet.
    tokio::spawn(async move { while owner.next().await.is_some() {} });

    // What they wrote: each at the pace the server allows a member (eight
    // at once, then two a second), all at the same time.
    let began = Instant::now();
    for (channel, count) in [(&long_id, long), (&busy_id, busy)] {
        let rounds = count.div_ceil(people.len());
        for round in 0..rounds {
            for (n, who) in people.iter().enumerate() {
                let i = round * people.len() + n;
                if i < count {
                    who.say(channel, sentence(i), None);
                }
            }
            if round >= 5 {
                tokio::time::sleep(Duration::from_millis(520)).await;
            }
        }
    }
    // Until the last of it is there, and a member may write again.
    tokio::time::sleep(Duration::from_secs(3)).await;
    for (n, who) in people.iter().rev().take(3).enumerate() {
        who.say(&general.0, format!("Good morning. {}", sentence(n)), None);
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    println!(
        "  {name}: {members} members, {long} + {busy} messages, {pictures} pictures in {:.0?}",
        began.elapsed()
    );
    Filled {
        url,
        invite,
        members: people,
        general,
        long: long_id,
        busy: busy_id,
        voice,
        _stop: stop,
    }
}

// ---------------------------------------------------------------- processes

/// A process and all that descend from it.
fn family(root: u32) -> Vec<u32> {
    let mut parents = Vec::new();
    for entry in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        if let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat"))
            && let Some(at) = stat.rfind(')')
            && let Some(parent) = stat[at + 2..]
                .split(' ')
                .nth(1)
                .and_then(|p| p.parse().ok())
        {
            parents.push((pid, parent));
        }
    }
    let mut mine = vec![root];
    loop {
        let more: Vec<u32> = parents
            .iter()
            .filter(|(pid, parent)| mine.contains(parent) && !mine.contains(pid))
            .map(|(pid, _)| *pid)
            .collect();
        if more.is_empty() {
            return mine;
        }
        mine.extend(more);
    }
}

/// The browser started with `--schatter-measure=<mark>`: its main process.
fn browser(mark: &str) -> Option<u32> {
    let wanted = format!("--schatter-measure={mark}");
    std::fs::read_dir("/proc")
        .ok()?
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .find(|pid| {
            std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|line| {
                let line = String::from_utf8_lossy(&line);
                line.contains(&wanted) && !line.contains("--type=")
            })
        })
}

/// PSS of a process and its descendants, in MB: a page shared by n
/// processes counts as 1/n in each, so they add up to what the client costs.
fn pss_mb(root: u32) -> f64 {
    family(root)
        .iter()
        .filter_map(|pid| std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).ok())
        .filter_map(|roll| {
            roll.lines()
                .find_map(|l| l.strip_prefix("Pss:"))
                .and_then(|v| v.trim().trim_end_matches("kB").trim().parse::<f64>().ok())
        })
        .sum::<f64>()
        / 1024.0
}

/// Seconds of processor a process and its descendants have used.
fn cpu_secs(root: u32) -> f64 {
    family(root)
        .iter()
        .filter_map(|pid| std::fs::read_to_string(format!("/proc/{pid}/stat")).ok())
        .filter_map(|stat| {
            let rest: Vec<&str> = stat[stat.rfind(')')? + 2..].split(' ').collect();
            Some(rest.get(11)?.parse::<f64>().ok()? + rest.get(12)?.parse::<f64>().ok()?)
        })
        .sum::<f64>()
        / 100.0
}

/// Seconds of processor each thread of a process has used, by its name:
/// threads of one name (a decoder's, the drawing library's) together.
fn threads(pid: u32) -> std::collections::BTreeMap<String, f64> {
    let mut out = std::collections::BTreeMap::new();
    for entry in std::fs::read_dir(format!("/proc/{pid}/task"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        let (Some(open), Some(close)) = (stat.find('('), stat.rfind(')')) else {
            continue;
        };
        let name = stat[open + 1..close]
            .trim_end_matches(|c: char| c.is_ascii_digit() || c == '-' || c == ':')
            .to_owned();
        let rest: Vec<&str> = stat[close + 2..].split(' ').collect();
        let ticks = |at: usize| {
            rest.get(at)
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(0.0)
        };
        *out.entry(name).or_insert(0.0) += (ticks(11) + ticks(12)) / 100.0;
    }
    out
}

/// Which threads used the processor between two looks, the busiest first,
/// in per cent of one core: where a state's cost goes.
fn busiest(
    before: &std::collections::BTreeMap<String, f64>,
    after: &std::collections::BTreeMap<String, f64>,
    secs: f64,
) -> String {
    let mut used: Vec<(f64, &String)> = after
        .iter()
        .map(|(name, t)| {
            (
                (t - before.get(name).copied().unwrap_or(0.0)) / secs * 100.0,
                name,
            )
        })
        .filter(|(p, _)| *p >= 0.5)
        .collect();
    used.sort_by(|a, b| b.0.total_cmp(&a.0));
    used.iter()
        .take(6)
        .map(|(p, name)| format!("{name} {p:.0} %"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn xdotool(args: &[&str]) {
    let _ = Command::new("xdotool").args(args).status();
}

const WINDOW: &str = "^(\\(\\d+\\) )?Schatter$";

/// `MEASURE_DISPLAY=wayland`: the program is a Wayland client of a headless
/// Sway, not an X11 one, and `wayland-input.py` (its FIFO is
/// `MEASURE_WL_CTL`) gives it keys and the pointer where xdotool would.
fn wayland() -> bool {
    std::env::var("MEASURE_DISPLAY").as_deref() == Ok("wayland")
}

/// A line for `wayland-input.py`.
fn wl(line: &str) {
    use std::io::Write;
    let fifo = std::env::var_os("MEASURE_WL_CTL").expect("MEASURE_WL_CTL: run ./measure.sh");
    let mut fifo = std::fs::OpenOptions::new()
        .write(true)
        .open(fifo)
        .expect("the input helper's FIFO");
    writeln!(fifo, "{line}").expect("a line to the input helper");
}

/// A key into the program's window, which is brought to the front first:
/// a browser that opened meanwhile would take it otherwise (under Wayland
/// the window is the only one, and has the keys).
fn key(keys: &str) {
    if wayland() {
        wl(&format!("key {keys}"));
        return;
    }
    xdotool(&["search", "--name", WINDOW, "windowactivate", "--sync"]);
    xdotool(&["key", keys]);
}

/// The program's window on screen. Under Wayland it is asked of Sway,
/// where its place is the output's own (no bar, no border).
fn window_shown() -> bool {
    if wayland() {
        fn named(node: &serde_json::Value) -> bool {
            let name = node["name"].as_str().unwrap_or("");
            let ours =
                name == "Schatter" || (name.starts_with('(') && name.ends_with(") Schatter"));
            (ours && node["visible"].as_bool() == Some(true) && node["pid"].is_number())
                || ["nodes", "floating_nodes"]
                    .iter()
                    .any(|k| node[k].as_array().is_some_and(|a| a.iter().any(named)))
        }
        return Command::new("swaymsg")
            .args(["-t", "get_tree", "-r"])
            .output()
            .ok()
            .and_then(|o| serde_json::from_slice::<serde_json::Value>(&o.stdout).ok())
            .is_some_and(|tree| named(&tree));
    }
    Command::new("xdotool")
        .args(["search", "--onlyvisible", "--name", WINDOW])
        .output()
        .is_ok_and(|o| !o.stdout.is_empty())
}

// ---------------------------------------------------------------- the clients

/// The numbers of the last `TRACE drawn` line.
#[derive(Clone, Copy, Default, Debug)]
struct Drawn {
    frames: u64,
    views: u64,
    view_us: u64,
    rebuilds: u64,
    whole: u64,
    rebuild_us: u64,
    kept: u64,
    older: bool,
}

/// The program, and what it prints with `--trace`.
struct App {
    child: Child,
    lines: Receiver<(Instant, String)>,
    drawn: Drawn,
    seen: VecDeque<(Instant, String)>,
}

impl App {
    fn start(args: &[&str], dir: &Path) -> Self {
        // The build beside this test, or another one to compare it with.
        let program = std::env::var_os("MEASURE_APP")
            .unwrap_or_else(|| env!("CARGO_BIN_EXE_schatter-native").into());
        let mut child = Command::new(program)
            .args(args)
            .arg("--trace")
            .env("SCHATTER_NATIVE_DIR", dir)
            // No sound card here: a tone for a microphone, sent as it is.
            .env("SCHATTER_AUDIO", "tone:1000")
            .env("SCHATTER_GATE", "off")
            .stdout(Stdio::piped())
            // Another build is there to be looked at: what it complains
            // of is shown.
            .stderr(if std::env::var_os("MEASURE_APP").is_some() {
                Stdio::inherit()
            } else {
                Stdio::null()
            })
            .spawn()
            .expect("the program starts");
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout)
                .lines()
                .map_while(Result::ok)
            {
                if tx.send((Instant::now(), line)).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            lines,
            drawn: Drawn::default(),
            seen: VecDeque::new(),
        }
    }

    /// Takes in what was printed so far.
    fn read(&mut self) {
        while let Ok((at, line)) = self.lines.try_recv() {
            if let Some(rest) = line.strip_prefix("TRACE drawn ") {
                let of = |name: &str| {
                    rest.split(' ')
                        .find_map(|p| p.strip_prefix(name)?.strip_prefix('='))
                        .unwrap_or("0")
                };
                let n = |name: &str| of(name).parse::<u64>().unwrap_or(0);
                self.drawn = Drawn {
                    frames: n("frames"),
                    views: n("views"),
                    view_us: n("view_us"),
                    rebuilds: n("rebuilds"),
                    whole: n("whole"),
                    rebuild_us: n("rebuild_us"),
                    kept: n("kept"),
                    older: of("older") == "true",
                };
            } else {
                // Kept, but not without end.
                if self.seen.len() >= 4096 {
                    self.seen.pop_front();
                }
                self.seen.push_back((at, line));
            }
        }
    }

    /// Waits for a line that `fits`, among those not yet asked about and
    /// those to come, and says when it was printed.
    async fn expect(&mut self, what: &str, fits: impl Fn(&str) -> bool) -> Instant {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            self.read();
            if let Some(at) = self.seen.iter().position(|(_, l)| fits(l)) {
                let (when, _) = self.seen.remove(at).unwrap();
                return when;
            }
            assert!(Instant::now() < deadline, "the program never said: {what}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// The newest count, no older than a second and a half.
    async fn count(&mut self) -> Drawn {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        self.read();
        self.drawn
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }

    fn stop(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The browsers (`measure.mjs`): a command a line, an answer a line.
struct Browsers {
    child: Child,
    to: ChildStdin,
    from: Receiver<String>,
}

impl Browsers {
    fn start() -> Self {
        let mut child = Command::new("node")
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/measure.mjs"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("node runs measure.mjs");
        let to = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, from) = channel();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout)
                .lines()
                .map_while(Result::ok)
            {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Self { child, to, from }
    }

    /// Asks, and waits for the answer: what follows `ok`, or `None` with
    /// the reason printed.
    async fn ask(&mut self, command: &str) -> Option<String> {
        writeln!(self.to, "{command}").ok()?;
        let deadline = Instant::now() + Duration::from_secs(240);
        loop {
            match self.from.try_recv() {
                Ok(line) => {
                    if let Some(rest) = line.strip_prefix("ok") {
                        return Some(rest.trim().to_owned());
                    }
                    println!("  browser: {command}: {line}");
                    return None;
                }
                Err(_) if Instant::now() > deadline => {
                    println!("  browser: {command}: no answer");
                    return None;
                }
                Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
            }
        }
    }
}

impl Drop for Browsers {
    fn drop(&mut self) {
        let _ = writeln!(self.to, "quit");
        std::thread::sleep(Duration::from_millis(500));
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// ---------------------------------------------------------------- the hour

/// A third of an hour's traffic, played in `secs`: `count` messages to the
/// watched channel, a third as many to others on the same server and a
/// tenth to another server, replies, reactions, edits and deletions.
async fn traffic(main: &Filled, side: &Filled, offset: usize, count: usize, secs: u64) {
    let every = Duration::from_secs_f64(secs as f64 / count as f64);
    let mut recent: VecDeque<(String, usize)> = VecDeque::new();
    let mut next = tokio::time::Instant::now();
    for k in 0..count {
        let i = offset + k;
        let who = i % main.members.len();
        let writer = &main.members[who];
        if k.is_multiple_of(10) {
            // One in ten is followed up on: its id is waited for.
            if let Some(id) = writer.say_for_id(&main.busy, sentence(i)).await {
                recent.push_back((id, who));
                if recent.len() > 20 {
                    recent.pop_front();
                }
            }
        } else if k % 10 == 5
            && let Some((id, _)) = recent.back()
        {
            let meta = serde_json::json!({ "re": id }).to_string();
            writer.say(&main.busy, sentence(i), Some(meta));
        } else {
            writer.say(&main.busy, sentence(i), None);
        }
        if k % 3 == 1 {
            let channel = if k % 2 == 0 {
                &main.long
            } else {
                &main.general.0
            };
            main.members[(who + 7) % main.members.len()].say(channel, sentence(i + 1), None);
        }
        if k % 10 == 3 {
            side.members[i % side.members.len()].say(&side.busy, sentence(i), None);
        }
        if k % 7 == 2
            && let Some((id, _)) = recent.back()
        {
            let _ = main.members[(who + 3) % main.members.len()]
                .todo
                .send(Do::React {
                    channel: main.busy.clone(),
                    id: id.clone(),
                    emoji: ["👍", "🌊", "⚓"][k % 3],
                });
        }
        if k % 20 == 12
            && let Some((id, author)) = recent.front()
        {
            let _ = main.members[*author].todo.send(Do::Edit {
                channel: main.busy.clone(),
                id: id.clone(),
                text: format!("{} (edited)", sentence(i)),
            });
        }
        if k % 40 == 31
            && let Some((id, author)) = recent.pop_front()
        {
            let _ = main.members[author].todo.send(Do::Delete {
                channel: main.busy.clone(),
                id,
            });
        }
        next += every;
        tokio::time::sleep_until(next).await;
    }
}

// ---------------------------------------------------------------- measuring

/// What was measured of one client.
#[derive(Default)]
struct Numbers {
    /// (what, value, unit), in the order measured.
    rows: Vec<(String, f64, &'static str)>,
}

impl Numbers {
    fn put(&mut self, what: &str, value: f64, unit: &'static str) {
        println!("    {what}: {value:.1} {unit}");
        self.rows.push((what.to_owned(), value, unit));
    }

    fn get(&self, what: &str) -> Option<f64> {
        self.rows.iter().find(|(w, ..)| w == what).map(|r| r.1)
    }
}

/// The processor a client uses over `secs`, in per cent of one core. Which
/// of the main process's threads used it is printed beside.
async fn processor(root: u32, secs: u64) -> f64 {
    let before = cpu_secs(root);
    let by_thread = threads(root);
    let began = Instant::now();
    tokio::time::sleep(Duration::from_secs(secs)).await;
    let took = began.elapsed().as_secs_f64();
    let split = busiest(&by_thread, &threads(root), took);
    if !split.is_empty() {
        println!("      ({split})");
    }
    (cpu_secs(root) - before) / took * 100.0
}

const PLACE: [&str; 2] = ["800", "450"];

/// The call both clients are measured in: four members who speak in turn.
fn call_begins(main: &Filled) {
    for (turn, who) in main.members.iter().take(4).enumerate() {
        let _ = who.todo.send(Do::Voice {
            channel: main.voice.0.clone(),
            turn: turn as u64,
        });
    }
}

fn call_ends(main: &Filled) {
    for who in main.members.iter().take(4) {
        let _ = who.todo.send(Do::Leave);
    }
}

/// Only what watching screens costs (`MEASURE_ONLY=watch`): the start,
/// the call and the screens; the web client not at all.
/// `MEASURE_ONLY=watch+quiet` adds idle, the long history and the busy
/// channel before the call, to see that nothing else got slower.
fn watch_only() -> bool {
    matches!(
        std::env::var("MEASURE_ONLY").as_deref(),
        Ok("watch" | "watch+quiet")
    )
}

/// `MEASURE_ONLY=watch+quiet`: see `watch_only`.
fn quiet_too() -> bool {
    std::env::var("MEASURE_ONLY").as_deref() == Ok("watch+quiet")
}

/// The newest `pictures=` of each screen the program said, and when.
fn pictures(app: &App) -> std::collections::HashMap<String, (Instant, u64)> {
    let mut newest = std::collections::HashMap::new();
    for (at, line) in &app.seen {
        let Some(rest) = line.strip_prefix("TRACE screen ") else {
            continue;
        };
        let mut parts = rest.split(' ');
        let user = parts.next().unwrap_or_default().to_owned();
        let shown = parts
            .find_map(|p| p.strip_prefix("pictures="))
            .and_then(|n| n.parse::<u64>().ok());
        if let Some(shown) = shown {
            newest.insert(user, (*at, shown));
        }
    }
    newest
}

/// Pictures shown a second, over all screens, between two looks.
fn shown_rate(
    before: &std::collections::HashMap<String, (Instant, u64)>,
    after: &std::collections::HashMap<String, (Instant, u64)>,
) -> f64 {
    after
        .iter()
        .filter_map(|(user, (t1, n1))| {
            let (t0, n0) = before.get(user)?;
            let secs = t1.duration_since(*t0).as_secs_f64();
            (secs > 0.5).then(|| n1.saturating_sub(*n0) as f64 / secs)
        })
        .sum()
}

/// Frames drawn and pictures shown while the program watches, from two
/// looks around `dwell` seconds.
async fn watched_for(app: &mut App, out: &mut Numbers, name: &str, dwell: u64) {
    let before = app.count().await;
    let shown_before = pictures(app);
    out.put(
        &format!("processor, watching {name}"),
        processor(app.pid(), dwell).await,
        "%",
    );
    let after = app.count().await;
    let shown_after = pictures(app);
    out.put(
        &format!("{name}: frames drawn"),
        (after.frames - before.frames) as f64 / (dwell as f64 + 1.5),
        "/s",
    );
    out.put(
        &format!("{name}: pictures shown"),
        shown_rate(&shown_before, &shown_after),
        "/s",
    );
    out.put(&format!("memory watching {name}"), pss_mb(app.pid()), "MB");
}

/// The program watches `stream` shared by `sharers` (members of the main
/// server, in the call), all at once, laid out beside each other or
/// filling the screen; what it costs goes in `out` under `name`.
#[allow(clippy::too_many_arguments)]
async fn watch_screens(
    app: &mut App,
    out: &mut Numbers,
    main: &Filled,
    dwell: u64,
    name: &str,
    sharers: std::ops::Range<usize>,
    stream: &Arc<Stream>,
    fill: bool,
) {
    for k in sharers.clone() {
        let _ = main.members[k].todo.send(Do::Share(stream.clone()));
    }
    tokio::time::sleep(Duration::from_secs(3)).await;
    app.read();
    app.seen.clear();
    for _ in sharers.clone() {
        key("ctrl+shift+w");
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
    for _ in sharers.clone() {
        app.expect("pictures of the screens", |l| {
            l.starts_with("TRACE screen ")
        })
        .await;
    }
    if fill {
        tokio::time::sleep(Duration::from_secs(1)).await;
        app.read();
        let tile = app
            .seen
            .iter()
            .rev()
            .find_map(|(_, l)| l.strip_prefix("TRACE tile "))
            .and_then(|rest| {
                let mut parts = rest.split(' ').skip(1);
                let (x, y) = parts.next()?.split_once(',')?;
                let (w, h) = parts.next()?.split_once('x')?;
                let n = |v: &str| v.parse::<f32>().ok();
                Some((n(x)? + n(w)? / 2.0, n(y)? + n(h)? / 2.0))
            });
        if let Some((x, y)) = tile {
            let (x, y) = ((x as i32).to_string(), (y as i32).to_string());
            if wayland() {
                wl(&format!("move {x} {y}"));
                wl("click 2");
            } else {
                xdotool(&["search", "--name", WINDOW, "windowactivate", "--sync"]);
                xdotool(&[
                    "search",
                    "--name",
                    WINDOW,
                    "mousemove",
                    "--window",
                    "%1",
                    &x,
                    &y,
                ]);
                xdotool(&["click", "--repeat", "2", "--delay", "80", "1"]);
            }
            app.expect("the screen filling the screen", |l| {
                l == "TRACE stage full true"
            })
            .await;
        } else {
            println!("    no tile was laid out: not filled");
        }
    }
    tokio::time::sleep(Duration::from_secs(3)).await;
    watched_for(app, out, name, dwell).await;
    if fill {
        key("Escape");
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    // Every screen is watched: the key stops watching them all.
    key("ctrl+shift+w");
    for k in sharers {
        let _ = main.members[k].todo.send(Do::Unshare);
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
}

async fn native(
    scale: &Scale,
    scratch: &Path,
    main: &Filled,
    sides: &[Filled],
    browsers: &mut Option<Browsers>,
) -> Numbers {
    println!("the native client");
    let mut out = Numbers::default();
    let dir = scratch.join("native");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("settings.json"), r#"{"theme":"moss-dark"}"#).unwrap();
    // It becomes a member of each, the large one last: that is where the
    // measured start opens.
    for server in sides.iter().chain([main]) {
        let mut app = App::start(
            &[
                "--address",
                &server.url,
                "--invite",
                &server.invite,
                "--name",
                "Mo",
            ],
            &dir,
        );
        app.expect("its members", |l| l.starts_with("TRACE ready members="))
            .await;
        tokio::time::sleep(Duration::from_secs(2)).await;
        app.stop();
    }

    // ---- start: five times, the one in the middle counts
    let mut starts: Vec<(Duration, Duration)> = Vec::new();
    let mut app = loop {
        let began = Instant::now();
        let shown = std::thread::spawn(move || {
            // Asked every few milliseconds: xdotool's own waiting looks twice a second.
            while began.elapsed() < Duration::from_secs(60) {
                if window_shown() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            began.elapsed()
        });
        let mut app = App::start(&[], &dir);
        let usable = app
            .expect("messages in its window", |l| l == "TRACE usable")
            .await;
        // Usable once both hold: the window is on screen, and a frame
        // with messages in it was drawn (which may come first).
        let shown = shown.join().unwrap();
        starts.push((shown, usable.duration_since(began).max(shown)));
        if starts.len() == 5 {
            break app;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        app.stop();
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    starts.sort_by_key(|s| s.1);
    let (shown, usable) = starts[starts.len() / 2];
    out.put(
        "start: a window on screen",
        shown.as_secs_f64() * 1000.0,
        "ms",
    );
    out.put("start: messages in it", usable.as_secs_f64() * 1000.0, "ms");
    let pid = app.pid();
    if wayland() {
        wl(&format!("move {} {}", PLACE[0], PLACE[1]));
    } else {
        xdotool(&["search", "--name", WINDOW, "windowactivate", "--sync"]);
        xdotool(&["mousemove", PLACE[0], PLACE[1]]);
    }

    if !watch_only() || quiet_too() {
        // ---- idle
        tokio::time::sleep(Duration::from_secs(scale.dwell)).await;
        out.put("memory after start", pss_mb(pid), "MB");
        let before = app.count().await;
        out.put("processor, idle", processor(pid, scale.dwell).await, "%");
        let after = app.count().await;
        out.put(
            "idle: frames drawn",
            (after.frames - before.frames) as f64 / (scale.dwell as f64 + 1.5),
            "/s",
        );
        out.put(
            "idle: window built anew",
            (after.views - before.views) as f64 / (scale.dwell as f64 + 1.5),
            "/s",
        );

        // ---- a long history, scrolled to its beginning
        key("ctrl+Tab");
        tokio::time::sleep(Duration::from_secs(2)).await;
        let before = app.count().await;
        let cpu = cpu_secs(pid);
        let began = Instant::now();
        loop {
            if wayland() {
                wl("scroll 40");
                std::thread::sleep(Duration::from_millis(200));
            } else {
                xdotool(&["click", "--repeat", "40", "--delay", "4", "4"]);
            }
            app.read();
            let d = app.drawn;
            if (d.kept > 0 && !d.older) || began.elapsed() > Duration::from_secs(180) {
                break;
            }
        }
        let took = began.elapsed().as_secs_f64();
        let after = app.count().await;
        out.put("history: to its beginning", took, "s");
        out.put("history: processor on the way", cpu_secs(pid) - cpu, "s");
        out.put("history: messages kept", after.kept as f64, "");
        out.put(
            "history: making the rows, each time",
            (after.rebuild_us - before.rebuild_us) as f64
                / (after.rebuilds - before.rebuilds).max(1) as f64
                / 1000.0,
            "ms",
        );
        out.put(
            "history: building the window, each time",
            (after.view_us - before.view_us) as f64
                / (after.views - before.views).max(1) as f64
                / 1000.0,
            "ms",
        );
        tokio::time::sleep(Duration::from_secs(scale.dwell)).await;
        out.put("memory after the history", pss_mb(pid), "MB");

        // ---- a busy channel: two messages a second, as a lively one has
        key("ctrl+Tab");
        tokio::time::sleep(Duration::from_secs(3)).await;
        let busy = 2 * scale.dwell as usize;
        {
            let before = app.count().await;
            let cpu = cpu_secs(pid);
            let by_thread = threads(pid);
            let began = Instant::now();
            traffic(main, &sides[0], 5_000, busy, scale.dwell).await;
            let took = began.elapsed().as_secs_f64();
            let used = (cpu_secs(pid) - cpu) / took * 100.0;
            println!("      ({})", busiest(&by_thread, &threads(pid), took));
            let after = app.count().await;
            out.put("processor, busy channel", used, "%");
            out.put(
                "busy: frames drawn",
                (after.frames - before.frames) as f64 / took,
                "/s",
            );
            out.put(
                "busy: window built anew",
                (after.views - before.views) as f64 / took,
                "/s",
            );
        }
    }

    // ---- a call
    call_begins(main);
    key("ctrl+j");
    app.expect("the call", |l| l == "TRACE voice connected")
        .await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let before = app.count().await;
    out.put(
        "processor, in a call",
        processor(pid, scale.dwell).await,
        "%",
    );
    let after = app.count().await;
    out.put(
        "call: frames drawn",
        (after.frames - before.frames) as f64 / (scale.dwell as f64 + 1.5),
        "/s",
    );
    out.put(
        "call: window built anew",
        (after.views - before.views) as f64 / (scale.dwell as f64 + 1.5),
        "/s",
    );
    out.put("memory in a call", pss_mb(pid), "MB");

    // ---- watching a screen
    let mut watched = false;
    if let Some(b) = browsers {
        let joined = b
            .ask(&format!(
                "sharer-join {}/#invite={} {}",
                main.url, main.invite, main.voice.1
            ))
            .await
            .is_some();
        if joined && b.ask("sharer-share").await.is_some() {
            tokio::time::sleep(Duration::from_secs(3)).await;
            key("ctrl+shift+w");
            app.read();
            app.seen.clear();
            app.expect("pictures of the screen", |l| l.starts_with("TRACE screen "))
                .await;
            tokio::time::sleep(Duration::from_secs(3)).await;
            watched_for(&mut app, &mut out, "a screen", scale.dwell).await;
            key("ctrl+shift+w");
            watched = true;
        }
        b.ask("sharer-close").await;
    }
    if !watched {
        println!("    no browser to share a screen: watching was not measured");
    }

    // ---- watching more: screens shared by members (made of the core),
    // larger, faster, several at once, filling the screen
    {
        let (hd, hd60, small) = tokio::task::spawn_blocking(|| {
            (
                Arc::new(stream(1920, 1080, 30.0, 4.0)),
                Arc::new(stream(1920, 1080, 60.0, 2.0)),
                Arc::new(stream(1280, 720, 30.0, 4.0)),
            )
        })
        .await
        .unwrap();
        for k in 4..10 {
            let _ = main.members[k].todo.send(Do::Join {
                channel: main.voice.0.clone(),
            });
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
        let dwell = scale.dwell;
        let cases: [(&str, std::ops::Range<usize>, &Arc<Stream>, bool); 6] = [
            ("1280 × 720, 30 a second", 4..5, &small, false),
            ("1920 × 1080, 30 a second", 4..5, &hd, false),
            ("1920 × 1080, 60 a second", 4..5, &hd60, false),
            ("two screens (1280 × 720, 30)", 4..6, &small, false),
            ("six screens (1280 × 720, 30)", 4..10, &small, false),
            ("1920 × 1080, 30, filling the screen", 4..5, &hd, true),
        ];
        for (name, sharers, stream, fill) in cases {
            watch_screens(&mut app, &mut out, main, dwell, name, sharers, stream, fill).await;
        }
        for member in &main.members[4..10] {
            let _ = member.todo.send(Do::Leave);
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    if watch_only() {
        app.stop();
        return out;
    }

    // ---- sharing its own
    tokio::time::sleep(Duration::from_secs(2)).await;
    key("ctrl+shift+s");
    app.expect("its share", |l| l == "TRACE sharing on").await;
    let _ = main.members[0].todo.send(Do::Watch(mo_of(&dir)));
    tokio::time::sleep(Duration::from_secs(3)).await;
    out.put(
        "processor, sharing a screen",
        processor(pid, scale.dwell).await,
        "%",
    );
    out.put("memory sharing a screen", pss_mb(pid), "MB");
    key("ctrl+shift+s");
    tokio::time::sleep(Duration::from_secs(1)).await;
    key("ctrl+j");
    tokio::time::sleep(Duration::from_secs(scale.dwell)).await;
    out.put("memory after the call", pss_mb(pid), "MB");
    // More calls, each with a share. What a share leaves behind (its
    // buffers, freed and kept by the allocator) is left by the first two
    // and no more after: two more are let pass, and the two after them
    // must add nothing, or it is a leak.
    for pair in 0..2 {
        for _ in 0..2 {
            app.read();
            app.seen.clear();
            key("ctrl+j");
            app.expect("the call again", |l| l == "TRACE voice connected")
                .await;
            key("ctrl+shift+s");
            app.expect("its share again", |l| l == "TRACE sharing on")
                .await;
            tokio::time::sleep(Duration::from_secs(scale.dwell.min(6))).await;
            key("ctrl+shift+s");
            tokio::time::sleep(Duration::from_secs(1)).await;
            key("ctrl+j");
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
        tokio::time::sleep(Duration::from_secs(scale.dwell.min(10))).await;
        out.put(
            [
                "memory after two more calls",
                "memory after four more calls",
            ][pair],
            pss_mb(pid),
            "MB",
        );
    }
    call_ends(main);
    tokio::time::sleep(Duration::from_secs(3)).await;

    // ---- an hour's worth of traffic in three minutes, in thirds
    out.put("memory before the hour", pss_mb(pid), "MB");
    for third in 0..3 {
        let before = app.count().await;
        let cpu = cpu_secs(pid);
        let began = Instant::now();
        traffic(
            main,
            &sides[0],
            10_000 + third * scale.third,
            scale.third,
            scale.third_secs,
        )
        .await;
        let used = (cpu_secs(pid) - cpu) / began.elapsed().as_secs_f64() * 100.0;
        let after = app.count().await;
        let minutes = (third + 1) * 20;
        out.put(
            &format!("the hour: processor, to {minutes} minutes"),
            used,
            "%",
        );
        out.put(
            &format!("the hour: making the rows, each time, to {minutes} minutes"),
            (after.rebuild_us - before.rebuild_us) as f64
                / (after.rebuilds - before.rebuilds).max(1) as f64
                / 1000.0,
            "ms",
        );
        out.put(
            &format!("the hour: all rows made anew, to {minutes} minutes"),
            (after.whole - before.whole) as f64 / (after.rebuilds - before.rebuilds).max(1) as f64
                * 100.0,
            "% of times",
        );
        tokio::time::sleep(Duration::from_secs(scale.dwell.min(10))).await;
        out.put(
            &format!("memory after {minutes} minutes"),
            pss_mb(pid),
            "MB",
        );
        app.read();
        out.put(
            &format!("messages kept after {minutes} minutes"),
            app.drawn.kept as f64,
            "",
        );
    }

    app.stop();
    out
}

/// The program's own id, from the identity it keeps.
fn mo_of(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("identity.json"))
        .ok()
        .and_then(|text| Identity::import(&text).ok())
        .map(|me| me.id().to_owned())
        .unwrap_or_default()
}

/// The web client, as far as it got: a step that fails ends it there,
/// with the reason printed.
async fn web(
    scale: &Scale,
    scratch: &Path,
    main: &Filled,
    sides: &[Filled],
    b: &mut Browsers,
) -> Numbers {
    println!("the web client in Chromium");
    let mut out = Numbers::default();
    let _ = web_steps(scale, scratch, main, sides, b, &mut out).await;
    b.ask("sharer-close").await;
    b.ask("web-close").await;
    out
}

async fn web_steps(
    scale: &Scale,
    scratch: &Path,
    main: &Filled,
    sides: &[Filled],
    b: &mut Browsers,
    out: &mut Numbers,
) -> Option<()> {
    let profile = scratch.join("web");
    let profile = profile.display();
    b.ask(&format!(
        "web-join {profile} {}/#invite={}",
        main.url, main.invite
    ))
    .await?;

    // ---- start
    let ms: f64 = b
        .ask(&format!("web-start {profile} {}", main.url))
        .await?
        .parse()
        .ok()?;
    out.put("start: messages in it", ms, "ms");
    let pid = browser("web")?;

    // ---- idle
    tokio::time::sleep(Duration::from_secs(scale.dwell)).await;
    out.put("memory after start", pss_mb(pid), "MB");
    out.put("processor, idle", processor(pid, scale.dwell).await, "%");

    // ---- a long history, scrolled to its beginning
    b.ask("web-channel long").await?;
    let cpu = cpu_secs(pid);
    let began = Instant::now();
    let kept: f64 = b.ask("web-top").await?.parse().ok()?;
    // The last second and a half of it was waiting to see that no more came.
    out.put(
        "history: to its beginning",
        began.elapsed().as_secs_f64() - 1.5,
        "s",
    );
    out.put("history: processor on the way", cpu_secs(pid) - cpu, "s");
    out.put("history: messages kept", kept, "");
    tokio::time::sleep(Duration::from_secs(scale.dwell)).await;
    out.put("memory after the history", pss_mb(pid), "MB");

    // ---- a busy channel: two messages a second
    b.ask("web-channel busy").await?;
    tokio::time::sleep(Duration::from_secs(3)).await;
    {
        let cpu = cpu_secs(pid);
        let began = Instant::now();
        traffic(
            main,
            &sides[0],
            6_000,
            2 * scale.dwell as usize,
            scale.dwell,
        )
        .await;
        out.put(
            "processor, busy channel",
            (cpu_secs(pid) - cpu) / began.elapsed().as_secs_f64() * 100.0,
            "%",
        );
    }

    // ---- a call
    call_begins(main);
    b.ask(&format!("web-voice {}", main.voice.1)).await?;
    tokio::time::sleep(Duration::from_secs(3)).await;
    out.put(
        "processor, in a call",
        processor(pid, scale.dwell).await,
        "%",
    );
    out.put("memory in a call", pss_mb(pid), "MB");

    // ---- watching a screen
    let joined = b
        .ask(&format!(
            "sharer-join {}/#invite={} {}",
            main.url, main.invite, main.voice.1
        ))
        .await
        .is_some();
    if joined && b.ask("sharer-share").await.is_some() && b.ask("web-watch").await.is_some() {
        tokio::time::sleep(Duration::from_secs(3)).await;
        out.put(
            "processor, watching a screen",
            processor(pid, scale.dwell).await,
            "%",
        );
        out.put("memory watching a screen", pss_mb(pid), "MB");
    }
    b.ask("sharer-close").await;

    // ---- sharing its own
    tokio::time::sleep(Duration::from_secs(2)).await;
    if b.ask("web-share").await.is_some() {
        tokio::time::sleep(Duration::from_secs(3)).await;
        out.put(
            "processor, sharing a screen",
            processor(pid, scale.dwell).await,
            "%",
        );
        out.put("memory sharing a screen", pss_mb(pid), "MB");
    }
    b.ask("web-leave").await;
    call_ends(main);
    tokio::time::sleep(Duration::from_secs(scale.dwell)).await;
    out.put("memory after the call", pss_mb(pid), "MB");

    // ---- an hour's worth of traffic in three minutes, in thirds; the
    // page went to the voice channel for its call, and is brought back
    b.ask("web-channel busy").await?;
    tokio::time::sleep(Duration::from_secs(3)).await;
    out.put("memory before the hour", pss_mb(pid), "MB");
    for third in 0..3 {
        let cpu = cpu_secs(pid);
        let began = Instant::now();
        traffic(
            main,
            &sides[0],
            20_000 + third * scale.third,
            scale.third,
            scale.third_secs,
        )
        .await;
        let minutes = (third + 1) * 20;
        out.put(
            &format!("the hour: processor, to {minutes} minutes"),
            (cpu_secs(pid) - cpu) / began.elapsed().as_secs_f64() * 100.0,
            "%",
        );
        tokio::time::sleep(Duration::from_secs(scale.dwell.min(10))).await;
        out.put(
            &format!("memory after {minutes} minutes"),
            pss_mb(pid),
            "MB",
        );
        let kept: f64 = b.ask("web-rows").await?.parse().ok()?;
        out.put(&format!("messages kept after {minutes} minutes"), kept, "");
    }
    Some(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a display, xdotool and minutes: run ./measure.sh"]
async fn what_the_program_costs() {
    let scale = Scale::chosen();
    let scratch = std::env::temp_dir().join(format!("schatter-measure-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();

    println!("filling three servers");
    let (main, one, two) = tokio::join!(
        fill(
            scratch.join("harbour"),
            "Harbour",
            scale.members,
            scale.long,
            scale.busy,
            scale.pictures
        ),
        fill(
            scratch.join("pier"),
            "Pier",
            scale.side_members,
            scale.side,
            scale.busy,
            0
        ),
        fill(
            scratch.join("boat"),
            "Boat",
            scale.side_members,
            scale.side,
            scale.busy,
            0
        ),
    );
    let sides = [one, two];
    let with_web = std::env::var("MEASURE_WEB").as_deref() != Ok("0");
    let mut browsers = with_web.then(Browsers::start);

    let native = if std::env::var("MEASURE_NATIVE").as_deref() == Ok("0") {
        Numbers::default()
    } else {
        native(&scale, &scratch, &main, &sides, &mut browsers).await
    };
    let web = match &mut browsers {
        Some(b) if !watch_only() => Some(web(&scale, &scratch, &main, &sides, b).await),
        _ => None,
    };
    drop(browsers);

    println!("\n{:<42}{:>12}{:>12}", "", "native", "web");
    let mut names: Vec<&String> = native.rows.iter().map(|r| &r.0).collect();
    for (name, ..) in web.iter().flat_map(|w| &w.rows) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let cell = |n: Option<f64>| n.map_or_else(|| "–".to_owned(), |n| format!("{n:.1}"));
    for name in &names {
        let unit = native
            .rows
            .iter()
            .chain(web.iter().flat_map(|w| &w.rows))
            .find(|r| &&r.0 == name)
            .map_or("", |r| r.2);
        println!(
            "{:<42}{:>12}{:>12}  {unit}",
            name,
            cell(native.get(name)),
            cell(web.as_ref().and_then(|w| w.get(name)))
        );
    }
    if let Some(file) = std::env::var_os("MEASURE_JSON") {
        let of = |n: &Numbers| {
            n.rows
                .iter()
                .map(|(what, value, unit)| serde_json::json!({ "what": what, "value": value, "unit": unit }))
                .collect::<Vec<_>>()
        };
        let all = serde_json::json!({ "native": of(&native), "web": web.as_ref().map(of) });
        std::fs::write(file, serde_json::to_string_pretty(&all).unwrap()).unwrap();
    }
    let _ = std::fs::remove_dir_all(&scratch);

    // A leak is a failure: with the channel full (2000 messages kept), the
    // last third of the hour may add little.
    if let (Some(a), Some(b)) = (
        native.get("memory after 40 minutes"),
        native.get("memory after 60 minutes"),
    ) && std::env::var_os("MEASURE_QUICK").is_none()
    {
        assert!(
            b - a < 15.0,
            "the program grew by {:.1} MB in the last third of the hour",
            b - a
        );
    }
    if let (Some(a), Some(b)) = (
        native.get("memory after two more calls"),
        native.get("memory after four more calls"),
    ) && std::env::var_os("MEASURE_QUICK").is_none()
    {
        assert!(
            b - a < 15.0,
            "the program grew by {:.1} MB over two more calls",
            b - a
        );
    }
}
