//! A voice connection: this client's microphone up, everyone else's voice
//! down, screens with their sound, and cameras, over WebRTC (ICE, DTLS-SRTP) to the
//! server, which forwards and never decodes.
//!
//! Two layers. [`Voice`] is the connection as a state machine without a
//! socket or a clock of its own: signalling and datagrams go in, datagrams
//! and events come out. [`Call`] runs one on a UDP socket next to a
//! [`Handle`], which is what an application uses.
//!
//! This crate carries media, it does not make it: frames go in and come
//! out encoded (Opus, VP8, H.264). Capture, playback and the codecs are
//! the application's.
//!
//! Should the engine underneath fail on something it is sent, that ends
//! this voice connection ([`VoiceEvent::Closed`]) and nothing else: join
//! again.

use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use str0m::bwe::{Bitrate, BweKind};
use str0m::change::{SdpAnswer, SdpOffer, SdpPendingOffer};
use str0m::crypto::CryptoProvider;
use str0m::format::{Codec, PayloadParams};
use str0m::media::{Direction, Frequency, MediaKind, MediaTime, Mid, Rid, Rids};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event as RtcEvent, IceConnectionState, Input, Output as RtcOutput, Rtc};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;

use crate::error::{Error, Result, brief};
use crate::identity::random_hex;
use crate::session::Handle;
use crate::wire::{CameraSlots, Frame, Layer, Request, ScreenSlots, Video};

/// The largest session description taken from a server. The server ends a
/// connection before its descriptions come near this.
const MAX_SDP: usize = 512 * 1024;
/// Tracks one connection can have, counted as the m-lines the engine holds
/// (live or not, of someone or of nobody), not only as the live tracks of
/// someone. The server starts a connection over at 128 lines.
const MAX_TRACKS: usize = 512;
/// fix-07: candidates one description may carry, and different remote
/// addresses one connection may take from all of them. The engine keeps
/// every remote candidate for the life of the connection and compares each
/// new one with all before it. An honest server has one host candidate per
/// address it listens on.
const MAX_SDP_CANDIDATES: usize = 16;
const MAX_REMOTE_CANDIDATES: usize = 64;
/// Layers one m-line may ask this client for: for each one named the engine
/// sets a stream up, whether or not anything is ever sent on it.
const MAX_SDP_LAYERS: usize = 4;
/// fix-07: offers taken at once, and how soon another may follow. A
/// server has one offer out at a time and makes the next when something
/// changes; one that offers faster for long ends the connection. An offer
/// costs about 0.1 µs a byte, so this holds offers to a tenth of a core.
const OFFER_BURST: u32 = 64;
const OFFER_EVERY: Duration = Duration::from_millis(250);
/// Answers to an earlier join that are passed over while the one to this is
/// due. There is one for each channel gone through before it answered.
const PASSED_OVER: u32 = 64;
/// How long the connection may take to come up, as the server allows.
const CONNECT_WITHIN: Duration = Duration::from_secs(20);
/// What the way to the server is taken to carry before it was measured.
/// The measuring begins here and finds the rest by sending more for a
/// moment and seeing what comes of it, which it can only do next to media
/// of some size: a share of a screen that stands still stays near this
/// until something moves (measured: 0.9 Mbit/s after ten seconds from 0.6
/// with 40 kbit/s of pictures, 5.5 with 540). So it is what a share should
/// be able to begin with, and more than a narrow line carries: there the
/// first second or two of a share are late or lost, until it is measured.
const ESTIMATE_START: u64 = 1_500_000;
/// The most an estimate is passed on as, and the most that can be asked
/// for: no server takes more of one screen.
const ESTIMATE_MOST: u64 = 100_000_000;
/// How often a new estimate is passed on at most, and how far it has to
/// lie from the last one told. What a server acknowledges decides how
/// often the engine has a new one; a server that acknowledges without end
/// gets no more events out of it than this.
const ESTIMATE_EVERY: Duration = Duration::from_millis(100);
/// How often the engine says how the connection is doing ([`Link`]).
const LINK_EVERY: Duration = Duration::from_secs(1);

/// A track the server sends: one m-line of the connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TrackId(Mid);

