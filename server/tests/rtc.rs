//! Voice and screen sharing with a client written in Rust instead of a
//! browser: real WebRTC peers (str0m, full ICE, DTLS-SRTP) on real UDP
//! sockets, against a real server. This is what a native client has to get
//! right, and what the server has to take from something that is not
//! Chrome or Firefox.
//!
//! The media is not real Opus or VP8: the server neither decodes nor looks
//! inside it, so marked bytes in the right packetization (and a VP8 frame
//! header that says whether it is a keyframe) show what arrived where.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine;
use clap::Parser;
use ed25519_dalek::{Signer, SigningKey};
use futures_util::{SinkExt, StreamExt};
use schatter_server::config::Config;
use schatter_server::{Server, auth};
use serde_json::{Value, json};
use str0m::change::{SdpAnswer, SdpOffer, SdpPendingOffer};
use str0m::format::Codec;
use str0m::media::{Direction, MediaKind, MediaTime, Mid};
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

/// What one remote m-line carried to this client.
#[derive(Default)]
struct Track {
    kind: Option<MediaKind>,
    stream_id: String,
    direction: Option<Direction>,
    frames: Vec<Arc<[u8]>>,
    keyframes: usize,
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
    began: Instant,
    /// Our microphone's m-line, and the m-lines the server set up for our
    /// screen capture.
    mic: Option<Mid>,
    screen_video: Option<Mid>,
    screen_audio: Option<Mid>,
    talking: bool,
    sharing: bool,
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
        let mut rtc = Rtc::builder()
            .clear_codecs()
            .enable_opus(true, false)
            .enable_vp8(true)
            .build(Instant::now());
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
            began: Instant::now(),
            mic: None,
            screen_video: None,
            screen_audio: None,
            talking: false,
            sharing: false,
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
        let sig = hex::encode(
            peer.key
                .sign(auth::auth_payload(&server_id, &host, server_nonce).as_bytes())
                .to_bytes(),
        );
        peer.server_id = server_id;
        peer.send(json!({
            "t": "auth", "user": peer.id, "sig": sig, "name": name, "host": host,
            "invite": invite, "claim": claim,
        }))
        .await;
        let verdict = peer.recv().await;
        (peer, verdict)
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
                        if data.data.first().is_some_and(|b| b & 1 == 0)
                            && data.params.spec().codec == Codec::Vp8
                        {
                            track.keyframes += 1;
                        }
                        track.frames.push(data.data);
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
                self.screen_video = slots["video"].as_str().map(Mid::from);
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

    /// One 20 ms frame of whatever this client is sending, each marked with
    /// who sent it, what it is and a running number.
    fn produce(&mut self) {
        if !self.rtc.is_connected() {
            return;
        }
        let n = self.sent;
        self.sent += 1;
        let now = Instant::now();
        let time: MediaTime = now.duration_since(self.began).into();
        let mark = self.id[..8].to_owned();
        if self.talking
            && let Some(mic) = self.mic
        {
            self.write(
                mic,
                Codec::Opus,
                now,
                time,
                format!("voice {mark} {n}").into_bytes(),
            );
        }
        if self.sharing
            && let Some(video) = self.screen_video
        {
            // A VP8 frame starts with a three-byte tag whose lowest bit is
            // zero for a keyframe; a keyframe then has the start code.
            let key = self.keyframe_asked || n.is_multiple_of(50);
            self.keyframe_asked = false;
            let mut frame = if key {
                vec![0x10, 0x02, 0x00, 0x9d, 0x01, 0x2a, 0x80, 0x07, 0x38, 0x04]
            } else {
                vec![0x11, 0x02, 0x00]
            };
            frame.extend(format!("screen {mark} {n} ").as_bytes());
            // Bigger than one packet, so it has to be split and put
            // together again.
            frame.resize(frame.len() + 3000, 0x5a);
            self.write(video, Codec::Vp8, now, time, frame);
            if let Some(audio) = self.screen_audio {
                let sound = format!("screen sound {mark} {n}").into_bytes();
                self.write(audio, Codec::Opus, now, time, sound);
            }
        }
    }

