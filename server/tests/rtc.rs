//! Voice and screen sharing with a client written in Rust instead of a
//! browser: real WebRTC peers (str0m, full ICE, DTLS-SRTP) on real UDP
//! sockets, against a real server. This is what a native client has to get
//! right, and what the server has to take from something that is not
//! Chrome or Firefox.
//!
//! Two kinds of media go through it. Marked bytes in VP8's packetization
//! show exactly what arrived where and in which order. Real Opus and H.264,
//! encoded here and decoded on the other side, show that what a person
//! would hear and see comes out as it went in: the right tones in the right
//! order, both channels of a share's sound apart, and pictures that read
//! back as the frames that were sent.

// Tests may end on what they did not expect; the code they test may not.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine;
use clap::Parser;
use ed25519_dalek::{Signer, SigningKey};
use futures_util::{SinkExt, StreamExt};
use openh264::OpenH264API;
use openh264::decoder::Decoder as H264Decoder;
use openh264::encoder::{BitRate, Encoder as H264Encoder, EncoderConfig, FrameRate};
use openh264::formats::{YUVBuffer, YUVSource};
use schatter_server::config::Config;
use schatter_server::{Server, auth};
use serde_json::{Value, json};
use str0m::change::{SdpAnswer, SdpOffer, SdpPendingOffer};
use str0m::format::{Codec, PayloadParams};
use str0m::media::{Direction, Frequency, MediaKind, MediaTime, Mid};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc};
use tokio::net::UdpSocket;
use tokio_tungstenite::tungstenite::Message;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

struct TestServer {
    addr: SocketAddr,
    claim: String,
    dir: std::path::PathBuf,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn start() -> TestServer {
    let dir = std::env::temp_dir().join(format!("schatter-rtc-{}", auth::random_hex::<8>()));
    let args = [
        "schatter".to_owned(),
        "--listen=127.0.0.1:0".to_owned(),
        "--guest-mode=off".to_owned(),
        "--voice-port=0".to_owned(),
        "--voice-ip=127.0.0.1".to_owned(),
        format!("--data-dir={}", dir.display()),
    ];
    let server = Server::bind(Config::parse_from(args)).await.unwrap();
    let addr = server.addr;
    let claim = server.claim_token.clone().unwrap();
    tokio::spawn(server.serve(std::future::pending()));
    TestServer { addr, claim, dir }
}

/// Media a client sends: its microphone, and while it shares, its screen
/// and the screen's sound. Called every 20 ms with a running number.
trait Source {
    fn voice(&mut self, n: u32) -> Vec<u8>;
    /// `None` when no picture is due in this 20 ms.
    fn picture(&mut self, n: u32, keyframe: bool) -> Option<Vec<u8>>;
    fn sound(&mut self, n: u32) -> Vec<u8>;
    fn video_codec(&self) -> Codec;
    /// The size this client keeps its packets within, where it is not the
    /// usual one.
    fn mtu(&self) -> Option<usize> {
        None
    }
}

/// What one remote m-line carried to this client.
#[derive(Default)]
struct Track {
    kind: Option<MediaKind>,
    stream_id: String,
    direction: Option<Direction>,
    codec: Option<Codec>,
    frames: Vec<Arc<[u8]>>,
    /// The RTP timestamp each of them came with.
    times: Vec<u32>,
}

impl Track {
    fn keyframes(&self) -> usize {
        self.frames
            .iter()
            .filter(|f| is_keyframe(self.codec, f))
            .count()
    }
}

fn is_keyframe(codec: Option<Codec>, frame: &[u8]) -> bool {
    match codec {
        // The lowest bit of a VP8 frame tag is zero for a keyframe.
        Some(Codec::Vp8) => frame.first().is_some_and(|b| b & 1 == 0),
        // An IDR picture: a NAL unit of type 5 after a start code.
        Some(Codec::H264) => frame
            .windows(4)
            .any(|w| w[..3] == [0, 0, 1] && w[3] & 0x1f == 5),
        _ => false,
    }
}

/// A native client: one WebSocket for signalling, one WebRTC connection for
/// voice, and nothing a browser would do for it.
struct Peer {
    ws: Ws,
    key: SigningKey,
    id: String,
    server_id: String,
    /// The WebSocket frames that are not voice signalling, in order.
    frames: Vec<Value>,

