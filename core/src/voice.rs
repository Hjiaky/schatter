//! A voice connection: this client's microphone up, everyone else's voice
//! down, and screens with their sound, over WebRTC (ICE, DTLS-SRTP) to the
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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use str0m::change::{SdpAnswer, SdpOffer, SdpPendingOffer};
use str0m::crypto::CryptoProvider;
use str0m::format::{Codec, PayloadParams};
use str0m::media::{Direction, Frequency, MediaKind, MediaTime, Mid};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event as RtcEvent, IceConnectionState, Input, Output as RtcOutput, Rtc};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;

use crate::error::{Error, Result, brief};
use crate::session::Handle;
use crate::wire::{Frame, Request, ScreenSlots};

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
/// fix-07: offers taken at once, and how soon another may follow. A
/// server has one offer out at a time and makes the next when something
/// changes; one that offers faster for long ends the connection. An offer
/// costs about 0.1 µs a byte, so this holds offers to a tenth of a core.
const OFFER_BURST: u32 = 64;
const OFFER_EVERY: Duration = Duration::from_millis(250);
/// How long the connection may take to come up, as the server allows.
const CONNECT_WITHIN: Duration = Duration::from_secs(20);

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
    TrackEnded { track: TrackId },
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
    /// One frame of a screen, put together from its packets (H.264 with
    /// start codes).
    Video {
        track: TrackId,
        codec: VideoCodec,
        data: Arc<[u8]>,
        contiguous: bool,
    },
    /// The server set up the slots for this client's screen: frames can be
    /// sent. `audio`: whether there is one for the screen's sound.
    ScreenReady { audio: bool },
    /// The slots are gone: the share is over.
    ScreenEnded,
    /// A viewer needs a whole picture: make the next frame a keyframe.
    KeyframeWanted,
    /// The connection is over, and why; nothing follows.
    Closed(String),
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

/// One voice connection, without a socket.
pub struct Voice {
    rtc: Rtc,
    local: SocketAddr,
    pending: Option<SdpPendingOffer>,
    mic: Option<Mid>,
    screen: Option<Slots>,
    tracks: HashMap<Mid, TrackKind>,
    voice_samples: u64,
    sound_samples: u64,
    video_began: Option<Instant>,
    queued: VecDeque<VoiceEvent>,
    dead: Option<String>,
    /// The server's addresses, from its candidates, and the m-lines it has
    /// named; both only grow, both are bounded.
    remote: HashSet<SocketAddr>,
    lines: HashSet<String>,
    /// Offers that may be taken now, as of `offered`.
    offers: u32,
    offered: Instant,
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
            tracks: HashMap::new(),
            voice_samples: 0,
            sound_samples: 0,
            video_began: None,
            queued: VecDeque::new(),
            dead: None,
            remote: HashSet::new(),
            lines: HashSet::new(),
            offers: OFFER_BURST,
            offered: now,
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
    pub fn offer(&mut self, sdp: &str, screen: Option<&ScreenSlots>) -> Result<String> {
        self.offer_at(Instant::now(), sdp, screen)
    }

