//! Voice through the core, against a real server: two clients in a channel
//! with real Opus, a screen share, leaving, coming back and being removed.

// Tests may end on what they did not expect; the code they test may not.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use common::{Client, channel, join, wait, with_owner};
use schatter_core::Event;
use schatter_core::voice::{Call, Link, Source, TrackId, TrackKind, VideoCodec, VoiceEvent};
use schatter_core::wire::{Action, ChannelKind, Frame, Layer, Request, Video};

const RATE: u32 = 48_000;
const FRAME: usize = 960;

/// Eight notes, 200 ms each, round and round; all on a bin of a 20 ms frame.
fn melody(base: f32) -> [f32; 8] {
    std::array::from_fn(|i| base + 100.0 * i as f32)
}

/// One client in a call: plays its melody into the microphone and keeps
/// what it hears.
struct Party {
    client: Client,
    call: Call,
    notes: [f32; 8],
    encoder: opus::Encoder,
    phase: f32,
    n: u32,
    connected: bool,
    tracks: HashMap<TrackId, (TrackKind, Source)>,
    ended: Vec<TrackId>,
    heard: HashMap<TrackId, Vec<Arc<[u8]>>>,
    /// The time each frame of sound was stamped with, at 48 kHz.
    stamps: HashMap<TrackId, Vec<u64>>,
    screen: Option<bool>,
    screen_ended: bool,
    sharing: bool,
    keyframes_wanted: usize,
    camera: Option<bool>,
    camera_whole: usize,
    /// The sizes its camera is sent in, while it is sent in several, and
    /// whole pictures asked for of each.
    sizes: Vec<Layer>,
    whole_of: Vec<Layer>,
    estimates: Vec<u64>,
    links: Vec<Link>,
    /// Bytes each picture of the screen is padded to.
    picture: usize,
    /// Whether the pictures are as large as the last estimate allows.
    follow: bool,
    closed: Option<String>,
}

impl Party {
    async fn new(client: Client, lounge: &str, base: f32) -> Party {
        let call = Call::join(&client.handle(), lounge).await.unwrap();
        Party {
            client,
            call,
            notes: melody(base),
            encoder: opus::Encoder::new(RATE, opus::Channels::Mono, opus::Application::Voip)
                .unwrap(),
            phase: 0.0,
            n: 0,
            connected: false,
            tracks: HashMap::new(),
            ended: Vec::new(),
            heard: HashMap::new(),
            stamps: HashMap::new(),
            screen: None,
            screen_ended: false,
            sharing: false,
            keyframes_wanted: 0,
            camera: None,
            camera_whole: 0,
            sizes: Vec::new(),
            whole_of: Vec::new(),
            estimates: Vec::new(),
            links: Vec::new(),
            picture: 3000,
            follow: false,
            closed: None,
        }
    }

    async fn run(&mut self, time: Duration) {
        let end = tokio::time::Instant::now() + time;
        let mut tick = tokio::time::interval(Duration::from_millis(20));
        loop {
            tokio::select! {
                _ = tokio::time::sleep_until(end) => return,
                event = self.client.session.next() => match event {
                    Some(Event::Frame(frame)) => {
                        if !self.call.signal(&frame) {
                            self.client.keep(frame);
                        }
                    }
                    other => panic!("{other:?}"),
                },
                event = self.call.next(), if self.closed.is_none() => match event {
                    Some(VoiceEvent::Connected) => self.connected = true,
                    Some(VoiceEvent::Track { track, kind, source }) => {
                        assert!(self.tracks.insert(track, (kind, source)).is_none());
                    }
                    Some(VoiceEvent::TrackEnded { track }) => self.ended.push(track),
                    Some(VoiceEvent::Audio { track, data, time, .. }) => {
                        assert!(self.tracks.contains_key(&track), "media on a track never told");
                        self.stamps.entry(track).or_default().push(time);
                        self.heard.entry(track).or_default().push(data);
                    }
                    Some(VoiceEvent::Video { track, data, .. }) => {
                        assert!(self.tracks.contains_key(&track), "media on a track never told");
                        self.heard.entry(track).or_default().push(data);
                    }
                    Some(VoiceEvent::ScreenReady { audio, .. }) => self.screen = Some(audio),
                    Some(VoiceEvent::ScreenEnded) => self.screen_ended = true,
                    Some(VoiceEvent::KeyframeWanted) => self.keyframes_wanted += 1,
                    Some(VoiceEvent::CameraReady { first }) => {
                        assert_eq!(first, Some(VideoCodec::Vp8), "the first the server lists");
                        self.camera = Some(true);
                    }
                    Some(VoiceEvent::CameraEnded) => self.camera = Some(false),
                    Some(VoiceEvent::CameraKeyframeWanted) => {
                        self.camera_whole += 1;
                        self.whole_of.push(Layer::High);
                    }
                    Some(VoiceEvent::SmallKeyframeWanted { video, layer }) => {
                        assert_eq!(video, Video::Camera);
                        self.whole_of.push(layer);
                    }
                    Some(VoiceEvent::Estimate(bits)) => {
                        self.estimates.push(bits);
                        if self.follow {
                            // Fifty pictures a second, nine tenths of it.
                            self.picture = (bits as usize * 9 / 10 / 8 / 50).clamp(200, 20_000);
                        }
                    }
                    Some(VoiceEvent::Link(link)) => self.links.push(link),
                    Some(VoiceEvent::Closed(why)) => self.closed = Some(why),
                    None => panic!("the call ended without saying so"),
                },
                _ = tick.tick() => self.produce(),
            }
        }
    }