    rtc: Rtc,
    socket: UdpSocket,
    local: SocketAddr,
    pending: Option<SdpPendingOffer>,
    source: Box<dyn Source>,
    /// Our microphone's m-line, and the m-lines the server set up for our
    /// screen capture.
    mic: Option<Mid>,
    screen_video: Option<Mid>,
    screen_audio: Option<Mid>,
    talking: bool,
    sharing: bool,
    /// Where the capture being sent counts its time from, in ticks, and
    /// where the next one will: a browser picks a start at random for each.
    /// The next one's is taken when the server gives the slots for it.
    capture_from: u32,
    next_capture_from: Option<u32>,
    sent: u32,
    keyframe_asked: bool,
    keyframe_requests: usize,
    /// What arrived, by m-line.
    tracks: HashMap<Mid, Track>,
    connected: bool,
    closed: Option<String>,
}

impl Peer {
    async fn connect(
        server: &TestServer,
        name: &str,
        claim: Option<&str>,
        invite: Option<&str>,
        source: Box<dyn Source>,
    ) -> (Peer, Value) {
        let (ws, _) = tokio_tungstenite::connect_async(format!("ws://{}/ws", server.addr))
            .await
            .unwrap();
        let key = SigningKey::from_bytes(&auth::random_bytes::<32>());
        let id = hex::encode(key.verifying_key().to_bytes());
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let local = socket.local_addr().unwrap();
        // A client is the controlling ICE agent; the server is ICE-lite. The
        // codecs are the ones a browser offers that the server forwards.
        let mut config = Rtc::builder()
            .clear_codecs()
            .enable_opus(true, false)
            .enable_vp8(true)
            .enable_h264(true);
        if let Some(mtu) = source.mtu() {
            config = config.set_mtu(mtu..=usize::MAX);
        }
        let mut rtc = config.build(Instant::now());
        rtc.add_local_candidate(Candidate::host(local, "udp").unwrap());
        let mut peer = Peer {
            ws,
            key,
            id,
            server_id: String::new(),
            frames: Vec::new(),
            rtc,
            socket,
            local,
            pending: None,
            source,
            mic: None,
            screen_video: None,
            screen_audio: None,
            talking: false,
            sharing: false,
            capture_from: 0,
            next_capture_from: None,
            sent: 0,
            keyframe_asked: false,
            keyframe_requests: 0,
            tracks: HashMap::new(),
            connected: false,
            closed: None,
        };

        let nonce = auth::random_hex::<32>();
        peer.send(json!({"t": "hello", "nonce": nonce})).await;
        let challenge = peer.recv().await;
        assert_eq!(challenge["t"], "challenge");
        let server_id = challenge["server"]["id"].as_str().unwrap().to_owned();
        let server_nonce = challenge["nonce"].as_str().unwrap();
        assert!(auth::verify(
            &server_id,
            &auth::server_proof_payload(&nonce, server_nonce),
            challenge["sig"].as_str().unwrap(),
        ));
        let host = server.addr.to_string();
        let sig = peer.sign(&auth::auth_payload(&server_id, &host, server_nonce));
        peer.server_id = server_id;
        peer.send(json!({
            "t": "auth", "user": peer.id, "sig": sig, "name": name, "host": host,
            "invite": invite, "claim": claim,
        }))
        .await;
        let verdict = peer.recv().await;
        (peer, verdict)
    }

    fn sign(&self, payload: &str) -> String {
        hex::encode(self.key.sign(payload.as_bytes()).to_bytes())
    }

    async fn send(&mut self, value: Value) {
        self.ws
            .send(Message::Text(value.to_string().into()))
            .await
            .unwrap();
    }

    /// The next text frame, for the handshake (no voice runs yet).
    async fn recv(&mut self) -> Value {
        loop {
            let msg = tokio::time::timeout(Duration::from_secs(5), self.ws.next())
                .await
                .expect("timed out waiting for a frame")
                .expect("connection closed")
                .unwrap();
            if let Message::Text(text) = msg {
                return serde_json::from_str(text.as_str()).unwrap();
            }
        }
    }

    /// Joins `channel` with a microphone, the way a browser does: one
    /// audio m-line, send only, in the offer that comes with `voice_join`.
    async fn join_voice(&mut self, channel: &str) {
        let mut change = self.rtc.sdp_api();
        let mic = change.add_media(MediaKind::Audio, Direction::SendOnly, None, None, None);
        let (offer, pending) = change.apply().unwrap();
        self.mic = Some(mic);
        self.pending = Some(pending);
        self.send(json!({"t": "voice_join", "channel": channel, "sdp": offer.to_sdp_string()}))
            .await;
    }

    /// Runs the client for `time`: signalling, ICE, DTLS, and 20 ms of
    /// media at a time from whatever it is sending.
    async fn run(&mut self, time: Duration) {
        let end = tokio::time::Instant::now() + time;
        let mut tick = tokio::time::interval(Duration::from_millis(20));
        let mut buf = vec![0u8; 2000];
        loop {
            let wake = self.poll();
            if tokio::time::Instant::now() >= end {
                return;
            }
            let wake = tokio::time::Instant::from_std(wake).min(end);
            tokio::select! {
                received = self.socket.recv_from(&mut buf) => {
                    let (n, source) = received.unwrap();
                    let input = Input::Receive(
                        Instant::now(),
                        Receive::new(Protocol::Udp, source, self.local, &buf[..n]).unwrap(),
                    );
                    self.rtc.handle_input(input).unwrap();
                }
                frame = self.ws.next() => {
                    let frame = frame.expect("connection closed").unwrap();
                    if let Message::Text(text) = frame {
                        self.signal(serde_json::from_str(text.as_str()).unwrap()).await;
                    }
                }
                _ = tick.tick() => self.produce(),
                _ = tokio::time::sleep_until(wake) => {
                    self.rtc.handle_input(Input::Timeout(Instant::now())).unwrap();
                }
            }
        }
    }

    /// Hands what str0m wants sent to the socket and takes in its events.
    /// Returns when it next wants to be woken.
    fn poll(&mut self) -> Instant {
        loop {
            match self.rtc.poll_output().unwrap() {
                Output::Timeout(at) => return at,
                Output::Transmit(t) => {
                    let _ = self.socket.try_send_to(&t.contents, t.destination);
                }
                Output::Event(event) => match event {
                    Event::Connected => self.connected = true,
                    Event::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                        self.connected = false;
                    }
                    Event::MediaAdded(added) => {
                        let stream_id = self
                            .rtc
                            .media(added.mid)
                            .map(|m| m.stream_id().to_owned())
                            .unwrap_or_default();
                        let track = self.tracks.entry(added.mid).or_default();
                        track.kind = Some(added.kind);
                        track.direction = Some(added.direction);
                        track.stream_id = stream_id;
                    }
                    Event::MediaData(data) => {
                        let track = self.tracks.entry(data.mid).or_default();
                        track.codec = Some(data.params.spec().codec);
                        track.frames.push(data.data);
                        // A timestamp counts in 32 bits.
                        track.times.push(data.time.numer() as u32);
                    }
                    Event::KeyframeRequest(request) if Some(request.mid) == self.screen_video => {
                        self.keyframe_requests += 1;
                        self.keyframe_asked = true;
                    }
                    _ => {}
                },
            }
        }
    }

