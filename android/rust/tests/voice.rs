//! The call as the phone uses it: engines on a real server, with threads
//! that hand over a microphone and take what is to be heard every 20 ms.

mod common;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{App, TestServer, server};
use futures_util::{SinkExt, StreamExt};
use schatter_android::Engine;
use schatter_android::voice::{FRAME, Picture};
use schatter_audio::{VoiceEncoder, purity};
use schatter_core::voice::{Call, VideoCodec, VoiceEvent};
use schatter_core::wire::{Layer, Video};
use schatter_core::{Identity, Options, Session};
use schatter_gate::corpus;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;

const SPEECH: u32 = 1;
const FAN: u32 = 2;
/// 300 ms: a whole number of periods of every tone used here.
const WINDOW: usize = 14_400;

/// What a phone has besides the app: a microphone and something to hear by.
struct Set {
    on: AtomicBool,
    /// Whether the recorder and the player run.
    records: AtomicBool,
    /// What is said: nothing (0), [`SPEECH`], [`FAN`], or a tone in Hz.
    says: AtomicU32,
    heard: Mutex<VecDeque<f32>>,
}

struct Phone {
    app: App,
    set: Arc<Set>,
}

impl Drop for Phone {
    fn drop(&mut self) {
        self.set.on.store(false, Ordering::Relaxed);
    }
}