    /// 20 ms of the melody, and of the screen while it is shared.
    fn produce(&mut self) {
        if !self.connected || self.closed.is_some() {
            return;
        }
        let n = self.n;
        self.n += 1;
        let note = self.notes[(n as usize / 10) % 8];
        let step = std::f32::consts::TAU * note / RATE as f32;
        let pcm: Vec<f32> = (0..FRAME)
            .map(|_| {
                let s = 0.3 * self.phase.sin();
                self.phase = (self.phase + step) % std::f32::consts::TAU;
                s
            })
            .collect();
        let mut out = vec![0u8; 1500];
        let len = self.encoder.encode_float(&pcm, &mut out).unwrap();
        self.call.send_voice(&out[..len], FRAME as u32);
        self.film();

        if self.sharing && self.screen.is_some() && !self.screen_ended {
            // Shaped like a VP8 frame (the lowest bit of the first byte is
            // zero for a keyframe), numbered, and larger than one packet.
            let mut frame = vec![if n.is_multiple_of(25) { 0x10 } else { 0x11 }, 0x02, 0x00];
            frame.extend(format!("screen {n} ").as_bytes());
            frame.resize(frame.len() + self.picture, 0x5a);
            self.call.send_screen_video(VideoCodec::Vp8, &frame);
            self.call
                .send_screen_audio(format!("sound {n}").as_bytes(), FRAME as u32);
        }
    }

    /// A picture of the camera beside each 20 ms, while it is on.
    fn film(&self) {
        if !self.sizes.is_empty() && self.camera == Some(true) {
            let n = self.n;
            for layer in &self.sizes {
                let mut frame = vec![u8::from(!n.is_multiple_of(25)) | 0x10, 0x02, 0x00];
                frame.extend(format!("{} {n} ", layer.name()).as_bytes());
                frame.resize(200 << (*layer as usize * 2), 0x5a);
                self.call
                    .send_layer(Video::Camera, *layer, VideoCodec::Vp8, &frame);
            }
        } else if self.camera == Some(true) {
            let n = self.n;
            let mut frame = vec![if n.is_multiple_of(25) { 0x10 } else { 0x11 }, 0x02, 0x00];
            frame.extend(format!("camera {n} ").as_bytes());
            frame.resize(1500, 0x5a);
            self.call.send_camera(VideoCodec::Vp8, &frame);
        }
    }

    fn track(&self, kind: TrackKind, source: &Source) -> Option<TrackId> {
        self.tracks
            .iter()
            .find(|(id, (k, s))| *k == kind && s == source && !self.ended.contains(id))
            .map(|(id, _)| *id)
    }

    fn frames(&self, kind: TrackKind, source: &Source) -> &[Arc<[u8]>] {
        self.track(kind, source)
            .and_then(|id| self.heard.get(&id))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

async fn until(
    a: &mut Party,
    b: &mut Party,
    what: &str,
    mut done: impl FnMut(&Party, &Party) -> bool,
) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !done(a, b) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for {what}"
        );
        tokio::join!(
            a.run(Duration::from_millis(100)),
            b.run(Duration::from_millis(100))
        );
    }
}

/// Power of `freq` in `pcm` against all the power there is (Goertzel).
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