    /// Voice signalling from the server; everything else is kept.
    async fn signal(&mut self, frame: Value) {
        match frame["t"].as_str() {
            Some("voice_answer") => {
                let answer = SdpAnswer::from_sdp_string(frame["sdp"].as_str().unwrap()).unwrap();
                let pending = self.pending.take().expect("an answer nobody asked for");
                self.rtc.sdp_api().accept_answer(pending, answer).unwrap();
            }
            Some("voice_offer") => {
                let offer = SdpOffer::from_sdp_string(frame["sdp"].as_str().unwrap()).unwrap();
                let answer = self.rtc.sdp_api().accept_offer(offer).unwrap();
                // The slots for a screen capture: the server receives on
                // them, so str0m answers them send only.
                let slots = &frame["screen"];
                let video = slots["video"].as_str().map(Mid::from);
                // Other slots are for another capture.
                if video.is_some()
                    && video != self.screen_video
                    && let Some(from) = self.next_capture_from.take()
                {
                    self.capture_from = from;
                }
                self.screen_video = video;
                self.screen_audio = slots["audio"].as_str().map(Mid::from);
                self.send(json!({"t": "voice_sdp", "sdp": answer.to_sdp_string()}))
                    .await;
            }
            Some("voice_closed") => {
                self.closed = Some(frame["reason"].as_str().unwrap_or("").to_owned());
            }
            _ => self.frames.push(frame),
        }
    }

    /// 20 ms of whatever this client is sending.
    fn produce(&mut self) {
        if !self.rtc.is_connected() {
            return;
        }
        let n = self.sent;
        self.sent += 1;
        let now = Instant::now();
        // Audio counts its samples at 48 kHz, video at 90 kHz.
        if self.talking
            && let Some(mic) = self.mic
        {
            let voice = self.source.voice(n);
            let time = MediaTime::new(u64::from(n) * 960, Frequency::FORTY_EIGHT_KHZ);
            self.write(mic, Codec::Opus, now, time, voice);
        }
        if self.sharing
            && let Some(video) = self.screen_video
        {
            // A capture has a start of its own, and counts in 32 bits.
            let from = self.capture_from;
            let since = |step: u32| u64::from(n.wrapping_mul(step).wrapping_add(from));
            if let Some(picture) = self.source.picture(n, self.keyframe_asked) {
                self.keyframe_asked = false;
                let codec = self.source.video_codec();
                let time = MediaTime::new(since(1800), Frequency::NINETY_KHZ);
                self.write(video, codec, now, time, picture);
            }
            if let Some(audio) = self.screen_audio {
                let sound = self.source.sound(n);
                let time = MediaTime::new(since(960), Frequency::FORTY_EIGHT_KHZ);
                self.write(audio, Codec::Opus, now, time, sound);
            }
        }
    }

    fn write(&mut self, mid: Mid, codec: Codec, now: Instant, time: MediaTime, data: Vec<u8>) {
        let writer = self.rtc.writer(mid).expect("a track to write to");
        let pt = writer
            .payload_params()
            .find(|p| fits(p, codec))
            .map(|p| p.pt())
            .expect("the codec was negotiated");
        writer.write(pt, now, time, data).unwrap();
    }

    /// The frame of type `t` that arrived first, if any.
    fn take(&mut self, t: &str) -> Option<Value> {
        let at = self.frames.iter().position(|f| f["t"] == t)?;
        Some(self.frames.remove(at))
    }

    /// The tracks that came from `stream_id`, received by this client.
    fn tracks_of(&self, stream_id: &str) -> Vec<&Track> {
        self.tracks
            .values()
            .filter(|t| t.stream_id == stream_id)
            .collect()
    }

    /// The one track of `kind` that came from `stream_id`.
    fn track(&self, stream_id: &str, kind: MediaKind) -> &Track {
        let found: Vec<_> = self
            .tracks_of(stream_id)
            .into_iter()
            .filter(|t| t.kind == Some(kind))
            .collect();
        assert_eq!(found.len(), 1, "{kind:?} tracks of {stream_id}");
        found[0]
    }
}

/// The payload type to send `codec` with. H.264 goes as constrained
/// baseline in packetization mode 1, which is what OpenH264 makes and
/// every browser takes.
fn fits(params: &PayloadParams, codec: Codec) -> bool {
    let spec = params.spec();
    spec.codec == codec
        && (codec != Codec::H264
            || (spec.format.profile_level_id == Some(0x42e01f)
                && spec.format.packetization_mode == Some(1)))
}

/// Runs both clients side by side until `done` holds or ten seconds pass.
async fn run_until(a: &mut Peer, b: &mut Peer, mut done: impl FnMut(&Peer, &Peer) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done(a, b) {
        assert!(Instant::now() < deadline, "timed out");
        assert_eq!(a.closed, None, "a's voice connection was closed");
        assert_eq!(b.closed, None, "b's voice connection was closed");
        run_both(a, b, Duration::from_millis(100)).await;
    }
}

async fn run_both(a: &mut Peer, b: &mut Peer, time: Duration) {
    tokio::join!(a.run(time), b.run(time));
}

fn screen_stream(user: &str) -> String {
    let bytes = hex::decode(user).unwrap();
    format!(
        "screen-{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
    )
}