    fn write(&mut self, mid: Mid, codec: Codec, now: Instant, time: MediaTime, data: Vec<u8>) {
        let writer = self.rtc.writer(mid).expect("a track to write to");
        let pt = writer
            .payload_params()
            .find(|p| p.spec().codec == codec)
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
}

/// Runs both clients side by side until `done` holds or ten seconds pass.
async fn run_until(a: &mut Peer, b: &mut Peer, mut done: impl FnMut(&Peer, &Peer) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done(a, b) {
        assert!(Instant::now() < deadline, "timed out");
        assert_eq!(a.closed, None, "a's voice connection was closed");
        assert_eq!(b.closed, None, "b's voice connection was closed");
        tokio::join!(
            a.run(Duration::from_millis(100)),
            b.run(Duration::from_millis(100))
        );
    }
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

fn screen_stream(user: &str) -> String {
    let bytes = hex::decode(user).unwrap();
    format!(
        "screen-{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
    )
}

#[tokio::test]
async fn a_rust_client_talks_and_shares_its_screen() {
    let server = start().await;
    let (mut olivia, ready) = Peer::connect(&server, "Olivia", Some(&server.claim), None).await;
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
    let sig = hex::encode(
        olivia
            .key
            .sign(auth::act_payload(&olivia.server_id, &act_id, ts, &act).as_bytes())
            .to_bytes(),
    );
    olivia
        .send(json!({"t": "act", "id": act_id, "ts": ts, "act": act, "sig": sig}))
        .await;
    let invite = loop {
        let frame = olivia.recv().await;
        if frame["t"] == "invite" {
            break frame["code"].as_str().unwrap().to_owned();
        }
    };
    let (mut mo, ready) = Peer::connect(&server, "Mo", None, Some(&invite)).await;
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
        let voices = receiver.tracks_of(&sender.id);
        assert_eq!(voices.len(), 1, "one voice track per other participant");
        let voice = voices[0];
        assert_eq!(voice.kind, Some(MediaKind::Audio));
        assert_eq!(voice.direction, Some(Direction::RecvOnly));
        let prefix = format!("voice {} ", &sender.id[..8]);
        assert!(arrived_in_order(&voice.frames, &prefix) >= 20);
        // Nothing but that voice on it.
        assert!(
            voice
                .frames
                .iter()
                .all(|f| f.starts_with(prefix.as_bytes()))
        );
    }
    // Each saw the other join.
    assert!(
        std::iter::from_fn(|| mo.take("voice_state"))
            .any(|f| f["state"]["user"] == o_id && f["state"]["channel"] == lounge.as_str())
    );

    // Olivia shares her screen with its sound. The server offers two empty
    // slots; she fills them. Nobody is sent video they did not ask for.
    olivia
        .send(json!({"t": "screen_start", "audio": true}))
        .await;
    olivia.sharing = true;
    run_until(&mut olivia, &mut mo, |o, m| {
        o.screen_video.is_some()
            && o.screen_audio.is_some()
            && m.frames
                .iter()
                .any(|f| f["t"] == "voice_state" && f["state"]["screen"] == true)
    })
    .await;
    let screen = screen_stream(&o_id);
    tokio::join!(
        olivia.run(Duration::from_millis(500)),
        mo.run(Duration::from_millis(500))
    );
    assert!(
        mo.tracks_of(&screen).is_empty(),
        "screen sent to someone who did not ask to watch"
    );

    // Mo watches. The server offers him her video and its sound, and asks
    // her encoder for a keyframe so he has a picture at once.
    mo.send(json!({"t": "screen_watch", "user": o_id, "watch": true}))
        .await;
    run_until(&mut olivia, &mut mo, |o, m| {
        let tracks = m.tracks_of(&screen);
        o.keyframe_requests > 0 && tracks.len() == 2 && tracks.iter().all(|t| t.frames.len() >= 20)
    })
    .await;
    let tracks = mo.tracks_of(&screen);
    let video = tracks
        .iter()
        .find(|t| t.kind == Some(MediaKind::Video))
        .expect("a video track");
    let sound = tracks
        .iter()
        .find(|t| t.kind == Some(MediaKind::Audio))
        .expect("the screen's sound");
    let mark = &o_id[..8];
    assert!(arrived_in_order(&video.frames, &format!("screen {mark} ")) >= 20);
    // Frames of several packets come out whole.
    assert!(video.frames.iter().all(|f| f.len() > 3000));
    assert!(video.keyframes >= 1, "no keyframe arrived");
    assert!(arrived_in_order(&sound.frames, &format!("screen sound {mark} ")) >= 20);
    // His viewing is no secret.
    assert!(mo.frames.iter().any(|f| f["t"] == "voice_state"
        && f["state"]["user"] == o_id
        && f["state"]["viewers"][0] == m_id.as_str()));
    // Voice goes on beside the share.
    let before = olivia.tracks_of(&m_id)[0].frames.len();
    tokio::join!(
        olivia.run(Duration::from_millis(500)),
        mo.run(Duration::from_millis(500))
    );
    assert!(olivia.tracks_of(&m_id)[0].frames.len() > before + 10);

    // She stops. The server takes the tracks away from him and nothing more
    // of the screen arrives.
    olivia.send(json!({"t": "screen_stop"})).await;
    run_until(&mut olivia, &mut mo, |_, m| {
        m.frames.iter().any(|f| {
            f["t"] == "voice_state" && f["state"]["user"] == o_id && f["state"]["screen"] == false
        })
    })
    .await;
    tokio::join!(
        olivia.run(Duration::from_millis(500)),
        mo.run(Duration::from_millis(500))
    );
    let after: usize = mo.tracks_of(&screen).iter().map(|t| t.frames.len()).sum();
    tokio::join!(
        olivia.run(Duration::from_millis(500)),
        mo.run(Duration::from_millis(500))
    );
    let later: usize = mo.tracks_of(&screen).iter().map(|t| t.frames.len()).sum();
    assert_eq!(after, later, "screen media after the share stopped");
    assert_eq!(olivia.closed, None);
    assert_eq!(mo.closed, None);
}
