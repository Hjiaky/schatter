//! Cameras, from the outside: the program is one of the people in a call,
//! the others are made of the core. Its own camera, the drawn one, is looked
//! at before anyone else sees it, then arrives at them as a still and, for
//! who asks, as a picture that moves; theirs stand on its stage as stills,
//! and live once pressed. With `$E2E_SHOTS` also what 2, 5 and 9 people look
//! like, alone and under a screen. Run by `./e2e.sh`.

use std::io::BufRead as _;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use clap::Parser as _;
use schatter_core::voice::{Call, Source, TrackId, VideoCodec, VoiceEvent};
use schatter_core::wire::{Action, ChannelKind, Frame, Layer, Video};
use schatter_core::{Event, Identity, Options, Session};
use schatter_server::Server;
use schatter_server::config::Config;
use schatter_video::{Decoder, Encoder, Picture, Vp8Decoder};
use tokio::sync::watch;

fn xdotool(args: &[&str]) -> String {
    let out = Command::new("xdotool")
        .args(args)
        .output()
        .expect("xdotool");
    assert!(out.status.success(), "xdotool {args:?}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

struct App {
    child: Child,
    lines: Receiver<String>,
    /// All it said so far.
    said: std::cell::RefCell<Vec<String>>,
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl App {
    fn start(args: &[&str], dir: &std::path::Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_schatter-native"))
            .args(args)
            .arg("--trace")
            .env("SCHATTER_NATIVE_DIR", dir)
            .env("SCHATTER_AUDIO", "null")
            .env("SCHATTER_CAMERA", "test")
            .stdout(Stdio::piped())
            .spawn()
            .expect("the program starts");
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            let read = std::io::BufReader::new(stdout);
            for line in read.lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            lines,
            said: Default::default(),
        }
    }

    fn next(&self) -> Option<String> {
        let line = self.lines.try_recv().ok()?;
        println!("  app: {line}");
        self.said.borrow_mut().push(line.clone());
        Some(line)
    }

    /// The first line from here on that `fits`, within half a minute.
    async fn expect(&self, what: &str, fits: impl Fn(&str) -> bool) -> String {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            while let Some(line) = self.next() {
                if fits(&line) {
                    return line;
                }
            }
            assert!(Instant::now() < deadline, "the program never said: {what}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Whether any line in the next `time` `fits`.
    async fn says(&self, time: Duration, fits: impl Fn(&str) -> bool) -> bool {
        tokio::time::sleep(time).await;
        let lines: Vec<String> = std::iter::from_fn(|| self.next()).collect();
        lines.iter().any(|l| fits(l))
    }

    /// Presses the middle of the tile of `id`, wherever it was drawn last.
    async fn press_tile(&self, id: &str, how: &str) {
        let [x, y, w, h] = self.tile(id, how).await;
        press(x + w / 2.0, y + h / 2.0);
    }

    /// Where the tile of `id` was drawn last: it says its place as it is
    /// laid out, and whether it is a `still` or `live`.
    async fn tile(&self, id: &str, how: &str) -> [f32; 4] {
        let start = format!("TRACE camera-tile {id}");
        let deadline = Instant::now() + Duration::from_secs(20);
        let line = loop {
            // Laid out as it is now.
            tokio::time::sleep(Duration::from_millis(400)).await;
            while self.next().is_some() {}
            let said = self.said.borrow();
            let last = said.iter().rev().find(|l| l.starts_with(&start));
            if let Some(line) = last.filter(|l| l.ends_with(how)) {
                break line.clone();
            }
            drop(said);
            assert!(Instant::now() < deadline, "no {how} tile of {id}");
        };
        let place: Vec<f32> = line
            .split(' ')
            .rev()
            .skip(1)
            .take(2)
            .flat_map(|two| two.split([',', 'x']))
            .map(|n| n.parse().unwrap())
            .collect();
        let &[w, h, x, y] = &place[..] else {
            panic!("{line}")
        };
        [x, y, w, h]
    }
}

/// Presses there, counted from the window's upper left corner.
fn press(x: f32, y: f32) {
    xdotool(&[
        "mousemove",
        "--window",
        &window_id(),
        &(x as i32).to_string(),
        &(y as i32).to_string(),
    ]);
    std::thread::sleep(Duration::from_millis(200));
    xdotool(&["click", "1"]);
}

fn window_id() -> String {
    let found = xdotool(&["search", "--onlyvisible", "--name", "Schatter"]);
    found.lines().last().expect("the window").to_owned()
}

fn screenshot(name: &str) {
    if let Ok(dir) = std::env::var("E2E_SHOTS") {
        std::thread::sleep(Duration::from_millis(500));
        let _ = Command::new("import")
            .args(["-window", &window_id(), &format!("{dir}/camera-{name}.png")])
            .status();
    }
}

// ------------------------------------------------------------- the others

/// Someone in front of a camera, in a room and clothes of their own.
fn person(hue: usize, width: u32, height: u32, n: u32) -> Picture {
    const ROOMS: [[i64; 3]; 8] = [
        [150, 170, 120],
        [120, 170, 190],
        [190, 160, 130],
        [140, 130, 190],
        [120, 190, 150],
        [180, 130, 150],
        [160, 180, 180],
        [110, 140, 170],
    ];
    let room = ROOMS[hue % 8];
    let clothes = ROOMS[(hue + 3) % 8].map(|c| c * 2 / 5);
    let (w, h) = (i64::from(width), i64::from(height));
    let sway = (i64::from(n % 60) - 30).abs() * w / 700;
    let (cx, cy) = (w / 2 + sway, h * 45 / 100);
    let (rx, ry) = (w * 9 / 100, h * 21 / 100);
    let mut bgra = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let within = |cx: i64, cy: i64, rx: i64, ry: i64| {
                let (dx, dy) = ((x - cx) * 1000 / rx.max(1), (y - cy) * 1000 / ry.max(1));
                dx * dx + dy * dy <= 1_000_000
            };
            let c = if within(cx - rx / 3, cy, rx / 9, ry / 10)
                || within(cx + rx / 3, cy, rx / 9, ry / 10)
            {
                [30, 30, 30]
            } else if y < cy - ry / 3 && within(cx, cy - ry / 5, rx * 11 / 10, ry) {
                [30 + hue as i64 * 12, 35, 45 + hue as i64 * 9]
            } else if within(cx, cy, rx, ry) {
                [
                    110 + hue as i64 * 6,
                    145 + hue as i64 * 5,
                    195 + hue as i64 * 4,
                ]
            } else if within(cx, h * 11 / 10, w / 4, h * 2 / 5) {
                clothes
            } else {
                room.map(|c| c - (x + y) * 60 / (w + h))
            };
            bgra.extend(c.map(|c| c.clamp(0, 255) as u8));
            bgra.push(255);
        }
    }
    Picture {
        width,
        height,
        bgra,
    }
}

fn jpeg(picture: &Picture) -> Vec<u8> {
    let rgb: Vec<u8> = picture
        .bgra
        .chunks(4)
        .flat_map(|p| [p[2], p[1], p[0]])
        .collect();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 75)
        .encode(
            &rgb,
            picture.width,
            picture.height,
            image::ExtendedColorType::Rgb8,
        )
        .unwrap();
    out
}

/// Two seconds of what someone shows, encoded once and sent round and round:
/// eight people who encode while they talk are more than a small machine
/// has time for beside the program.
fn film(fps: f32, bits: u32, pictures: impl Iterator<Item = Picture>) -> Vec<Vec<u8>> {
    let mut encoder = None;
    pictures
        .enumerate()
        .map(|(n, p)| {
            let encoder =
                encoder.get_or_insert_with(|| Encoder::new(p.width, p.height, fps, bits).unwrap());
            encoder.encode(&p, n == 0).unwrap()
        })
        .filter(|frame| !frame.is_empty())
        .collect()
}

fn page() -> Picture {
    let mut page = Picture {
        width: 1280,
        height: 720,
        bgra: vec![235; 1280 * 720 * 4],
    };
    for (at, px) in page.bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (at % 1280, at / 1280);
        if y % 40 > 24 && x > 80 && x < 700 + y / 40 * 137 % 500 {
            px[..3].fill(90);
        }
    }
    page
}