/// A server with Olivia (the owner) and Mo, both in its voice channel,
/// both talking, both connected and each hearing the other.
async fn two_in_voice(
    olivia: Box<dyn Source>,
    mo: Box<dyn Source>,
) -> (TestServer, Peer, Peer, String) {
    let server = start().await;
    let (mut olivia, ready) =
        Peer::connect(&server, "Olivia", Some(&server.claim), None, olivia).await;
    assert_eq!(ready["t"], "ready", "{ready}");
    let lounge = ready["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["kind"] == "voice")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Sign an invite for the second client.
    let act_id = auth::random_hex::<10>();
    let ts = 1_700_000_000_000i64;
    let act = json!({"k": "invite_create"}).to_string();
    let sig = olivia.sign(&auth::act_payload(&olivia.server_id, &act_id, ts, &act));
    olivia
        .send(json!({"t": "act", "id": act_id, "ts": ts, "act": act, "sig": sig}))
        .await;
    let invite = loop {
        let frame = olivia.recv().await;
        if frame["t"] == "invite" {
            break frame["code"].as_str().unwrap().to_owned();
        }
    };
    let (mut mo, ready) = Peer::connect(&server, "Mo", None, Some(&invite), mo).await;
    assert_eq!(ready["t"], "ready", "{ready}");

    // Both join. The server answers the microphone offer, ICE and DTLS
    // come up, and each is offered the other's voice as a stream named
    // after them.
    olivia.join_voice(&lounge).await;
    mo.join_voice(&lounge).await;
    olivia.talking = true;
    mo.talking = true;
    let (o_id, m_id) = (olivia.id.clone(), mo.id.clone());
    run_until(&mut olivia, &mut mo, |o, m| {
        o.connected
            && m.connected
            && o.tracks_of(&m_id).iter().any(|t| t.frames.len() >= 20)
            && m.tracks_of(&o_id).iter().any(|t| t.frames.len() >= 20)
    })
    .await;
    for (receiver, sender) in [(&olivia, &mo), (&mo, &olivia)] {
        assert_eq!(
            receiver.tracks_of(&sender.id).len(),
            1,
            "one voice track per other participant"
        );
        let voice = receiver.track(&sender.id, MediaKind::Audio);
        assert_eq!(voice.direction, Some(Direction::RecvOnly));
    }
    // Each saw the other join.
    assert!(
        std::iter::from_fn(|| mo.take("voice_state"))
            .any(|f| f["state"]["user"] == o_id && f["state"]["channel"] == lounge.as_str())
    );
    (server, olivia, mo, lounge)
}

/// Olivia starts sharing her screen with its sound, Mo starts watching, and
/// both run until `frames` of each screen track have reached him.
async fn share_and_watch(olivia: &mut Peer, mo: &mut Peer, frames: usize) {
    let (o_id, m_id) = (olivia.id.clone(), mo.id.clone());
    let screen = screen_stream(&o_id);

    // The server offers two empty slots; she fills them. Nobody is sent
    // video they did not ask for.
    olivia
        .send(json!({"t": "screen_start", "audio": true}))
        .await;
    olivia.sharing = true;
    run_until(olivia, mo, |o, m| {
        o.screen_video.is_some()
            && o.screen_audio.is_some()
            && m.frames
                .iter()
                .any(|f| f["t"] == "voice_state" && f["state"]["screen"] == true)
    })
    .await;
    run_both(olivia, mo, Duration::from_millis(500)).await;
    assert!(
        mo.tracks_of(&screen).is_empty(),
        "screen sent to someone who did not ask to watch"
    );

    // Mo watches. The server offers him her video and its sound, and asks
    // her encoder for a keyframe so he has a picture at once.
    mo.send(json!({"t": "screen_watch", "user": o_id, "watch": true}))
        .await;
    run_until(olivia, mo, |o, m| {
        let tracks = m.tracks_of(&screen);
        o.keyframe_requests > 0
            && tracks.len() == 2
            && tracks.iter().all(|t| t.frames.len() >= frames)
    })
    .await;
    // His viewing is no secret.
    assert!(mo.frames.iter().any(|f| f["t"] == "voice_state"
        && f["state"]["user"] == o_id
        && f["state"]["viewers"][0] == m_id.as_str()));
}

// ---------------------------------------------------------------------------
// Marked bytes: what arrives where, in which order.

/// Bytes that say who sent them, what they are and their running number.
/// The pictures are shaped like VP8 frames and span several packets.
struct Marked {
    mark: String,
}

impl Source for Marked {
    fn voice(&mut self, n: u32) -> Vec<u8> {
        format!("voice {} {n}", self.mark).into_bytes()
    }

    fn picture(&mut self, n: u32, keyframe: bool) -> Option<Vec<u8>> {
        // A VP8 frame starts with a three-byte tag whose lowest bit is
        // zero for a keyframe; a keyframe then has the start code.
        let key = keyframe || n.is_multiple_of(50);
        let mut frame = if key {
            vec![0x10, 0x02, 0x00, 0x9d, 0x01, 0x2a, 0x80, 0x07, 0x38, 0x04]
        } else {
            vec![0x11, 0x02, 0x00]
        };
        frame.extend(format!("screen {} {n} ", self.mark).as_bytes());
        // Bigger than one packet, so it has to be split and put together
        // again.
        frame.resize(frame.len() + 3000, 0x5a);
        Some(frame)
    }

    fn sound(&mut self, n: u32) -> Vec<u8> {
        format!("screen sound {} {n}", self.mark).into_bytes()
    }

    fn video_codec(&self) -> Codec {
        Codec::Vp8
    }
}

fn marked(key: &str) -> Box<dyn Source> {
    Box::new(Marked {
        mark: key.to_owned(),
    })
}

/// How many of `frames` carry `prefix` and a running number; fails unless
/// those numbers only grow (nothing reordered or repeated on the way).
fn arrived_in_order(frames: &[Arc<[u8]>], prefix: &str) -> usize {
    let numbers: Vec<u32> = frames
        .iter()
        .filter_map(|f| {
            let text = String::from_utf8_lossy(f);
            let at = text.find(prefix)?;
            text[at + prefix.len()..].split(' ').next()?.parse().ok()
        })
        .collect();
    assert!(
        numbers.windows(2).all(|w| w[0] < w[1]),
        "out of order or repeated: {numbers:?}"
    );
    numbers.len()
}

#[tokio::test]
async fn a_rust_client_talks_and_shares_its_screen() {
    let (_server, mut olivia, mut mo, _lounge) = two_in_voice(marked("olivia"), marked("mo")).await;
    let (o_id, m_id) = (olivia.id.clone(), mo.id.clone());
    for (receiver, mark) in [(&olivia, "mo"), (&mo, "olivia")] {
        let sender = if mark == "mo" { &m_id } else { &o_id };
        let voice = receiver.track(sender, MediaKind::Audio);
        let prefix = format!("voice {mark} ");
        assert!(arrived_in_order(&voice.frames, &prefix) >= 20);
        // Nothing but that voice on it.
        assert!(
            voice
                .frames
                .iter()
                .all(|f| f.starts_with(prefix.as_bytes()))
        );
    }

    share_and_watch(&mut olivia, &mut mo, 20).await;
    let screen = screen_stream(&o_id);
    let video = mo.track(&screen, MediaKind::Video);
    let sound = mo.track(&screen, MediaKind::Audio);
    assert!(arrived_in_order(&video.frames, "screen olivia ") >= 20);
    // Frames of several packets come out whole.
    assert!(video.frames.iter().all(|f| f.len() > 3000));
    assert!(video.keyframes() >= 1, "no keyframe arrived");
    assert!(arrived_in_order(&sound.frames, "screen sound olivia ") >= 20);
    // Voice goes on beside the share.
    let before = olivia.track(&m_id, MediaKind::Audio).frames.len();
    run_both(&mut olivia, &mut mo, Duration::from_millis(500)).await;
    assert!(olivia.track(&m_id, MediaKind::Audio).frames.len() > before + 10);

    // She stops. The server takes the tracks away from him and nothing more
    // of the screen arrives.
    olivia.send(json!({"t": "screen_stop"})).await;
    run_until(&mut olivia, &mut mo, |_, m| {
        m.frames.iter().any(|f| {
            f["t"] == "voice_state" && f["state"]["user"] == o_id && f["state"]["screen"] == false
        })
    })
    .await;
    run_both(&mut olivia, &mut mo, Duration::from_millis(500)).await;
    let count = |mo: &Peer| -> usize { mo.tracks_of(&screen).iter().map(|t| t.frames.len()).sum() };
    let after = count(&mo);
    run_both(&mut olivia, &mut mo, Duration::from_millis(500)).await;
    assert_eq!(after, count(&mo), "screen media after the share stopped");
    assert_eq!(olivia.closed, None);
    assert_eq!(mo.closed, None);
}

// ---------------------------------------------------------------------------
// Real media: Opus and H.264, encoded here and decoded on the other side.

const RATE: u32 = 48_000;
/// Samples in 20 ms at 48 kHz.
const FRAME: usize = 960;
const WIDTH: usize = 320;
const HEIGHT: usize = 240;
/// The frame number is drawn as this many blocks across the top, one bit
/// each, so a decoded picture says which frame it is.
const BITS: usize = 16;
const BLOCK: usize = WIDTH / BITS;

/// A voice that plays a melody of eight notes, each for 200 ms, round and
/// round. All notes are multiples of 50 Hz, so each falls on one bin of a
/// 20 ms frame.
fn melody(base: f32) -> [f32; 8] {
    std::array::from_fn(|i| base + 100.0 * i as f32)
}
const OLIVIA_NOTES: f32 = 400.0;
const MO_NOTES: f32 = 1300.0;
/// The share's sound: one tone on the left, another on the right.
const LEFT: f32 = 500.0;
const RIGHT: f32 = 1500.0;
/// Pictures every other 20 ms: 25 frames a second.
const PICTURE_EVERY: u32 = 2;

struct Real {
    notes: [f32; 8],
    voice: opus::Encoder,
    voice_phase: f32,
    sound: opus::Encoder,
    sound_phase: (f32, f32),
    video: H264Encoder,
}

/// Real media around the melody that starts at `base`.
fn real(base: f32) -> Box<dyn Source> {
    let mut voice =
        opus::Encoder::new(RATE, opus::Channels::Mono, opus::Application::Voip).unwrap();
    voice.set_inband_fec(true).unwrap();
    let sound = opus::Encoder::new(RATE, opus::Channels::Stereo, opus::Application::Audio).unwrap();
    let config = EncoderConfig::new()
        .bitrate(BitRate::from_bps(1_000_000))
        .max_frame_rate(FrameRate::from_hz(25.0));
    let video = H264Encoder::with_api_config(OpenH264API::from_source(), config).unwrap();
    Box::new(Real {
        notes: melody(base),
        voice,
        voice_phase: 0.0,
        sound,
        sound_phase: (0.0, 0.0),
        video,
    })
}

/// The next `FRAME` samples of a sine at `freq`, continuing from `phase`.
fn tone(freq: f32, phase: &mut f32) -> impl Iterator<Item = f32> + '_ {
    let step = std::f32::consts::TAU * freq / RATE as f32;
    (0..FRAME).map(move |_| {
        let s = 0.3 * phase.sin();
        *phase = (*phase + step) % std::f32::consts::TAU;
        s
    })
}