/// Decodes a voice and checks that it plays `notes` in their order.
fn hear_melody(frames: &[Arc<[u8]>], notes: &[f32; 8]) {
    let mut decoder = opus::Decoder::new(RATE, opus::Channels::Mono).unwrap();
    let mut pcm = vec![0f32; FRAME];
    let mut heard = Vec::new();
    for frame in frames {
        assert_eq!(decoder.decode_float(frame, &mut pcm, false).unwrap(), FRAME);
        let (note, clean) = notes
            .iter()
            .enumerate()
            .map(|(i, f)| (i, purity(&pcm, *f)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        if clean > 0.8 {
            heard.push(note);
        }
    }
    assert!(
        heard.len() * 10 >= frames.len() * 8,
        "only {} of {} frames are a clean note",
        heard.len(),
        frames.len()
    );
    heard.dedup();
    assert!(
        heard.windows(2).all(|w| w[1] == (w[0] + 1) % 8),
        "notes out of order: {heard:?}"
    );
    assert!(heard.len() >= 4, "too few notes to tell: {heard:?}");
}

fn numbers(frames: &[Arc<[u8]>], prefix: &str) -> Vec<u32> {
    frames
        .iter()
        .filter_map(|f| {
            let text = String::from_utf8_lossy(f);
            let at = text.find(prefix)?;
            text[at + prefix.len()..].split(' ').next()?.parse().ok()
        })
        .collect()
}

/// A camera beside a screen of the same person: each asked for apart, its
/// stills for everyone, and over when it is turned off.
#[tokio::test]
async fn a_camera_is_shown_as_stills_and_live_to_who_asks() {
    let (server, olivia_id, mut owner, ready) = with_owner().await;
    let lounge = channel(&ready, ChannelKind::Voice);
    let (_, mo_client, _) = join(&server, &mut owner, "Mo").await;
    let o = olivia_id.id().to_owned();
    let (camera, screen) = (Source::Camera(o.clone()), Source::Screen(o.clone()));
    let mut olivia = Party::new(owner, &lounge, 400.0).await;
    let mut mo = Party::new(mo_client, &lounge, 1300.0).await;
    until(&mut olivia, &mut mo, "the call", |o, m| {
        o.connected && m.connected
    })
    .await;

    olivia.call.start_camera().await.unwrap();
    olivia.call.start_screen(false).await.unwrap();
    olivia.sharing = true;
    until(&mut olivia, &mut mo, "both slots", |o, _| {
        o.camera == Some(true) && o.screen == Some(false)
    })
    .await;
    // What is no still is not sent.
    assert!(olivia.call.send_still(b"nothing").await.is_err());
    let mut still = vec![
        0xff, 0xd8, 0xff, 0xc0, 0, 11, 8, 0, 180, 1, 64, 1, 1, 0x11, 0,
    ];
    still.resize(900, 7);
    olivia.call.send_still(&still).await.unwrap();
    let seen = wait(&mut mo.client, |frame| match frame {
        Frame::CameraSnap { user, data } if *user == o => schatter_core::wire::read_still(data),
        _ => None,
    });
    let (_, seen) = tokio::join!(olivia.run(Duration::from_millis(300)), seen);
    assert_eq!(seen, still);
    assert!(mo.track(TrackKind::Video, &camera).is_none());

    // The camera alone, then the screen as well, then the camera no more:
    // its track stays where it is, and nothing comes on it.
    mo.call.watch_camera(&o, true).await.unwrap();
    until(&mut olivia, &mut mo, "the camera", |o, m| {
        o.camera_whole > 0 && m.frames(TrackKind::Video, &camera).len() >= 20
    })
    .await;
    assert!(mo.track(TrackKind::Video, &screen).is_none());
    let numbered = numbers(mo.frames(TrackKind::Video, &camera), "camera ");
    assert!(numbered.windows(2).all(|w| w[0] < w[1]), "{numbered:?}");
    mo.call.watch(&o, true).await.unwrap();
    until(&mut olivia, &mut mo, "the screen beside it", |_, m| {
        m.frames(TrackKind::Video, &screen).len() >= 20
    })
    .await;
    mo.call.watch_camera(&o, false).await.unwrap();
    let both = Duration::from_millis(300);
    tokio::join!(olivia.run(both), mo.run(both));
    let (cameras, screens) = (
        mo.frames(TrackKind::Video, &camera).len(),
        mo.frames(TrackKind::Video, &screen).len(),
    );
    tokio::join!(olivia.run(both), mo.run(both));
    assert_eq!(mo.frames(TrackKind::Video, &camera).len(), cameras);
    assert!(mo.frames(TrackKind::Video, &screen).len() > screens);
    let track = mo.track(TrackKind::Video, &camera).unwrap();
    mo.call.watch_camera(&o, true).await.unwrap();
    until(&mut olivia, &mut mo, "the camera again", |_, m| {
        m.frames(TrackKind::Video, &camera).len() > cameras + 10
    })
    .await;
    assert_eq!(mo.track(TrackKind::Video, &camera), Some(track));

    olivia.call.stop_camera().await.unwrap();
    until(&mut olivia, &mut mo, "the end of the camera", |o, m| {
        o.camera == Some(false) && m.track(TrackKind::Video, &camera).is_none()
    })
    .await;
    assert!(mo.track(TrackKind::Video, &screen).is_some());
    assert!(olivia.closed.is_none() && mo.closed.is_none());
}

/// A camera in three sizes: its owner is told which are looked at, the
/// viewer is sent the one they ask for, and over a change of size every
/// picture goes on to arrive whole, one after the other.
#[tokio::test]
async fn a_camera_in_several_sizes_is_sent_in_the_one_asked_for() {
    let (server, olivia_id, mut owner, ready) = with_owner().await;
    let lounge = channel(&ready, ChannelKind::Voice);
    let (_, mo_client, _) = join(&server, &mut owner, "Mo").await;
    let o = olivia_id.id().to_owned();
    let camera = Source::Camera(o.clone());
    let mut olivia = Party::new(owner, &lounge, 400.0).await;
    let mut mo = Party::new(mo_client, &lounge, 1300.0).await;
    until(&mut olivia, &mut mo, "the call", |o, m| {
        o.connected && m.connected
    })
    .await;
    let all = [Layer::Low, Layer::Mid, Layer::High];
    olivia.call.start_camera_in(&all).await.unwrap();
    olivia.sizes = all.to_vec();
    until(&mut olivia, &mut mo, "the slot", |o, _| {
        o.camera == Some(true)
    })
    .await;

    // How many of the last pictures are of `layer`, and all of them in turn.
    let last = |m: &Party, layer: Layer, n: usize| {
        let frames = m.frames(TrackKind::Video, &camera);
        let of = |f: &Arc<[u8]>| f[3..].starts_with(format!("{} ", layer.name()).as_bytes());
        frames.len() >= n && frames[frames.len() - n..].iter().all(of)
    };
    for (n, layer) in [Layer::Low, Layer::High, Layer::Mid]
        .into_iter()
        .enumerate()
    {
        olivia.whole_of.clear();
        mo.call.watch_in(&o, Video::Camera, layer).await.unwrap();
        until(&mut olivia, &mut mo, "the size asked for", |_, m| {
            last(m, layer, 20)
        })
        .await;
        // One that begins a whole picture came along by itself, or was
        // asked for by its name.
        assert!(
            n == 0 || olivia.whole_of.contains(&layer),
            "{:?}",
            olivia.whole_of
        );
        // A viewer is moved once a second at most.
        let while_ = Duration::from_millis(1100);
        tokio::join!(olivia.run(while_), mo.run(while_));
    }
    let shown: Vec<Vec<Layer>> = {
        let seen = |f: &Frame| match f {
            Frame::LayerShown { layer, layers, .. } => {
                assert_eq!(layers[..], all);
                Some(vec![*layer])
            }
            _ => None,
        };
        mo.client.kept().iter().filter_map(seen).collect()
    };
    assert_eq!(shown, [[Layer::Low], [Layer::High], [Layer::Mid]]);
    let wanted = olivia.client.kept().iter().filter_map(|f| match f {
        Frame::LayersWanted { kind, layers } => Some((*kind, layers.clone())),
        _ => None,
    });
    let wanted: Vec<_> = wanted.collect();
    assert_eq!(wanted[0], (Video::Camera, vec![Layer::High]));
    assert!(
        wanted.contains(&(Video::Camera, vec![Layer::Low])),
        "{wanted:?}"
    );
    // Who watches is told how their own line does, on which nothing is lost;
    // who shows is not.
    let lines = |p: &Party| -> Vec<u8> {
        let lost = p.client.kept().iter().filter_map(|f| match f {
            Frame::Line { lost } => Some(*lost),
            _ => None,
        });
        lost.collect()
    };
    assert_eq!((lines(&mo), lines(&olivia)), (vec![0], vec![]));

    // Every picture is whole, and each later than the last.
    let frames = mo.frames(TrackKind::Video, &camera);
    let number = |f: &Arc<[u8]>| -> u32 {
        let text = String::from_utf8_lossy(&f[3..20]).into_owned();
        text.split(' ').nth(1).unwrap().parse().unwrap()
    };
    let numbers: Vec<u32> = frames.iter().map(number).collect();
    assert!(numbers.windows(2).all(|w| w[0] <= w[1]), "{numbers:?}");
    let gaps = numbers.windows(2).filter(|w| w[1] - w[0] > 1).count();
    assert!(gaps <= 1, "{gaps} gaps: {numbers:?}");
    assert!(olivia.closed.is_none() && mo.closed.is_none());
}

#[tokio::test]
async fn two_clients_talk_share_leave_and_come_back() {
    let (server, olivia_id, mut owner, ready) = with_owner().await;
    let lounge = channel(&ready, ChannelKind::Voice);
    let (mo_id, mo_client, _) = join(&server, &mut owner, "Mo").await;
    let o_voice = Source::Voice(olivia_id.id().to_owned());
    let m_voice = Source::Voice(mo_id.id().to_owned());
    let o_screen = Source::Screen(olivia_id.id().to_owned());

    let mut olivia = Party::new(owner, &lounge, 400.0).await;
    let mut mo = Party::new(mo_client, &lounge, 1300.0).await;

    // Each hears the other, and it is the other's melody.
    until(&mut olivia, &mut mo, "both voices", |o, m| {
        o.frames(TrackKind::Audio, &m_voice).len() >= 75
            && m.frames(TrackKind::Audio, &o_voice).len() >= 75
    })
    .await;
    hear_melody(mo.frames(TrackKind::Audio, &o_voice), &melody(400.0));
    hear_melody(olivia.frames(TrackKind::Audio, &m_voice), &melody(1300.0));
    assert_eq!(olivia.tracks.len(), 1);
    assert_eq!(mo.tracks.len(), 1);

    // Olivia shares her screen with sound. Mo is sent none of it unasked.
    olivia.call.start_screen(true).await.unwrap();
    olivia.sharing = true;
    until(&mut olivia, &mut mo, "the screen slots", |o, _| {
        o.screen == Some(true)
    })
    .await;
    // She says what it shows, and he is told; what no server would take is
    // not sent.
    olivia.call.set_screen_title("  Factorio ").await.unwrap();
    assert!(olivia.call.set_screen_title("two\nlines").await.is_err());
    assert!(olivia.call.set_screen_title(&"x".repeat(65)).await.is_err());
    tokio::join!(
        olivia.run(Duration::from_millis(400)),
        mo.run(Duration::from_millis(400))
    );
    assert_eq!(mo.tracks.len(), 1, "a screen nobody asked to watch");
    let title = wait(&mut mo.client, |frame| match frame {
        Frame::VoiceState { state } if state.user == olivia_id.id() && state.screen => {
            state.title.clone()
        }
        _ => None,
    })
    .await;
    assert_eq!(title, "Factorio");

    // He asks; she is asked for a keyframe; picture and sound arrive whole
    // and in order.
    mo.call.watch(olivia_id.id(), true).await.unwrap();
    until(&mut olivia, &mut mo, "the screen", |o, m| {
        o.keyframes_wanted > 0
            && m.frames(TrackKind::Video, &o_screen).len() >= 20
            && m.frames(TrackKind::Audio, &o_screen).len() >= 20
    })
    .await;
    let pictures = mo.frames(TrackKind::Video, &o_screen);
    assert!(pictures.iter().all(|f| f.len() > 3000));
    let seen = numbers(pictures, "screen ");
    assert!(
        seen.len() >= 20 && seen.windows(2).all(|w| w[0] < w[1]),
        "{seen:?}"
    );
    let sound = numbers(mo.frames(TrackKind::Audio, &o_screen), "sound ");
    assert!(
        sound.len() >= 20 && sound.windows(2).all(|w| w[0] < w[1]),
        "{sound:?}"
    );

    // She stops: her slots go, and his tracks of her screen end.
    olivia.call.stop_screen().await.unwrap();
    until(&mut olivia, &mut mo, "the end of the share", |o, m| {
        o.screen_ended
            && m.track(TrackKind::Video, &o_screen).is_none()
            && m.track(TrackKind::Audio, &o_screen).is_none()
    })
    .await;
    assert_eq!(mo.ended.len(), 2);
    assert_eq!(olivia.closed, None);
    assert_eq!(mo.closed, None);

    // Mo leaves: his voice ends for her, and everyone is told.
    let Party {
        client: mo_client,
        call,
        ..
    } = mo;
    call.leave().await;
    let mut mo_client = mo_client;
    wait(&mut mo_client, |f| match f {
        Frame::VoiceState { state } if state.user == mo_id.id() && state.channel.is_none() => {
            Some(())
        }
        _ => None,
    })
    .await;

    // And comes back: a new connection, and they hear each other again.
    let mut mo = Party::new(mo_client, &lounge, 1300.0).await;
    let before = olivia.heard.values().map(Vec::len).sum::<usize>();
    until(&mut olivia, &mut mo, "the voices again", |o, m| {
        m.frames(TrackKind::Audio, &o_voice).len() >= 75
            && o.heard.values().map(Vec::len).sum::<usize>() >= before + 75
    })
    .await;
    hear_melody(mo.frames(TrackKind::Audio, &o_voice), &melody(400.0));
    // His earlier voice track ended for her; the new one is another track.
    assert!(olivia.ended.len() == 1, "{:?}", olivia.ended);
    hear_melody(olivia.frames(TrackKind::Audio, &m_voice), &melody(1300.0));

    // The owner removes him from voice: his call is told and ends; his
    // session does not.
    olivia
        .client
        .act(&Action::VoiceKick {
            user: mo_id.id().to_owned(),
        })
        .await
        .unwrap();
    until(&mut olivia, &mut mo, "the kick", |_, m| m.closed.is_some()).await;
    mo.client
        .say(&channel(&ready, ChannelKind::Text), "still here", None)
        .await
        .unwrap();
    wait(&mut olivia.client, |f| match f {
        Frame::Message { m } if m.content == "still here" => Some(()),
        _ => None,
    })
    .await;
}

/// A client that sends nothing while nobody speaks stamps the frame after
/// a pause with when it was spoken: the other side sees the pause as a
/// pause, not as sound that is late.
/// Someone turns a camera on just as this person goes to another channel: the
/// offer about it is on its way when they leave, and comes before the answer
/// to the next join. It is of the call that is over, and ends nothing.
#[tokio::test]
async fn an_offer_of_the_call_before_does_not_end_the_next() {
    let (_server, _id, owner, ready) = with_owner().await;
    let lounge = channel(&ready, ChannelKind::Voice);
    let mut olivia = Party::new(owner, &lounge, 262.0).await;
    for camera in [None, Some("3")] {
        let late = serde_json::json!({"t": "voice_offer", "sdp": "v=0\r\n", "camera": camera.map(|video| serde_json::json!({"video": video}))});
        let late: Frame = serde_json::from_value(late).unwrap();
        assert!(olivia.call.signal(&late));
    }
    olivia.run(Duration::from_secs(3)).await;
    assert_eq!(olivia.closed, None);
    assert!(olivia.connected);
}

#[tokio::test]
async fn a_pause_arrives_as_a_pause() {
    let (server, _olivia_id, mut owner, ready) = with_owner().await;
    let lounge = channel(&ready, ChannelKind::Voice);
    let (_mo_id, mo_client, _) = join(&server, &mut owner, "Mo").await;
    let mut olivia = Call::join(&owner.handle(), &lounge).await.unwrap();
    let mut mo = Call::join(&mo_client.handle(), &lounge).await.unwrap();

    // Both connections up, each answering the server's offers.
    let mut owner = owner;
    let mut mo_client = mo_client;
    let mut times: Vec<u64> = Vec::new();
    let mut up = (false, false);
    let mut encoder =
        opus::Encoder::new(RATE, opus::Channels::Mono, opus::Application::Voip).unwrap();
    let pcm = vec![0.1f32; FRAME];
    let mut sent = 0u32;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let mut tick = tokio::time::interval(Duration::from_millis(20));
    // Ten frames, then as if 50 frames (one second) were not sent, then ten more.
    // Until the last of them is here, not until twenty are: the server may
    // still be setting up the way to Mo when the first one or two are sent,
    // and those then never arrive.
    let last = 69 * FRAME as u64;
    while times.last() != Some(&last) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the last frame did not arrive; these did: {:?}",
            times.iter().map(|t| t / FRAME as u64).collect::<Vec<_>>()
        );
        tokio::select! {
            Some(Event::Frame(frame)) = owner.session.next() => { olivia.signal(&frame); }
            Some(Event::Frame(frame)) = mo_client.session.next() => { mo.signal(&frame); }
            Some(event) = olivia.next() => if event == VoiceEvent::Connected { up.0 = true },
            Some(event) = mo.next() => match event {
                VoiceEvent::Connected => up.1 = true,
                VoiceEvent::Audio { time, .. } => times.push(time),
                _ => {}
            },
            _ = tick.tick() => {
                if up.0 && up.1 && sent < 20 {
                    let at = u64::from(sent + if sent >= 10 { 50 } else { 0 }) * FRAME as u64;
                    let mut out = vec![0u8; 1500];
                    let len = encoder.encode_float(&pcm, &mut out).unwrap();
                    olivia.send_voice_at(&out[..len], FRAME as u32, at);
                    sent += 1;
                }
            }
        }
    }
    let steps: Vec<u64> = times.windows(2).map(|w| w[1].wrapping_sub(w[0])).collect();
    let pauses: Vec<u64> = steps
        .iter()
        .copied()
        .filter(|s| *s != FRAME as u64)
        .collect();
    // One step of the pause (51 frames: the frame and the 50 not sent);
    // every other step is one frame.
    assert_eq!(
        pauses,
        [51 * FRAME as u64],
        "steps between frames: {steps:?}"
    );
}