/// What the test asks of someone, from outside their task.
#[derive(Clone, Default, PartialEq, Debug)]
struct Wish {
    camera: bool,
    screen: bool,
    /// The screen is a phone's, held upright, and has a sound.
    tall: bool,
    watch: Option<String>,
    /// In which size it is watched, where that is said.
    layer: Option<Layer>,
    /// Its line carries the small size of what it sends and no more.
    short: bool,
}

/// What someone has seen of the program's camera.
#[derive(Clone, Default, Debug)]
struct Seen {
    connected: bool,
    stills: usize,
    /// Pictures that decoded, and the last one's size and the colour of its
    /// upper left corner, where the drawn camera has its mark.
    pictures: usize,
    size: (u32, u32),
    corner: [u8; 3],
    on: bool,
    watchers: usize,
    /// Which sizes of its own camera are looked at, and the program was
    /// sent last.
    wanted: Vec<Layer>,
}

struct Other {
    id: String,
    wish: watch::Sender<Wish>,
    seen: watch::Receiver<Seen>,
    _task: tokio::task::JoinHandle<()>,
}

impl Other {
    fn wish(&self, change: impl FnOnce(&mut Wish)) {
        self.wish.send_modify(change);
    }

    async fn until(&mut self, what: &str, done: impl Fn(&Seen) -> bool) -> Seen {
        let mut seen = self.seen.clone();
        let wait = tokio::time::timeout(Duration::from_secs(20), seen.wait_for(done));
        let done = wait.await.ok().map(|seen| seen.unwrap().clone());
        done.unwrap_or_else(|| panic!("never: {what}; {:?}", *self.seen.borrow()))
    }
}