fn opus_frame(encoder: &mut opus::Encoder, pcm: &[f32]) -> Vec<u8> {
    let mut out = vec![0u8; 1500];
    let len = encoder.encode_float(pcm, &mut out).unwrap();
    out.truncate(len);
    out
}

impl Source for Real {
    fn voice(&mut self, n: u32) -> Vec<u8> {
        let note = self.notes[(n as usize / 10) % 8];
        let pcm: Vec<f32> = tone(note, &mut self.voice_phase).collect();
        opus_frame(&mut self.voice, &pcm)
    }

    fn picture(&mut self, n: u32, keyframe: bool) -> Option<Vec<u8>> {
        if !n.is_multiple_of(PICTURE_EVERY) {
            return None;
        }
        if keyframe {
            self.video.force_intra_frame();
        }
        let picture = YUVBuffer::from_vec(picture(n / PICTURE_EVERY), WIDTH, HEIGHT);
        Some(self.video.encode(&picture).unwrap().to_vec())
    }

    fn sound(&mut self, _n: u32) -> Vec<u8> {
        let (mut left, mut right) = self.sound_phase;
        let pcm: Vec<f32> = tone(LEFT, &mut left)
            .zip(tone(RIGHT, &mut right))
            .flat_map(|(l, r)| [l, r])
            .collect();
        self.sound_phase = (left, right);
        opus_frame(&mut self.sound, &pcm)
    }