/// A share is told what the way to the server carries, and how the
/// connection does. On one machine that is far more than it began with,
/// found within seconds of asking for it; a call with voice alone is told
/// where it starts and nothing is sent to find more.
#[tokio::test]
async fn a_share_is_told_what_the_way_carries() {
    let (server, olivia_id, mut owner, ready) = with_owner().await;
    let lounge = channel(&ready, ChannelKind::Voice);
    let (_mo_id, mo_client, _) = join(&server, &mut owner, "Mo").await;
    let mut olivia = Party::new(owner, &lounge, 400.0).await;
    let mut mo = Party::new(mo_client, &lounge, 1300.0).await;
    until(&mut olivia, &mut mo, "a second of voice", |o, m| {
        !o.links.is_empty() && !m.links.is_empty()
    })
    .await;
    let voice = olivia.links[0];
    assert!(voice.sent > 0 && voice.sent < 20_000, "{voice:?}");
    assert!(voice.rtt_ms.is_some_and(|ms| ms < 1000), "{voice:?}");
    assert!(olivia.estimates.iter().all(|&bits| bits <= 1_500_000));

    olivia.call.start_screen(false).await.unwrap();
    olivia.sharing = true;
    olivia.picture = 20_000; // fifty a second: 8 Mbit/s
    olivia.call.want_bitrate(8_000_000);
    until(&mut olivia, &mut mo, "the screen slots", |o, _| {
        o.screen.is_some()
    })
    .await;
    mo.call.watch(olivia_id.id(), true).await.unwrap();
    until(&mut olivia, &mut mo, "room for the share", |o, m| {
        o.estimates.last().is_some_and(|&bits| bits > 3_000_000)
            && m.links.last().is_some_and(|l| l.received > 1_000_000)
    })
    .await;
    let last = olivia.links.last().unwrap();
    assert!(last.sent > 1_000_000, "{last:?}");
    assert!(last.lost_out.is_some_and(|lost| lost < 50), "{last:?}");
    // Told when it changed, not with every acknowledgement.
    assert!(olivia.estimates.len() < 200, "{}", olivia.estimates.len());
    assert_eq!(olivia.closed, None);
}