fn hold(engine: &Arc<Engine>, set: Arc<Set>) {
    let sound = engine.sound.clone();
    std::thread::spawn(move || {
        let speech = corpus::sentence(-24.0, 1.0, 1.0, 7).samples;
        let fan = corpus::fan(2.0, -50.0, 3);
        let mut next = Instant::now();
        let mut at = 0usize;
        while set.on.load(Ordering::Relaxed) {
            if set.records.load(Ordering::Relaxed) {
                let of = |from: &[f32], n: usize| from.get(n % from.len()).copied().unwrap_or(0.0);
                let mic: Vec<f32> = (at..at + FRAME)
                    .map(|n| match set.says.load(Ordering::Relaxed) {
                        0 => 0.0,
                        SPEECH => of(&speech, n),
                        FAN => of(&fan, n),
                        hz => {
                            0.2 * (std::f32::consts::TAU
                                * ((n as f32 * hz as f32 / 48_000.0) % 1.0))
                                .sin()
                        }
                    })
                    .collect();
                at = (at + FRAME) % (48_000 * 60);
                sound.mic(&mic);
                let mut out = [0f32; FRAME * 2];
                sound.speaker(&mut out);
                let mut heard = set.heard.lock().unwrap();
                heard.extend(out.chunks(2).map(|s| s[0]));
                let over = heard.len().saturating_sub(WINDOW);
                heard.drain(..over);
            }
            next += Duration::from_millis(20);
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
    });
}

fn rms(pcm: &[f32]) -> f32 {
    (pcm.iter().map(|s| s * s).sum::<f32>() / pcm.len().max(1) as f32).sqrt()
}

impl Phone {
    fn start(name: &str, says: u32) -> Phone {
        let app = App::start(name);
        let set = Arc::new(Set {
            on: AtomicBool::new(true),
            records: AtomicBool::new(true),
            says: AtomicU32::new(says),
            heard: Mutex::new(VecDeque::new()),
        });
        hold(&app.engine, set.clone());
        // Sent as it is, unless a test says otherwise.
        let phone = Phone { app, set };
        phone.voice(json!({ "t": "gate", "mode": "open", "suppress": false,
            "threshold": -45.0, "level": false }));
        phone
    }

    fn says(&self, what: u32) {
        self.set.says.store(what, Ordering::Relaxed);
    }

    fn voice(&self, mut cmd: Value) {
        cmd["area"] = "voice".into();
        self.app.send(cmd);
    }

    fn enter(&self, server: &TestServer, channel: &str) {
        self.voice(json!({ "t": "join", "server": server.url, "channel": channel }));
    }

    async fn call(&mut self, what: &str, mut pick: impl FnMut(&Value) -> bool) -> Value {
        self.app
            .wait(what, |u| {
                u["area"] == "voice" && u["t"] == "call" && pick(u)
            })
            .await
    }

    async fn connected(&mut self) -> Value {
        self.call("a call", |u| u["status"] == "connected").await
    }

    fn heard(&self) -> Vec<f32> {
        self.set.heard.lock().unwrap().iter().copied().collect()
    }

    /// Waits until what is heard is this tone and little else, and says how
    /// loud it is.
    async fn hears(&self, hz: u32) -> f32 {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let heard = self.heard();
            let clean = purity(&heard, hz as f32);
            if heard.len() == WINDOW && clean > 0.9 {
                return rms(&heard);
            }
            assert!(
                Instant::now() < until,
                "no {hz} Hz: {clean} of {}",
                rms(&heard)
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// Waits until nothing is heard, and that it stays so.
    async fn hears_nothing(&self) {
        let until = Instant::now() + Duration::from_secs(10);
        let mut quiet = 0;
        while quiet < 10 {
            quiet = if rms(&self.heard()) < 0.001 {
                quiet + 1
            } else {
                0
            };
            assert!(Instant::now() < until, "still {}", rms(&self.heard()));
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

/// Olivia (400 Hz) and Gus (1300 Hz) on a server, and its voice channel.
async fn two(server: &TestServer) -> (Phone, Phone, String) {
    let mut olivia = Phone::start("Olivia", 400);
    olivia.app.join(server, ("claim", &server.claim)).await;
    let lounge = new_channel(&mut olivia, server, "den").await;
    let invite = olivia.app.invite(server).await;
    let mut gus = Phone::start("Gus", 1300);
    gus.app.join(server, ("invite", &invite)).await;
    (olivia, gus, lounge)
}

async fn new_channel(phone: &mut Phone, server: &TestServer, name: &str) -> String {
    act(
        phone,
        server,
        json!({ "k": "channel_create", "name": name, "kind": "voice" }),
    );
    let named = |u: &Value| {
        let channels = u["channels"].as_array()?;
        let made = channels.iter().find(|c| c["name"] == name)?;
        made["id"].as_str().map(str::to_owned)
    };
    let state = phone
        .app
        .wait("the channel", |u| u["t"] == "state" && named(u).is_some())
        .await;
    named(&state).unwrap()
}

fn act(phone: &Phone, server: &TestServer, action: Value) {
    phone
        .app
        .send(json!({ "area": "server", "t": "act", "server": server.url,
        "action": action }));
}

#[tokio::test(flavor = "multi_thread")]
async fn two_phones_hear_each_other() {
    let server = server().await;
    let (mut olivia, mut gus, den) = two(&server).await;
    olivia.enter(&server, &den);
    olivia
        .call("connecting", |u| u["status"] == "connecting")
        .await;
    let call = olivia.connected().await;
    assert_eq!(
        (&call["channel"], &call["muted"]),
        (&json!(den), &json!(false))
    );
    gus.voice(json!({ "t": "join", "server": server.url, "channel": den, "muted": true }));
    assert_eq!(gus.connected().await["muted"], true);
    let loud = gus.hears(400).await;
    assert!((0.1..0.2).contains(&loud), "{loud}");
    olivia.hears_nothing().await;

    gus.voice(json!({ "t": "mute", "on": false }));
    olivia.hears(1300).await;
    let link = olivia
        .app
        .wait("the link", |u| u["t"] == "link" && u["rtt"].is_number());
    let rtt = link.await["rtt"].as_f64().unwrap();
    assert!((0.0..1000.0).contains(&rtt), "{rtt}");

    // Half as loud, twice as loud, and as it came.
    for gain in [0.5, 2.0, 1.0] {
        gus.voice(json!({ "t": "volume", "user": olivia.app.id, "gain": gain }));
        tokio::time::sleep(Duration::from_millis(600)).await;
        let now = gus.hears(400).await / loud;
        assert!((now - gain as f32).abs() < 0.1, "{gain}: {now}");
    }

    // Muted by herself, for all to see.
    olivia.voice(json!({ "t": "mute", "on": true }));
    gus.hears_nothing().await;
    let her = olivia.app.id.clone();
    let shown = |on: bool| {
        let her = her.clone();
        move |u: &Value| {
            u["voice"].as_array().is_some_and(|all| {
                all.iter()
                    .any(|v| v["user"] == her.as_str() && v["muted"] == on)
            })
        }
    };
    gus.app.wait("her mute", shown(true)).await;
    // Deafened, one hears nothing either; not any more, one is as before.
    olivia.voice(json!({ "t": "deafen", "on": true }));
    olivia.call("deafened", |u| u["deafened"] == true).await;
    olivia.hears_nothing().await;
    olivia.voice(json!({ "t": "deafen", "on": false }));
    let call = olivia
        .call("hearing", |u| u["deafened"] == false && u["muted"] == true)
        .await;
    assert_eq!(call["status"], "connected");
    olivia.hears(1300).await;
    // To speak again is to hear again.
    olivia.voice(json!({ "t": "deafen", "on": true }));
    olivia.voice(json!({ "t": "mute", "on": false }));
    gus.hears(400).await;
    olivia.hears(1300).await;

    olivia.voice(json!({ "t": "leave" }));
    let call = olivia.call("the end", |u| u["status"] == "idle").await;
    assert!(call["why"].is_null() && call["channel"] == "");
    gus.hears_nothing().await;
    olivia.hears_nothing().await;
    // And back.
    olivia.enter(&server, &den);
    olivia.connected().await;
    gus.hears(400).await;
    olivia.hears(1300).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_gate_sends_a_voice_and_no_noise() {
    let server = server().await;
    let (mut olivia, mut gus, den) = two(&server).await;
    olivia.voice(
        json!({ "t": "gate", "mode": "voice", "suppress": true, "threshold": -45.0,
        "hold": 200 }),
    );
    olivia.says(FAN);
    gus.says(0);
    olivia.enter(&server, &den);
    gus.enter(&server, &den);
    olivia.connected().await;
    gus.connected().await;
    gus.hears_nothing().await;

    // Both are told that she speaks, and that she stopped.
    let her = json!([olivia.app.id]);
    olivia.says(SPEECH);
    for phone in [&mut olivia, &mut gus] {
        phone
            .app
            .wait("her speaking", |u| {
                u["t"] == "speaking" && u["users"] == her
            })
            .await;
    }
    let until = Instant::now() + Duration::from_secs(5);
    while rms(&gus.heard()) < 0.02 {
        assert!(Instant::now() < until, "her voice does not arrive");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    olivia.says(FAN);
    for phone in [&mut olivia, &mut gus] {
        phone
            .app
            .wait("silence", |u| {
                u["t"] == "speaking" && u["users"] == json!([])
            })
            .await;
    }

    // Push to talk: only while it is held.
    olivia.voice(json!({ "t": "gate", "mode": "push", "suppress": false, "threshold": -45.0 }));
    olivia.says(400);
    gus.hears_nothing().await;
    olivia.voice(json!({ "t": "talk", "on": true }));
    gus.hears(400).await;
    olivia.voice(json!({ "t": "talk", "on": false }));
    gus.hears_nothing().await;
}

/// Lengths are not encrypted: what arrives of someone who speaks is as long
/// in every frame, also where a word begins and where the gate closes.
#[tokio::test(flavor = "multi_thread")]
async fn the_length_of_a_frame_says_nothing_of_the_speech() {
    let server = server().await;
    let (mut olivia, _gus, den) = two(&server).await;
    olivia.voice(
        json!({ "t": "gate", "mode": "voice", "suppress": true, "threshold": -45.0,
        "hold": 200 }),
    );
    olivia.says(SPEECH);
    let ada = Identity::generate("Ada").unwrap();
    let mut options = Options::new(&server.url);
    options.invite = Some(olivia.app.invite(&server).await);
    let (mut session, _) = Session::connect(&ada, &options).await.unwrap();
    let mut call = Call::join(&session.handle(), &den).await.unwrap();
    olivia.enter(&server, &den);
    olivia.connected().await;

    let mut lengths = Vec::new();
    let listened = tokio::time::timeout(Duration::from_secs(20), async {
        while lengths.len() < 200 {
            tokio::select! {
                event = session.next() => match event {
                    Some(schatter_core::Event::Frame(frame)) => { call.signal(&frame); }
                    Some(_) => {}
                    None => panic!("the connection ended"),
                },
                event = call.next() => match event {
                    Some(VoiceEvent::Audio { data, .. }) => lengths.push(data.len()),
                    Some(_) => {}
                    None => panic!("the call ended"),
                },
            }
        }
    });
    assert!(listened.await.is_ok(), "only {} frames came", lengths.len());
    assert!(lengths.iter().all(|n| *n == lengths[0]), "{lengths:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn one_goes_from_channel_to_channel() {
    let server = server().await;
    let (mut olivia, mut gus, den) = two(&server).await;
    let attic = new_channel(&mut olivia, &server, "attic").await;
    gus.enter(&server, &den);
    gus.connected().await;
    // As fast as one can press, ending where he is.
    for channel in [&den, &attic, &den, &attic, &den] {
        olivia.enter(&server, channel);
    }
    let call = olivia.connected().await;
    assert_eq!(call["channel"], den.as_str());
    gus.hears(400).await;
    olivia.hears(1300).await;

    olivia.enter(&server, &attic);
    let call = olivia
        .call("the attic", |u| {
            u["status"] == "connected" && u["channel"] == attic.as_str()
        })
        .await;
    assert!(call["why"].is_null());
    gus.hears_nothing().await;
    olivia.hears_nothing().await;
}

/// What a server still says of the call before is not taken for the next:
/// by the name of the call, or, from a server that gives none, by the lines
/// of the answer.
#[tokio::test(flavor = "multi_thread")]
async fn what_was_said_of_another_call_does_not_end_this_one() {
    let mut server = server().await;
    let way = way(&server.url.clone()).await;
    server.url = way.url.clone();
    let (_olivia, mut gus, den) = two(&server).await;
    let other = "0123456789abcdef";
    for round in 0..3 {
        gus.enter(&server, &den);
        // On its way with the join, before and after its answer.
        for _ in 0..4 {
            for frame in [
                json!({ "t": "voice_answer", "sdp": "v=0\r\na=mid:zz\r\n" }),
                json!({ "t": "voice_answer", "sdp": "v=0", "call": other }),
                json!({ "t": "voice_closed", "reason": "moved", "call": other }),
                json!({ "t": "error", "code": "full", "message": "Full.",
                        "ref": "voice_join", "call": other }),
            ] {
                way.slip_in(&frame);
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let call = gus
            .call("the call", |u| {
                u["status"] == "connected" || !u["why"].is_null()
            })
            .await;
        assert_eq!(call["status"], "connected", "round {round}: {call}");
        gus.voice(json!({ "t": "leave" }));
        gus.call("the end", |u| u["status"] == "idle").await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_says_why_it_ended() {
    let server = server().await;
    let (mut olivia, mut gus, den) = two(&server).await;
    // A channel there is none of: the server's own words.
    gus.enter(&server, &"ab".repeat(16));
    let call = gus.call("a refusal", |u| u["status"] == "idle").await;
    assert_eq!(call["why"], "voice.err.setup");
    assert!(call["detail"].as_str().is_some_and(|d| !d.is_empty()));
    gus.voice(json!({ "t": "join", "server": "http://127.0.0.1:1", "channel": den }));
    let call = gus.call("nothing there", |u| u["status"] == "idle").await;
    assert_eq!(call["why"], "voice.err.notConnected");

    gus.enter(&server, &den);
    gus.connected().await;
    act(
        &olivia,
        &server,
        json!({ "k": "voice_kick", "user": gus.app.id }),
    );
    let call = gus.call("the kick", |u| u["status"] == "idle").await;
    assert_eq!(call["why"], "voice.closed.kicked");

    // Muted by a moderator, nothing of his is sent, a sound neither.
    olivia.enter(&server, &den);
    gus.enter(&server, &den);
    olivia.connected().await;
    gus.connected().await;
    olivia.hears(1300).await;
    let mute = |on: bool| json!({ "k": "voice_mute", "user": gus.app.id, "on": on });
    act(&olivia, &server, mute(true));
    olivia.hears_nothing().await;
    assert!(!gus.app.engine.sound.play([0.1; 4800].into(), 1.0));
    act(&olivia, &server, mute(false));
    olivia.hears(1300).await;

    act(
        &olivia,
        &server,
        json!({ "k": "channel_delete", "id": den }),
    );
    for phone in [&mut olivia, &mut gus] {
        let call = phone.call("the end", |u| u["status"] == "idle").await;
        assert_eq!(call["why"], "voice.closed.channelDeleted");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sound_of_the_soundboard_reaches_everyone() {
    let server = server().await;
    let (mut olivia, mut gus, den) = two(&server).await;
    // Her microphone is closed, and she says nothing with it.
    olivia.voice(json!({ "t": "gate", "mode": "push", "suppress": false, "threshold": -45.0 }));
    olivia.enter(&server, &den);
    gus.says(0);
    gus.enter(&server, &den);
    olivia.connected().await;
    gus.connected().await;
    let tone: Arc<[f32]> = (0..48_000 * 2)
        .map(|n| 0.4 * (std::f32::consts::TAU * ((n as f32 / 60.0) % 1.0)).sin())
        .collect();
    let sound = olivia.app.engine.sound.clone();
    assert!(sound.play(tone.clone(), 0.5));
    let (there, here) = tokio::join!(gus.hears(800), olivia.hears(800));
    assert!((0.1..0.2).contains(&there) && (0.1..0.2).contains(&here));
    sound.stop();
    assert!(!sound.playing());
    gus.hears_nothing().await;

    // Without a microphone or a player it is sent all the same, and what
    // the others say does not wait for the player to come back.
    olivia.set.records.store(false, Ordering::Relaxed);
    gus.says(1300);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(sound.play(tone.clone(), 0.5));
    gus.hears(800).await;
    let until = Instant::now() + Duration::from_secs(5);
    while sound.playing() {
        assert!(Instant::now() < until, "the sound does not end");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    olivia.set.records.store(true, Ordering::Relaxed);
    olivia.hears(1300).await;
}

/// A way to the server that can be cut, and on which a frame can be slipped
/// in as the server's.
struct Way {
    url: String,
    cut: Arc<tokio::sync::Notify>,
    open: Arc<AtomicBool>,
    slip: tokio::sync::broadcast::Sender<Vec<u8>>,
}

impl Way {
    /// Says `frame` to everyone who came this way.
    fn slip_in(&self, frame: &Value) {
        let text = frame.to_string();
        assert!(text.len() < 126);
        let mut bytes = vec![0x81, text.len() as u8];
        bytes.extend(text.as_bytes());
        self.slip.send(bytes).unwrap();
    }
}

async fn way(to: &str) -> Way {
    let to = to.trim_start_matches("http://").to_owned();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let cut = Arc::new(tokio::sync::Notify::new());
    let open = Arc::new(AtomicBool::new(true));
    let (cuts, opens) = (cut.clone(), open.clone());
    let slip = tokio::sync::broadcast::Sender::<Vec<u8>>::new(16);
    let slips = slip.clone();
    tokio::spawn(async move {
        while let Ok((mut from, _)) = listener.accept().await {
            if !opens.load(Ordering::Relaxed) {
                continue;
            }
            let (to, cuts, mut slips) = (to.clone(), cuts.clone(), slips.subscribe());
            tokio::spawn(async move {
                let there = TcpStream::connect(&to).await.unwrap();
                let (mut up, mut down) = from.split();
                let (mut from_server, mut to_server) = there.into_split();
                let back = async {
                    let mut buf = vec![0u8; 1 << 16];
                    loop {
                        tokio::select! {
                            read = from_server.read(&mut buf) => match read {
                                Ok(n) if n > 0 => down.write_all(&buf[..n]).await.unwrap(),
                                _ => return,
                            },
                            Ok(bytes) = slips.recv() => down.write_all(&bytes).await.unwrap(),
                        }
                    }
                };
                tokio::select! {
                    _ = tokio::io::copy(&mut up, &mut to_server) => {}
                    () = back => {}
                    () = cuts.notified() => {}
                }
            });
        }
    });
    Way {
        url,
        cut,
        open,
        slip,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_comes_back_after_a_lost_connection() {
    let mut server = server().await;
    let straight = server.url.clone();
    let way = way(&straight).await;
    server.url = way.url.clone();
    let (mut olivia, mut gus, den) = two(&server).await;
    let mut ada = Sharer::join(&mut olivia, &server, &straight, &den).await;
    for phone in [&mut olivia, &mut gus] {
        phone.enter(&server, &den);
        phone.connected().await;
    }
    // (Her screen's sound would be in the way of what is measured.)
    gus.voice(json!({ "t": "volume", "user": ada.id, "screen": true, "gain": 0.0 }));
    ada.shares().await;
    watch(&mut gus, &ada.id).await;
    assert!(next_picture(&gus).await.key);
    gus.hears(400).await;
    gus.voice(json!({ "t": "mute", "on": true }));

    way.open.store(false, Ordering::Relaxed);
    way.cut.notify_waiters();
    for phone in [&mut olivia, &mut gus] {
        let call = phone
            .call("the loss", |u| u["status"] == "reconnecting")
            .await;
        assert_eq!(call["channel"], den.as_str());
        assert!(call["why"].is_null());
    }
    gus.hears_nothing().await;
    way.open.store(true, Ordering::Relaxed);
    for phone in [&mut olivia, &mut gus] {
        phone.connected().await;
    }
    // As it was: muted, and her screen watched.
    gus.hears(400).await;
    olivia.hears_nothing().await;
    let call = gus
        .call("the watching", |u| u["watching"] == json!([ada.id]))
        .await;
    assert_eq!(call["muted"], true);
    assert!(next_picture(&gus).await.key);

    // Left while it is away, it stays left.
    way.open.store(false, Ordering::Relaxed);
    way.cut.notify_waiters();
    gus.call("the loss", |u| u["status"] == "reconnecting")
        .await;
    gus.voice(json!({ "t": "leave" }));
    gus.call("the end", |u| u["status"] == "idle").await;
    way.open.store(true, Ordering::Relaxed);
    olivia.connected().await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    gus.hears_nothing().await;
}

/// He went on in the call on another device while his phone was away: the
/// phone does not throw that out of it by coming back. By hand, it does.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_that_is_back_does_not_take_the_call_from_another_device() {
    let mut server = server().await;
    let straight = server.url.clone();
    let way = way(&straight).await;
    server.url = way.url.clone();
    let (_olivia, mut gus, den) = two(&server).await;
    gus.enter(&server, &den);
    gus.connected().await;
    way.open.store(false, Ordering::Relaxed);
    way.cut.notify_waiters();
    gus.call("the loss", |u| u["status"] == "reconnecting")
        .await;

    let him = Identity::from_secret_hex(&gus.app.secret, "Gus").unwrap();
    let (mut laptop, _) = Session::connect(&him, &Options::new(&straight))
        .await
        .unwrap();
    let mut there = Call::join(&laptop.handle(), &den).await.unwrap();
    let ends = tokio::spawn(async move {
        loop {
            tokio::select! {
                event = laptop.next() => match event {
                    Some(schatter_core::Event::Frame(frame)) => { there.signal(&frame); }
                    Some(_) => {}
                    None => return "the connection".to_owned(),
                },
                event = there.next() => match event {
                    Some(VoiceEvent::Closed(why)) => return why,
                    Some(_) => {}
                    None => return "nothing said".to_owned(),
                },
            }
        }
    });
    way.open.store(true, Ordering::Relaxed);
    let call = gus.call("the end", |u| u["status"] == "idle").await;
    assert_eq!(call["why"], "voice.closed.elsewhere");
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!ends.is_finished(), "thrown out");
    gus.enter(&server, &den);
    gus.connected().await;
    assert_eq!(ends.await.unwrap(), "moved");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_the_server_breaks_is_made_again_a_few_times() {
    let mut server = server().await;
    let (mut olivia, _, den) = two(&server).await;
    let invite = olivia.app.invite(&server).await;
    olivia.enter(&server, &den);
    olivia.connected().await;
    let way = way(&server.url).await;
    server.url = way.url.clone();
    let mut eve = Phone::start("Eve", 700);
    eve.app.join(&server, ("invite", &invite)).await;
    eve.enter(&server, &den);
    eve.connected().await;
    for _ in 0..5 {
        way.slip_in(&json!({ "t": "voice_closed", "reason": "renegotiate" }));
        eve.call("the break", |u| u["status"] == "reconnecting")
            .await;
        eve.connected().await;
    }
    olivia.hears(700).await;
    eve.hears(400).await;
    way.slip_in(&json!({ "t": "voice_closed", "reason": "renegotiate" }));
    let call = eve.call("the end", |u| u["status"] == "idle").await;
    assert_eq!(call["why"], "voice.err.afresh");
    // Not again by itself, but when she asks for it.
    olivia.hears_nothing().await;
    eve.enter(&server, &den);
    eve.connected().await;
    olivia.hears(700).await;
    let call = {
        way.slip_in(&json!({ "t": "voice_closed", "reason": "moved" }));
        eve.call("the move", |u| u["status"] == "idle").await
    };
    assert_eq!(call["why"], "voice.closed.moved");
}

/// Someone on a computer who shares a screen: pictures shaped like VP8
/// frames, 25 a second, whole ones only when asked, with a tone of 2000 Hz.
/// Or has their camera on: the same pictures, a still, and no tone.
struct Sharer {
    id: String,
    /// 1: to share; 2: sharing; 3: to stop; 11, 12 and 13 the camera.
    share: Arc<AtomicU8>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Sharer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Sharer {
    async fn join(owner: &mut Phone, server: &TestServer, url: &str, channel: &str) -> Sharer {
        let ada = Identity::generate("Ada").unwrap();
        let mut options = Options::new(url);
        options.invite = Some(owner.app.invite(server).await);
        let (mut session, _) = Session::connect(&ada, &options).await.unwrap();
        let mut call = Call::join(&session.handle(), channel).await.unwrap();
        let share = Arc::new(AtomicU8::new(0));
        let sharing = share.clone();
        let task = tokio::spawn(async move {
            let mut encoder = VoiceEncoder::new().unwrap();
            let mut tick = tokio::time::interval(Duration::from_millis(20));
            let (mut n, mut whole) = (0usize, true);
            loop {
                tokio::select! {
                    event = session.next() => match event {
                        Some(schatter_core::Event::Frame(frame)) => { call.signal(&frame); }
                        Some(_) => {}
                        None => return,
                    },
                    event = call.next() => match event {
                        Some(VoiceEvent::ScreenReady { .. }) => sharing.store(2, Ordering::Relaxed),
                        Some(VoiceEvent::KeyframeWanted) => whole = true,
                        Some(VoiceEvent::CameraReady { .. }) => {
                            call.send_still(STILL).await.unwrap();
                            sharing.store(12, Ordering::Relaxed);
                        }
                        Some(VoiceEvent::CameraKeyframeWanted | VoiceEvent::SmallKeyframeWanted { .. }) => whole = true,
                        Some(_) => {}
                        None => return,
                    },
                    _ = tick.tick() => {
                        match sharing.load(Ordering::Relaxed) {
                            1 => { call.start_screen(true).await.unwrap(); sharing.store(0, Ordering::Relaxed); }
                            3 => { call.stop_screen().await.unwrap(); sharing.store(0, Ordering::Relaxed); }
                            11 => { call.start_camera_in(&[Layer::Low, Layer::High]).await.unwrap(); sharing.store(0, Ordering::Relaxed); }
                            13 => { call.stop_camera().await.unwrap(); sharing.store(0, Ordering::Relaxed); }
                            12 => {
                                if n.is_multiple_of(2) {
                                    let mut picture = vec![if whole { 0x10 } else { 0x11 }, 2, 0];
                                    whole = false;
                                    picture.extend(n.to_le_bytes());
                                    picture.resize(2000, 0x5a);
                                    call.send_camera(VideoCodec::Vp8, &picture);
                                    picture.resize(500, 0x5a);
                                    call.send_layer(Video::Camera, Layer::Low, VideoCodec::Vp8, &picture);
                                }
                                n += 1;
                            }
                            2 => {
                                if n.is_multiple_of(2) {
                                    let mut picture = vec![if whole { 0x10 } else { 0x11 }, 2, 0];
                                    whole = false;
                                    picture.extend(n.to_le_bytes());
                                    picture.resize(3000, 0x5a);
                                    call.send_screen_video(VideoCodec::Vp8, &picture);
                                }
                                let pcm: Vec<f32> = (0..FRAME)
                                    .map(|s| 0.2 * (std::f32::consts::TAU * s as f32 / 24.0).sin())
                                    .collect();
                                call.send_screen_audio(&encoder.encode(&pcm).unwrap(), FRAME as u32);
                                n += 1;
                            }
                            _ => {}
                        }
                    }
                }
            }
        });
        Sharer {
            id: ada.id().to_owned(),
            share,
            task,
        }
    }

    async fn shares(&mut self) {
        self.share.store(1, Ordering::Relaxed);
        let until = Instant::now() + Duration::from_secs(10);
        while self.share.load(Ordering::Relaxed) != 2 {
            assert!(Instant::now() < until, "no share");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

/// A photograph of 32 by 16 points.
const STILL: &[u8] = include_bytes!("../../../native/crates/video/tests/camera.jpg");

/// Asks to watch until the phone knows of the share.
async fn watch(phone: &mut Phone, user: &str) {
    phone
        .app
        .wait("the share", |u| {
            u["voice"]
                .as_array()
                .is_some_and(|all| all.iter().any(|v| v["user"] == user && v["screen"] == true))
        })
        .await;
    phone.voice(json!({ "t": "watch", "user": user, "on": true }));
    phone
        .call("the watching", |u| u["watching"] == json!([user]))
        .await;
}

async fn picture(phone: &Phone, within: Duration) -> Option<Picture> {
    let sound = phone.app.engine.sound.clone();
    tokio::task::spawn_blocking(move || sound.picture(within))
        .await
        .unwrap()
}

async fn next_picture(phone: &Phone) -> Picture {
    for _ in 0..10 {
        if let Some(picture) = picture(phone, Duration::from_secs(1)).await {
            return picture;
        }
    }
    panic!("no picture");
}

fn number(picture: &Picture) -> usize {
    usize::from_le_bytes(picture.data[3..11].try_into().unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_watched_screen_arrives() {
    let server = server().await;
    let (mut olivia, mut gus, den) = two(&server).await;
    let mut ada = Sharer::join(&mut olivia, &server, &server.url, &den).await;
    gus.enter(&server, &den);
    gus.connected().await;
    // Nobody who shares nothing is watched, and nothing comes unasked.
    gus.voice(json!({ "t": "watch", "user": ada.id, "on": true }));
    ada.shares().await;
    assert!(picture(&gus, Duration::from_millis(500)).await.is_none());

    watch(&mut gus, &ada.id).await;
    let first = next_picture(&gus).await;
    assert!(first.key && first.user == ada.id && first.data.len() == 3000);
    assert_eq!(first.mime, "video/x-vnd.on2.vp8");
    let mut last = number(&first);
    for _ in 0..30 {
        let next = next_picture(&gus).await;
        assert!(next.key || number(&next) == last + 2, "a gap");
        last = number(&next);
    }
    // With its sound, as loud as was chosen.
    let loud = gus.hears(2000).await;
    gus.voice(json!({ "t": "volume", "user": ada.id, "screen": true, "gain": 2.0 }));
    tokio::time::sleep(Duration::from_millis(600)).await;
    let louder = gus.hears(2000).await / loud;
    assert!((1.8..2.2).contains(&louder), "{louder}");

    // The decoder gave up: it goes on with a whole picture.
    while picture(&gus, Duration::ZERO).await.is_some() {}
    gus.voice(json!({ "t": "keyframe", "user": ada.id }));
    let until = Instant::now() + Duration::from_secs(5);
    while !next_picture(&gus).await.key {
        assert!(Instant::now() < until, "no whole picture");
    }
    // One that stops taking pictures for a while misses some, and goes on
    // with a whole one as well.
    tokio::time::sleep(Duration::from_secs(3)).await;
    while !next_picture(&gus).await.key {
        assert!(Instant::now() < until + Duration::from_secs(5), "stuck");
    }

    gus.voice(json!({ "t": "watch", "user": ada.id, "on": false }));
    gus.call("no watching", |u| u["watching"] == json!([]))
        .await;
    assert!(picture(&gus, Duration::from_millis(300)).await.is_none());
    gus.hears_nothing().await;
    // Watched again, until she stops sharing.
    gus.voice(json!({ "t": "watch", "user": ada.id, "on": true }));
    gus.call("the watching", |u| u["watching"] == json!([ada.id]))
        .await;
    assert!(next_picture(&gus).await.key);
    ada.share.store(3, Ordering::Relaxed);
    gus.call("the end", |u| u["watching"] == json!([])).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_camera_shows_a_still_and_moves_for_who_asks() {
    let server = server().await;
    let (mut olivia, mut gus, den) = two(&server).await;
    let ada = Sharer::join(&mut olivia, &server, &server.url, &den).await;
    gus.enter(&server, &den);
    gus.connected().await;
    let camera = format!("camera:{}", ada.id);
    // One that is off is not watched, whoever asks.
    gus.voice(json!({ "t": "watch", "user": camera, "on": true }));
    ada.share.store(11, Ordering::Relaxed);
    let still = gus.app.wait("the still", |u| u["t"] == "still").await;
    assert_eq!(still["user"], ada.id);
    let data = still["data"].as_str().unwrap();
    assert_eq!(schatter_core::wire::read_still(data).unwrap(), STILL);
    assert!(picture(&gus, Duration::from_millis(500)).await.is_none());

    gus.voice(json!({ "t": "watch", "user": camera, "on": true }));
    gus.call("the watching", |u| u["watching"] == json!([camera]))
        .await;
    let first = next_picture(&gus).await;
    assert!(first.key && first.user == camera && first.data.len() == 2000);
    // It comes in two sizes, and the small one is there for the asking.
    let size = gus.app.wait("its size", |u| u["t"] == "size").await;
    let said = json!([size["user"], size["several"], size["choice"], size["why"]]);
    assert_eq!(said, json!([camera, true, "auto", null]));
    gus.voice(json!({ "t": "size", "user": camera, "choice": "small" }));
    let size = gus.app.wait("the choice", |u| u["t"] == "size").await;
    assert_eq!(size["choice"], "small");
    let until = Instant::now() + Duration::from_secs(10);
    while next_picture(&gus).await.data.len() != 500 {
        assert!(Instant::now() < until, "the small one never came");
    }
    gus.voice(json!({ "t": "size", "user": camera, "choice": "auto" }));
    while next_picture(&gus).await.data.len() != 2000 {
        assert!(Instant::now() < until, "the large one never came back");
    }
    // Drawn as small as a thumbnail, it is asked for as one.
    gus.voice(json!({ "t": "placed", "user": camera, "height": 90.0 }));
    while next_picture(&gus).await.data.len() != 500 {
        assert!(Instant::now() < until, "the small one never came again");
    }
    gus.voice(json!({ "t": "watch", "user": camera, "on": false }));
    gus.call("no watching", |u| u["watching"] == json!([]))
        .await;
    while picture(&gus, Duration::ZERO).await.is_some() {}
    assert!(picture(&gus, Duration::from_millis(300)).await.is_none());
    // Watched again, until it is off.
    gus.voice(json!({ "t": "watch", "user": camera, "on": true }));
    gus.call("the watching", |u| u["watching"] == json!([camera]))
        .await;
    assert!(next_picture(&gus).await.key);
    ada.share.store(13, Ordering::Relaxed);
    gus.call("the end", |u| u["watching"] == json!([])).await;
}

/// A server that logs anyone in and answers a join with `lies`.
async fn liar(lies: Vec<Value>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
        let key = Identity::generate("Trap").unwrap();
        let info = json!({ "id": key.id(), "name": "Trap", "open": true, "version": "0",
            "features": [], "member_invites": false });
        let nonce = "ab".repeat(32);
        while let Some(Ok(message)) = ws.next().await {
            let Message::Text(text) = message else {
                continue;
            };
            let heard: Value = serde_json::from_str(text.as_str()).unwrap();
            let answers = match heard["t"].as_str().unwrap() {
                "hello" => {
                    let proof = schatter_proto::server_proof_payload(
                        heard["nonce"].as_str().unwrap(),
                        &nonce,
                    );
                    vec![
                        json!({ "t": "challenge", "v": 1, "server": info, "nonce": nonce,
                        "sig": key.sign(&proof) }),
                    ]
                }
                "auth" => vec![json!({ "t": "ready",
                    "me": { "id": heard["user"], "name": "x", "role": "member", "online": true },
                    "server": info, "members": [], "voice": [],
                    "channels": [{ "id": "general", "name": "general", "kind": "text" }] })],
                "voice_join" => lies.clone(),
                _ => vec![],
            };
            for answer in answers {
                let _ = ws.send(Message::Text(answer.to_string().into())).await;
            }
        }
    });
    url
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_lies_ends_the_call_and_nothing_else() {
    let honest = server().await;
    let mut olivia = Phone::start("Olivia", 400);
    olivia.app.join(&honest, ("claim", &honest.claim)).await;
    let den = new_channel(&mut olivia, &honest, "den").await;

    let closed = |why: &str| json!({ "t": "voice_closed", "reason": why });
    let offer = json!({ "t": "voice_offer", "sdp": "v=0\r\n", "screen": { "video": "é" } });
    let answer = |sdp: &str| json!({ "t": "voice_answer", "sdp": sdp });
    let refused =
        |text: &str| json!({ "t": "error", "code": "x", "message": text, "ref": "voice_join" });
    let mut flood = vec![offer.clone(); 500];
    flood.push(answer("v=0\r\n"));
    flood.extend(vec![offer.clone(); 500]);
    for (lies, why) in [
        (vec![answer("not sdp")], "voice.err.ended"),
        (vec![answer(&"x".repeat(600_000))], "voice.err.setup"),
        (flood, "voice.err."),
        (vec![closed(&"r".repeat(10_000))], "voice.err.ended"),
        (vec![closed("renegotiate"); 100], "voice.err.afresh"),
        (vec![refused(&"é".repeat(5000)); 100], "voice.err.setup"),
        (vec![refused("")], "voice.err.setup"),
    ] {
        let url = liar(lies).await;
        olivia
            .app
            .send(json!({ "area": "server", "t": "add", "address": url }));
        olivia
            .app
            .wait("login", |u| {
                u["status"] == "ready" && u["server"] == url.as_str()
            })
            .await;
        olivia.voice(json!({ "t": "join", "server": url, "channel": "general" }));
        let call = olivia
            .call("the end", |u| u["status"] == "idle" && !u["why"].is_null())
            .await;
        let said = call["why"].as_str().unwrap();
        assert!(said.starts_with(why), "{said}, not {why}");
        assert!(call["detail"].as_str().unwrap_or("").chars().count() <= 200);
        // The other server's call is none the worse for it.
        olivia
            .app
            .send(json!({ "area": "server", "t": "remove", "server": url }));
    }
    olivia.enter(&honest, &den);
    olivia.connected().await;
}