    fn video_codec(&self) -> Codec {
        Codec::H264
    }
}

/// Picture number `n` as I420: a row of blocks spelling `n` in binary
/// along the top, below it gradients in brightness and colour that move
/// with `n`.
fn picture(n: u32) -> Vec<u8> {
    let (cw, ch) = (WIDTH / 2, HEIGHT / 2);
    let mut yuv = Vec::with_capacity(WIDTH * HEIGHT + 2 * cw * ch);
    let shift = n as usize * 4;
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            yuv.push(if y < BLOCK {
                let bit = BITS - 1 - x / BLOCK;
                if n >> bit & 1 == 1 { 235 } else { 16 }
            } else {
                (32 + (x + shift) % 192) as u8
            });
        }
    }
    for y in 0..ch {
        for _ in 0..cw {
            yuv.push((64 + y) as u8);
        }
    }
    for y in 0..ch {
        for x in 0..cw {
            yuv.push((64 + (x + y + shift / 2) % 128) as u8);
        }
    }
    yuv
}

/// Power of `freq` in `pcm` against all the power there is: near 1 for a
/// clean tone at that frequency (Goertzel).
fn purity(pcm: &[f32], freq: f32) -> f32 {
    let w = std::f32::consts::TAU * freq / RATE as f32;
    let coeff = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f32, 0.0f32);
    for &x in pcm {
        let s = x + coeff * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    let power = s1 * s1 + s2 * s2 - coeff * s1 * s2;
    let energy: f32 = pcm.iter().map(|x| x * x).sum();
    if energy == 0.0 {
        return 0.0;
    }
    2.0 * power / (pcm.len() as f32 * energy)
}