/// A share that sends no more than the estimate allows still finds the
/// room there is: what it asked for is looked for with more than it sends.
#[tokio::test]
async fn a_share_that_follows_the_estimate_finds_room() {
    let (server, olivia_id, mut owner, ready) = with_owner().await;
    let lounge = channel(&ready, ChannelKind::Voice);
    let (_mo_id, mo_client, _) = join(&server, &mut owner, "Mo").await;
    let mut olivia = Party::new(owner, &lounge, 400.0).await;
    let mut mo = Party::new(mo_client, &lounge, 1300.0).await;
    until(&mut olivia, &mut mo, "both up", |o, m| {
        o.connected && m.connected
    })
    .await;
    olivia.call.start_screen(false).await.unwrap();
    olivia.sharing = true;
    olivia.follow = true;
    olivia.picture = 3375; // what the first estimate allows
    olivia.call.want_bitrate(8_000_000);
    until(&mut olivia, &mut mo, "the screen slots", |o, _| {
        o.screen.is_some()
    })
    .await;
    mo.call.watch(olivia_id.id(), true).await.unwrap();
    let began = std::time::Instant::now();
    until(&mut olivia, &mut mo, "room for the share", |o, _| {
        o.estimates.last().is_some_and(|&bits| bits > 4_000_000)
    })
    .await;
    eprintln!("found in {:?}: {:?}", began.elapsed(), olivia.estimates);
}

