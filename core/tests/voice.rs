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
use schatter_core::voice::{Call, Source, TrackId, TrackKind, VideoCodec, VoiceEvent};
use schatter_core::wire::{Action, ChannelKind, Frame};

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
    screen: Option<bool>,
    screen_ended: bool,
    sharing: bool,
    keyframes_wanted: usize,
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
            screen: None,
            screen_ended: false,
            sharing: false,
            keyframes_wanted: 0,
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
                    Some(VoiceEvent::Audio { track, data, .. })
                    | Some(VoiceEvent::Video { track, data, .. }) => {
                        assert!(self.tracks.contains_key(&track), "media on a track never told");
                        self.heard.entry(track).or_default().push(data);
                    }
                    Some(VoiceEvent::ScreenReady { audio }) => self.screen = Some(audio),
                    Some(VoiceEvent::ScreenEnded) => self.screen_ended = true,
                    Some(VoiceEvent::KeyframeWanted) => self.keyframes_wanted += 1,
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

        if self.sharing && self.screen.is_some() && !self.screen_ended {
            // Shaped like a VP8 frame (the lowest bit of the first byte is
            // zero for a keyframe), numbered, and larger than one packet.
            let mut frame = vec![if n.is_multiple_of(25) { 0x10 } else { 0x11 }, 0x02, 0x00];
            frame.extend(format!("screen {n} ").as_bytes());
            frame.resize(frame.len() + 3000, 0x5a);
            self.call.send_screen_video(VideoCodec::Vp8, &frame);
            self.call
                .send_screen_audio(format!("sound {n}").as_bytes(), FRAME as u32);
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