/// Decodes a voice and checks it plays `notes` in their order. Returns how
/// many 20 ms frames came out as one clean note.
fn hear_melody(frames: &[Arc<[u8]>], notes: &[f32; 8]) -> usize {
    let mut decoder = opus::Decoder::new(RATE, opus::Channels::Mono).unwrap();
    let mut heard = Vec::new();
    let mut pcm = vec![0f32; FRAME];
    for frame in frames {
        let len = decoder.decode_float(frame, &mut pcm, false).unwrap();
        assert_eq!(len, FRAME, "a 20 ms frame decodes to 20 ms");
        let (note, clean) = notes
            .iter()
            .enumerate()
            .map(|(i, f)| (i, purity(&pcm, *f)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        // A frame where one note ends and the next begins is two tones.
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
    heard.len()
}

/// Decodes a screen and checks every picture reads back as the frame that
/// was sent, numbers only growing, and looks like it. Returns how many.
fn see_pictures(frames: &[Arc<[u8]>]) -> usize {
    let mut decoder = H264Decoder::new().unwrap();
    let mut seen: Vec<u32> = Vec::new();
    let mut worst = f64::INFINITY;
    for frame in frames {
        let picture = match decoder.decode(frame) {
            Ok(Some(picture)) => picture,
            // Before the first keyframe there is nothing to decode against.
            Err(_) | Ok(None) if seen.is_empty() => continue,
            Err(e) => panic!("frame {} does not decode: {e}", seen.len()),
            Ok(None) => panic!("frame {} decodes to nothing", seen.len()),
        };
        assert_eq!(picture.dimensions(), (WIDTH, HEIGHT));
        let (ys, us, vs) = picture.strides();
        let (y, u, v) = (picture.y(), picture.u(), picture.v());
        let n = (0..BITS).fold(0u32, |n, bit| {
            let x = (BITS - 1 - bit) * BLOCK + BLOCK / 2;
            n | (u32::from(y[BLOCK / 2 * ys + x] > 128) << bit)
        });
        // Every plane against the picture that was sent.
        let sent = picture_planes(n);
        let mut error = 0f64;
        let mut count = 0f64;
        for (plane, stride, w, h, original) in [
            (y, ys, WIDTH, HEIGHT, &sent.0),
            (u, us, WIDTH / 2, HEIGHT / 2, &sent.1),
            (v, vs, WIDTH / 2, HEIGHT / 2, &sent.2),
        ] {
            for row in 0..h {
                for col in 0..w {
                    let d =
                        f64::from(plane[row * stride + col]) - f64::from(original[row * w + col]);
                    error += d * d;
                    count += 1.0;
                }
            }
        }
        let psnr = 10.0 * (255.0f64 * 255.0 / (error / count).max(1e-9)).log10();
        worst = worst.min(psnr);
        seen.push(n);
    }
    assert!(
        seen.windows(2).all(|w| w[0] < w[1]),
        "pictures out of order or repeated: {seen:?}"
    );
    assert!(worst > 30.0, "a picture came out at {worst:.1} dB");
    seen.len()
}

fn picture_planes(n: u32) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let mut all = picture(n);
    let chroma = (WIDTH / 2) * (HEIGHT / 2);
    let v = all.split_off(WIDTH * HEIGHT + chroma);
    let u = all.split_off(WIDTH * HEIGHT);
    (all, u, v)
}

/// Decodes a share's sound and checks the left and the right channel each
/// carry their own tone.
fn hear_stereo(frames: &[Arc<[u8]>]) {
    let mut decoder = opus::Decoder::new(RATE, opus::Channels::Stereo).unwrap();
    let mut pcm = vec![0f32; FRAME * 2];
    let mut clean = 0;
    for frame in frames {
        let len = decoder.decode_float(frame, &mut pcm, false).unwrap();
        assert_eq!(len, FRAME);
        let left: Vec<f32> = pcm.iter().step_by(2).copied().collect();
        let right: Vec<f32> = pcm.iter().skip(1).step_by(2).copied().collect();
        if purity(&left, LEFT) > 0.9 && purity(&right, RIGHT) > 0.9 {
            clean += 1;
        }
    }
    // The first frames of a stream are the codec settling in.
    assert!(
        clean + 5 >= frames.len(),
        "only {clean} of {} frames have both channels apart",
        frames.len()
    );
}

#[tokio::test]
async fn real_sound_and_pictures_come_out_as_they_went_in() {
    let (_server, mut olivia, mut mo, _lounge) =
        two_in_voice(real(OLIVIA_NOTES), real(MO_NOTES)).await;
    let (o_id, m_id) = (olivia.id.clone(), mo.id.clone());

    // A second and a half of each voice: enough for several notes.
    run_until(&mut olivia, &mut mo, |o, m| {
        o.track(&m_id, MediaKind::Audio).frames.len() >= 75
            && m.track(&o_id, MediaKind::Audio).frames.len() >= 75
    })
    .await;
    hear_melody(
        &mo.track(&o_id, MediaKind::Audio).frames,
        &melody(OLIVIA_NOTES),
    );
    hear_melody(
        &olivia.track(&m_id, MediaKind::Audio).frames,
        &melody(MO_NOTES),
    );

    // Her screen in H.264 with stereo sound, to Mo.
    share_and_watch(&mut olivia, &mut mo, 40).await;
    let screen = screen_stream(&o_id);
    let video = mo.track(&screen, MediaKind::Video);
    assert_eq!(video.codec, Some(Codec::H264));
    assert!(video.keyframes() >= 1, "no keyframe arrived");
    assert!(see_pictures(&video.frames) >= 20);
    hear_stereo(&mo.track(&screen, MediaKind::Audio).frames);
    // And her voice is still her voice.
    hear_melody(
        &mo.track(&o_id, MediaKind::Audio).frames,
        &melody(OLIVIA_NOTES),
    );
}

// fix-03: voice. Tests for the December 2026 review's voice findings.

/// R04-2 (docs/review/verify-05-call-privacy.md): a member who says it is
/// muted is shown as muted to everyone; what it still sends must then not
/// reach them.
#[tokio::test]
async fn a_voice_that_says_it_is_muted_is_not_forwarded() {
    let (_server, mut olivia, mut mo, _lounge) = two_in_voice(marked("olivia"), marked("mo")).await;
    let o_id = olivia.id.clone();

    // Olivia says she is muted and keeps talking, as any client can.
    olivia
        .send(json!({"t": "voice_state", "muted": true, "deafened": false}))
        .await;
    run_until(&mut olivia, &mut mo, |_, m| {
        m.frames.iter().any(|f| {
            f["t"] == "voice_state" && f["state"]["user"] == o_id && f["state"]["muted"] == true
        })
    })
    .await;
    // What was on its way when she muted may still come.
    run_both(&mut olivia, &mut mo, Duration::from_millis(300)).await;
    let before = mo.track(&o_id, MediaKind::Audio).frames.len();
    run_both(&mut olivia, &mut mo, Duration::from_secs(1)).await;
    let during = mo.track(&o_id, MediaKind::Audio).frames.len() - before;
    assert_eq!(
        during, 0,
        "Mo is shown Olivia as muted and got {during} of her voice frames in one second"
    );

    // Unmuted, she is heard again.
    olivia
        .send(json!({"t": "voice_state", "muted": false, "deafened": false}))
        .await;
    run_until(&mut olivia, &mut mo, |_, m| {
        m.track(&o_id, MediaKind::Audio).frames.len() >= before + 20
    })
    .await;
}

/// R04-2: a member's own mute silences their microphone only. Their
/// screen and its sound still reach whoever watches (a moderator's mute
/// is what ends a share).
#[tokio::test]
async fn a_muted_member_still_shares_their_screen() {
    let (_server, mut olivia, mut mo, _lounge) = two_in_voice(marked("olivia"), marked("mo")).await;
    let o_id = olivia.id.clone();
    olivia
        .send(json!({"t": "voice_state", "muted": true, "deafened": false}))
        .await;
    run_until(&mut olivia, &mut mo, |_, m| {
        m.frames.iter().any(|f| {
            f["t"] == "voice_state" && f["state"]["user"] == o_id && f["state"]["muted"] == true
        })
    })
    .await;
    share_and_watch(&mut olivia, &mut mo, 20).await;
    let screen = screen_stream(&o_id);
    assert!(
        arrived_in_order(
            &mo.track(&screen, MediaKind::Audio).frames,
            "screen sound olivia "
        ) >= 20
    );
}

/// R04-3: a share started again while it runs (as a client does to change
/// codec) comes to its viewers on the tracks they have. New ones at every
/// restart would grow each viewer's connection until it had to start over.
#[tokio::test]
async fn a_share_started_again_keeps_its_viewers_tracks() {
    let (_server, mut olivia, mut mo, _lounge) = two_in_voice(marked("olivia"), marked("mo")).await;
    let o_id = olivia.id.clone();
    share_and_watch(&mut olivia, &mut mo, 10).await;
    let screen = screen_stream(&o_id);
    // A join and the first share took two of the ten at once.
    for round in 0..6 {
        let old = olivia.screen_video;
        olivia
            .send(json!({"t": "screen_start", "audio": true}))
            .await;
        run_until(&mut olivia, &mut mo, |o, _| {
            o.screen_video.is_some() && o.screen_video != old && o.screen_audio.is_some()
        })
        .await;
        let (video, sound) = (
            mo.track(&screen, MediaKind::Video).frames.len(),
            mo.track(&screen, MediaKind::Audio).frames.len(),
        );
        run_until(&mut olivia, &mut mo, |_, m| {
            m.track(&screen, MediaKind::Video).frames.len() >= video + 10
                && m.track(&screen, MediaKind::Audio).frames.len() >= sound + 10
        })
        .await;
        assert_eq!(mo.tracks_of(&screen).len(), 2, "round {round}");
    }
    // What came on them came in order, across the restarts.
    assert!(
        arrived_in_order(
            &mo.track(&screen, MediaKind::Audio).frames,
            "screen sound olivia "
        ) >= 60
    );
    assert_eq!(mo.closed, None);
}

/// A capture counts its time from a start of its own, which a browser
/// picks at random: the next capture of a share is as often stamped earlier
/// than the last as later. On the tracks its viewers keep, time goes on all
/// the same. A browser takes a picture in a new codec that is stamped
/// earlier than the last one it had for one left over from before, and
/// shows none of them: every other change of codec, the picture stood still
/// for those who were watching already.
#[tokio::test]
async fn a_share_started_again_goes_on_in_time_on_its_viewers_tracks() {
    let (_server, mut olivia, mut mo, _lounge) = two_in_voice(marked("olivia"), marked("mo")).await;
    let o_id = olivia.id.clone();
    olivia.capture_from = 3_000_000_000;
    share_and_watch(&mut olivia, &mut mo, 10).await;
    let screen = screen_stream(&o_id);
    // The next captures count from far behind the one before, as a receiver
    // counts in 32 bits, from a little behind it, and from far ahead of it.
    for from in [2_000_000_000, 1_999_000_000, 3_499_000_000] {
        let old = olivia.screen_video;
        olivia.next_capture_from = Some(from);
        olivia
            .send(json!({"t": "screen_start", "audio": true}))
            .await;
        run_until(&mut olivia, &mut mo, |o, _| {
            o.screen_video.is_some() && o.screen_video != old && o.screen_audio.is_some()
        })
        .await;
        assert_eq!(olivia.capture_from, from);
        let (video, sound) = (
            mo.track(&screen, MediaKind::Video).frames.len(),
            mo.track(&screen, MediaKind::Audio).frames.len(),
        );
        run_until(&mut olivia, &mut mo, |_, m| {
            m.track(&screen, MediaKind::Video).frames.len() >= video + 10
                && m.track(&screen, MediaKind::Audio).frames.len() >= sound + 10
        })
        .await;
    }
    assert_eq!(mo.tracks_of(&screen).len(), 2);
    for (kind, rate) in [(MediaKind::Video, 90_000u32), (MediaKind::Audio, 48_000)] {
        let track = mo.track(&screen, kind);
        assert!(track.times.len() >= 40, "{kind:?}: {}", track.times.len());
        // Every one later than the one before, as a receiver counts, and by
        // no more than the time a restart can have taken here.
        let steps: Vec<u32> = track
            .times
            .windows(2)
            .map(|w| w[1].wrapping_sub(w[0]))
            .collect();
        assert!(
            steps.iter().all(|step| (1..10 * rate).contains(step)),
            "{kind:?} did not go on in time: {:?}",
            track.times
        );
    }
    // All of it came in the order it was sent.
    assert!(
        arrived_in_order(
            &mo.track(&screen, MediaKind::Video).frames,
            "screen olivia "
        ) >= 40
    );
    assert_eq!(mo.closed, None);
}

/// The most a client of this library can be told to put in a datagram.
const SWOLLEN_MTU: usize = 1500;

/// A client that does not keep its packets small: while `swell` is set,
/// each frame of its voice goes out as one RTP packet that carries 1410
/// bytes, more than the server passes on.
struct Swollen {
    swell: Arc<std::sync::atomic::AtomicBool>,
}

impl Source for Swollen {
    fn voice(&mut self, n: u32) -> Vec<u8> {
        if !self.swell.load(std::sync::atomic::Ordering::Relaxed) {
            return format!("voice olivia {n}").into_bytes();
        }
        let mut frame = format!("swollen {n} ").into_bytes();
        frame.resize(1410, 0x5a);
        frame
    }

    fn picture(&mut self, _: u32, _: bool) -> Option<Vec<u8>> {
        None
    }

    fn sound(&mut self, _: u32) -> Vec<u8> {
        Vec::new()
    }

    fn video_codec(&self) -> Codec {
        Codec::Vp8
    }

    fn mtu(&self) -> Option<usize> {
        Some(SWOLLEN_MTU)
    }
}

/// A packet is passed on with a longer header than it came with, into a
/// buffer of fixed size on every listener's connection. One too large for
/// that must cost nobody their connection, least of all the listeners: it
/// is not passed on.
#[tokio::test]
async fn a_packet_too_large_is_not_passed_on_and_costs_no_listener_the_call() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let swell = Arc::new(AtomicBool::new(false));
    let source = Box::new(Swollen {
        swell: swell.clone(),
    });
    let (_server, mut olivia, mut mo, _lounge) = two_in_voice(source, marked("mo")).await;
    let o_id = olivia.id.clone();
    let m_id = mo.id.clone();
    swell.store(true, Ordering::Relaxed);
    run_both(&mut olivia, &mut mo, Duration::from_millis(1500)).await;
    assert_eq!(mo.closed, None, "the listener was put out of the call");
    assert_eq!(olivia.closed, None);
    let heard = mo.track(&o_id, MediaKind::Audio);
    assert!(
        heard
            .frames
            .iter()
            .all(|f| f.starts_with(b"voice olivia ") && f.len() < 100),
        "a packet too large was passed on"
    );
    // What she says in packets of a usual size is heard as before, and so
    // is he.
    let before = heard.frames.len();
    let before_him = olivia.track(&m_id, MediaKind::Audio).frames.len();
    swell.store(false, Ordering::Relaxed);
    run_both(&mut olivia, &mut mo, Duration::from_millis(600)).await;
    assert!(mo.track(&o_id, MediaKind::Audio).frames.len() > before + 10);
    assert!(olivia.track(&m_id, MediaKind::Audio).frames.len() > before_him + 10);
}