/// Whoever watches a screen sees it as it is now. More than six megabits
/// a second used to wait in the sender, a millisecond's timer for every
/// packet, and after some minutes the picture was a minute old (reported
/// from use, 2026-12-25). The same share again after a pause in its sound:
/// the sound is stamped with the pause, as the pictures are.
#[tokio::test]
async fn a_share_of_many_bits_is_seen_as_it_happens() {
    let (server, olivia_id, mut owner, ready) = with_owner().await;
    let lounge = channel(&ready, ChannelKind::Voice);
    let (_mo_id, mo_client, _) = join(&server, &mut owner, "Mo").await;
    let mut olivia = Party::new(owner, &lounge, 400.0).await;
    let mut mo = Party::new(mo_client, &lounge, 1300.0).await;
    until(&mut olivia, &mut mo, "both up", |o, m| {
        o.connected && m.connected
    })
    .await;
    olivia.call.start_screen(true).await.unwrap();
    olivia.sharing = true;
    olivia.picture = 20_000; // fifty a second: 8 Mbit/s
    olivia.call.want_bitrate(16_000_000);
    until(&mut olivia, &mut mo, "the screen slots", |o, _| {
        o.screen.is_some()
    })
    .await;
    mo.call.watch(olivia_id.id(), true).await.unwrap();
    let source = Source::Screen(olivia_id.id().to_owned());
    let mut behind = Vec::new();
    for _ in 0..10 {
        tokio::join!(
            olivia.run(Duration::from_secs(1)),
            mo.run(Duration::from_secs(1))
        );
        let last = numbers(mo.frames(TrackKind::Video, &source), "screen ")
            .last()
            .copied()
            .unwrap_or(0);
        behind.push(olivia.n.saturating_sub(last) * 20);
    }
    eprintln!("behind, in ms: {behind:?}");
    // It was 2700 and growing by 250 with every second.
    let late = behind[5..].iter().filter(|ms| **ms > 1000).count();
    assert!(late <= 1, "{behind:?}");

    let sound = mo.track(TrackKind::Audio, &source).expect("its sound");
    olivia.sharing = false;
    let before = *mo.stamps[&sound].last().unwrap();
    tokio::join!(
        olivia.run(Duration::from_secs(2)),
        mo.run(Duration::from_secs(2))
    );
    olivia.sharing = true;
    tokio::join!(
        olivia.run(Duration::from_millis(500)),
        mo.run(Duration::from_millis(500))
    );
    let after = mo.stamps[&sound]
        .iter()
        .copied()
        .find(|t| *t > before + 48_000);
    assert!(after.is_some(), "the pause was not in the sound's time");
}