impl std::fmt::Display for TrackId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Whose track, and what of theirs.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Source {
    /// The voice of this user.
    Voice(String),
    /// The screen of this user: its video or its sound.
    Screen(String),
    /// The camera of this user.
    Camera(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackKind {
    Audio,
    Video,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoCodec {
    Vp8,
    /// Constrained baseline, packetization mode 1: what every browser takes.
    H264,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceEvent {
    /// Media flows from here on.
    Connected,
    /// The server now sends this track.
    Track {
        track: TrackId,
        kind: TrackKind,
        source: Source,
    },
    /// It no longer does.
    TrackEnded {
        track: TrackId,
    },
    /// One Opus frame of a voice or of a screen's sound. `contiguous` is
    /// false when something before it was lost.
    Audio {
        track: TrackId,
        data: Arc<[u8]>,
        contiguous: bool,
        /// When it was spoken, in samples at 48 kHz on the sender's clock
        /// (where its stream began is the sender's choice). A gap between
        /// two frames that is larger than the first one's length is a
        /// pause in which nothing was sent.
        time: u64,
    },
    /// One frame of a screen or a camera, put together from its packets (H.264 with
    /// start codes).
    Video {
        track: TrackId,
        codec: VideoCodec,
        data: Arc<[u8]>,
        contiguous: bool,
    },
    /// The server set up the slots for this client's screen: frames can be
    /// sent. `audio`: whether there is one for the screen's sound.
    /// `first`: of the codecs this client sends, the one the server's
    /// offer lists first on the screen's line: what a browser sends where
    /// the server does not rank codecs (no `codecs` feature).
    ScreenReady {
        audio: bool,
        first: Option<VideoCodec>,
    },
    /// The slots are gone: the share is over.
    ScreenEnded,
    /// A viewer needs a whole picture: make the next frame a keyframe.
    KeyframeWanted,
    /// The same three of this client's camera.
    CameraReady {
        first: Option<VideoCodec>,
    },
    CameraEnded,
    CameraKeyframeWanted,
    /// The same of a smaller size of either: only where this client said
    /// that it sends one ([`Call::start_screen_in`]).
    SmallKeyframeWanted {
        video: Video,
        layer: Layer,
    },
    /// What the way to the server is now thought to carry, in bits a
    /// second, all that is sent taken together. Measured from what the
    /// server says arrived and when; it is the server's word, so it can
    /// make a share worse than it had to be, and no more than that. Told
    /// when it changed, ten times a second at most; one that finds the
    /// queue full is dropped.
    Estimate(u64),
    /// How the connection did over the last second; dropped like sound
    /// when the queue is full.
    Link(Link),
    /// The connection is over, and why; nothing follows.
    Closed(String),
}

/// How the connection to the server is doing, as the engine counts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Link {
    /// The last estimate (see [`VoiceEvent::Estimate`]), once there is one.
    pub estimate: Option<u64>,
    /// There and back, in milliseconds.
    pub rtt_ms: Option<u32>,
    /// Of a thousand packets sent, how many the server says it missed.
    pub lost_out: Option<u16>,
    /// Of a thousand packets the server sent, how many did not arrive.
    pub lost_in: Option<u16>,
    /// Bytes of media sent and received since the connection began.
    pub sent: u64,
    pub received: u64,
}

/// What [`Voice::poll`] wants done.
#[derive(Debug)]
pub enum Output {
    /// Send this datagram.
    Transmit {
        to: SocketAddr,
        data: Vec<u8>,
    },
    Event(VoiceEvent),
    /// Nothing until then, unless a datagram or a signal arrives.
    Wait(Instant),
}

#[derive(Debug, Clone, Copy)]
struct Slots {
    video: Mid,
    audio: Option<Mid>,
}

/// A picture this client sends: how its frames go out in time.
#[derive(Debug)]
struct Sending {
    video: Video,
    layer: Layer,
    began: Option<Instant>,
    /// Pictures are left out until the ones that wait have gone and a
    /// whole one comes ([`SCREEN_LATE`]); and when one was last asked for.
    cut: bool,
    whole_asked: Option<Instant>,
}

impl Sending {
    fn new(video: Video, layer: Layer) -> Self {
        Self {
            video,
            layer,
            began: None,
            cut: false,
            whole_asked: None,
        }
    }

    fn keyframe_wanted(&self) -> VoiceEvent {
        whole_wanted(self.video, self.layer)
    }
}

fn sizes(video: Video) -> [Sending; 3] {
    [Layer::Low, Layer::Mid, Layer::High].map(|layer| Sending::new(video, layer))
}

/// The event that asks for a whole picture of this size of a video.
fn whole_wanted(video: Video, layer: Layer) -> VoiceEvent {
    match (video, layer) {
        (Video::Screen, Layer::High) => VoiceEvent::KeyframeWanted,
        (Video::Camera, Layer::High) => VoiceEvent::CameraKeyframeWanted,
        (video, layer) => VoiceEvent::SmallKeyframeWanted { video, layer },
    }
}

/// One voice connection, without a socket.
pub struct Voice {
    rtc: Rtc,
    local: SocketAddr,
    pending: Option<SdpPendingOffer>,
    mic: Option<Mid>,
    screen: Option<Slots>,
    /// The m-line of this client's camera.
    camera: Option<Mid>,
    tracks: HashMap<Mid, TrackKind>,
    voice_samples: u64,
    sound_samples: u64,
    sound_began: Option<Instant>,
    /// By size, the smallest first.
    screen_out: [Sending; 3],
    camera_out: [Sending; 3],
    queued: VecDeque<VoiceEvent>,
    dead: Option<String>,
    /// The server's addresses, from its candidates, and the m-lines it has
    /// named; both only grow, both are bounded.
    remote: HashSet<SocketAddr>,
    lines: HashSet<String>,
    /// Offers that may be taken now, as of `offered`.
    offers: u32,
    offered: Instant,
    /// Answers that were for another connection; see [`PASSED_OVER`].
    passed_over: u32,
    /// The time last heard of, for what the engine says without one.
    clock: Instant,
    /// The estimate as the engine last gave it, and as it was last passed
    /// on, with when.
    estimate: Option<u64>,
    estimate_told: Option<(Instant, u64)>,
}

fn crypto() -> Arc<CryptoProvider> {
    static PROVIDER: OnceLock<Arc<CryptoProvider>> = OnceLock::new();
    PROVIDER
        .get_or_init(|| Arc::new(str0m::crypto::from_feature_flags()))
        .clone()
}

impl Voice {
    /// `local`: the address of the socket this connection's datagrams will
    /// be sent from.
    pub fn new(local: SocketAddr, now: Instant) -> Result<Self> {
        Self::with_video(local, now, &[VideoCodec::Vp8, VideoCodec::H264])
    }

    /// The same, taking only these video codecs. The server never
    /// transcodes: a client names what it can show, and whoever shares a
    /// screen is told to send that.
    pub fn with_video(local: SocketAddr, now: Instant, video: &[VideoCodec]) -> Result<Self> {
        let (vp8, h264) = (
            video.contains(&VideoCodec::Vp8),
            video.contains(&VideoCodec::H264),
        );
        let made = catch_unwind(|| {
            // A client is the controlling ICE agent; the server is
            // ICE-lite. The codecs are the ones the server forwards.
            let mut rtc = Rtc::builder()
                .set_crypto_provider(crypto())
                .enable_bwe(Some(Bitrate::bps(ESTIMATE_START)))
                .set_stats_interval(Some(LINK_EVERY))
                .clear_codecs()
                .enable_opus(true, false)
                .enable_vp8(vp8)
                .enable_h264(h264)
                .build(now);
            let candidate = Candidate::host(local, "udp").map_err(|e| e.to_string())?;
            rtc.add_local_candidate(candidate);
            Ok::<_, String>(rtc)
        });
        let rtc = match made {
            Ok(Ok(rtc)) => rtc,
            Ok(Err(why)) => return Err(Error::Voice(brief(&why, 200))),
            Err(_) => return Err(Error::Voice("the engine failed to start".into())),
        };
        Ok(Self {
            rtc,
            local,
            pending: None,
            mic: None,
            screen: None,
            camera: None,
            tracks: HashMap::new(),
            voice_samples: 0,
            sound_samples: 0,
            sound_began: None,
            screen_out: sizes(Video::Screen),
            camera_out: sizes(Video::Camera),
            queued: VecDeque::new(),
            dead: None,
            remote: HashSet::new(),
            lines: HashSet::new(),
            offers: OFFER_BURST,
            offered: now,
            passed_over: 0,
            clock: now,
            estimate: None,
            estimate_told: None,
        })
    }

    /// The offer that goes into `voice_join`: one audio line, this
    /// client's microphone. Once per connection.
    pub fn join_offer(&mut self) -> Result<String> {
        self.guarded(|v| {
            if v.mic.is_some() {
                return Err(Error::Invalid("already joining"));
            }
            let mut change = v.rtc.sdp_api();
            let mic = change.add_media(MediaKind::Audio, Direction::SendOnly, None, None, None);
            let Some((offer, pending)) = change.apply() else {
                return Err(v.fail("no offer to make"));
            };
            v.mic = Some(mic);
            v.pending = Some(pending);
            Ok(offer.to_sdp_string())
        })
    }

    /// The server's `voice_answer` to the offer of [`Voice::join_offer`].
    pub fn answer(&mut self, sdp: &str) -> Result<()> {
        self.guarded(|v| {
            let Some(pending) = v.pending.take() else {
                // An answer nobody asked for changes nothing.
                return Ok(());
            };
            if sdp.len() > MAX_SDP {
                return Err(v.fail("the server's answer is too long"));
            }
            // To the join before this one, on its way when that was left.
            if v.of_another(sdp) && v.passed_over < PASSED_OVER {
                v.passed_over += 1;
                v.pending = Some(pending);
                return Ok(());
            }
            v.bounded(sdp)?;
            let answer = match SdpAnswer::from_sdp_string(sdp) {
                Ok(answer) => answer,
                Err(e) => return Err(v.fail(&format!("the server's answer: {e}"))),
            };
            if let Err(e) = v.rtc.sdp_api().accept_answer(pending, answer) {
                return Err(v.fail(&format!("the server's answer: {e}")));
            }
            Ok(())
        })
    }

    /// A `voice_offer` of the server (someone came or went, a screen was
    /// started, watched or stopped). Returns the answer for `voice_sdp`.
    pub fn offer(
        &mut self,
        sdp: &str,
        screen: Option<&ScreenSlots>,
        camera: Option<&CameraSlots>,
    ) -> Result<String> {
        self.offer_at(Instant::now(), sdp, screen, camera)
    }

    /// The same, at `now`: offers are held to [`OFFER_BURST`] at once and
    /// one every [`OFFER_EVERY`] after.
    pub fn offer_at(
        &mut self,
        now: Instant,
        sdp: &str,
        screen: Option<&ScreenSlots>,
        camera: Option<&CameraSlots>,
    ) -> Result<String> {
        self.guarded(|v| {
            if !v.answered() {
                // The server offers only on a connection it has answered.
                return Err(v.fail("an offer before the answer"));
            }
            let since = now.saturating_duration_since(v.offered);
            let earned = since.as_millis() / OFFER_EVERY.as_millis();
            if earned > 0 {
                let earned = u32::try_from(earned).unwrap_or(u32::MAX);
                v.offers = v.offers.saturating_add(earned).min(OFFER_BURST);
                v.offered = now;
            }
            if v.offers == 0 {
                return Err(v.fail("too many offers"));
            }
            v.offers -= 1;
            if sdp.len() > MAX_SDP {
                return Err(v.fail("the server's offer is too long"));
            }
            v.bounded(sdp)?;
            let offer = match SdpOffer::from_sdp_string(sdp) {
                Ok(offer) => offer,
                Err(e) => return Err(v.fail(&format!("the server's offer: {e}"))),
            };
            let answer = match v.rtc.sdp_api().accept_offer(offer) {
                Ok(answer) => answer,
                Err(e) => return Err(v.fail(&format!("the server's offer: {e}"))),
            };
            let first = screen.and_then(|s| first_video(sdp, &s.video));
            // The slots for a screen capture: the server receives on them,
            // so they are answered send only.
            let slots = screen.map(|s| Slots {
                video: Mid::from(s.video.as_str()),
                audio: s.audio.as_deref().map(Mid::from),
            });
            match (v.screen.is_some(), slots) {
                (false, Some(slots)) => {
                    v.sound_samples = 0;
                    v.screen_out = sizes(Video::Screen);
                    v.queued.push_back(VoiceEvent::ScreenReady {
                        audio: slots.audio.is_some(),
                        first,
                    });
                }
                (true, None) => v.queued.push_back(VoiceEvent::ScreenEnded),
                _ => {}
            }
            v.screen = slots;
            let slot = camera.map(|c| Mid::from(c.video.as_str()));
            match (v.camera.is_some(), slot) {
                (false, Some(_)) => {
                    v.camera_out = sizes(Video::Camera);
                    let first = camera.and_then(|c| first_video(sdp, &c.video));
                    v.queued.push_back(VoiceEvent::CameraReady { first });
                }
                (true, None) => v.queued.push_back(VoiceEvent::CameraEnded),
                _ => {}
            }
            v.camera = slot;
            Ok(answer.to_sdp_string())
        })
    }

    /// Holds a description of the server to what the engine may be made to
    /// keep: at most [`MAX_SDP_CANDIDATES`] candidates in it, at most
    /// [`MAX_REMOTE_CANDIDATES`] remote addresses and [`MAX_TRACKS`]
    /// m-lines in all that were taken. Past that, the connection is over.
    fn bounded(&mut self, sdp: &str) -> Result<()> {
        let mut candidates = 0;
        let mut lines = 0;
        for line in sdp.lines() {
            let line = line.trim_end_matches('\r');
            if let Some(candidate) = line.strip_prefix("a=candidate:") {
                candidates += 1;
                if candidates > MAX_SDP_CANDIDATES {
                    return Err(self.fail("too many candidates"));
                }
                // foundation, component, transport, priority, address, port
                let mut fields = candidate.split_ascii_whitespace().skip(4);
                if let (Some(ip), Some(port)) = (fields.next(), fields.next())
                    && let (Ok(ip), Ok(port)) = (ip.parse::<IpAddr>(), port.parse::<u16>())
                {
                    self.remote.insert(SocketAddr::new(ip, port));
                    if self.remote.len() > MAX_REMOTE_CANDIDATES {
                        return Err(self.fail("too many candidates"));
                    }
                }
            } else if let Some(layers) = line.strip_prefix("a=simulcast:") {
                // `recv l;m;h`: every word and every name in it.
                if layers.split([' ', ';', ',']).count() > MAX_SDP_LAYERS + 1 {
                    return Err(self.fail("too many layers"));
                }
            } else if line.starts_with("m=") {
                lines += 1;
            } else if let Some(mid) = line.strip_prefix("a=mid:")
                && !self.lines.contains(mid)
            {
                self.lines.insert(mid.to_owned());
            }
            if lines > MAX_TRACKS || self.lines.len() > MAX_TRACKS {
                return Err(self.fail("too many tracks"));
            }
        }
        Ok(())
    }

    /// A datagram that arrived on the socket. What is not part of this
    /// connection is dropped: anyone can send to a UDP port. A server is
    /// ICE-lite and asks nothing; a STUN request from an address it never
    /// named would make the engine keep another candidate, and is dropped.
    pub fn receive(&mut self, now: Instant, from: SocketAddr, data: &[u8]) {
        if stun_request(data) && !self.remote.contains(&from) {
            return;
        }
        self.clock = self.clock.max(now);
        let _ = self.guarded(|v| {
            let Ok(receive) = Receive::new(Protocol::Udp, from, v.local, data) else {
                return Ok(());
            };
            let input = Input::Receive(now, receive);
            if !v.rtc.accepts(&input) {
                return Ok(());
            }
            if let Err(e) = v.rtc.handle_input(input) {
                return Err(v.fail(&format!("the connection: {e}")));
            }
            Ok(())
        });
    }

    /// The time [`Output::Wait`] named has come.
    pub fn tick(&mut self, now: Instant) {
        self.clock = self.clock.max(now);
        let _ = self.guarded(|v| {
            if let Err(e) = v.rtc.handle_input(Input::Timeout(now)) {
                return Err(v.fail(&format!("the connection: {e}")));
            }
            Ok(())
        });
    }

    /// Whether `sdp` is the answer to the offer of another connection: it
    /// names its lines, and none of them by the name this one made up for
    /// its microphone ([`Voice::join_offer`]). An answer that names nothing
    /// is only broken.
    fn of_another(&self, sdp: &str) -> bool {
        self.mic.is_some_and(|mic| answers_another(sdp, &mic))
    }

    /// The server took the join: from here on it may offer more.
    fn answered(&self) -> bool {
        self.mic.is_some() && self.pending.is_none()
    }

    /// What is to be done next. Call until it says [`Output::Wait`].
    pub fn poll(&mut self) -> Output {
        loop {
            if let Some(event) = self.queued.pop_front() {
                return Output::Event(event);
            }
            if self.dead.is_some() {
                return Output::Wait(Instant::now() + Duration::from_secs(3600));
            }
            let polled = catch_unwind(AssertUnwindSafe(|| self.rtc.poll_output()));
            match polled {
                Err(_) => {
                    self.fail("the engine failed");
                }
                Ok(Err(e)) => {
                    self.fail(&format!("the connection: {e}"));
                }
                Ok(Ok(RtcOutput::Timeout(at))) => return Output::Wait(at),
                Ok(Ok(RtcOutput::Transmit(t))) => {
                    return Output::Transmit {
                        to: t.destination,
                        data: t.contents.to_vec(),
                    };
                }
                Ok(Ok(RtcOutput::Event(event))) => self.took(event),
            }
        }
    }

    /// A whole picture is asked for, of the size called `rid`; of one
    /// without a name where there is only one.
    fn whole_wanted(&mut self, video: Video, rid: Option<Rid>) {
        let named = |layer: &Layer| rid.is_some_and(|rid| *rid == *layer.name());
        let layer = if rid.is_none() {
            Some(Layer::High)
        } else {
            [Layer::Low, Layer::Mid, Layer::High]
                .into_iter()
                .find(named)
        };
        if let Some(layer) = layer {
            self.queued.push_back(whole_wanted(video, layer));
        }
    }

    fn took(&mut self, event: RtcEvent) {
        match event {
            RtcEvent::Connected => self.queued.push_back(VoiceEvent::Connected),
            RtcEvent::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                self.fail("connection_lost");
            }
            RtcEvent::MediaAdded(added) => {
                if self.is_ours(added.mid) || self.tracks.contains_key(&added.mid) {
                    return;
                }
                let Some(source) = self
                    .rtc
                    .media(added.mid)
                    .and_then(|m| source_of(m.stream_id()))
                else {
                    // A track of nobody: nothing to play it as.
                    return;
                };
                let kind = match added.kind {
                    MediaKind::Audio => TrackKind::Audio,
                    MediaKind::Video => TrackKind::Video,
                };
                if kind == TrackKind::Audio && matches!(source, Source::Camera(_)) {
                    // A camera has no sound: that is the microphone's track,
                    // with a volume of its own. This one is of nothing.
                    return;
                }
                if self.tracks.len() >= MAX_TRACKS {
                    self.fail("too many tracks");
                    return;
                }
                self.tracks.insert(added.mid, kind);
                self.queued.push_back(VoiceEvent::Track {
                    track: TrackId(added.mid),
                    kind,
                    source,
                });
            }
            RtcEvent::MediaChanged(changed) => {
                if changed.direction == Direction::Inactive
                    && self.tracks.remove(&changed.mid).is_some()
                {
                    self.queued.push_back(VoiceEvent::TrackEnded {
                        track: TrackId(changed.mid),
                    });
                }
            }
            RtcEvent::MediaData(data) => {
                let Some(kind) = self.tracks.get(&data.mid) else {
                    return;
                };
                let track = TrackId(data.mid);
                let event = match (kind, data.params.spec().codec) {
                    (TrackKind::Audio, Codec::Opus) => VoiceEvent::Audio {
                        track,
                        time: data.time.rebase(Frequency::FORTY_EIGHT_KHZ).numer(),
                        data: data.data,
                        contiguous: data.contiguous,
                    },
                    (TrackKind::Video, Codec::Vp8) => VoiceEvent::Video {
                        track,
                        codec: VideoCodec::Vp8,
                        data: data.data,
                        contiguous: data.contiguous,
                    },
                    (TrackKind::Video, Codec::H264) => VoiceEvent::Video {
                        track,
                        codec: VideoCodec::H264,
                        data: data.data,
                        contiguous: data.contiguous,
                    },
                    _ => return,
                };
                self.queued.push_back(event);
            }
            RtcEvent::KeyframeRequest(request)
                if self.screen.is_some_and(|s| s.video == request.mid) =>
            {
                self.whole_wanted(Video::Screen, request.rid);
            }
            RtcEvent::KeyframeRequest(request) if self.camera == Some(request.mid) => {
                self.whole_wanted(Video::Camera, request.rid);
            }
            RtcEvent::EgressBitrateEstimate(BweKind::Twcc { estimate, .. }) => {
                let bits = bits_of(estimate);
                self.estimate = Some(bits);
                // Passed on when it moved by a twentieth or more, and not
                // sooner than a tenth of a second after the last.
                let news = match self.estimate_told {
                    None => true,
                    Some((at, told)) => {
                        self.clock.saturating_duration_since(at) >= ESTIMATE_EVERY
                            && bits.abs_diff(told) > told / 20
                    }
                };
                if news {
                    self.estimate_told = Some((self.clock, bits));
                    self.queued.push_back(VoiceEvent::Estimate(bits));
                }
            }
            RtcEvent::PeerStats(stats) => {
                let per_mille = |fraction: Option<f32>| {
                    fraction
                        .filter(|f| f.is_finite())
                        .map(|f| (f.clamp(0.0, 1.0) * 1000.0) as u16)
                };
                self.queued.push_back(VoiceEvent::Link(Link {
                    estimate: self.estimate,
                    rtt_ms: stats
                        .rtt
                        .map(|rtt| u32::try_from(rtt.as_millis()).unwrap_or(u32::MAX)),
                    lost_out: per_mille(stats.egress_loss_fraction),
                    lost_in: per_mille(stats.ingress_loss_fraction),
                    sent: stats.bytes_tx,
                    received: stats.bytes_rx,
                }));
            }
            _ => {}
        }
    }

    /// Sends one Opus frame of the microphone that holds `samples` samples
    /// at 48 kHz (960 for 20 ms), straight after the one before. Before the
    /// connection is up, frames are dropped.
    pub fn send_voice(&mut self, now: Instant, frame: &[u8], samples: u32) -> Result<()> {
        let next = self.voice_samples;
        self.send_voice_at(now, frame, samples, next)
    }

    /// The same, for a frame captured at sample `at` of the microphone (48
    /// kHz, counted from wherever the caller started). A client that
    /// sends nothing while nobody speaks says so this way: the frame after
    /// a pause is stamped with when it was spoken, and the other side
    /// plays it after a pause of that length instead of drifting ever
    /// further behind. `at` never takes the stream back in time: earlier
    /// than the end of the frame before, it counts as straight after it.
    pub fn send_voice_at(
        &mut self,
        now: Instant,
        frame: &[u8],
        samples: u32,
        at: u64,
    ) -> Result<()> {
        self.guarded(|v| {
            let mid = v.mic.ok_or(Error::Invalid("not joined"))?;
            let start = at.max(v.voice_samples);
            let time = MediaTime::new(start, Frequency::FORTY_EIGHT_KHZ);
            v.voice_samples = start.saturating_add(u64::from(samples));
            v.write(
                mid,
                None,
                |p| p.spec().codec == Codec::Opus,
                now,
                time,
                frame,
            )
        })
    }

    /// How long the oldest packet of this client's screen that has not
    /// gone out has waited: how far behind whoever watches is, from this
    /// side alone. Whoever makes the pictures should leave some out while
    /// it is more than a few of them take; past [`SCREEN_LATE`] they are
    /// left out here.
    pub fn screen_behind(&mut self, now: Instant) -> Duration {
        self.screen.map_or(Duration::ZERO, |slots| {
            self.behind(slots.video, Layer::High, now)
        })
    }

    /// The same of this client's camera.
    pub fn camera_behind(&mut self, now: Instant) -> Duration {
        self.camera
            .map_or(Duration::ZERO, |mid| self.behind(mid, Layer::High, now))
    }

    /// What the engine calls this size on the m-line `mid`: nothing where
    /// the server asks for a picture as it is, which is then the high one.
    /// `Err` where there is no such size.
    fn rid(&self, mid: Mid, layer: Layer) -> Result<Option<Rid>> {
        let none = Error::Invalid("the server does not ask for this size");
        match self.rtc.media(mid).map(|media| media.rids_tx()) {
            Some(Rids::Specific(rids)) => {
                let rid = rids.iter().find(|rid| ***rid == *layer.name());
                rid.copied().map(Some).ok_or(none)
            }
            _ if layer == Layer::High => Ok(None),
            _ => Err(none),
        }
    }

    fn behind(&mut self, mid: Mid, layer: Layer, now: Instant) -> Duration {
        let Ok(rid) = self.rid(mid, layer) else {
            return Duration::ZERO;
        };
        let mut api = self.rtc.direct_api();
        api.stream_tx_by_mid(mid, rid)
            .and_then(|stream| stream.queue_info())
            .filter(|queue| queue.packet_count() > 0)
            .and_then(|queue| queue.first_unsent())
            .map_or(Duration::ZERO, |since| now.saturating_duration_since(since))
    }

    fn out(&mut self, video: Video, layer: Layer) -> &mut Sending {
        let [low, mid, high] = match video {
            Video::Screen => &mut self.screen_out,
            Video::Camera => &mut self.camera_out,
        };
        match layer {
            Layer::Low => low,
            Layer::Mid => mid,
            Layer::High => high,
        }
    }

    /// Whether a picture is to be left out: a screen and a camera are
    /// watched for what happens on them now, so what the way does not carry
    /// is dropped and never kept for later. What follows a picture left
    /// out builds on it, so a whole one is asked for and waited for.
    fn leaves_out(
        &mut self,
        (video, layer): (Video, Layer),
        mid: Mid,
        now: Instant,
        codec: VideoCodec,
        frame: &[u8],
    ) -> bool {
        let behind = self.behind(mid, layer, now);
        let out = self.out(video, layer);
        out.cut |= behind > SCREEN_LATE;
        if !out.cut {
            return false;
        }
        if behind > SCREEN_AGAIN {
            return true;
        }
        if is_whole(codec, frame) {
            out.cut = false;
            out.whole_asked = None;
            return false;
        }
        let asked = out.whole_asked;
        if asked.is_none_or(|at| now.saturating_duration_since(at) >= WHOLE_EVERY) {
            out.whole_asked = Some(now);
            let wanted = out.keyframe_wanted();
            self.queued.push_back(wanted);
        }
        true
    }

    fn send_video(
        &mut self,
        (video, layer): (Video, Layer),
        mid: Mid,
        now: Instant,
        codec: VideoCodec,
        frame: &[u8],
    ) -> Result<()> {
        let rid = self.rid(mid, layer)?;
        if self.leaves_out((video, layer), mid, now, codec, frame) {
            return Ok(());
        }
        // One start for all sizes: they are of one picture.
        let began = *self.out(video, Layer::High).began.get_or_insert(now);
        let time: MediaTime = now.saturating_duration_since(began).into();
        self.write(mid, rid, |p| fits(p, codec), now, time, frame)
    }

    /// Sends one frame of a size of this client's screen or camera, on a
    /// slot whose offer asked for several ([`Call::start_screen_in`]). A
    /// size the server did not ask for is an error and nothing else.
    pub fn send_layer(
        &mut self,
        now: Instant,
        video: Video,
        layer: Layer,
        codec: VideoCodec,
        frame: &[u8],
    ) -> Result<()> {
        self.guarded(|v| {
            let mid = match video {
                Video::Screen => v.screen.map(|slots| slots.video),
                Video::Camera => v.camera,
            };
            let mid = mid.ok_or(Error::Invalid("nothing is set up to send it"))?;
            v.send_video((video, layer), mid, now, codec, frame)
        })
    }

    /// Sends one frame of this client's screen (H.264 with start codes).
    /// Only between [`VoiceEvent::ScreenReady`] and [`VoiceEvent::ScreenEnded`].
    /// One that would only be seen late is left out
    /// ([`Voice::screen_behind`]).
    pub fn send_screen_video(
        &mut self,
        now: Instant,
        codec: VideoCodec,
        frame: &[u8],
    ) -> Result<()> {
        self.guarded(|v| {
            let slots = v
                .screen
                .ok_or(Error::Invalid("no screen share is set up"))?;
            v.send_video((Video::Screen, Layer::High), slots.video, now, codec, frame)
        })
    }

    /// Sends one frame of this client's camera, likewise: only between
    /// [`VoiceEvent::CameraReady`] and [`VoiceEvent::CameraEnded`].
    pub fn send_camera(&mut self, now: Instant, codec: VideoCodec, frame: &[u8]) -> Result<()> {
        self.guarded(|v| {
            let mid = v.camera.ok_or(Error::Invalid("no camera is set up"))?;
            v.send_video((Video::Camera, Layer::High), mid, now, codec, frame)
        })
    }

    /// Sends one Opus frame of the screen's sound, `samples` at 48 kHz.
    /// After a pause (nothing played, frames lost before this) it is
    /// stamped with the time it is sent at: counted on from the frame
    /// before, the sound would lag behind the pictures by every pause
    /// there was, and a browser holds the pictures back for it.
    pub fn send_screen_audio(&mut self, now: Instant, frame: &[u8], samples: u32) -> Result<()> {
        self.guarded(|v| {
            let mid = v
                .screen
                .and_then(|s| s.audio)
                .ok_or(Error::Invalid("no screen sound is set up"))?;
            let began = *v.sound_began.get_or_insert(now);
            let since = now.saturating_duration_since(began).as_millis();
            let real = u64::try_from(since).unwrap_or(u64::MAX).saturating_mul(48);
            if real > v.sound_samples.saturating_add(SOUND_PAUSE) {
                v.sound_samples = real;
            }
            let time = MediaTime::new(v.sound_samples, Frequency::FORTY_EIGHT_KHZ);
            v.sound_samples = v.sound_samples.saturating_add(u64::from(samples));
            v.write(
                mid,
                None,
                |p| p.spec().codec == Codec::Opus,
                now,
                time,
                frame,
            )
        })
    }

    /// Asks the sender of a screen for a whole picture, after loss.
    pub fn request_keyframe(&mut self, track: TrackId) -> Result<()> {
        self.guarded(|v| {
            if v.tracks.get(&track.0) != Some(&TrackKind::Video) {
                return Err(Error::Invalid("not a video track"));
            }
            let mut api = v.rtc.direct_api();
            if let Some(stream) = api.stream_rx_by_mid(track.0, None) {
                stream.request_keyframe(str0m::media::KeyframeRequestKind::Pli);
            }
            Ok(())
        })
    }

    /// Says how much this client would send if the way carried it, in bits
    /// a second: the engine then looks for that much room, by sending
    /// more for a moment, and [`VoiceEvent::Estimate`] says what it found.
    /// Without it nothing is looked for beyond what is sent anyway. It
    /// sends nothing by itself and promises nothing.
    pub fn want_bitrate(&mut self, bits: u64) -> Result<()> {
        self.guarded(|v| {
            let bits = bits.min(ESTIMATE_MOST);
            v.rtc.bwe().set_bitrate(Bitrate::ZERO, Bitrate::bps(bits));
            Ok(())
        })
    }

    /// Whether media flows.
    pub fn is_connected(&self) -> bool {
        self.dead.is_none() && self.rtc.is_connected()
    }

    /// Ends the connection from this side.
    pub fn close(&mut self) {
        if self.dead.is_none() {
            let _ = catch_unwind(AssertUnwindSafe(|| self.rtc.disconnect()));
            self.fail("left");
        }
    }

    fn write(
        &mut self,
        mid: Mid,
        rid: Option<Rid>,
        wanted: impl Fn(&PayloadParams) -> bool,
        now: Instant,
        time: MediaTime,
        frame: &[u8],
    ) -> Result<()> {
        if frame.is_empty() {
            return Err(Error::Invalid("an empty frame"));
        }
        let Some(writer) = self.rtc.writer(mid) else {
            return Err(Error::Invalid("the track is not open"));
        };
        let Some(pt) = writer.payload_params().find(|p| wanted(p)).map(|p| p.pt()) else {
            return Err(Error::Invalid("the server does not take this codec here"));
        };
        let writer = match rid {
            Some(rid) => writer.rid(rid),
            None => writer,
        };
        writer
            .write(pt, now, time, frame.to_vec())
            .map_err(|e| Error::Voice(brief(&e.to_string(), 200)))
    }

    fn is_ours(&self, mid: Mid) -> bool {
        self.mic == Some(mid)
            || self.camera == Some(mid)
            || self
                .screen
                .is_some_and(|s| s.video == mid || s.audio == Some(mid))
    }

    /// Ends the connection for good and says so once.
    fn fail(&mut self, why: &str) -> Error {
        let why = brief(why, 200);
        if self.dead.is_none() {
            self.dead = Some(why.clone());
            self.queued.push_back(VoiceEvent::Closed(why.clone()));
        }
        Error::Voice(why)
    }

    /// Runs a step on a connection that is alive, and keeps a failure of
    /// the engine to this connection.
    fn guarded<T>(&mut self, step: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if let Some(why) = &self.dead {
            return Err(Error::Voice(why.clone()));
        }
        match catch_unwind(AssertUnwindSafe(|| step(self))) {
            Ok(result) => result,
            Err(_) => Err(self.fail("the engine failed")),
        }
    }
}

/// Whether a datagram is a STUN binding request (RFC 8489: type 0x0001,
/// the magic cookie).
fn stun_request(data: &[u8]) -> bool {
    data.len() >= 20 && data[..2] == [0x00, 0x01] && data[4..8] == [0x21, 0x12, 0xa4, 0x42]
}

/// Whose track a stream id names: `{user}` for a voice, `screen-` or `cam-`
/// and the packed user id for a screen or a camera. Anything else is nobody's.
fn source_of(stream_id: &str) -> Option<Source> {
    if schatter_proto::is_hex(stream_id, 64) {
        return Some(Source::Voice(stream_id.to_owned()));
    }
    schatter_proto::screen_stream_user(stream_id)
        .map(Source::Screen)
        .or_else(|| schatter_proto::camera_stream_user(stream_id).map(Source::Camera))
}

/// An estimate of the engine as bits a second: whatever it is, a number
/// between nothing and [`ESTIMATE_MOST`].
fn bits_of(estimate: Bitrate) -> u64 {
    let bits = estimate.as_f64();
    if bits.is_finite() && bits > 0.0 {
        (bits as u64).min(ESTIMATE_MOST)
    } else {
        0
    }
}

/// Of the codecs this client sends, the one an offer lists first on the
/// m-line `mid`: a VP8, or an H.264 as [`fits`] takes it. One pass over
/// the offer, whatever it holds; what does not read is passed over.
fn first_video(sdp: &str, mid: &str) -> Option<VideoCodec> {
    /// What a payload type of the line was said to be: its name (VP8,
    /// H.264, or another), and whether its parameters are those of the
    /// H.264 this client sends.
    #[derive(Default, Clone, Copy)]
    struct Kind {
        vp8: bool,
        h264: bool,
        baseline: bool,
    }
    let mut payloads: Option<&str> = None;
    let mut ours = false;
    let mut kinds: HashMap<&str, Kind> = HashMap::new();
    for line in sdp.lines().map(|line| line.trim_end_matches('\r')) {
        if let Some(rest) = line.strip_prefix("m=") {
            if ours {
                break;
            }
            payloads = rest.splitn(4, ' ').nth(3);
            kinds.clear();
        } else if line.strip_prefix("a=mid:").map(str::trim) == Some(mid) {
            ours = true;
        } else if let Some(rest) = line.strip_prefix("a=rtpmap:") {
            let (pt, name) = rest.split_once(' ').unwrap_or((rest, ""));
            let name = name.split('/').next().unwrap_or("");
            let kind = kinds.entry(pt).or_default();
            kind.vp8 = name.eq_ignore_ascii_case("VP8");
            kind.h264 = name.eq_ignore_ascii_case("H264");
        } else if let Some(rest) = line.strip_prefix("a=fmtp:") {
            let (pt, params) = rest.split_once(' ').unwrap_or((rest, ""));
            let field = |key: &str| {
                params
                    .split(';')
                    .filter_map(|p| p.trim().split_once('='))
                    .find(|(k, _)| k.eq_ignore_ascii_case(key))
                    .map(|(_, v)| v.trim())
            };
            let baseline = field("profile-level-id")
                .and_then(|id| u32::from_str_radix(id, 16).ok())
                == Some(0x42e01f);
            let mode = field("packetization-mode") == Some("1");
            kinds.entry(pt).or_default().baseline = baseline && mode;
        }
    }
    if !ours {
        return None;
    }
    payloads?
        .split_ascii_whitespace()
        .find_map(|pt| match kinds.get(pt) {
            Some(kind) if kind.vp8 => Some(VideoCodec::Vp8),
            Some(kind) if kind.h264 && kind.baseline => Some(VideoCodec::H264),
            _ => None,
        })
}

#[cfg(test)]
mod first_video_tests {
    use super::{VideoCodec, first_video};

    const LINE: &str = "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=mid:0\r\na=rtpmap:111 opus/48000/2\r\n\
        m=video 9 UDP/TLS/RTP/SAVPF 97 96 98\r\na=mid:1\r\na=rtpmap:96 VP8/90000\r\n\
        a=rtpmap:97 rtx/90000\r\na=fmtp:97 apt=96;profile-level-id=42e01f;packetization-mode=1\r\n\
        a=rtpmap:98 H264/90000\r\na=fmtp:98 profile-level-id=42e01f;packetization-mode=1\r\n";

    #[test]
    fn the_first_codec_this_client_sends_in_the_order_of_the_line() {
        // rtx is passed over, though its parameters look like H.264's.
        assert_eq!(first_video(LINE, "1"), Some(VideoCodec::Vp8));
        let h264_first = LINE.replace("97 96 98", "98 96");
        assert_eq!(first_video(&h264_first, "1"), Some(VideoCodec::H264));
        // An H.264 of another profile is not what this client sends.
        let high = h264_first
            .replace("98 96", "98")
            .replace("42e01f", "640c1f");
        assert_eq!(first_video(&high, "1"), None);
        assert_eq!(first_video(LINE, "0"), None);
        assert_eq!(first_video(LINE, "2"), None);
        assert_eq!(first_video("", "1"), None);
        assert_eq!(first_video("m=video\na=mid:1\na=rtpmap:96", "1"), None);
    }
}

fn fits(params: &PayloadParams, codec: VideoCodec) -> bool {
    let spec = params.spec();
    match codec {
        VideoCodec::Vp8 => spec.codec == Codec::Vp8,
        VideoCodec::H264 => {
            spec.codec == Codec::H264
                && spec.format.profile_level_id == Some(0x42e01f)
                && spec.format.packetization_mode == Some(1)
        }
    }
}

// ------------------------------------------------------------------ Call

enum Cmd {
    Answer(String),
    Offer(String, Option<ScreenSlots>, Option<CameraSlots>),
    Voice(Vec<u8>, u32, Option<u64>),
    Picture(Video, Layer, VideoCodec, Vec<u8>),
    ScreenAudio(Vec<u8>, u32),
    Keyframe(TrackId),
    Want(u64),
    Closed(String),
    Leave,
}

/// How long a picture of the screen may wait to be sent: with one that has
/// waited longer, no more are taken until those have gone. And when they
/// count as gone.
const SCREEN_LATE: Duration = Duration::from_millis(500);
const SCREEN_AGAIN: Duration = Duration::from_millis(50);
/// How often a whole picture is asked for while none comes.
const WHOLE_EVERY: Duration = Duration::from_secs(1);
/// How far the screen's sound may fall behind the clock, in samples,
/// before that is a pause: more than frames come unevenly by.
const SOUND_PAUSE: u64 = 4_800;

/// Whether a frame can be shown without the ones before it.
fn is_whole(codec: VideoCodec, frame: &[u8]) -> bool {
    match codec {
        VideoCodec::Vp8 => frame.first().is_some_and(|b| b & 1 == 0),
        // A NAL unit of type 5 (IDR) after a start code.
        VideoCodec::H264 => frame
            .windows(4)
            .any(|w| matches!(w, [0, 0, 1, nal] if nal & 0x1f == 5)),
    }
}

/// How many packets go out one after another before the call looks at what
/// came in meanwhile: what the server acknowledges is what the next ones
/// are paced by.
const AT_ONCE: u32 = 16;
/// A wait too short for a timer.
const SOON: Duration = Duration::from_micros(20);

/// Events waiting to be taken, and commands waiting to be run. Media that
/// finds its queue full is dropped: late sound is worth nothing.
const CALL_QUEUE: usize = 512;
/// fix-07: how long leaving may take before the task is given up on.
const LEAVE_WITHIN: Duration = Duration::from_secs(3);

/// A voice connection that runs: a [`Voice`] on a UDP socket, signalling
/// through a session's [`Handle`].
///
/// The session's frames have to be shown to it ([`Call::signal`]); it takes
/// the ones that are voice signalling. Dropping it leaves the channel.
pub struct Call {
    mark: Mark,
    handle: Handle,
    cmds: mpsc::Sender<Cmd>,
    events: mpsc::Receiver<VoiceEvent>,
    task: tokio::task::JoinHandle<()>,
    /// Set when signalling found the command queue full: the call has
    /// missed something it had to take, and the task ends it.
    overrun: Arc<AtomicBool>,
    /// [`Call::screen_behind`] and [`Call::camera_behind`].
    behind: Behind,
}

#[derive(Clone, Default)]
struct Behind {
    screen: Arc<AtomicU32>,
    camera: Arc<AtomicU32>,
}

/// What tells a call from the ones before it on the same connection, whose
/// signalling may still be on its way.
#[derive(Debug, Clone)]
pub struct Mark {
    id: String,
    /// The line of its microphone, which an answer to its offer names.
    mic: String,
}

impl Mark {
    /// What the join was called for the server, made up for it alone. The
    /// server says it back, also of a call it still holds after the
    /// connection was lost ([`crate::wire::Ready::elsewhere`]).
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Whether what a frame calls its call fits this one. A server without
    /// the feature `call` names none.
    fn named(&self, call: Option<&str>) -> bool {
        call.is_none_or(|call| call == self.id)
    }

    /// Whether `frame`, an answer, an offer, an end or the refusal of a
    /// join, is about this call, as far as it says.
    pub fn means(&self, frame: &Frame) -> bool {
        match frame {
            Frame::VoiceAnswer { sdp, call } => {
                self.named(call.as_deref())
                    && !(sdp.len() <= MAX_SDP && answers_another(sdp, &self.mic))
            }
            Frame::VoiceOffer { call, .. }
            | Frame::VoiceClosed { call, .. }
            | Frame::Error { call, .. } => self.named(call.as_deref()),
            _ => true,
        }
    }
}

/// Whether `sdp` names its lines, and none of them `mic`.
fn answers_another(sdp: &str, mic: &str) -> bool {
    let mut mids = sdp
        .lines()
        .filter_map(|line| line.trim().strip_prefix("a=mid:"))
        .peekable();
    mids.peek().is_some() && mids.all(|mid| mid != mic)
}

impl Call {
    /// What tells this call from others.
    pub fn mark(&self) -> &Mark {
        &self.mark
    }

    /// Joins the voice channel `channel`.
    pub async fn join(handle: &Handle, channel: &str) -> Result<Call> {
        Self::join_with_video(handle, channel, &[VideoCodec::Vp8, VideoCodec::H264]).await
    }

    /// Joins, taking only these video codecs (see [`Voice::with_video`]).
    pub async fn join_with_video(
        handle: &Handle,
        channel: &str,
        video: &[VideoCodec],
    ) -> Result<Call> {
        let net = |e: std::io::Error| Error::Network(brief(&e.to_string(), 200));
        // The address this machine reaches the server from is the one to
        // offer; asking a socket for its route sends nothing.
        let peer = handle.peer_addr();
        let any: IpAddr = if peer.is_ipv4() {
            Ipv4Addr::UNSPECIFIED.into()
        } else {
            Ipv6Addr::UNSPECIFIED.into()
        };
        let socket = UdpSocket::bind((any, 0)).await.map_err(net)?;
        let probe = UdpSocket::bind((any, 0)).await.map_err(net)?;
        probe.connect(peer).await.map_err(net)?;
        let local = SocketAddr::new(
            probe.local_addr().map_err(net)?.ip(),
            socket.local_addr().map_err(net)?.port(),
        );

        let mut voice = Voice::with_video(local, Instant::now(), video)?;
        let sdp = voice.join_offer()?;
        let mark = Mark {
            id: random_hex::<16>()?,
            mic: voice.mic.map(|mic| mic.to_string()).unwrap_or_default(),
        };
        handle
            .request(Request::VoiceJoin {
                channel: channel.to_owned(),
                sdp,
                call: mark.id.clone(),
            })
            .await?;
        let (cmds, cmd_rx) = mpsc::channel(CALL_QUEUE);
        let (event_tx, events) = mpsc::channel(CALL_QUEUE);
        let overrun = Arc::new(AtomicBool::new(false));
        let behind = Behind::default();
        let task = tokio::spawn(run(
            voice,
            socket,
            handle.clone(),
            cmd_rx,
            event_tx,
            overrun.clone(),
            behind.clone(),
        ));
        Ok(Call {
            mark,
            handle: handle.clone(),
            cmds,
            events,
            task,
            overrun,
            behind,
        })
    }

    /// Shows the call a frame of the session. Returns whether it was voice
    /// signalling, which the call has then dealt with.
    pub fn signal(&self, frame: &Frame) -> bool {
        // Of a call before this one: dealt with by leaving it be.
        if let Frame::VoiceAnswer { call, .. }
        | Frame::VoiceOffer { call, .. }
        | Frame::VoiceClosed { call, .. } = frame
            && !self.mark.named(call.as_deref())
        {
            return true;
        }
        let cmd = match frame {
            // Too long to be read: not copied into the queue either. The
            // call ends as it would on reading it.
            Frame::VoiceAnswer { sdp, .. } | Frame::VoiceOffer { sdp, .. }
                if sdp.len() > MAX_SDP =>
            {
                Cmd::Closed("a session description that is too long".into())
            }
            Frame::VoiceAnswer { sdp, .. } => Cmd::Answer(sdp.clone()),
            Frame::VoiceOffer {
                sdp,
                screen,
                camera,
                ..
            } => Cmd::Offer(sdp.clone(), screen.clone(), camera.clone()),
            Frame::VoiceClosed { reason, .. } => Cmd::Closed(brief(reason, 100)),
            _ => return false,
        };
        // Signalling is rare and has to arrive: a full queue means the
        // call is stuck, and a call that misses an offer is over. The
        // queue that is full cannot say so; the flag can.
        if self.cmds.try_send(cmd).is_err() {
            self.overrun.store(true, Ordering::Release);
        }
        true
    }

    /// The next event. After [`VoiceEvent::Closed`], and only then, `None`.
    pub async fn next(&mut self) -> Option<VoiceEvent> {
        self.events.recv().await
    }

    /// One Opus frame of the microphone, `samples` at 48 kHz.
    pub fn send_voice(&self, frame: &[u8], samples: u32) {
        let _ = self
            .cmds
            .try_send(Cmd::Voice(frame.to_vec(), samples, None));
    }

    /// One Opus frame of the microphone captured at sample `at` (see
    /// [`Voice::send_voice_at`]): for a client that sends nothing in pauses.
    pub fn send_voice_at(&self, frame: &[u8], samples: u32, at: u64) {
        let _ = self
            .cmds
            .try_send(Cmd::Voice(frame.to_vec(), samples, Some(at)));
    }

    /// How far behind this client's screen is, in milliseconds, kept up to
    /// date while the call runs ([`Voice::screen_behind`]): for whoever
    /// makes the pictures, to make none that would have to wait.
    pub fn screen_behind(&self) -> Arc<AtomicU32> {
        self.behind.screen.clone()
    }

    /// The same of this client's camera.
    pub fn camera_behind(&self) -> Arc<AtomicU32> {
        self.behind.camera.clone()
    }

    /// One frame of this client's camera.
    pub fn send_camera(&self, codec: VideoCodec, frame: &[u8]) {
        self.send_layer(Video::Camera, Layer::High, codec, frame);
    }

    pub fn send_screen_video(&self, codec: VideoCodec, frame: &[u8]) {
        self.send_layer(Video::Screen, Layer::High, codec, frame);
    }

    /// One frame of a size of either ([`Voice::send_layer`]).
    pub fn send_layer(&self, video: Video, layer: Layer, codec: VideoCodec, frame: &[u8]) {
        let picture = Cmd::Picture(video, layer, codec, frame.to_vec());
        let _ = self.cmds.try_send(picture);
    }

    pub fn send_screen_audio(&self, frame: &[u8], samples: u32) {
        let _ = self
            .cmds
            .try_send(Cmd::ScreenAudio(frame.to_vec(), samples));
    }

    pub fn request_keyframe(&self, track: TrackId) {
        let _ = self.cmds.try_send(Cmd::Keyframe(track));
    }

    /// How much a share would send if the way carried it (see
    /// [`Voice::want_bitrate`]).
    pub fn want_bitrate(&self, bits: u64) {
        let _ = self.cmds.try_send(Cmd::Want(bits));
    }

    /// Tells everyone whether this client is muted or deafened. Muting is
    /// then the application's to do: send no voice.
    pub async fn set_state(&self, muted: bool, deafened: bool) -> Result<()> {
        self.handle
            .request(Request::VoiceState { muted, deafened })
            .await
    }

    /// Asks to share the screen; [`VoiceEvent::ScreenReady`] follows.
    pub async fn start_screen(&self, audio: bool) -> Result<()> {
        self.start_screen_in(audio, &[]).await
    }

    /// The same, saying in which sizes this client can send it, on a server
    /// that lists `simulcast`. Until [`Frame::LayersWanted`] says otherwise
    /// the high one is looked at.
    pub async fn start_screen_in(&self, audio: bool, layers: &[Layer]) -> Result<()> {
        self.handle
            .request(Request::ScreenStart {
                audio,
                title: None,
                layers: layers.to_vec(),
            })
            .await
    }

    /// Says what the running share shows, to everyone who sees the
    /// channel, or with an empty `title` nothing any more. For a server
    /// that lists `screen_title`; white space around it is not sent, and
    /// what no server takes is refused here
    /// ([`schatter_proto::screen_title_ok`]).
    pub async fn set_screen_title(&self, title: &str) -> Result<()> {
        let title = title.trim();
        if !title.is_empty() && !schatter_proto::screen_title_ok(title) {
            return Err(Error::Invalid("not a title for a screen share"));
        }
        self.handle
            .request(Request::ScreenTitle {
                title: title.to_owned(),
            })
            .await
    }

    pub async fn stop_screen(&self) -> Result<()> {
        self.handle.request(Request::ScreenStop).await
    }

    /// Starts or stops watching `user`'s screen. Nobody is sent video they
    /// did not ask for.
    pub async fn watch(&self, user: &str, watch: bool) -> Result<()> {
        self.handle
            .request(Request::ScreenWatch {
                user: user.to_owned(),
                watch,
            })
            .await
    }

    /// Asks to turn the camera on; [`VoiceEvent::CameraReady`] follows. For
    /// a server that lists `camera`, as all that follows here.
    pub async fn start_camera(&self) -> Result<()> {
        self.start_camera_in(&[]).await
    }

    /// The same, saying in which sizes ([`Call::start_screen_in`]).
    pub async fn start_camera_in(&self, layers: &[Layer]) -> Result<()> {
        let layers = layers.to_vec();
        self.handle.request(Request::CameraStart { layers }).await
    }

    pub async fn stop_camera(&self) -> Result<()> {
        self.handle.request(Request::CameraStop).await
    }

    /// Shows everyone in the call a still of the camera that is on: a JPEG
    /// as [`schatter_proto::still_ok`] says, one every half minute.
    pub async fn send_still(&self, jpeg: &[u8]) -> Result<()> {
        let data = crate::wire::write_still(jpeg).ok_or(Error::Invalid("not a still"))?;
        self.handle.request(Request::CameraSnap { data }).await
    }

    /// Starts or stops watching `user`'s camera live.
    pub async fn watch_camera(&self, user: &str, on: bool) -> Result<()> {
        self.handle
            .request(Request::Watch {
                user: user.to_owned(),
                kind: Video::Camera,
                on,
                layer: None,
            })
            .await
    }

    /// Watches either of `user` in the size there is use for
    /// ([`crate::layers`]), or, watching already, asks for another; for a
    /// server that lists `simulcast`.
    pub async fn watch_in(&self, user: &str, kind: Video, layer: Layer) -> Result<()> {
        self.handle
            .request(Request::Watch {
                user: user.to_owned(),
                kind,
                on: true,
                layer: Some(layer),
            })
            .await
    }

    /// Leaves the voice channel. Returns once the server has been told,
    /// so that what is asked of it next (joining another channel, say)
    /// comes after the leaving and is not undone by it; or, should the
    /// call's task not end within [`LEAVE_WITHIN`], once it is ended and
    /// the server told from here. It never waits longer than twice that.
    pub async fn leave(self) {
        let Call {
            handle,
            cmds,
            events,
            mut task,
            ..
        } = self;
        // Nobody takes the events anymore: the task must not wait for that,
        // and this must not wait for a task that waits for it.
        drop(events);
        // Leave, or, with the queue full, end when the queue does.
        let _ = cmds.try_send(Cmd::Leave);
        drop(cmds);
        if tokio::time::timeout(LEAVE_WITHIN, &mut task).await.is_err() {
            task.abort();
            let _ = tokio::time::timeout(LEAVE_WITHIN, handle.request(Request::VoiceLeave)).await;
        }
    }
}

async fn run(
    mut voice: Voice,
    socket: UdpSocket,
    handle: Handle,
    mut cmds: mpsc::Receiver<Cmd>,
    events: mpsc::Sender<VoiceEvent>,
    overrun: Arc<AtomicBool>,
    behind: Behind,
) {
    let began = Instant::now();
    let mut connected = false;
    let mut told_server = false;
    // The answer to an offer, until the session has room for it. The call
    // goes on meanwhile: a server that stops reading holds up its answer,
    // not the media. One at a time: a server that offers again before it
    // could have read the answer to the last offer is not negotiating.
    let mut answer: Option<String> = None;
    let mut buf = vec![0u8; 2000];
    'life: loop {
        if overrun.load(Ordering::Acquire) {
            voice.fail("overrun");
        }
        // Everything the engine has to say, then wait for what comes first.
        // The engine wants to be told the time after every packet it sends
        // by its pace. That is not waited for with a timer, whose shortest
        // wait is a millisecond or two: a packet each would be all that
        // ever went out, some six megabits a second, and whatever more a
        // screen made would wait here, longer and longer.
        let mut told = 0;
        let wake = loop {
            match voice.poll() {
                Output::Wait(at) if told < AT_ONCE && at <= Instant::now() + SOON => {
                    told += 1;
                    while Instant::now() < at {
                        std::hint::spin_loop();
                    }
                    voice.tick(Instant::now());
                }
                Output::Wait(at) => break at,
                Output::Transmit { to, data } => {
                    // Real-time media: if the socket is full, drop.
                    let _ = socket.try_send_to(&data, to);
                }
                Output::Event(event) => {
                    let last = matches!(event, VoiceEvent::Closed(_));
                    connected |= event == VoiceEvent::Connected;
                    // Media and measurements: the next one makes up for
                    // one that found no room.
                    let media = matches!(
                        event,
                        VoiceEvent::Audio { .. }
                            | VoiceEvent::Video { .. }
                            | VoiceEvent::Estimate(_)
                            | VoiceEvent::Link(_)
                    );
                    if media {
                        let _ = events.try_send(event);
                    } else if events.send(event).await.is_err() {
                        // Nobody listens anymore.
                        voice.close();
                    }
                    if last {
                        break 'life;
                    }
                }
            }
        };
        let now = Instant::now();
        let millis = |late: Duration| u32::try_from(late.as_millis()).unwrap_or(u32::MAX);
        behind
            .screen
            .store(millis(voice.screen_behind(now)), Ordering::Relaxed);
        behind
            .camera
            .store(millis(voice.camera_behind(now)), Ordering::Relaxed);
        // More is to go out at once: only what is there already is taken.
        let at_once = told >= AT_ONCE;
        if !connected && began.elapsed() > CONNECT_WITHIN {
            voice.fail("timeout");
            continue;
        }
        let wake = tokio::time::Instant::from_std(wake)
            .min(tokio::time::Instant::now() + Duration::from_secs(1));
        tokio::select! {
            received = socket.recv_from(&mut buf) => {
                // An error here is about one datagram (a port that is
                // closed on the other side, say), not about the socket.
                if let Ok((n, from)) = received
                    && let Some(data) = buf.get(..n)
                {
                    voice.receive(Instant::now(), from, data);
                }
            }
            cmd = cmds.recv() => match cmd {
                Some(Cmd::Answer(sdp)) => {
                    let _ = voice.answer(&sdp);
                }
                // Of the call before this one: it was on its way when that was
                // left. Of this one there is none before its answer.
                Some(Cmd::Offer(..)) if !voice.answered() => {}
                Some(Cmd::Offer(sdp, screen, camera)) => {
                    if answer.is_some() {
                        voice.fail("overrun");
                    } else if let Ok(sdp) = voice.offer_at(Instant::now(), &sdp, screen.as_ref(), camera.as_ref()) {
                        answer = Some(sdp);
                    }
                }
                Some(Cmd::Voice(frame, samples, at)) => {
                    let _ = match at {
                        Some(at) => voice.send_voice_at(Instant::now(), &frame, samples, at),
                        None => voice.send_voice(Instant::now(), &frame, samples),
                    };
                }
                Some(Cmd::Picture(video, layer, codec, frame)) => {
                    let _ = voice.send_layer(Instant::now(), video, layer, codec, &frame);
                }
                Some(Cmd::ScreenAudio(frame, samples)) => {
                    let _ = voice.send_screen_audio(Instant::now(), &frame, samples);
                }
                Some(Cmd::Keyframe(track)) => {
                    let _ = voice.request_keyframe(track);
                }
                Some(Cmd::Want(bits)) => {
                    let _ = voice.want_bitrate(bits);
                }
                Some(Cmd::Closed(reason)) => {
                    // The server ended it; there is nothing to tell it.
                    told_server = true;
                    voice.fail(&reason);
                }
                Some(Cmd::Leave) | None => voice.close(),
            },
            room = handle.reserve(), if answer.is_some() => match (room, answer.take()) {
                (Ok(room), Some(sdp)) => room.send(Request::VoiceSdp { sdp }),
                _ => {
                    voice.fail("the session is closed");
                }
            },
            _ = tokio::task::yield_now(), if at_once => voice.tick(Instant::now()),
            _ = tokio::time::sleep_until(wake) => voice.tick(Instant::now()),
        }
    }
    if !told_server {
        let _ = handle.request(Request::VoiceLeave).await;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn estimate(bits: f64) -> RtcEvent {
        RtcEvent::EgressBitrateEstimate(BweKind::Twcc {
            estimate: Bitrate::from(bits),
            can_probe: true,
        })
    }

    #[test]
    fn a_whole_picture_is_told_by_its_bytes() {
        use VideoCodec::{H264, Vp8};
        assert!(is_whole(Vp8, &[0x10, 2, 0]) && !is_whole(Vp8, &[0x11, 2, 0]));
        // Its parameters, then an IDR; a slice that builds on others.
        assert!(is_whole(
            H264,
            &[0, 0, 0, 1, 0x67, 1, 0, 0, 1, 0x68, 1, 0, 0, 1, 0x65, 9]
        ));
        assert!(!is_whole(H264, &[0, 0, 0, 1, 0x41, 0x65, 5]));
        for codec in [Vp8, H264] {
            assert!(!is_whole(codec, &[]) && !is_whole(codec, &[1]));
        }
    }

    /// A camera has no sound. A server that offers one is not heard: whoever
    /// plays tracks would play it, at a volume nobody set.
    #[test]
    fn a_camera_with_a_sound_is_a_picture_only() {
        let mut now = Instant::now();
        let here: SocketAddr = "127.0.0.1:9".parse().unwrap();
        let there: SocketAddr = "127.0.0.1:8".parse().unwrap();
        let mut voice = Voice::new(here, now).unwrap();
        let mut server = Rtc::builder().build(now);
        server.add_local_candidate(Candidate::host(there, "udp").unwrap());
        let offer = SdpOffer::from_sdp_string(&voice.join_offer().unwrap()).unwrap();
        let answer = server.sdp_api().accept_offer(offer).unwrap();
        voice.answer(&answer.to_sdp_string()).unwrap();
        let user = "ab".repeat(32);
        let (camera, screen) = (
            schatter_proto::camera_stream_id(&user),
            schatter_proto::screen_stream_id(&user),
        );
        let mut change = server.sdp_api();
        for (kind, stream) in [
            (MediaKind::Audio, &user),
            (MediaKind::Video, &camera),
            (MediaKind::Audio, &camera),
            (MediaKind::Audio, &screen),
        ] {
            change.add_media(kind, Direction::SendOnly, Some(stream.clone()), None, None);
        }
        let (offer, pending) = change.apply().unwrap();
        let answer = voice.offer(&offer.to_sdp_string(), None, None).unwrap();
        let answer = SdpAnswer::from_sdp_string(&answer).unwrap();
        server.sdp_api().accept_answer(pending, answer).unwrap();
        // The two of them, on a wire of the test's own: a track is told once
        // the connection is up.
        let mut told = Vec::new();
        for _ in 0..300 {
            now += Duration::from_millis(10);
            voice.tick(now);
            server.handle_input(Input::Timeout(now)).unwrap();
            loop {
                match voice.poll() {
                    Output::Wait(_) => break,
                    Output::Transmit { data, .. } => {
                        let data = Receive::new(Protocol::Udp, here, there, &data).unwrap();
                        server.handle_input(Input::Receive(now, data)).unwrap();
                    }
                    Output::Event(VoiceEvent::Track { kind, source, .. }) => {
                        told.push((kind, source));
                    }
                    Output::Event(VoiceEvent::Closed(why)) => panic!("{why}"),
                    Output::Event(_) => {}
                }
            }
            loop {
                match server.poll_output().unwrap() {
                    RtcOutput::Timeout(_) => break,
                    RtcOutput::Transmit(t) => voice.receive(now, there, &t.contents),
                    RtcOutput::Event(_) => {}
                }
            }
        }
        assert_eq!(
            told,
            [
                (TrackKind::Audio, Source::Voice(user.clone())),
                (TrackKind::Video, Source::Camera(user.clone())),
                (TrackKind::Audio, Source::Screen(user)),
            ]
        );
    }

    /// An estimate comes out of what a server acknowledges, as often as it
    /// likes: it is passed on a few times a second and no more, and
    /// whatever number it is arrives as one between nothing and the most.
    #[test]
    fn estimates_are_held_to_a_rate_and_a_range() {
        let start = Instant::now();
        let mut voice = Voice::new("127.0.0.1:9".parse().unwrap(), start).unwrap();
        for n in 0..100_000u32 {
            voice.took(estimate(f64::from(n % 7) * 1e6));
        }
        assert_eq!(voice.queued.len(), 1, "one, while no time passed");
        voice.queued.clear();

        // A second of them, a thousand each millisecond.
        for ms in 1..=1000u64 {
            voice.tick(start + Duration::from_millis(ms));
            for n in 0..1000u32 {
                voice.took(estimate(f64::from(n) * 1e4));
            }
        }
        let told = voice
            .queued
            .iter()
            .filter(|e| matches!(e, VoiceEvent::Estimate(_)))
            .count();
        assert!((1..=10).contains(&told), "{told}");
        voice.queued.clear();

        for (ms, odd) in [f64::NAN, f64::INFINITY, -1.0, 1e30, 0.0]
            .into_iter()
            .enumerate()
        {
            voice.tick(start + Duration::from_secs(2 + ms as u64));
            voice.took(estimate(odd));
            assert!(voice.estimate.unwrap() <= ESTIMATE_MOST, "{odd}");
        }
        assert!(voice.queued.iter().all(|e| match e {
            VoiceEvent::Estimate(bits) => *bits <= ESTIMATE_MOST,
            _ => true,
        }));
        // And asking for more than there is asks for the most.
        voice.want_bitrate(u64::MAX).unwrap();
    }
}