/// Someone who joins the call and then does as they are wished to.
async fn join(url: &str, name: &str, hue: usize, app: &str) -> Other {
    let who = Identity::generate(name).unwrap();
    let id = who.id().to_owned();
    let (url, invite) = url.split_once(' ').unwrap();
    let mut options = Options::new(url);
    options.invite = Some(invite.to_owned());
    let (mut session, ready) = Session::connect(&who, &options).await.unwrap();
    let voice = ready.channels.iter().find(|c| c.kind == ChannelKind::Voice);
    let lounge = voice.unwrap().id.clone();
    let mut call = Call::join(&session.handle(), &lounge).await.unwrap();
    let (wish_tx, mut wishes) = watch::channel(Wish::default());
    let (seen_tx, seen_rx) = watch::channel(Seen::default());
    let app = app.to_owned();
    let (face, small, desk, phone) = tokio::task::spawn_blocking(move || {
        let faces = (0..20).map(|n| person(hue, 640, 360, n * 3));
        let small = (0..20).map(|n| person(hue, 320, 180, n * 3));
        (
            film(10.0, 300_000, faces),
            film(10.0, 100_000, small),
            film(10.0, 1_000_000, (0..3).map(|_| page())),
            film(10.0, 400_000, (0..3).map(|n| person(hue, 450, 800, n * 3))),
        )
    })
    .await
    .unwrap();
    let task = tokio::spawn(async move {
        let mut now = Wish::default();
        // How far into each it is, while there is a slot for it; from the
        // beginning again, which is a whole picture, when one is asked for.
        let (mut filming, mut sharing) = (None::<usize>, None::<usize>);
        let mut from_app: Option<TrackId> = None;
        let (mut h264, mut vp8) = (Decoder::new().unwrap(), Vp8Decoder::new());
        let mut tick = tokio::time::interval(Duration::from_millis(100));
        loop {
            tokio::select! {
                changed = wishes.changed() => {
                    if changed.is_err() { return; }
                    let next = wishes.borrow_and_update().clone();
                    if next.camera != now.camera {
                        if next.camera { call.start_camera_in(&[Layer::Low, Layer::High]).await } else { call.stop_camera().await }.unwrap();
                    }
                    if next.screen != now.screen {
                        if next.screen { call.start_screen_in(next.tall, &[Layer::Low, Layer::High]).await } else { call.stop_screen().await }.unwrap();
                    }
                    if (&next.watch, next.layer) != (&now.watch, now.layer) {
                        if let Some(user) = &now.watch && next.watch != now.watch {
                            call.watch_camera(user, false).await.unwrap();
                        }
                        match (&next.watch, next.layer) {
                            (Some(user), Some(layer)) => call.watch_in(user, Video::Camera, layer).await.unwrap(),
                            (Some(user), None) => call.watch_camera(user, true).await.unwrap(),
                            _ => {}
                        }
                    }
                    now = next;
                }
                event = session.next() => match event {
                    Some(Event::Frame(frame)) => {
                        if call.signal(&frame) { continue; }
                        match frame {
                            Frame::CameraSnap { user, data } if user == app => {
                                assert!(schatter_core::wire::read_still(&data).is_some());
                                seen_tx.send_modify(|s| s.stills += 1);
                            }
                            Frame::LayersWanted { kind: Video::Camera, layers } => {
                                // A size that begins to be looked at begins
                                // with a whole picture.
                                filming = filming.map(|_| 0);
                                seen_tx.send_modify(|s| s.wanted = layers);
                            }
                            Frame::VoiceState { state } if state.user == app => {
                                seen_tx.send_modify(|s| {
                                    s.on = state.camera;
                                    s.watchers = state.camera_viewers.len();
                                });
                            }
                            _ => {}
                        }
                    }
                    _ => return,
                },
                event = call.next() => match event {
                    Some(VoiceEvent::Connected) => seen_tx.send_modify(|s| s.connected = true),
                    Some(VoiceEvent::CameraReady { .. }) => {
                        filming = Some(0);
                        call.send_still(&jpeg(&person(hue, 320, 180, 0))).await.unwrap();
                    }
                    Some(VoiceEvent::CameraEnded) => filming = None,
                    Some(VoiceEvent::CameraKeyframeWanted | VoiceEvent::SmallKeyframeWanted { .. }) => {
                        filming = filming.map(|_| 0);
                    }
                    Some(VoiceEvent::ScreenReady { .. }) => sharing = Some(0),
                    Some(VoiceEvent::ScreenEnded) => sharing = None,
                    Some(VoiceEvent::KeyframeWanted) => sharing = sharing.map(|_| 0),
                    Some(VoiceEvent::Track { track, source: Source::Camera(user), .. }) if user == app => {
                        from_app = Some(track);
                    }
                    Some(VoiceEvent::Video { track, codec, data, .. }) if Some(track) == from_app => {
                        let picture = match codec {
                            VideoCodec::H264 => h264.decode(&data),
                            VideoCodec::Vp8 => vp8.decode(&data),
                        };
                        if let Ok(Some(p)) = picture {
                            let at = ((p.height / 6 * p.width + p.width / 10) * 4) as usize;
                            seen_tx.send_modify(|s| {
                                s.pictures += 1;
                                s.size = (p.width, p.height);
                                s.corner = [p.bgra[at], p.bgra[at + 1], p.bgra[at + 2]];
                            });
                        }
                    }
                    // The channel deleted at the end of a test.
                    Some(VoiceEvent::Closed(why)) if why == "channel_deleted" => return,
                    Some(VoiceEvent::Closed(why)) => panic!("{why}"),
                    Some(_) => {}
                    None => return,
                },
                _ = tick.tick() => {
                    if let Some(at) = &mut filming {
                        let wanted = seen_tx.borrow().wanted.clone();
                        for (layer, film) in [(Layer::Low, &small), (Layer::High, &face)] {
                            if now.short && layer == Layer::High {
                                continue;
                            }
                            if (now.short && layer == Layer::Low) || wanted.contains(&layer) || (wanted.is_empty() && layer == Layer::High) {
                                call.send_layer(Video::Camera, layer, VideoCodec::H264, &film[*at % film.len()]);
                            }
                        }
                        *at += 1;
                    }
                    if let Some(at) = &mut sharing {
                        let layer = if now.short { Layer::Low } else { Layer::High };
                        let show = if now.tall { &phone } else { &desk };
                        call.send_layer(Video::Screen, layer, VideoCodec::H264, &show[*at % show.len()]);
                        *at += 1;
                    }
                }
            }
        }
    });
    let mut other = Other {
        id,
        wish: wish_tx,
        seen: seen_rx,
        _task: task,
    };
    other.until("the call", |s| s.connected).await;
    other
}