/// A sharer whose way to the server is narrow: the connection by hand
/// ([`Voice`] on a socket of the test's), with every datagram it sends
/// put through a line that carries so many bits a second, holds a fifth
/// of a second of them and drops what comes after. It sends fifty
/// pictures a second, as large as nine tenths of the last estimate allow.
struct Narrow {
    client: Client,
    voice: schatter_core::voice::Voice,
    socket: tokio::net::UdpSocket,
    /// Bits a second the line carries; `None`: all of them.
    line: Option<u64>,
    /// When the line is free again, and what waits on it.
    free: std::time::Instant,
    waiting: std::collections::VecDeque<(std::time::Instant, std::net::SocketAddr, Vec<u8>)>,
    dropped: usize,
    connected: bool,
    screen: bool,
    picture: usize,
    estimates: Vec<(std::time::Instant, u64)>,
    n: u32,
    /// Pictures of this size whatever the estimate says, as a share that
    /// does not follow it; the longest one waited to go out, and how often
    /// a whole one was asked for.
    stubborn: Option<usize>,
    behind: Duration,
    asked: usize,
    whole: bool,
}

impl Narrow {
    async fn new(client: Client, lounge: &str) -> Narrow {
        use schatter_core::voice::Voice;
        let socket = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let now = std::time::Instant::now();
        let mut voice = Voice::new(socket.local_addr().unwrap(), now).unwrap();
        let sdp = voice.join_offer().unwrap();
        let join = Request::VoiceJoin {
            channel: lounge.to_owned(),
            sdp,
            call: "a".repeat(16),
        };
        client.handle().request(join).await.unwrap();
        Narrow {
            client,
            voice,
            socket,
            line: None,
            free: now,
            waiting: Default::default(),
            dropped: 0,
            connected: false,
            screen: false,
            picture: 3375,
            estimates: Vec::new(),
            n: 0,
            stubborn: None,
            behind: Duration::ZERO,
            asked: 0,
            whole: true,
        }
    }

    /// Everything the engine has to say; returns when it next wants time.
    fn drain(&mut self) -> std::time::Instant {
        use schatter_core::voice::Output;
        loop {
            match self.voice.poll() {
                Output::Wait(at) => return at,
                Output::Transmit { to, data } => {
                    let now = std::time::Instant::now();
                    let Some(line) = self.line else {
                        self.waiting.push_back((now, to, data));
                        continue;
                    };
                    let takes = Duration::from_micros(data.len() as u64 * 8_000_000 / line);
                    let leaves = self.free.max(now) + takes;
                    if leaves - now > Duration::from_millis(200) {
                        self.dropped += 1;
                    } else {
                        self.free = leaves;
                        self.waiting.push_back((leaves, to, data));
                    }
                }
                Output::Event(VoiceEvent::Connected) => self.connected = true,
                Output::Event(VoiceEvent::ScreenReady { .. }) => self.screen = true,
                Output::Event(VoiceEvent::Estimate(bits)) => {
                    self.estimates.push((std::time::Instant::now(), bits));
                    self.picture = (bits as usize * 9 / 10 / 8 / 50).clamp(200, 20_000);
                }
                Output::Event(VoiceEvent::KeyframeWanted) => {
                    self.asked += 1;
                    self.whole = true;
                }
                Output::Event(VoiceEvent::Closed(why)) => panic!("closed: {why}"),
                Output::Event(_) => {}
            }
        }
    }

    async fn run(&mut self, time: Duration) {
        let end = tokio::time::Instant::now() + time;
        let mut tick = tokio::time::interval(Duration::from_millis(20));
        let mut buf = vec![0u8; 2000];
        loop {
            let wake = self.drain();
            // What has come to the end of the line leaves it.
            let now = std::time::Instant::now();
            while self.waiting.front().is_some_and(|(at, ..)| *at <= now) {
                let (_, to, data) = self.waiting.pop_front().unwrap();
                let _ = self.socket.try_send_to(&data, to);
            }
            let next = self.waiting.front().map_or(wake, |(at, ..)| wake.min(*at));
            tokio::select! {
                _ = tokio::time::sleep_until(end) => return,
                event = self.client.session.next() => match event {
                    Some(Event::Frame(Frame::VoiceAnswer { sdp, .. })) => {
                        self.voice.answer(&sdp).unwrap();
                    }
                    Some(Event::Frame(Frame::VoiceOffer { sdp, screen, .. })) => {
                        let sdp = self.voice.offer(&sdp, screen.as_ref(), None).unwrap();
                        let answer = Request::VoiceSdp { sdp };
                        self.client.handle().request(answer).await.unwrap();
                    }
                    Some(Event::Frame(frame)) => self.client.keep(frame),
                    other => panic!("{other:?}"),
                },
                got = self.socket.recv_from(&mut buf) => {
                    if let Ok((len, from)) = got {
                        self.voice.receive(std::time::Instant::now(), from, &buf[..len]);
                    }
                }
                _ = tokio::time::sleep_until(tokio::time::Instant::from_std(next)) => {
                    self.voice.tick(std::time::Instant::now());
                }
                _ = tick.tick() => {
                    if !self.connected {
                        continue;
                    }
                    let now = std::time::Instant::now();
                    self.n += 1;
                    let _ = self.voice.send_voice(now, &[0x5a; 80], FRAME as u32);
                    if self.screen {
                        let whole = match self.stubborn {
                            Some(_) => std::mem::take(&mut self.whole),
                            None => self.n.is_multiple_of(25),
                        };
                        let mut frame = vec![if whole { 0x10 } else { 0x11 }, 2, 0];
                        frame.resize(self.stubborn.unwrap_or(self.picture), 0x5a);
                        let _ = self.voice.send_screen_video(now, VideoCodec::Vp8, &frame);
                        self.behind = self.behind.max(self.voice.screen_behind(now));
                    }
                }
            }
        }
    }