    /// The same, at `now`: offers are held to [`OFFER_BURST`] at once and
    /// one every [`OFFER_EVERY`] after.
    pub fn offer_at(
        &mut self,
        now: Instant,
        sdp: &str,
        screen: Option<&ScreenSlots>,
    ) -> Result<String> {
        self.guarded(|v| {
            if v.mic.is_none() || v.pending.is_some() {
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
            // The slots for a screen capture: the server receives on them,
            // so they are answered send only.
            let slots = screen.map(|s| Slots {
                video: Mid::from(s.video.as_str()),
                audio: s.audio.as_deref().map(Mid::from),
            });
            match (v.screen.is_some(), slots) {
                (false, Some(slots)) => {
                    v.sound_samples = 0;
                    v.video_began = None;
                    v.queued.push_back(VoiceEvent::ScreenReady {
                        audio: slots.audio.is_some(),
                    });
                }
                (true, None) => v.queued.push_back(VoiceEvent::ScreenEnded),
                _ => {}
            }
            v.screen = slots;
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
        let _ = self.guarded(|v| {
            if let Err(e) = v.rtc.handle_input(Input::Timeout(now)) {
                return Err(v.fail(&format!("the connection: {e}")));
            }
            Ok(())
        });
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
                self.queued.push_back(VoiceEvent::KeyframeWanted);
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
            v.write(mid, |p| p.spec().codec == Codec::Opus, now, time, frame)
        })
    }

    /// Sends one frame of this client's screen (H.264 with start codes).
    /// Only between [`VoiceEvent::ScreenReady`] and [`VoiceEvent::ScreenEnded`].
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
            let began = *v.video_began.get_or_insert(now);
            let time: MediaTime = now.saturating_duration_since(began).into();
            v.write(slots.video, |p| fits(p, codec), now, time, frame)
        })
    }

    /// Sends one Opus frame of the screen's sound, `samples` at 48 kHz,
    /// straight after the one before.
    pub fn send_screen_audio(&mut self, now: Instant, frame: &[u8], samples: u32) -> Result<()> {
        let next = self.sound_samples;
        self.send_screen_audio_at(now, frame, samples, next)
    }

    /// The same, for a frame that belongs at sample `at` of the screen's
    /// sound (48 kHz, counted from the start of this share): the twin of
    /// [`Voice::send_voice_at`]. A sender that pauses (a film, a song) and
    /// sends nothing meanwhile stamps the frame after the pause with the
    /// time that passed, and the other side plays it after a pause instead
    /// of stretching the sound to catch up with frames it takes for late.
    /// `at` never takes the stream back in time: earlier than the end of
    /// the frame before, it counts as straight after it.
    pub fn send_screen_audio_at(
        &mut self,
        now: Instant,
        frame: &[u8],
        samples: u32,
        at: u64,
    ) -> Result<()> {
        self.guarded(|v| {
            let mid = v
                .screen
                .and_then(|s| s.audio)
                .ok_or(Error::Invalid("no screen sound is set up"))?;
            let start = at.max(v.sound_samples);
            let time = MediaTime::new(start, Frequency::FORTY_EIGHT_KHZ);
            v.sound_samples = start.saturating_add(u64::from(samples));
            v.write(mid, |p| p.spec().codec == Codec::Opus, now, time, frame)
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
        writer
            .write(pt, now, time, frame.to_vec())
            .map_err(|e| Error::Voice(brief(&e.to_string(), 200)))
    }

    fn is_ours(&self, mid: Mid) -> bool {
        self.mic == Some(mid)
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

/// Whose track a stream id names: `{user}` for a voice, `screen-` and the
/// packed user id for a screen. Anything else is nobody's.
fn source_of(stream_id: &str) -> Option<Source> {
    if schatter_proto::is_hex(stream_id, 64) {
        return Some(Source::Voice(stream_id.to_owned()));
    }
    schatter_proto::screen_stream_user(stream_id).map(Source::Screen)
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
    Offer(String, Option<ScreenSlots>),
    Voice(Vec<u8>, u32, Option<u64>),
    ScreenVideo(VideoCodec, Vec<u8>),
    ScreenAudio(Vec<u8>, u32, Option<u64>),
    Keyframe(TrackId),
    Closed(String),
    Leave,
}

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
    handle: Handle,
    cmds: mpsc::Sender<Cmd>,
    events: mpsc::Receiver<VoiceEvent>,
    task: tokio::task::JoinHandle<()>,
    /// Set when signalling found the command queue full: the call has
    /// missed something it had to take, and the task ends it.
    overrun: Arc<AtomicBool>,
}

impl Call {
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
        handle
            .request(Request::VoiceJoin {
                channel: channel.to_owned(),
                sdp,
            })
            .await?;
        let (cmds, cmd_rx) = mpsc::channel(CALL_QUEUE);
        let (event_tx, events) = mpsc::channel(CALL_QUEUE);
        let overrun = Arc::new(AtomicBool::new(false));
        let task = tokio::spawn(run(
            voice,
            socket,
            handle.clone(),
            cmd_rx,
            event_tx,
            overrun.clone(),
        ));
        Ok(Call {
            handle: handle.clone(),
            cmds,
            events,
            task,
            overrun,
        })
    }

    /// Shows the call a frame of the session. Returns whether it was voice
    /// signalling, which the call has then dealt with.
    pub fn signal(&self, frame: &Frame) -> bool {
        let cmd = match frame {
            // Too long to be read: not copied into the queue either. The
            // call ends as it would on reading it.
            Frame::VoiceAnswer { sdp } | Frame::VoiceOffer { sdp, .. } if sdp.len() > MAX_SDP => {
                Cmd::Closed("a session description that is too long".into())
            }
            Frame::VoiceAnswer { sdp } => Cmd::Answer(sdp.clone()),
            Frame::VoiceOffer { sdp, screen } => Cmd::Offer(sdp.clone(), screen.clone()),
            Frame::VoiceClosed { reason } => Cmd::Closed(brief(reason, 100)),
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

    pub fn send_screen_video(&self, codec: VideoCodec, frame: &[u8]) {
        let _ = self.cmds.try_send(Cmd::ScreenVideo(codec, frame.to_vec()));
    }

    pub fn send_screen_audio(&self, frame: &[u8], samples: u32) {
        let _ = self
            .cmds
            .try_send(Cmd::ScreenAudio(frame.to_vec(), samples, None));
    }

    /// One Opus frame of the screen's sound that belongs at sample `at` of
    /// this share (see [`Voice::send_screen_audio_at`]): for a sender that
    /// pauses and sends nothing meanwhile.
    pub fn send_screen_audio_at(&self, frame: &[u8], samples: u32, at: u64) {
        let _ = self
            .cmds
            .try_send(Cmd::ScreenAudio(frame.to_vec(), samples, Some(at)));
    }

    pub fn request_keyframe(&self, track: TrackId) {
        let _ = self.cmds.try_send(Cmd::Keyframe(track));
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
        self.handle.request(Request::ScreenStart { audio }).await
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
) {
    let began = Instant::now();
    let mut connected = false;
    let mut told_server = false;
    let mut buf = vec![0u8; 2000];
    'life: loop {
        if overrun.load(Ordering::Acquire) {
            voice.fail("overrun");
        }
        // Everything the engine has to say, then wait for what comes first.
        let wake = loop {
            match voice.poll() {
                Output::Wait(at) => break at,
                Output::Transmit { to, data } => {
                    // Real-time media: if the socket is full, drop.
                    let _ = socket.try_send_to(&data, to);
                }
                Output::Event(event) => {
                    let last = matches!(event, VoiceEvent::Closed(_));
                    connected |= event == VoiceEvent::Connected;
                    let media =
                        matches!(event, VoiceEvent::Audio { .. } | VoiceEvent::Video { .. });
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
                Some(Cmd::Offer(sdp, screen)) => {
                    if let Ok(answer) = voice.offer_at(Instant::now(), &sdp, screen.as_ref())
                        && handle.request(Request::VoiceSdp { sdp: answer }).await.is_err()
                    {
                        voice.fail("the session is closed");
                    }
                }
                Some(Cmd::Voice(frame, samples, at)) => {
                    let _ = match at {
                        Some(at) => voice.send_voice_at(Instant::now(), &frame, samples, at),
                        None => voice.send_voice(Instant::now(), &frame, samples),
                    };
                }
                Some(Cmd::ScreenVideo(codec, frame)) => {
                    let _ = voice.send_screen_video(Instant::now(), codec, &frame);
                }
                Some(Cmd::ScreenAudio(frame, samples, at)) => {
                    let _ = match at {
                        Some(at) => voice.send_screen_audio_at(Instant::now(), &frame, samples, at),
                        None => voice.send_screen_audio(Instant::now(), &frame, samples),
                    };
                }
                Some(Cmd::Keyframe(track)) => {
                    let _ = voice.request_keyframe(track);
                }
                Some(Cmd::Closed(reason)) => {
                    // The server ended it; there is nothing to tell it.
                    told_server = true;
                    voice.fail(&reason);
                }
                Some(Cmd::Leave) | None => voice.close(),
            },
            _ = tokio::time::sleep_until(wake) => voice.tick(Instant::now()),
        }
    }
    if !told_server {
        let _ = handle.request(Request::VoiceLeave).await;
    }
}