/// The program in the call of a server of its own; how to join it there, its
/// id, and where its files are.
async fn scene(name: &str, settings: &str) -> (App, String, String, std::path::PathBuf) {
    let scratch =
        std::env::temp_dir().join(format!("schatter-camera-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let app_dir = scratch.join("app");
    std::fs::create_dir_all(&app_dir).unwrap();
    std::fs::write(app_dir.join("settings.json"), settings).unwrap();
    // An address joins an open server three times an hour; whoever comes
    // here comes by a link.
    let server = Server::bind(Config::parse_from([
        "schatter",
        "--listen=127.0.0.1:0",
        "--voice-port=0",
        "--voice-ip=127.0.0.1",
        "--name=Harbour",
        "--guest-mode=off",
        "--max-connections-per-ip=0",
        &format!("--data-dir={}", scratch.join("server").display()),
    ]))
    .await
    .unwrap();
    let url = format!("http://{}", server.addr);
    let claim = server.claim_token.clone().unwrap();
    tokio::spawn(async move {
        let _ = server.serve(std::future::pending::<()>()).await;
    });
    let host = Identity::generate("Host").unwrap();
    let mut claimed = Options::new(&url);
    claimed.claim = Some(claim);
    let (mut session, _) = Session::connect(&host, &claimed).await.unwrap();
    let invite = Action::InviteCreate {
        max_uses: None,
        expires_in: None,
    };
    session.act(&invite).await.unwrap();
    let invite = loop {
        match session.next().await {
            Some(Event::Frame(Frame::Invite { code })) => break code,
            Some(_) => {}
            None => panic!("no invite"),
        }
    };
    let app = App::start(
        &["--address", &url, "--invite", &invite, "--name", "Olivia"],
        &app_dir,
    );
    app.expect("its state", |l| l.starts_with("TRACE ready members=2"))
        .await;
    // Into the first voice channel, by its key.
    tokio::time::sleep(Duration::from_millis(700)).await;
    xdotool(&["key", "ctrl+j"]);
    app.expect("the call", |l| l == "TRACE voice connected")
        .await;
    let me = loop {
        match session.next().await {
            Some(Event::Frame(Frame::VoiceState { state })) => break state.user,
            Some(_) => {}
            None => panic!("nobody in the call"),
        }
    };
    drop(session);
    // For a test in which the server's owner does something later.
    std::fs::write(scratch.join("host"), host.export()).unwrap();
    let url = format!("{url} {invite}");
    (app, url, me, scratch)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn a_camera_is_looked_at_shown_and_watched() {
    let (app, url, owner, scratch) = scene("one", r#"{"theme":"moss-dark","language":"en"}"#).await;
    let mut mo = join(&url, "Mo", 0, &owner).await;

    // Its button opens the question, with the picture and what the others
    // will see of it; nobody has seen anything yet.
    screenshot("start");
    let button = || press(CAMERA.0, CAMERA.1);
    button();
    app.expect("the question", |l| l == "TRACE dialog camera")
        .await;
    app.expect("a look at it", |l| l == "TRACE camera looked at")
        .await;
    tokio::time::sleep(Duration::from_millis(900)).await;
    screenshot("ask-en");
    assert!(!mo.seen.borrow().on);
    // Escape is a no: the camera is let go of.
    xdotool(&["key", "Escape"]);
    app.expect("the camera let go of", |l| l == "TRACE camera off")
        .await;
    button();
    app.expect("the question again", |l| l == "TRACE dialog camera")
        .await;
    tokio::time::sleep(Duration::from_millis(900)).await;
    // Backwards from the first control: the last, which turns it on.
    xdotool(&["key", "shift+Tab"]);
    xdotool(&["key", "Return"]);
    app.expect("the camera on", |l| l == "TRACE camera on")
        .await;
    mo.until("a still", |s| s.on && s.stills == 1).await;
    assert_eq!(
        mo.seen.borrow().pictures,
        0,
        "sent to someone who did not ask"
    );
    screenshot("own");

    // Watched: it moves, at the size of the settings and the right way
    // round (the mark on the left), and stops when it is closed.
    mo.wish(|w| w.watch = Some(owner.clone()));
    let seen = mo.until("its picture", |s| s.pictures >= 10).await;
    assert_eq!((seen.size, seen.watchers), ((1280, 720), 1));
    let near = |c: [u8; 3]| {
        c.iter()
            .zip([60u8, 200, 240])
            .all(|(a, b)| a.abs_diff(b) < 30)
    };
    assert!(near(seen.corner), "{:?}", seen.corner);
    tokio::time::sleep(Duration::from_millis(300)).await;
    screenshot("own-watched");
    mo.wish(|w| w.watch = None);
    mo.until("nobody watching", |s| s.watchers == 0).await;

    // Mo's: a still on the stage; pressed, it moves; pressed again, the
    // still is back and nothing is decoded any more.
    mo.wish(|w| w.camera = true);
    app.expect("Mo's still", |l| l.starts_with("TRACE still from"))
        .await;
    let short: String = mo.id.chars().take(8).collect();
    screenshot("still");
    app.press_tile(&short, "still").await;
    app.expect("Mo watched", |l| {
        l == "TRACE camerastate Mo on=true viewers=1"
    })
    .await;
    app.expect("Mo moving", |l| {
        l.starts_with(&format!("TRACE camera-tile {short}")) && l.ends_with("live")
    })
    .await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    screenshot("live");
    app.press_tile(&short, "live").await;
    app.expect("Mo no longer watched", |l| {
        l == "TRACE camerastate Mo on=true viewers=0"
    })
    .await;
    let decoding = |l: &str| l.starts_with("TRACE screen camera:");
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let _ = app.says(Duration::ZERO, |_| false).await;
    assert!(!app.says(Duration::from_millis(1500), decoding).await);
    // And again, on the track that is still there.
    xdotool(&["mousemove", "5", "5"]);
    app.press_tile(&short, "still").await;
    app.expect("Mo moving again", |l| {
        l.starts_with(&format!("TRACE camera-tile {short}")) && l.ends_with("live")
    })
    .await;

    // Off by its button, at once and for all; leaving a call with it on
    // turns it off, and the next call begins without.
    button();
    app.expect("the camera off", |l| l == "TRACE camera off")
        .await;
    mo.until("it off", |s| !s.on).await;
    button();
    app.expect("the question", |l| l == "TRACE dialog camera")
        .await;
    tokio::time::sleep(Duration::from_millis(900)).await;
    xdotool(&["key", "shift+Tab"]);
    xdotool(&["key", "Return"]);
    mo.until("it on", |s| s.on).await;
    xdotool(&["key", "ctrl+j"]);
    app.expect("the end of the call", |l| l == "TRACE camera off")
        .await;
    mo.until("it gone", |s| !s.on).await;
    xdotool(&["key", "ctrl+j"]);
    app.expect("the next call", |l| l == "TRACE voice connected")
        .await;
    assert!(
        !app.says(Duration::from_secs(1), |l| l.starts_with("TRACE camera "))
            .await,
        "the next call began with the camera"
    );

    // The question is open, and the channel is deleted: it closes with the
    // call, and the camera that was looked at goes off.
    button();
    app.expect("the question", |l| l == "TRACE dialog camera")
        .await;
    app.expect("a look at it", |l| l == "TRACE camera looked at")
        .await;
    let host = Identity::import(&std::fs::read_to_string(scratch.join("host")).unwrap()).unwrap();
    let (session, ready) = Session::connect(&host, &Options::new(url.split_once(' ').unwrap().0))
        .await
        .unwrap();
    let lounge = ready.channels.iter().find(|c| c.kind == ChannelKind::Voice);
    let id = lounge.unwrap().id.clone();
    session.act(&Action::ChannelDelete { id }).await.unwrap();
    app.expect("the question to close", |l| l == "TRACE dialog closed")
        .await;
    app.expect("the camera let go of", |l| l == "TRACE camera off")
        .await;
    xdotool(&["key", "Return"]);
    assert!(
        !app.says(Duration::from_secs(1), |l| l.starts_with("TRACE camera "))
            .await,
        "the camera came on after the call"
    );
    drop(app);
    let _ = std::fs::remove_dir_all(&scratch);
}

/// The program's camera in two sizes, each made while someone looks at it;
/// and of someone else's the size its tile has use for, or the one chosen at
/// the tile.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn a_picture_comes_in_the_size_there_is_use_for() {
    let settings = r#"{"theme":"moss-dark","language":"en","camera_preview":false}"#;
    let (app, url, owner, scratch) = scene("sizes", settings).await;
    let mut mo = join(&url, "Mo", 0, &owner).await;
    let mut ada = join(&url, "Ada", 1, &owner).await;
    press(CAMERA.0, CAMERA.1);
    app.expect("the camera on", |l| l == "TRACE camera on")
        .await;
    mo.wish(|w| (w.watch, w.layer) = (Some(owner.clone()), Some(Layer::High)));
    // As large as it was asked for, or as a machine that is short of time
    // has it: two thirds of that.
    let large = |s: &Seen| s.size == (1280, 720) || s.size == (852, 478);
    mo.until("the large picture", |s| s.pictures >= 5 && large(s))
        .await;
    ada.wish(|w| (w.watch, w.layer) = (Some(owner.clone()), Some(Layer::Low)));
    app.expect("that both are looked at", |l| {
        l == "TRACE wanted of the Camera: [Low, High]"
    })
    .await;
    ada.until("the small picture", |s| {
        s.pictures >= 5 && s.size == (320, 180)
    })
    .await;
    let near = |c: [u8; 3]| {
        let mark = c.iter().zip([60u8, 200, 240]);
        mark.into_iter().all(|(a, b)| a.abs_diff(b) < 40)
    };
    assert!(
        near(ada.seen.borrow().corner),
        "{:?}",
        ada.seen.borrow().corner
    );
    // Mo wants the small one too: some seconds later the large one is no
    // longer made, and both go on seeing the small one.
    mo.wish(|w| w.layer = Some(Layer::Low));
    mo.until("the small picture as well", |s| s.size == (320, 180))
        .await;
    app.expect("that only the small one is looked at", |l| {
        l == "TRACE wanted of the Camera: [Low]"
    })
    .await;
    let before = mo.seen.borrow().pictures;
    mo.until("it to go on", |s| s.pictures >= before + 20).await;
    assert_eq!(mo.seen.borrow().size, (320, 180));
    // Large again: the other encoder begins with a whole picture.
    mo.wish(|w| w.layer = Some(Layer::High));
    mo.until("the large picture again", large).await;
    mo.wish(|w| (w.watch, w.layer) = (None, None));
    ada.wish(|w| (w.watch, w.layer) = (None, None));

    // Mo's camera on the program's stage, alone and so large.
    mo.wish(|w| w.camera = true);
    app.expect("Mo's still", |l| l.starts_with("TRACE still from"))
        .await;
    let short: String = mo.id.chars().take(8).collect();
    app.press_tile(&short, "still").await;
    let large = |l: &str| l.starts_with("TRACE screen camera:") && l.contains(" 640x360 ");
    let little = |l: &str| l.starts_with("TRACE screen camera:") && l.contains(" 320x180 ");
    app.expect("that there is a choice", |l| {
        l.starts_with("TRACE size camera:") && l.contains("several: true")
    })
    .await;
    app.expect("the large one on the stage", large).await;
    // The button beside the one for the full screen, and its menu.
    let at = app.tile(&short, "live").await;
    let button = (at[0] + 50.0, at[1] + 18.0);
    press(button.0, button.1);
    tokio::time::sleep(Duration::from_millis(1200)).await;
    screenshot("size-menu-dark-en");
    xdotool(&["key", "Down"]);
    xdotool(&["key", "Down"]);
    xdotool(&["key", "Return"]);
    app.expect("the small one that was chosen", little).await;
    mo.until("only that to be looked at", |s| s.wanted == [Layer::Low])
        .await;
    drop(app);
    let _ = std::fs::remove_dir_all(&scratch);
}

/// Pictures only, for eyes: the stage with more and more people.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn the_stage_with_many() {
    if std::env::var_os("E2E_SHOTS").is_none() {
        return;
    }
    let names = [
        "Ada", "Ben", "Carla", "Dilan", "Esra", "Finn", "Greta", "Mo",
    ];
    for (look, settings, size) in [
        (
            "dark-en",
            r#"{"theme":"moss-dark","language":"en","camera_preview":false}"#,
            (1360, 880),
        ),
        (
            "light-de-narrow",
            r#"{"theme":"moss-light","language":"de","camera_preview":false}"#,
            (820, 780),
        ),
    ] {
        let (app, url, owner, scratch) = scene(look, settings).await;
        xdotool(&[
            "windowsize",
            "--sync",
            &window_id(),
            &size.0.to_string(),
            &size.1.to_string(),
        ]);
        tokio::time::sleep(Duration::from_millis(700)).await;
        press(CAMERA.0, size.1 as f32 - CAMERA_UP);
        app.expect("the camera on", |l| l == "TRACE camera on")
            .await;
        xdotool(&["key", "ctrl+comma"]);
        app.expect("the settings", |l| l == "TRACE dialog settings")
            .await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        // Its page is the third; the dialog, 720 wide, is in the middle.
        press(size.0 as f32 / 2.0 - 265.0, size.1 as f32 / 2.0 - 204.0);
        tokio::time::sleep(Duration::from_millis(900)).await;
        screenshot(&format!("settings-{look}"));
        xdotool(&["key", "Escape"]);
        tokio::time::sleep(Duration::from_millis(500)).await;
        xdotool(&["mousemove", "5", "5"]);
        let mut others: Vec<Other> = Vec::new();
        for (n, name) in names.iter().enumerate() {
            let other = join(&url, name, n, &owner).await;
            other.wish(|w| w.camera = true);
            app.expect("a still", |l| l.starts_with("TRACE still from"))
                .await;
            others.push(other);
            if [0, 3, 7].contains(&n) {
                screenshot(&format!("{}-stills-{look}", n + 2));
                let watched = others.len();
                for other in &others[if n == 0 {
                    0
                } else if n == 3 {
                    1
                } else {
                    4
                }..]
                {
                    let short: String = other.id.chars().take(8).collect();
                    app.press_tile(&short, "still").await;
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
                xdotool(&["mousemove", "5", "5"]);
                tokio::time::sleep(Duration::from_millis(1500)).await;
                screenshot(&format!("{}-live-{look}", watched + 1));
            }
        }
        // A screen: the next one shared is watched with its key.
        others[7].wish(|w| w.screen = true);
        app.expect("a screen", |l| l.contains("screen=true")).await;
        press_watch_key();
        app.expect("the screen's tile", |l| l.starts_with("TRACE tile "))
            .await;
        tokio::time::sleep(Duration::from_millis(1500)).await;
        screenshot(&format!("9-and-a-screen-{look}"));
        drop(app);
        drop(others);
        let _ = std::fs::remove_dir_all(&scratch);
    }
}

/// Four phones held upright beside each other: their tiles are narrower than
/// the buttons over them are long. Every button is on its tile all the same,
/// and none over the sound's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn narrow_screens_keep_their_buttons() {
    let settings = r#"{"theme":"moss-dark","language":"en"}"#;
    let (app, url, owner, scratch) = scene("upright", settings).await;
    xdotool(&["windowsize", "--sync", &window_id(), "1360", "880"]);
    let mut others = Vec::new();
    for (n, name) in ["Ada", "Ben", "Carla Bruckner", "Mo"].iter().enumerate() {
        let other = join(&url, name, n, &owner).await;
        other.wish(|w| (w.screen, w.tall) = (true, true));
        app.expect("a screen", |l| l.contains("screen=true")).await;
        press_watch_key();
        let tile = format!("TRACE tile {}", &other.id[..8]);
        app.expect("its tile", |l| l.starts_with(&tile)).await;
        others.push(other);
    }
    tokio::time::sleep(Duration::from_millis(1500)).await;
    while app.next().is_some() {}
    let last = |what: &str, id: &str| -> [f32; 4] {
        let start = format!("TRACE {what} {id}");
        let said = app.said.borrow();
        let line = said.iter().rev().find(|l| l.starts_with(&start));
        let line = line.unwrap_or_else(|| panic!("no {what} of {id}"));
        let place = line.split(' ').skip(3).take(2);
        let place: Vec<f32> = place
            .flat_map(|two| two.split([',', 'x']))
            .map(|n| n.parse().unwrap())
            .collect();
        place.try_into().unwrap()
    };
    let last_one = last("tile", &others[2].id[..8]);
    for step in [0.0, 6.0] {
        let x = last_one[0] + last_one[2] / 2.0 + step;
        let y = last_one[1] + last_one[3] / 3.0;
        let to = (x.to_string(), y.to_string());
        xdotool(&["mousemove", "--window", &window_id(), &to.0, &to.1]);
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    screenshot("four-upright");
    for other in &others {
        let id = &other.id[..8];
        let tile = last("tile-box", id);
        assert!(tile[2] < 188.0, "wide enough for all: {tile:?}");
        let bars = [last("tile-buttons", id), last("tile-sound", id)];
        for bar in bars {
            let within = bar[0] >= tile[0]
                && bar[1] >= tile[1]
                && bar[0] + bar[2] <= tile[0] + tile[2] + 0.5
                && bar[1] + bar[3] <= tile[1] + tile[3] + 0.5;
            assert!(within, "{bar:?} is not on {tile:?}");
        }
        let [buttons, sound] = bars;
        let apart = sound[1] + sound[3] <= buttons[1] || buttons[1] + buttons[3] <= sound[1];
        assert!(apart, "{buttons:?} over {sound:?}");
    }
    drop(app);
    drop(others);
    let _ = std::fs::remove_dir_all(&scratch);
}

/// Pictures only: the choice of a size, and the words over a picture that
/// comes small because its sender's line carries no more.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a display with a window manager and xdotool: run ./e2e.sh"]
async fn what_a_size_looks_like() {
    if std::env::var_os("E2E_SHOTS").is_none() {
        return;
    }
    for (look, settings, size) in [
        (
            "dark-en",
            r#"{"theme":"moss-dark","language":"en"}"#,
            (1360, 880),
        ),
        (
            "light-de-narrow",
            r#"{"theme":"moss-light","language":"de"}"#,
            (820, 780),
        ),
    ] {
        let (app, url, owner, scratch) = scene(&format!("size-{look}"), settings).await;
        let (w, h) = (size.0.to_string(), size.1.to_string());
        xdotool(&["windowsize", "--sync", &window_id(), &w, &h]);
        let mo = join(&url, "Mo", 0, &owner).await;
        mo.wish(|w| (w.camera, w.short) = (true, true));
        app.expect("a still", |l| l.starts_with("TRACE still from"))
            .await;
        let short: String = mo.id.chars().take(8).collect();
        app.press_tile(&short, "still").await;
        app.expect("why it is small", |l| {
            l.starts_with("TRACE size camera:") && l.contains("Sender")
        })
        .await;
        let at = app.tile(&short, "live").await;
        press(at[0] + 50.0, at[1] + 18.0);
        tokio::time::sleep(Duration::from_millis(1200)).await;
        screenshot(&format!("size-camera-{look}"));
        xdotool(&["key", "Escape"]);
        app.press_tile(&short, "live").await;
        mo.wish(|w| (w.camera, w.screen) = (false, true));
        app.expect("a screen", |l| l.contains("screen=true")).await;
        press_watch_key();
        app.expect("its tile", |l| l.starts_with("TRACE tile "))
            .await;
        // In the narrow window its place has no use for more than is sent.
        let why = |l: &str| l.starts_with("TRACE size ") && l.contains("Sender");
        assert_eq!(
            app.says(Duration::from_secs(9), why).await,
            look == "dark-en"
        );
        // The pointer on it, for its buttons.
        let line = {
            let said = app.said.borrow();
            let tile = said.iter().rev().find(|l| l.starts_with("TRACE tile "));
            tile.expect("its tile").clone()
        };
        let place = line.split(' ').rev().skip(1).take(2);
        let place = place.flat_map(|two| two.split([',', 'x']));
        let place: Vec<f32> = place.map(|n| n.parse().unwrap()).collect();
        let (x, y) = (place[2] + place[0] / 2.0, place[3] + place[1] / 2.0);
        for step in [0.0, 6.0] {
            let to = ((x + step).to_string(), y.to_string());
            xdotool(&["mousemove", "--window", &window_id(), &to.0, &to.1]);
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        screenshot(&format!("size-screen-{look}"));
        drop(app);
        drop(mo);
        let _ = std::fs::remove_dir_all(&scratch);
    }
}

fn press_watch_key() {
    xdotool(&["key", "ctrl+shift+w"]);
}

/// Where the camera's button is from the window's upper left corner, and
/// from its lower edge.
const CAMERA: (f32, f32) = (206.0, 772.0);
const CAMERA_UP: f32 = 88.0;