    /// The largest estimate of the last `time`.
    fn most_of_late(&self, time: Duration) -> u64 {
        let since = std::time::Instant::now() - time;
        self.estimates
            .iter()
            .filter(|(at, _)| *at >= since)
            .map(|(_, bits)| *bits)
            .max()
            .or(self.estimates.last().map(|(_, bits)| *bits))
            .unwrap_or(0)
    }
}

/// A share that sends four times what its way carries is not kept for
/// later: what would be seen late is left out, a whole picture is asked for
/// and the share goes on from there, over and over.
#[tokio::test]
async fn what_the_way_does_not_carry_is_left_out_and_not_shown_late() {
    let (server, olivia_id, mut owner, ready) = with_owner().await;
    let lounge = channel(&ready, ChannelKind::Voice);
    let (_mo_id, mo_client, _) = join(&server, &mut owner, "Mo").await;
    let mut olivia = Narrow::new(owner, &lounge).await;
    let mut mo = Party::new(mo_client, &lounge, 1300.0).await;
    let both = async |o: &mut Narrow, m: &mut Party, time: Duration| {
        tokio::join!(o.run(time), m.run(time));
    };
    olivia.line = Some(2_000_000);
    olivia.stubborn = Some(20_000); // fifty a second: 8 Mbit/s
    let start = Request::ScreenStart {
        layers: Vec::new(),
        audio: false,
        title: None,
    };
    for n in 0..100 {
        if n == 0 {
            olivia.client.handle().request(start.clone()).await.unwrap();
        }
        if olivia.screen && mo.connected {
            break;
        }
        both(&mut olivia, &mut mo, Duration::from_millis(100)).await;
        if olivia.connected && !olivia.screen {
            olivia.client.handle().request(start.clone()).await.unwrap();
        }
    }
    assert!(olivia.screen && mo.connected);
    olivia.voice.want_bitrate(8_000_000).unwrap();
    mo.call.watch(olivia_id.id(), true).await.unwrap();
    both(&mut olivia, &mut mo, Duration::from_secs(6)).await;
    let source = Source::Screen(olivia_id.id().to_owned());
    let half = mo.frames(TrackKind::Video, &source).len();
    both(&mut olivia, &mut mo, Duration::from_secs(6)).await;
    let pictures = mo.frames(TrackKind::Video, &source).len();
    eprintln!(
        "waited at most {:?}, whole ones asked for {}, pictures {half} then {pictures}",
        olivia.behind, olivia.asked
    );
    assert!(olivia.behind > Duration::from_millis(500), "nothing waited");
    assert!(
        olivia.behind < Duration::from_secs(3),
        "{:?}",
        olivia.behind
    );
    assert!(olivia.asked >= 2, "{}", olivia.asked);
    assert!(pictures > half, "the screen stopped: {half}, {pictures}");
}

/// The estimate is of the connection there is: on a way that carries two
/// megabits a share is told about that much, not what it asked for and
/// not next to nothing, and when the way widens it is told so.
#[tokio::test]
async fn the_estimate_follows_a_narrow_way_and_a_wider_one() {
    let (server, olivia_id, mut owner, ready) = with_owner().await;
    let lounge = channel(&ready, ChannelKind::Voice);
    let (_mo_id, mo_client, _) = join(&server, &mut owner, "Mo").await;
    let mut olivia = Narrow::new(owner, &lounge).await;
    let mut mo = Party::new(mo_client, &lounge, 1300.0).await;
    let both = async |o: &mut Narrow, m: &mut Party, time: Duration| {
        tokio::join!(o.run(time), m.run(time));
    };
    for _ in 0..50 {
        if olivia.connected && mo.connected {
            break;
        }
        both(&mut olivia, &mut mo, Duration::from_millis(100)).await;
    }
    assert!(olivia.connected && mo.connected);

    olivia.line = Some(2_000_000);
    let start = Request::ScreenStart {
        layers: Vec::new(),
        audio: false,
        title: None,
    };
    olivia.client.handle().request(start).await.unwrap();
    olivia.voice.want_bitrate(8_000_000).unwrap();
    for _ in 0..50 {
        if olivia.screen {
            break;
        }
        both(&mut olivia, &mut mo, Duration::from_millis(100)).await;
    }
    assert!(olivia.screen);
    mo.call.watch(olivia_id.id(), true).await.unwrap();

    both(&mut olivia, &mut mo, Duration::from_secs(15)).await;
    let narrow = olivia.most_of_late(Duration::from_secs(5));
    eprintln!(
        "narrow: {narrow} (dropped {}), {:?}",
        olivia.dropped,
        olivia
            .estimates
            .iter()
            .map(|(_, b)| b / 1000)
            .collect::<Vec<_>>()
    );
    assert!((700_000..=2_600_000).contains(&narrow), "{narrow}");
    let pictures = mo.heard.values().map(Vec::len).max().unwrap_or(0);
    assert!(pictures > 300, "the screen still arrives: {pictures}");

    olivia.line = None;
    let mut wide = 0;
    for _ in 0..20 {
        both(&mut olivia, &mut mo, Duration::from_secs(1)).await;
        wide = olivia.most_of_late(Duration::from_secs(1));
        if wide > 4_000_000 {
            break;
        }
    }
    eprintln!("wide: {wide}");
    assert!(wide > 4_000_000, "{wide}");
}
