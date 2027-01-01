//! Voice engine: a selective forwarding unit (SFU) on a single UDP port.
//!
//! Every participant has one WebRTC connection to the server carrying their
//! microphone upstream and one downstream track per other participant in the
//! channel. The server never decodes or mixes media: RTP packets are
//! forwarded as they arrive, so the added latency is one network hop.
//!
//! Screens and cameras ride the same connection: whoever shows one sends a
//! video track (and with a screen, optionally the capture's audio), which is
//! forwarded the same way, but only to participants who asked to watch.
//!
//! The engine is sans-IO ([`str0m`]) and owns all connections on one task.
//! It knows nothing about WebSockets or permissions; it receives [`Cmd`]s and
//! emits [`Event`]s keyed by session id.

use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use schatter_proto::{camera_stream_id, screen_stream_id};
use str0m::change::{SdpAnswer, SdpOffer, SdpPendingOffer};
use str0m::config::DtlsCert;
use str0m::format::{Codec, PayloadParams};
use str0m::media::{
    Direction, KeyframeRequestKind, MediaKind, Mid, Pt, Rid, Simulcast, SimulcastLayer,
};
use str0m::net::{Protocol, Receive};
use str0m::rtp::{ExtensionValues, RtpPacket, RtpWrite, SeqNo};
use str0m::{Candidate, Event as RtcEvent, IceConnectionState, Input, Output, Rtc};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tracing::{debug, info};

use crate::budget::TokenBucket;
use crate::layers::{
    self, Heard, LEAST_RATE, LINGER, Layer, Layers, MOVE_EVERY, Vp8Counts, WAIT_FOR_WANTED,
};
use crate::proto::Video;

pub type SessionId = u64;

#[derive(Debug)]
pub enum Cmd {
    Join {
        session: SessionId,
        /// Comes back in every [`Event`] about this connection.
        tag: u64,
        user: String,
        channel: String,
        offer: String,
    },
    /// The client's answer to an [`Event::Offer`].
    Answer {
        session: SessionId,
        sdp: String,
    },
    Leave {
        session: SessionId,
    },
    /// Deafened participants are not sent any audio. Muted ones are
    /// shown to everyone as muted, so their microphone is not passed on
    /// (their camera, their screen and its sound are).
    SetDeafened {
        session: SessionId,
        deafened: bool,
        muted: bool,
    },
    /// Muted by a moderator: nothing this participant sends is passed on.
    SetGagged {
        session: SessionId,
        gagged: bool,
    },
    /// The participant wants to publish a video; `audio` adds a slot for
    /// the sound that comes with it (a screen's: a camera has none), and
    /// `layers` says that it can be sent in several sizes, and in which.
    VideoStart {
        session: SessionId,
        video: Video,
        audio: bool,
        layers: Option<Layers>,
    },
    VideoStop {
        session: SessionId,
        video: Video,
    },
    /// Subscribe `session` to (or unsubscribe it from) a video of `origin`,
    /// in the size it has use for.
    Watch {
        session: SessionId,
        origin: SessionId,
        video: Video,
        watch: bool,
        layer: Layer,
    },
}

#[derive(Debug)]
pub enum Event {
    /// Answer to the offer in [`Cmd::Join`]. Every event carries the `tag`
    /// of the join it belongs to: a session can leave and join again, and
    /// what was said about its earlier connection is not about the new one.
    Answer {
        session: SessionId,
        tag: u64,
        sdp: String,
    },
    /// Server-initiated renegotiation. `screen` names the m-lines (video,
    /// audio) that wait for this participant's screen capture, `camera` the
    /// one that waits for their camera.
    Offer {
        session: SessionId,
        tag: u64,
        sdp: String,
        screen: Option<(String, Option<String>)>,
        camera: Option<String>,
    },
    /// A viewer of this video of `session` cannot take the codec it is sent
    /// in. `accepts` names what that viewer could take instead.
    Codecs {
        session: SessionId,
        tag: u64,
        video: Video,
        accepts: Vec<String>,
    },
    /// Which sizes of this video of `session` anyone looks at: only those
    /// need to be sent. Said of a video that has several, as it starts and
    /// when it changes.
    Wanted {
        session: SessionId,
        tag: u64,
        video: Video,
        layers: Layers,
    },
    /// `session` is now sent this size of a video of the user `of`, which
    /// comes in the sizes `layers`.
    Shown {
        session: SessionId,
        tag: u64,
        of: String,
        video: Video,
        layer: Layer,
        layers: Layers,
    },
    /// Of a hundred packets sent to `session` in the last second, how many
    /// were lost on the way. Said to who watches something, when it changes.
    Line {
        session: SessionId,
        tag: u64,
        lost: u8,
    },
    /// The connection ended without a [`Cmd::Leave`].
    Closed {
        session: SessionId,
        tag: u64,
        reason: String,
    },
}

#[derive(Clone)]
pub struct VoiceHandle {
    tx: mpsc::UnboundedSender<Cmd>,
    /// What each connection last measured; read by `link`.
    stats: Arc<Mutex<HashMap<SessionId, Link>>>,
    /// Bytes of SDP handed to the engine that it has not taken yet.
    queued: Arc<AtomicUsize>,
}

/// SDP that may wait for the engine, in bytes. Everything else a client
/// has sent it is a few bytes, and on a budget. Offers and answers are up
/// to 32 and 128 kB; when the engine falls behind (a flood of datagrams,
/// say), more of them are refused rather than kept (R04-5).
const MAX_QUEUED_SDP: usize = 16 * 1024 * 1024;

/// The SDP a command carries, in bytes.
fn sdp_bytes(cmd: &Cmd) -> usize {
    match cmd {
        Cmd::Join { offer, .. } => offer.len(),
        Cmd::Answer { sdp, .. } => sdp.len(),
        _ => 0,
    }
}

/// The newest measurement of one voice connection.
#[derive(Debug, Clone, Copy, Default)]
pub struct Link {
    pub rtt: Option<Duration>,
    /// Loss of what the client sent, and of what it was sent.
    pub loss_up: Option<f32>,
    pub loss_down: Option<f32>,
    pub bytes_up: u64,
    pub bytes_down: u64,
    /// Bytes per second over the last few seconds.
    pub rate_up: u64,
    pub rate_down: u64,
    at: Option<Instant>,
}

/// How often a connection is measured, and over how long its rates are.
/// The library says of the packets of the last second which were lost.
const STATS_EVERY: Duration = Duration::from_secs(1);
const RATES_OVER: Duration = Duration::from_millis(1900);

/// Of fewer packets than this in a second, one that is missing says nothing
/// about a line.
const TELLING: u32 = 20;

impl VoiceHandle {
    pub fn send(&self, cmd: Cmd) {
        let bytes = sdp_bytes(&cmd);
        self.queued.fetch_add(bytes, Ordering::Relaxed);
        if self.tx.send(cmd).is_err() {
            self.queued.fetch_sub(bytes, Ordering::Relaxed);
        }
    }

    /// Whether `bytes` more of SDP may wait for the engine.
    pub fn has_room(&self, bytes: usize) -> bool {
        self.queued.load(Ordering::Relaxed).saturating_add(bytes) <= MAX_QUEUED_SDP
    }

    /// The newest measurement of the voice connection of `session`.
    pub fn link(&self, session: SessionId) -> Option<Link> {
        self.stats
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&session)
            .copied()
    }
}

/// Addresses to advertise to clients as ICE host candidates. Explicitly
/// configured addresses win; otherwise every local IPv4 interface is offered.
pub fn candidate_ips(configured: &[IpAddr]) -> Vec<IpAddr> {
    if !configured.is_empty() {
        return configured.to_vec();
    }
    let mut ips: Vec<IpAddr> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .map(|i| i.ip())
        .filter(|ip| ip.is_ipv4() && !ip.is_loopback())
        .collect();
    ips.sort();
    ips.dedup();
    // Loopback last: lets a browser on the same machine connect.
    ips.push(IpAddr::V4(Ipv4Addr::LOCALHOST));
    ips
}

/// Whether `offer` is SDP the engine could read at all. Asked before a
/// join is announced: one that is not would be told to everyone as a join
/// and then a leave, and end the member's other connection (R04-6).
pub fn is_offer(offer: &str) -> bool {
    std::panic::catch_unwind(|| SdpOffer::from_sdp_string(offer).is_ok()).unwrap_or(false)
}

/// What is passed on of one video at most, in bytes per second.
#[derive(Clone, Copy, Debug)]
pub struct Rates {
    pub screen: f64,
    pub camera: f64,
}

/// Binds the UDP socket and spawns the engine task.
pub async fn start(
    port: u16,
    ips: Vec<IpAddr>,
    rates: Rates,
    events: mpsc::UnboundedSender<Event>,
) -> Result<VoiceHandle> {
    // One DTLS certificate for all connections. Generating one per join is
    // slow enough that join requests alone could stall the engine.
    let provider = str0m::crypto::from_feature_flags();
    let dtls_cert = provider
        .dtls_provider
        .generate_certificate()
        .context("generating the DTLS certificate")?;
    provider.install_process_default();

    let socket = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port))
        .with_context(|| format!("binding voice UDP port {port}"))?;
    socket.set_nonblocking(true)?;
    let port = socket.local_addr()?.port();
    let candidates: Vec<SocketAddr> = ips
        .into_iter()
        .map(|ip| SocketAddr::new(ip, port))
        .collect();
    anyhow::ensure!(!candidates.is_empty(), "no address to advertise for voice");
    info!(
        "voice listening on udp/{port}, advertising {}",
        candidates
            .iter()
            .map(|c| c.ip().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    );

    let (tx, rx) = mpsc::unbounded_channel();
    let stats = Arc::new(Mutex::new(HashMap::new()));
    let for_engine = stats.clone();
    let queued = Arc::new(AtomicUsize::new(0));
    let taken = queued.clone();

    // A thread and a clock of its own. Voice is the one thing here that
    // cannot wait: on the threads everything else shares, a slow request to
    // the database or a burst of them would be heard as stutter by everyone
    // in a call.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("starting the voice engine")?;
    std::thread::Builder::new()
        .name("voice".into())
        .spawn(move || {
            runtime.block_on(async move {
                let socket = match UdpSocket::from_std(socket) {
                    Ok(socket) => socket,
                    Err(e) => {
                        tracing::error!("voice socket: {e}");
                        return;
                    }
                };
                let engine = Engine {
                    stats: for_engine,
                    socket: Arc::new(socket),
                    candidates,
                    peers: Vec::new(),
                    events,
                    dirty: false,
                    queue: Vec::new(),
                    dtls_cert,
                    rates,
                    joins: 0,
                    looked: Instant::now(),
                };
                engine.run(rx, taken).await;
            });
        })
        .context("starting the voice engine")?;
    Ok(VoiceHandle { tx, stats, queued })
}

struct Engine {
    stats: Arc<Mutex<HashMap<SessionId, Link>>>,
    socket: Arc<UdpSocket>,
    /// Advertised addresses. The first one doubles as the nominal local
    /// address of every datagram: all candidates share the one socket.
    candidates: Vec<SocketAddr>,
    peers: Vec<Peer>,
    events: mpsc::UnboundedSender<Event>,
    /// Whether who-should-receive-what may have changed since the last
    /// negotiation pass.
    dirty: bool,
    /// Output of peers that still has to reach other peers.
    queue: Vec<Propagated>,
    dtls_cert: DtlsCert,
    /// Upstream budgets for one video of each kind.
    rates: Rates,
    /// Connections made so far; the next one's `epoch`.
    joins: u64,
    /// When it was last gone through who looks at which layer.
    looked: Instant,
}

/// How often what layers are looked at is gone through, where nothing else
/// asks for it.
const LOOK_EVERY: Duration = Duration::from_millis(500);

/// A viewer is told of the size of one picture as often as they may be moved
/// ([`MOVE_EVERY`]), and this often at once (a share that starts again right
/// after they were moved). [`TrackOut::takes_layer`] and [`VideoIn::comes`]
/// already see to that; this holds whatever they overlook. A frame that a
/// packet of media sets off is on no budget of a member's, and there are
/// thousands of packets a second.
const SHOWN_AT_ONCE: f64 = 3.0;

struct Peer {
    stats: Arc<Mutex<HashMap<SessionId, Link>>>,
    session: SessionId,
    /// Which connection of that session this is. The session is the
    /// WebSocket's and comes back when it joins voice again; whatever
    /// others hold for the earlier connection (a track, a place in its
    /// stream of sequence numbers) is told apart by this.
    epoch: u64,
    /// What the join was called by whoever asked for it; see [`Event`].
    tag: u64,
    user: String,
    channel: String,
    rtc: Rtc,
    /// Addresses it sent an authenticated STUN request from; see
    /// [`MAX_SOURCES`].
    sources: Vec<SocketAddr>,
    /// A server offer the client has not answered yet, and since when.
    pending: Option<(SdpPendingOffer, Instant)>,
    joined: Instant,
    /// Whether media ever flowed to this peer.
    connected: bool,
    /// Something this connection was given made the code that handles it
    /// panic. It is not touched again and goes at the next `reap`.
    broken: bool,
    /// M-lines the server added to this connection so far, by weight (see
    /// [`MAX_LINES`]). They are never taken out again, only stopped.
    lines: usize,
    /// The lines of slots that have ended ([`Peer::forget_ended`]).
    ended: Vec<Mid>,
    /// Streams (RTP SSRCs) this peer has sent from, and how many new ones
    /// it may still start; see [`Peer::takes_stream`].
    streams: HashSet<u32>,
    new_streams: f64,
    streams_at: Instant,
    /// Stream ids seen in datagrams from this peer's address that have not
    /// passed authentication yet, oldest first; see [`Peer::tried_stream`].
    on_trial: VecDeque<u32>,
    /// Whether the latest datagram came out of the library authenticated.
    heard: bool,
    /// The m-line carrying this peer's microphone, once negotiated.
    mid_in: Option<Mid>,
    screen: VideoIn,
    camera: VideoIn,
    /// The videos this peer asked to watch, by whose they are, and in which
    /// layer.
    watching: HashMap<(SessionId, Video), Layer>,
    outs: Vec<TrackOut>,
    /// Packets passed on to this peer since its line was last measured, how
    /// many of a hundred were lost on the way there, and what of that it was
    /// told ([`Event::Line`]).
    passed_on: u32,
    lost: u8,
    lost_told: Option<u8>,
    deafened: bool,
    muted: bool,
    gagged: bool,
    close_reason: Option<String>,
    /// Upstream budgets, indexed by [`Kind`]. Whatever a participant sends
    /// is multiplied by the number of listeners, so it is capped here.
    budgets: [Budget; 4],
    /// How its pictures fared, for the log.
    fared: Fared,
}

/// How often the log is told, at most, that this machine falls behind.
const COMPLAIN_EVERY: Duration = Duration::from_secs(60);
/// Seconds with pictures before a connection is worth a line in the log:
/// so nobody fills it by joining and leaving.
const WORTH_A_LINE: u32 = 10;
/// From what part lost a second counts as a bad one.
const BAD_LOSS: f32 = 0.02;
/// A turn of the engine that takes longer is heard and seen.
const SLOW_TURN: Duration = Duration::from_millis(50);

/// How the pictures of one connection fared, over all of it. Written to the
/// log when it ends ([`Peer::sum_up`]); every second of it is there with
/// `RUST_LOG=info,streams=debug`.
#[derive(Default)]
struct Fared {
    /// Packets of pictures in this second: from this peer, and to it.
    came: u32,
    went: u32,
    /// Seconds in which any came and went, and those that lost packets.
    up: u32,
    down: u32,
    bad_up: u32,
    bad_down: u32,
    worst_rtt: Duration,
    /// Packets of pictures over what may be passed on of them.
    over: u64,
    /// Datagrams the system did not take for sending.
    unsent: u64,
    /// Whole pictures this viewer asked for.
    asked: u32,
}

impl Fared {
    /// A second has passed, with this measured.
    fn second(&mut self, link: &Link) {
        let bad = |loss: Option<f32>| u32::from(loss.is_some_and(|l| l >= BAD_LOSS));
        if std::mem::take(&mut self.came) > 0 {
            self.up = self.up.saturating_add(1);
            self.bad_up = self.bad_up.saturating_add(bad(link.loss_up));
        }
        if std::mem::take(&mut self.went) > 0 {
            self.down = self.down.saturating_add(1);
            self.bad_down = self.bad_down.saturating_add(bad(link.loss_down));
        }
        self.worst_rtt = self.worst_rtt.max(link.rtt.unwrap_or_default());
    }
}

/// How many datagrams the system threw away because the engine had not read
/// those before them yet, since the socket was made.
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
fn overrun(socket: &UdpSocket) -> u32 {
    use std::os::fd::AsRawFd;
    // `SK_MEMINFO_DROPS` is the last of the nine numbers the kernel gives.
    let mut info = [0u32; 9];
    let mut len = std::mem::size_of_val(&info) as libc::socklen_t;
    // SAFETY: the kernel writes at most `len` bytes, the size of `info`.
    let done = unsafe {
        libc::getsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_MEMINFO,
            info.as_mut_ptr().cast(),
            &raw mut len,
        )
    };
    if done == 0 { info[8] } else { 0 }
}

#[cfg(not(target_os = "linux"))]
fn overrun(_: &UdpSocket) -> u32 {
    0
}

/// Byte budget for one upstream track (a token bucket).
struct Budget {
    /// Bytes per second.
    rate: f64,
    available: f64,
    updated: Instant,
}

/// Opus tops out at 510 kbit/s; this is that, with headroom.
const AUDIO_RATE: f64 = 80_000.0;

/// What every packet counts as besides its payload: about what its headers
/// take on the wire. Without it a flood of empty packets would cost the
/// sender's budget nothing and every listener a packet each.
const PACKET_OVERHEAD: usize = 64;

/// A client answers an offer at once. One that does not has stopped
/// following who should hear and see what, and is disconnected: its tracks
/// would stay as they were while everyone around it changes.
const ANSWER_WITHIN: Duration = Duration::from_secs(15);

/// A connection that carries nothing this long after joining never will.
/// Until it does, nothing is sent to it, and so nothing is kept for it.
const CONNECT_WITHIN: Duration = Duration::from_secs(20);

/// The start of an id, as the log names people.
fn short(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

/// M-lines the server adds to one connection before it asks the client to
/// start over, counted by weight: an audio line is 1, a video line 4, which
/// is how their sizes compare in a browser's answer (about 0.7 kB and
/// 2.5 kB). Every line stays in every offer and answer from then on, so
/// without an end the answers would outgrow what the server accepts
/// (`ws.rs`, 128 kB: this many audio lines are about 90 kB).
const MAX_LINES: usize = 128;

/// New streams a peer may start at once, per second after that, and in
/// all. A microphone is one, a screen share three, a camera two, one in
/// layers up to six, and a share may be started every ten seconds.
const NEW_STREAMS_AT_ONCE: f64 = 32.0;
const NEW_STREAMS_PER_SECOND: f64 = 0.5;
const MAX_STREAMS: usize = 2048;

/// Stream ids kept while they have not proven genuine. Anyone who can
/// forge a participant's address can send under new ids; what the library
/// keeps for those is let go of, oldest first, past this many.
const ON_TRIAL: usize = 16;

/// Bytes of media one RTP packet may carry and still be passed on. A sender
/// keeps a packet within what a path carries, about 1200 bytes; nothing
/// honest comes near this. A larger one is not passed on: every receiver's
/// connection writes it into a buffer of fixed size behind a header that is
/// longer on the way out than it was on the way in, and one that did not fit
/// there would end the receivers' connections, not the sender's.
const MAX_RTP_PAYLOAD: usize = 1400;

/// Streams (SSRCs) and candidates one description of a client may name.
/// Chrome names a stream only where it sends: one for a microphone, three
/// for a screen with sound. Firefox names one in every section, also where
/// it only receives, and a connection has up to [`MAX_LINES`] sections; so
/// the bound is two for each of them and a few more, not the handful one
/// browser would need. A candidate is an address the client has, and a
/// computer with many networks has many. Every stream named is kept and
/// looked at on each step of the connection, without having sent a packet
/// and so without counting against [`MAX_STREAMS`]; an answer of the size
/// the server accepts could name thousands.
const MAX_SDP_STREAMS: usize = 2 * MAX_LINES + 16;
const MAX_SDP_CANDIDATES: usize = 256;

/// Layers one description may name in all its sections. For each that a
/// section asks to be sent the library sets a stream up, with nothing sent
/// yet. A video line weighs 4 of [`MAX_LINES`] and has three at most.
const MAX_SDP_LAYERS: usize = MAX_LINES;

/// Addresses one connection may send from. The library keeps every address
/// an authenticated STUN request came from for as long as the connection
/// lasts, and goes through them at each step: a member who sends their
/// client's request from one port after the other would slow voice for
/// everyone. A client has one, and another each time its network changes.
const MAX_SOURCES: usize = 32;

/// Whether a client's description names no more streams, candidates and
/// layers than a client has ([`MAX_SDP_STREAMS`], [`MAX_SDP_CANDIDATES`],
/// [`MAX_SDP_LAYERS`]). Counted
/// on the text, before it is parsed: each spelling counts as its own, so
/// what the parser would take as one can only count as more here.
fn modest(sdp: &str) -> bool {
    let mut streams = std::collections::HashSet::new();
    let mut candidates = std::collections::HashSet::new();
    let mut layers = 0;
    for line in sdp.split(['\r', '\n']) {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("a=ssrc:") {
            streams.insert(rest.split_whitespace().next().unwrap_or(""));
        } else if let Some(rest) = line.strip_prefix("a=ssrc-group:") {
            streams.extend(rest.split_whitespace().skip(1));
        } else if line.starts_with("a=candidate:") {
            candidates.insert(line);
        } else if let Some(rest) = line.strip_prefix("a=simulcast:") {
            // `send l;m;h recv l,m`: every word and every name in it.
            layers += rest.split([' ', ';', ',']).count().saturating_sub(1);
        }
        if streams.len() > MAX_SDP_STREAMS
            || candidates.len() > MAX_SDP_CANDIDATES
            || layers > MAX_SDP_LAYERS
        {
            return false;
        }
    }
    true
}

/// Runs a step on one connection. Whatever a participant sends is parsed
/// by a great deal of code, here and in the libraries, and with overflow
/// checks on, a number that runs over is a panic. Should one be reached,
/// it costs the connection it was reached on and no other: before, it
/// cost everyone their voice, which made any such bug a switch for one
/// member to turn voice off with.
fn contain<T>(peer: &mut Peer, step: impl FnOnce(&mut Peer) -> T) -> Option<T> {
    if peer.broken {
        return None;
    }
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| step(peer))) {
        Ok(value) => Some(value),
        Err(_) => {
            peer.broken = true;
            tracing::error!(
                "voice session {} hit an internal error and is disconnected",
                peer.session
            );
            None
        }
    }
}

/// How many lines short of [`MAX_LINES`] a connection starts over, from
/// 0 to 23. Sessions are numbered in order, so people who joined together
/// have neighbouring numbers: the number is mixed (SplitMix64's finalizer)
/// so that neighbours do not get neighbouring thresholds, a join apart.
fn stagger(session: SessionId) -> usize {
    let mut z = session.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    (z % 24) as usize
}

fn weight(kind: MediaKind) -> usize {
    match kind {
        MediaKind::Video => 4,
        MediaKind::Audio => 1,
    }
}

/// STUN messages start with two zero bits, and their first byte is 0 or 1.
fn is_stun(data: &[u8]) -> bool {
    data.first().is_some_and(|b| *b < 4)
}

/// The stream id (SSRC) of a datagram if it is RTP: version 2, and not one
/// of the payload types RTCP uses on the same port. STUN and DTLS start
/// with other bytes.
fn rtp_ssrc(data: &[u8]) -> Option<u32> {
    let rtp = data.len() >= 12 && data[0] & 0xC0 == 0x80 && !(64..96).contains(&(data[1] & 0x7F));
    rtp.then(|| u32::from_be_bytes([data[8], data[9], data[10], data[11]]))
}

impl Budget {
    fn new(rate: f64, now: Instant) -> Self {
        Self {
            rate,
            available: rate,
            updated: now,
        }
    }

    /// Whether a packet of `bytes` still fits. Bursts of up to one second's
    /// worth are fine (video keyframes are bursty).
    fn allow(&mut self, bytes: usize, now: Instant) -> bool {
        let elapsed = now.duration_since(self.updated).as_secs_f64();
        self.available = (self.available + elapsed * self.rate).min(self.rate);
        self.updated = now;
        let bytes = bytes as f64;
        if self.available >= bytes {
            self.available -= bytes;
            true
        } else {
            false
        }
    }
}

/// What a track carries.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Voice,
    ScreenVideo,
    ScreenAudio,
    Camera,
}

impl Kind {
    fn index(self) -> usize {
        match self {
            Kind::Voice => 0,
            Kind::ScreenVideo => 1,
            Kind::ScreenAudio => 2,
            Kind::Camera => 3,
        }
    }

    /// Which video it belongs to: what one has to watch to be sent it. A
    /// voice belongs to none.
    fn of(self) -> Option<Video> {
        match self {
            Kind::Voice => None,
            Kind::ScreenVideo | Kind::ScreenAudio => Some(Video::Screen),
            Kind::Camera => Some(Video::Camera),
        }
    }

    fn is_picture(self) -> bool {
        self.media() == MediaKind::Video
    }

    fn media(self) -> MediaKind {
        match self {
            Kind::ScreenVideo | Kind::Camera => MediaKind::Video,
            Kind::Voice | Kind::ScreenAudio => MediaKind::Audio,
        }
    }

    /// Ticks per second of the timestamps on such a track: what RTP gives
    /// video (VP8 and H.264 alike) and Opus, the only codecs enabled.
    fn clock_rate(self) -> u32 {
        match self {
            Kind::ScreenVideo | Kind::Camera => 90_000,
            Kind::Voice | Kind::ScreenAudio => 48_000,
        }
    }
}

/// A video a peer publishes: their screen, or their camera.
struct VideoIn {
    video: Video,
    /// What the participant asked for.
    want: bool,
    audio: bool,
    /// Tear down the current slots and offer fresh ones (a new capture).
    restart: bool,
    /// A share that starts again (another codec, say) while it runs: its
    /// viewers keep their tracks and take the new capture on them. New
    /// tracks would cost each viewer lines (see [`MAX_LINES`]) at every
    /// restart, until their connections had to start over.
    carried: bool,
    state: InState,
    last_keyframe_request: Option<Instant>,
    /// The layers this video comes in, as its owner said; `None` for one
    /// that is as it is.
    layers: Option<Layers>,
    /// Whether what comes on its slots comes under the names of the layers,
    /// or as one that has none (a client may answer an offer of several
    /// without them); `None` before its first packet, which says so for the
    /// whole of the capture ([`VideoIn::comes`]).
    named: Option<bool>,
    /// When each layer last arrived, was last looked at, was last asked for
    /// a whole picture, and what it may take.
    heard: Heard,
    wanted: [Option<Instant>; 3],
    asked: [Option<Instant>; 3],
    lanes: [Budget; 3],
    /// What its owner was last told that is looked at; nothing before.
    told: Layers,
    /// The viewer who asked for a keyframe last, passed on or not, and when.
    last_ask: Option<(SessionId, Instant)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum InState {
    Off,
    /// Slots (video, audio) offered, waiting for the client's answer.
    Negotiating(Mid, Option<Mid>),
    Open(Mid, Option<Mid>),
    Stopping,
}

impl VideoIn {
    /// `rate`: what is passed on of all of it.
    fn new(video: Video, rate: f64, now: Instant) -> Self {
        let lane = |layer: Layer| Budget::new((rate * layer.share()).max(LEAST_RATE), now);
        Self {
            video,
            want: false,
            audio: false,
            restart: false,
            carried: false,
            state: InState::Off,
            last_keyframe_request: None,
            layers: None,
            named: None,
            heard: Heard::default(),
            wanted: [None; 3],
            asked: [None; 3],
            lanes: Layer::ALL.map(lane),
            told: Layers::default(),
            last_ask: None,
        }
    }

    /// A new capture comes in `layers`: nothing that was heard of the last
    /// one holds for it, and its owner is told anew what is looked at. (What
    /// they were told of the last one may still be on its way.)
    fn begin(&mut self, layers: Option<Layers>) {
        self.layers = layers.filter(|l| *l != Layers::HIGH);
        self.named = None;
        self.heard = Heard::default();
        self.wanted = [None; 3];
        self.asked = [None; 3];
        self.told = Layers::default();
    }

    /// Whether a packet that comes under a name (`named`), or under none,
    /// is of this capture. The library takes both on one line where the
    /// answer named no layers, and a video that is one thing and the other
    /// in turn would move everyone who watches it with every packet.
    fn comes(&mut self, named: bool) -> bool {
        *self.named.get_or_insert(named) == named
    }

    /// Whether it is to have slots and has none yet.
    fn opens(&self) -> bool {
        self.want && self.state == InState::Off
    }

    /// Whether its slots are to be taken away.
    fn closes(&self) -> bool {
        (!self.want || self.restart) && matches!(self.state, InState::Open(..))
    }

    /// What the slots it asks for count as (see [`MAX_LINES`]).
    fn lines(&self) -> usize {
        weight(MediaKind::Video)
            + if self.audio {
                weight(MediaKind::Audio)
            } else {
                0
            }
    }

    /// `Some(has_audio)` while it is there to be watched.
    fn published(&self) -> Option<bool> {
        match self.state {
            // Starting again: still shared, as far as viewers go.
            _ if self.want && self.carried => Some(self.audio),
            InState::Open(_, audio) => Some(audio.is_some()),
            _ => None,
        }
    }

    /// The m-lines waiting for the capture, for the client.
    fn slots(&self) -> Option<(String, Option<String>)> {
        match self.state {
            InState::Negotiating(video, audio) | InState::Open(video, audio) => {
                Some((video.to_string(), audio.map(|a| a.to_string())))
            }
            _ => None,
        }
    }
}

/// A downstream track: media of `origin` forwarded to the owning peer.
struct TrackOut {
    origin: SessionId,
    /// Whose it is, for the log.
    user: String,
    /// The connection of `origin` this track was made for.
    epoch: u64,
    kind: Kind,
    /// Tells the receiving client what the track is: `{user}` for a voice,
    /// [`screen_stream_id`] for both tracks of a screen,
    /// [`camera_stream_id`] for a camera.
    stream_id: String,
    state: OutState,
    /// What it was made for has ended: it goes, and one that starts later
    /// gets a track of its own.
    over: bool,
    /// Payload type translation (incoming → this connection), cached.
    pt: Option<(Pt, Pt)>,
    /// Sequence number of the first forwarded packet, to rebase onto a stream
    /// that starts near zero for this receiver.
    seq_base: Option<u64>,
    /// The highest number of the sender that was forwarded.
    seq_last: Option<u64>,
    /// Where forwarding went on after the last pause: what is older and
    /// comes late would go out under numbers already used.
    seq_floor: u64,
    /// How this viewer's own keyframe requests are rationed (video).
    asks: Asks,
    /// Of a video in several layers, the one this viewer is sent; `None`
    /// before the first whole picture of one.
    layer: Option<Layer>,
    /// The video came in several when something last went out on this track:
    /// its viewer was told of sizes.
    sized: bool,
    /// What its viewer is still to be told of that ([`Event::Shown`]), and
    /// how often they are told anything.
    news: Option<(Layer, Layers)>,
    says: TokenBucket,
    /// When it was last moved to another, or since when it waits for the
    /// first.
    moved: Option<Instant>,
    /// Whole pictures asked for to move it, rationed like its own requests:
    /// everyone else who watches that layer pays for them.
    moves: Asks,
    counts: Vp8Counts,
    /// The sharer was told that this viewer cannot take its codec.
    told: bool,
    /// Added to every number this track sends, and the highest it sent:
    /// when a new capture comes on the same track, its numbers go on from
    /// where the last one's ended.
    carry: u64,
    sent_last: Option<u64>,
    /// Added to every timestamp this track sends, and the newest it sent
    /// with the moment it went out: a new capture counts its time from a
    /// start of its own, and on the same track it goes on from where the
    /// last one's ended ([`TrackOut::stamp`]).
    shift: u32,
    stamp_last: Option<(u32, Instant)>,
    /// A new capture comes on this track; its first packet is where its
    /// time starts.
    resumed: bool,
}

impl TrackOut {
    /// The number a packet of the sender goes out under: gaps are kept (so
    /// the receiver notices loss), but the stream starts near zero.
    fn number(&mut self, seq_in: u64) -> Option<u64> {
        let mut base = *self.seq_base.get_or_insert(seq_in);
        // A pause in forwarding (the receiver was deafened or not connected)
        // or a sender that skips ahead is not loss to make up for. A receiver
        // counts in 16 bits: past a jump of 65536 it decrypts nothing of the
        // stream again. So after a long gap the count goes on where it was.
        if let Some(last) = self.seq_last
            && let Some(jump) = seq_in.checked_sub(last)
            && jump > Self::LONGEST_GAP
        {
            base = base.saturating_add(jump - 1);
            self.seq_base = Some(base);
            self.seq_floor = seq_in;
        }
        if seq_in < self.seq_floor {
            return None;
        }
        // Older than the first packet we forwarded, or than the pause.
        let offset = seq_in.checked_sub(base)?;
        self.seq_last = Some(self.seq_last.map_or(seq_in, |last| last.max(seq_in)));
        // The number is the sender's to choose, all 64 bits of it.
        let number = offset.checked_add(1)?.checked_add(self.carry)?;
        self.sent_last = Some(self.sent_last.map_or(number, |last| last.max(number)));
        Some(number)
    }

    /// The timestamp a packet of the sender goes out under: the sender's,
    /// moved by what this track adds to it. That is nothing until a new
    /// capture comes on the track ([`TrackOut::carry_on`]). A capture counts
    /// its time from a start picked at random, so the new one's is as often
    /// behind the last one's as ahead of it, and a receiver takes one track
    /// for one run of time: Chrome throws a picture in another codec away
    /// as left over from before the change unless it is stamped later than
    /// the last one it put together, and goes on doing so until the new
    /// count has caught up, which takes hours. So the first packet of a new
    /// capture goes out as long after the last one sent as it came after
    /// it, and what follows keeps its distance to that. `rate` is the
    /// clock of the timestamps, in ticks per second.
    fn stamp(&mut self, time: u32, rate: u32, now: Instant) -> u32 {
        if std::mem::take(&mut self.resumed)
            && let Some((last, at)) = self.stamp_last
        {
            let passed = now.saturating_duration_since(at).as_secs_f64() * f64::from(rate);
            // Later by one tick at least, and never by so much that a
            // receiver, counting in 32 bits, would take it for earlier.
            let step = passed.clamp(1.0, Self::LONGEST_STEP) as u32;
            self.shift = last.wrapping_add(step).wrapping_sub(time);
        }
        // The timestamp is the sender's to choose, all 32 bits of it.
        let time = time.wrapping_add(self.shift);
        // The newest as a receiver counts: packets may come out of order.
        if self
            .stamp_last
            .is_none_or(|(last, _)| time.wrapping_sub(last) < 1 << 31)
        {
            self.stamp_last = Some((time, now));
        }
        time
    }

    /// A new capture of the same share comes on this track: its packets
    /// start a count of their own, and go out after what was sent, in
    /// numbers and in time, in the codec they come in.
    fn carry_on(&mut self) {
        self.carry = self.sent_last.unwrap_or(self.carry);
        self.seq_base = None;
        self.seq_last = None;
        self.seq_floor = 0;
        self.layer = None;
        // Which size of the last one they are sent is not so any more. That
        // it comes in one still is, and is said no second time.
        if self.sized {
            self.news = None;
        }
        self.moved = None;
        self.pt = None;
        self.told = false;
        self.resumed = true;
    }

    /// The longest gap passed on as one, in packets: well under the 32768 a
    /// receiver can tell from going backwards.
    const LONGEST_GAP: u64 = 10_000;

    /// The furthest a new capture is put after the last one, in ticks: a
    /// quarter of what a timestamp counts, half of what a receiver can tell
    /// from going backwards.
    const LONGEST_STEP: f64 = (1u32 << 30) as f64;
}

/// Rations the keyframe requests of one viewer. A keyframe costs every
/// viewer of that screen some sharpness, so a viewer whose connection keeps
/// losing the picture must not be able to order one after the other: each
/// request that follows soon after the last one doubles the wait.
#[derive(Default)]
struct Asks {
    /// The last request that was passed on, and how long the viewer had to
    /// wait after it.
    last: Option<(Instant, Duration)>,
}

impl Asks {
    const FIRST_WAIT: Duration = Duration::from_secs(2);
    const LONGEST_WAIT: Duration = Duration::from_secs(30);
    /// After this long without a request the viewer starts afresh.
    const FORGET: Duration = Duration::from_secs(60);
    /// Two viewers asking within this long lost the same picture.
    const SAME_LOSS: Duration = Duration::from_secs(2);

    /// The longest wait between whole pictures asked for because a viewer is
    /// moved to another layer. Shorter: a window made large and small again
    /// is no sign of a line that cannot carry what it asks for.
    const LONGEST_MOVE: Duration = Duration::from_secs(8);

    /// Whether a request made at `now` is passed on to the sharer.
    fn allow(&mut self, now: Instant) -> bool {
        self.allow_within(now, Self::LONGEST_WAIT)
    }

    fn allow_within(&mut self, now: Instant, longest: Duration) -> bool {
        let wait = match self.last {
            None => Self::FIRST_WAIT,
            Some((at, wait)) => {
                let since = now.saturating_duration_since(at);
                if since < wait {
                    return false;
                }
                if since >= Self::FORGET {
                    Self::FIRST_WAIT
                } else {
                    (wait * 2).min(longest)
                }
            }
        };
        self.last = Some((now, wait));
        true
    }
}

/// Whether a keyframe request goes to the sharer although its viewer's
/// ration refused it. The ration is there so that one viewer's bad
/// connection does not cost the others. It does not apply where nobody else
/// pays (`alone`), nor where another viewer lost the picture at the same
/// time (`other` is when one asked last): then the loss is on the sharer's
/// side, and every viewer would sit on a frozen picture for as long as
/// their own wait lasts. Such requests are passed on once per
/// [`Asks::FIRST_WAIT`] (`sent` is the last one that went out).
fn refused_anyway(
    alone: bool,
    other: Option<Instant>,
    sent: Option<Instant>,
    now: Instant,
) -> bool {
    let within = |t: Option<Instant>, d| t.is_some_and(|t| now.saturating_duration_since(t) < d);
    (alone || within(other, Asks::SAME_LOSS)) && !within(sent, Asks::FIRST_WAIT)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum OutState {
    ToOpen,
    Negotiating(Mid),
    Open(Mid),
    ToStop(Mid),
    NegotiatingStop(Mid),
}

/// What other peers need to know about a peer to decide their subscriptions.
struct Published {
    session: SessionId,
    epoch: u64,
    user: String,
    channel: String,
    voice: bool,
    /// `Some(has_audio)` while a screen is being published.
    screen: Option<bool>,
    camera: bool,
}

/// Something a peer produced that concerns other peers.
enum Propagated {
    Rtp {
        session: SessionId,
        kind: Kind,
        /// Which layer of a video that comes in several.
        layer: Option<Layer>,
        /// Codec parameters of the packet on the sender's connection (video).
        params: Option<PayloadParams>,
        packet: Box<RtpPacket>,
    },
    /// `viewer` asks `origin` for a keyframe of this video; `rationed` when
    /// the viewer asked again too soon ([`Asks`]).
    Keyframe {
        origin: SessionId,
        video: Video,
        /// Where it comes in several: the one they are sent, or wait for.
        layer: Layer,
        viewer: SessionId,
        rationed: bool,
    },
}

const MAX_BATCH: usize = 64;

impl Engine {
    async fn run(mut self, mut rx: mpsc::UnboundedReceiver<Cmd>, queued: Arc<AtomicUsize>) {
        let socket = self.socket.clone();
        let mut buf = vec![0u8; 2000];
        let (mut complained, mut overran, mut slowest) = (Instant::now(), 0, Duration::ZERO);
        let mut woke = Instant::now();
        loop {
            let deadline = self
                .guarded(|engine| engine.settle())
                .unwrap_or_else(Instant::now);
            slowest = slowest.max(woke.elapsed());
            if complained.elapsed() >= COMPLAIN_EVERY {
                let now = overrun(&socket);
                let lost = now.wrapping_sub(std::mem::replace(&mut overran, now));
                let slow = std::mem::take(&mut slowest);
                if lost > 0 || slow >= SLOW_TURN {
                    tracing::warn!(
                        target: "streams",
                        "voice falls behind: in the last minute the system dropped {lost} \
                         datagrams that waited to be read, and the longest turn took {} ms",
                        slow.as_millis(),
                    );
                }
                complained = Instant::now();
            }
            let sleep = tokio::time::sleep_until(deadline.into());
            tokio::select! {
                cmd = rx.recv() => match cmd {
                    Some(cmd) => {
                        woke = Instant::now();
                        queued.fetch_sub(sdp_bytes(&cmd), Ordering::Relaxed);
                        self.guarded(|engine| engine.handle_cmd(cmd));
                    }
                    None => break,
                },
                res = socket.recv_from(&mut buf) => {
                    woke = Instant::now();
                    self.guarded(|engine| {
                        match res {
                            Ok((n, source)) => engine.handle_datagram(source, &buf[..n]),
                            Err(e) => debug!("voice socket recv: {e}"),
                        }
                        // Take what is already waiting before a full drive.
                        for _ in 1..MAX_BATCH {
                            match socket.try_recv_from(&mut buf) {
                                Ok((n, source)) => engine.handle_datagram(source, &buf[..n]),
                                Err(_) => break,
                            }
                        }
                    });
                }
                _ = sleep => woke = Instant::now(),
            }
            // ponytail: every connection is told the time after every
            // wake-up, so after each batch of datagrams too, whether or
            // not anything of its own is due. The way up is to keep the
            // deadline each connection names when it is polled and to tell
            // only those whose time has come.
            self.guarded(|engine| engine.tell_time());
        }
    }

    fn tell_time(&mut self) {
        let now = Instant::now();
        for peer in &mut self.peers {
            contain(peer, |peer| peer.input(Input::Timeout(now)));
        }
    }

    /// [`Engine::drive`], and what that left due at once. A packet written
    /// to a receiver goes out only when that connection is next told the
    /// time, and a timer set for now fires a millisecond later: slept on,
    /// it would hold back every packet passed on by that much. Once and no
    /// more: a connection that is always due must not keep the engine from
    /// its socket.
    fn settle(&mut self) -> Instant {
        let deadline = self.drive();
        if deadline > Instant::now() {
            return deadline;
        }
        self.tell_time();
        self.drive()
    }

    /// Runs a step of the engine. The engine parses whatever clients and the
    /// network send it; should that ever hit a bug that panics, voice must
    /// not stay dead until someone restarts the server. Everyone is
    /// disconnected instead (clients rejoin by themselves) and the engine
    /// carries on with a clean slate.
    fn guarded<T>(&mut self, step: impl FnOnce(&mut Self) -> T) -> Option<T> {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| step(self))) {
            Ok(value) => Some(value),
            Err(_) => {
                tracing::error!("voice engine hit an internal error; resetting all voice sessions");
                self.queue.clear();
                self.dirty = false;
                {
                    let mut stats = self.stats.lock().unwrap_or_else(|e| e.into_inner());
                    stats.clear();
                }
                for peer in std::mem::take(&mut self.peers) {
                    self.emit(Event::Closed {
                        session: peer.session,
                        tag: peer.tag,
                        reason: "server_error".into(),
                    });
                }
                None
            }
        }
    }

    fn peer(&mut self, session: SessionId) -> Option<&mut Peer> {
        self.peers.iter_mut().find(|p| p.session == session)
    }

    fn handle_cmd(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Join {
                session,
                tag,
                user,
                channel,
                offer,
            } => {
                // A session has at most one voice connection, and so has a
                // person: whatever else is theirs ends here, whether or not
                // anyone told the engine.
                self.remove(session);
                let theirs: Vec<SessionId> = self
                    .peers
                    .iter()
                    .filter(|p| p.user == user)
                    .map(|p| p.session)
                    .collect();
                for other in theirs {
                    self.remove(other);
                }
                // An offer is the largest thing a client hands the engine; if
                // reading one goes wrong, nobody else is in this yet.
                let joined = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    self.join(session, user, channel, &offer)
                }))
                .unwrap_or_else(|_| Err(anyhow::anyhow!("internal error")));
                match joined {
                    Ok(answer) => {
                        if let Some(peer) = self.peer(session) {
                            peer.tag = tag;
                        }
                        self.emit(Event::Answer {
                            session,
                            tag,
                            sdp: answer,
                        });
                    }
                    Err(e) => {
                        // A member's doing, as often as they like: not for the log.
                        debug!("voice join failed for session {session}: {e:#}");
                        self.emit(Event::Closed {
                            session,
                            tag,
                            reason: "negotiation_failed".into(),
                        });
                    }
                }
            }
            Cmd::Answer { session, sdp } => {
                let Some(peer) = self.peer(session) else {
                    return;
                };
                // An answer to nothing is not read and changes nothing.
                if peer.pending.is_none() {
                    return;
                }
                let (need_keyframes, carried) =
                    contain(peer, |peer| peer.accept_answer(&sdp)).unwrap_or_default();
                self.dirty = true;
                // A video started again is open: its viewers' tracks take
                // the new capture from here.
                if !carried.is_empty() {
                    for other in &mut self.peers {
                        for out in &mut other.outs {
                            if out.origin == session
                                && out.kind.of().is_some_and(|video| carried.contains(&video))
                            {
                                out.carry_on();
                            }
                        }
                    }
                }
                let now = Instant::now();
                for (origin, video, want) in need_keyframes {
                    self.fresh_picture(origin, video, want, now);
                }
            }
            Cmd::Leave { session } => self.remove(session),
            Cmd::SetDeafened {
                session,
                deafened,
                muted,
            } => {
                if let Some(peer) = self.peer(session) {
                    peer.deafened = deafened;
                    peer.muted = muted;
                }
            }
            Cmd::SetGagged { session, gagged } => {
                if let Some(peer) = self.peer(session) {
                    peer.gagged = gagged;
                }
            }
            Cmd::VideoStart {
                session,
                video,
                audio,
                layers,
            } => {
                if let Some(peer) = self.peer(session) {
                    let shown = peer.video(video);
                    shown.begin(layers);
                    // A new capture always gets fresh slots; those who
                    // watch keep theirs.
                    // Slots that are being taken away already are followed
                    // by fresh ones as it is.
                    if shown.state != InState::Stopping {
                        shown.restart = shown.state != InState::Off;
                        shown.carried = shown.restart;
                    }
                    shown.want = true;
                    shown.audio = audio;
                    self.dirty = true;
                    self.look_through(Instant::now());
                }
            }
            Cmd::VideoStop { session, video } => {
                let Some(peer) = self.peer(session) else {
                    return;
                };
                let shown = peer.video(video);
                shown.want = false;
                shown.restart = false;
                shown.carried = false;
                // Whoever watched this one watched this one: the next is
                // asked for again, not sent along unasked.
                for other in &mut self.peers {
                    other.watching.remove(&(session, video));
                    for out in &mut other.outs {
                        out.over |= out.origin == session && out.kind.of() == Some(video);
                    }
                }
                self.dirty = true;
            }
            Cmd::Watch {
                session,
                origin,
                video,
                watch,
                layer,
            } => {
                // What is not shown has no viewers: a watch that arrives
                // after it ended must not wait for the next.
                let shown = self.peer(origin).is_some_and(|p| p.video(video).want);
                let Some(peer) = self.peer(session) else {
                    return;
                };
                let on = watch && shown && origin != session;
                let before = if on {
                    peer.watching.insert((origin, video), layer)
                } else {
                    peer.watching.remove(&(origin, video))
                };
                let changed = before.is_some() != on;
                // Looked at again, on the track that is still there
                // ([`Peer::negotiate`]): the picture begins anew.
                let kept = changed
                    && on
                    && peer.outs.iter().any(|o| {
                        o.origin == origin
                            && !o.over
                            && o.kind.is_picture()
                            && o.kind.of() == Some(video)
                            && matches!(o.state, OutState::Open(_))
                    });
                // Asking again for what already holds is no reason to
                // go through everyone's tracks.
                self.dirty |= changed;
                let now = Instant::now();
                if kept {
                    // The others pay for it with sharpness: rationed like a
                    // viewer who is moved, or whoever looks away and back
                    // without end would order one after the other.
                    let mut asks = false;
                    if let Some(peer) = self.peer(session) {
                        for out in &mut peer.outs {
                            if out.origin == origin && out.kind.of() == Some(video) {
                                // Nothing was sent on it meanwhile.
                                out.stand_by();
                                asks |= out.kind.is_picture()
                                    && out.moves.allow_within(now, Asks::LONGEST_MOVE);
                            }
                        }
                    }
                    if asks || self.alone(session, origin, video) {
                        self.fresh_picture(origin, video, layer, now);
                    }
                }
                // What is not looked at yet has to be asked for before it
                // can come.
                if before != on.then_some(layer) {
                    self.look_through(now);
                }
            }
        }
    }

    /// Whether nobody but `viewer` looks at this video, or would pay for a
    /// whole picture of it.
    fn alone(&self, viewer: SessionId, origin: SessionId, video: Video) -> bool {
        let looks = |p: &Peer| p.watching.contains_key(&(origin, video));
        !self.peers.iter().any(|p| p.session != viewer && looks(p))
    }

    /// Asks for the whole picture with which `origin`'s video begins for
    /// someone who starts to look at it.
    fn fresh_picture(&mut self, origin: SessionId, video: Video, want: Layer, now: Instant) {
        if let Some(origin) = self.peer(origin) {
            contain(origin, |origin| {
                let shown = origin.video(video);
                let layer = shown.layers.and_then(|all| {
                    // One that is not sent yet begins with one by itself.
                    shown.heard.arriving().nearest(want).or(all.nearest(want))
                });
                origin.request_keyframe(video, layer, now);
            });
        }
    }

    /// Goes through who looks at which layer of each video that has
    /// several, and tells its owner where that changed. A layer that
    /// someone wants is asked for at once, one that nobody does is let go
    /// after [`LINGER`], and where nobody watches it is the high one, as
    /// for a video that has no other: whoever comes next finds a picture.
    fn look_through(&mut self, now: Instant) {
        self.looked = now;
        let mut wants: Vec<(SessionId, Video, Layer)> = Vec::new();
        for peer in &self.peers {
            for (&(origin, video), &layer) in &peer.watching {
                wants.push((origin, video, layer));
            }
        }
        let mut news = Vec::new();
        // What a viewer was told too often to be told at once.
        let mut late = Vec::new();
        for peer in &mut self.peers {
            let (session, tag) = (peer.session, peer.tag);
            // Whoever watches nothing has no use for it.
            if peer.watching.is_empty() {
                peer.lost_told = None;
            } else if peer.lost_told != Some(peer.lost) {
                peer.lost_told = Some(peer.lost);
                news.push(Event::Line {
                    session,
                    tag,
                    lost: peer.lost,
                });
            }
            for out in &mut peer.outs {
                if let Some(video) = out.kind.of()
                    && !out.over
                    && peer.watching.contains_key(&(out.origin, video))
                    && let Some(size) = out.tells()
                {
                    late.push((session, tag, out.origin, video, size));
                }
            }
            for shown in [&mut peer.screen, &mut peer.camera] {
                let Some(all) = shown.layers.filter(|_| shown.want) else {
                    continue;
                };
                let video = shown.video;
                for (_, _, want) in wants
                    .iter()
                    .filter(|(o, v, _)| *o == session && *v == video)
                {
                    if let Some(layer) = all.nearest(*want) {
                        shown.wanted[layer.index()] = Some(now);
                    }
                }
                let lately = |l: &Layer| {
                    let at = shown.wanted[l.index()];
                    at.is_some_and(|at| now.saturating_duration_since(at) < LINGER)
                };
                let mut layers = all
                    .iter()
                    .filter(lately)
                    .fold(Layers::default(), Layers::with);
                if layers.is_empty() {
                    layers = Layers::HIGH;
                }
                if layers != shown.told {
                    shown.told = layers;
                    news.push(Event::Wanted {
                        session,
                        tag,
                        video,
                        layers,
                    });
                }
            }
        }
        for (session, tag, origin, video, (layer, layers)) in late {
            if let Some(of) = self.peers.iter().find(|p| p.session == origin) {
                news.push(Event::Shown {
                    session,
                    tag,
                    of: of.user.clone(),
                    video,
                    layer,
                    layers,
                });
            }
        }
        for event in news {
            self.emit(event);
        }
    }

    fn join(
        &mut self,
        session: SessionId,
        user: String,
        channel: String,
        offer: &str,
    ) -> Result<String> {
        // Parse first: a request that is not even SDP should cost nothing.
        anyhow::ensure!(modest(offer), "an offer that names too much");
        let offer = SdpOffer::from_sdp_string(offer).context("parsing offer")?;
        let mut rtc = Rtc::builder()
            .set_dtls_cert(self.dtls_cert.clone())
            .set_ice_lite(true)
            .set_rtp_mode(true)
            .set_stats_interval(Some(STATS_EVERY))
            .clear_codecs()
            .enable_opus(true, false)
            .enable_vp8(true)
            .enable_h264(true)
            .build(Instant::now());
        for addr in &self.candidates {
            let candidate = Candidate::host(*addr, "udp").context("creating host candidate")?;
            rtc.add_local_candidate(candidate);
        }
        let answer = rtc
            .sdp_api()
            .accept_offer(offer)
            .context("accepting offer")?;

        self.joins += 1;
        let now = Instant::now();
        self.peers.push(Peer {
            stats: self.stats.clone(),
            session,
            epoch: self.joins,
            tag: 0,
            user,
            channel,
            rtc,
            sources: Vec::new(),
            pending: None,
            joined: Instant::now(),
            connected: false,
            broken: false,
            lines: 0,
            ended: Vec::new(),
            streams: HashSet::new(),
            new_streams: NEW_STREAMS_AT_ONCE,
            streams_at: Instant::now(),
            on_trial: VecDeque::new(),
            heard: false,
            mid_in: None,
            screen: VideoIn::new(Video::Screen, self.rates.screen, now),
            camera: VideoIn::new(Video::Camera, self.rates.camera, now),
            watching: HashMap::new(),
            outs: Vec::new(),
            passed_on: 0,
            lost: 0,
            lost_told: None,
            deafened: false,
            gagged: false,
            muted: false,
            close_reason: None,
            budgets: [
                Budget::new(AUDIO_RATE, now),
                Budget::new(self.rates.screen, now),
                Budget::new(AUDIO_RATE, now),
                Budget::new(self.rates.camera, now),
            ],
            fared: Fared::default(),
        });
        self.dirty = true;
        Ok(answer.to_sdp_string())
    }

    fn remove(&mut self, session: SessionId) {
        if let Some(idx) = self.peers.iter().position(|p| p.session == session) {
            let mut peer = self.peers.swap_remove(idx);
            peer.sum_up();
            contain(&mut peer, |peer| peer.rtc.disconnect());
            self.forget(session);
        }
    }

    /// Cleans up after a peer that is gone. Its downstream tracks at other
    /// peers are stopped by the next negotiation pass.
    fn forget(&mut self, session: SessionId) {
        for peer in &mut self.peers {
            peer.watching.retain(|(origin, _), _| *origin != session);
            // The id is that of their connection to the server and will be
            // used again if they join another channel: a track that still
            // waits for them here must not start carrying them from there.
            // Tracks that are open are stopped by the next negotiation, and
            // carry nothing until then (see `propagate`).
            peer.outs
                .retain(|o| o.origin != session || o.state != OutState::ToOpen);
        }
        {
            let mut stats = self.stats.lock().unwrap_or_else(|e| e.into_inner());
            stats.remove(&session);
        }
        self.dirty = true;
    }

    fn handle_datagram(&mut self, source: SocketAddr, data: &[u8]) {
        let Ok(contents) = data.try_into() else {
            return;
        };
        let input = Input::Receive(
            Instant::now(),
            Receive {
                proto: Protocol::Udp,
                source,
                destination: self.candidates[0],
                contents,
            },
        );
        // ponytail: every datagram is held against every connection in turn
        // until one takes it, so a packet costs more the more people are in
        // voice on the whole server, and one from nobody costs the most.
        // The way up is a map from source address to connection that is
        // tried first and filled from what this loop finds.
        let mut whose = None;
        for (at, peer) in self.peers.iter_mut().enumerate() {
            if contain(peer, |peer| peer.rtc.accepts(&input)) == Some(true) {
                whose = Some(at);
                break;
            }
        }
        let Some(at) = whose else {
            return;
        };
        let peer = &mut self.peers[at];
        if is_stun(data) && !peer.sources.contains(&source) {
            if peer.sources.len() >= MAX_SOURCES {
                return;
            }
            peer.sources.push(source);
        }
        let (socket, queue) = (&self.socket, &mut self.queue);
        let polled = contain(peer, |peer| {
            let fresh = peer.takes_stream(data, Instant::now())?;
            let declared = fresh.is_some_and(|ssrc| peer.knows_stream(ssrc));
            peer.heard = false;
            peer.input(input);
            // A connection must be drained after every input: it only holds
            // on to the result of the latest one.
            let polled = peer.poll(socket, queue);
            if let Some(ssrc) = fresh {
                peer.tried_stream(ssrc, declared);
            }
            Some(polled)
        });
        match polled {
            // Not taken: nothing happened.
            Some(None) => {}
            Some(Some((_, changed))) => self.dirty |= changed,
            // One that broke goes at the next pass, which this asks for.
            None => self.dirty = true,
        }
    }

    /// Runs every connection until it has nothing more to do and returns when
    /// the engine next needs to wake up.
    fn drive(&mut self) -> Instant {
        loop {
            if self.dirty {
                self.dirty = false;
                self.negotiate();
            }
            let now = Instant::now();
            if now.saturating_duration_since(self.looked) >= LOOK_EVERY {
                self.look_through(now);
            }

            let mut deadline = Instant::now() + Duration::from_millis(250);
            let mut queue = std::mem::take(&mut self.queue);
            for peer in &mut self.peers {
                let socket = &self.socket;
                if let Some((t, changed)) = contain(peer, |peer| peer.poll(socket, &mut queue)) {
                    deadline = deadline.min(t);
                    self.dirty |= changed;
                }
            }

            self.reap();

            if queue.is_empty() && !self.dirty {
                return deadline;
            }
            for item in queue {
                self.propagate(item);
            }
        }
    }

    fn propagate(&mut self, item: Propagated) {
        match item {
            Propagated::Rtp {
                session,
                kind,
                layer,
                params,
                packet,
            } => {
                let Some(sender) = self.peers.iter().find(|p| p.session == session) else {
                    return;
                };
                if sender.gagged || (sender.muted && matches!(kind, Kind::Voice)) {
                    return;
                }
                let channel = sender.channel.clone();
                let epoch = sender.epoch;
                let now = Instant::now();
                // What there is of a video in several layers, and whether
                // this packet is one to begin with.
                let sizes = layer.and_then(|layer| {
                    let shown = match kind.of()? {
                        Video::Screen => &sender.screen,
                        Video::Camera => &sender.camera,
                    };
                    let codec = params?.spec().codec;
                    Some(Sizes {
                        layer,
                        all: shown.layers?,
                        arriving: shown.heard.arriving(),
                        begins: layers::begins_whole_picture(codec, &packet.payload),
                        vp8: codec == Codec::Vp8,
                    })
                });
                // Viewers to be told that they are sent another layer, and
                // whether one needs a whole picture for it.
                let (mut tells, mut waits) = (Vec::new(), false);
                // Viewers that turn out unable to show this codec.
                let mut stuck = Vec::new();
                for (idx, peer) in self.peers.iter_mut().enumerate() {
                    // What is said in a channel stays in it. Which tracks a
                    // peer has follows from that, but only once it answers
                    // an offer; this holds whether it does or not.
                    if peer.channel != channel {
                        continue;
                    }
                    // Deafened means no sound; pictures still arrive.
                    if peer.session == session || (peer.deafened && !kind.is_picture()) {
                        continue;
                    }
                    let forwarded = contain(peer, |peer| {
                        peer.forward((session, epoch), kind, sizes.as_ref(), params, &packet, now)
                    });
                    match forwarded {
                        Some(Forwarded::Stuck(mid)) => stuck.push((idx, mid)),
                        Some(Forwarded::Tells(layer, layers)) => {
                            tells.push((peer.session, peer.tag, layer, layers));
                        }
                        Some(Forwarded::Waits) => waits = true,
                        Some(Forwarded::Done) | None => {}
                    }
                }
                if let Some(video) = kind.of() {
                    if waits && let Some(origin) = self.peer(session) {
                        contain(origin, |origin| {
                            origin.request_keyframe(video, layer, now);
                        });
                    }
                    let of = self.peers.iter().find(|p| p.session == session);
                    let of = of.map(|p| p.user.as_str()).unwrap_or_default();
                    for (session, tag, layer, layers) in tells {
                        self.emit(Event::Shown {
                            session,
                            tag,
                            of: of.to_owned(),
                            video,
                            layer,
                            layers,
                        });
                    }
                }
                let Some(video) = kind.of().filter(|_| !stuck.is_empty()) else {
                    return;
                };
                // Tell the sharer what those viewers could show instead.
                let Some(origin) = self.peers.iter().find(|p| p.session == session) else {
                    return;
                };
                let codecs = origin.rtc.codec_config().params().to_vec();
                let tag = origin.tag;
                for (idx, mid) in stuck {
                    // Library code on what a client negotiated: should it
                    // fail, it costs that viewer, not everyone's voice.
                    let Some(accepts) =
                        contain(&mut self.peers[idx], |peer| peer.takes(mid, &codecs))
                    else {
                        continue;
                    };
                    debug!(
                        "voice session {} cannot show the {video:?} of {session}; takes {accepts:?}",
                        self.peers[idx].session
                    );
                    self.emit(Event::Codecs {
                        session,
                        tag,
                        video,
                        accepts,
                    });
                }
            }
            Propagated::Keyframe {
                origin,
                video,
                layer,
                viewer,
                rationed,
            } => {
                let now = Instant::now();
                let alone = self.alone(viewer, origin, video);
                if let Some(peer) = self.peer(origin) {
                    let shown = peer.video(video);
                    let other = shown.last_ask.filter(|(s, _)| *s != viewer).map(|(_, t)| t);
                    shown.last_ask = Some((viewer, now));
                    let layer = shown.layers.and_then(|all| all.nearest(layer));
                    if !rationed || refused_anyway(alone, other, shown.last_keyframe_request, now) {
                        contain(peer, |peer| peer.request_keyframe(video, layer, now));
                    }
                }
            }
        }
    }

    /// Starts an SDP renegotiation for every peer whose set of tracks should
    /// change and who is not already mid-negotiation.
    fn negotiate(&mut self) {
        let published: Vec<Published> = self
            .peers
            .iter()
            .map(|p| Published {
                session: p.session,
                epoch: p.epoch,
                user: p.user.clone(),
                channel: p.channel.clone(),
                voice: p.mid_in.is_some(),
                screen: p.screen.published(),
                camera: p.camera.published().is_some(),
            })
            .collect();

        let mut offers = Vec::new();
        for peer in &mut self.peers {
            if let Some(Some(sdp)) = contain(peer, |peer| peer.negotiate(&published)) {
                offers.push(Event::Offer {
                    session: peer.session,
                    tag: peer.tag,
                    sdp,
                    screen: peer.screen.slots(),
                    camera: peer.camera.slots().map(|(video, _)| video),
                });
            }
        }
        for offer in offers {
            self.emit(offer);
        }
    }

    fn reap(&mut self) {
        let now = Instant::now();
        for peer in &mut self.peers {
            contain(peer, |peer| {
                peer.connected |= peer.rtc.is_connected();
                let silent = !peer.connected && now.duration_since(peer.joined) >= CONNECT_WITHIN;
                let unanswered = peer
                    .pending
                    .as_ref()
                    .is_some_and(|(_, since)| now.duration_since(*since) >= ANSWER_WITHIN);
                if silent {
                    peer.kill("connection_lost");
                } else if unanswered {
                    peer.kill("negotiation_failed");
                }
            });
        }
        let mut i = 0;
        while i < self.peers.len() {
            let alive = contain(&mut self.peers[i], |peer| peer.rtc.is_alive());
            if alive == Some(true) {
                i += 1;
                continue;
            }
            let peer = self.peers.swap_remove(i);
            debug!("voice session {} closed", peer.session);
            peer.sum_up();
            self.forget(peer.session);
            let reason = match peer.close_reason.clone() {
                // The client joins again; whatever broke its connection is
                // gone with the connection.
                _ if peer.broken => "server_error".into(),
                Some(reason) => reason,
                None => "connection_lost".into(),
            };
            self.emit(Event::Closed {
                session: peer.session,
                tag: peer.tag,
                reason,
            });
        }
    }

    fn emit(&self, event: Event) {
        let _ = self.events.send(event);
    }
}

impl TrackOut {
    fn new(origin: &Published, kind: Kind) -> Self {
        Self {
            origin: origin.session,
            user: origin.user.clone(),
            epoch: origin.epoch,
            kind,
            stream_id: match kind {
                Kind::Voice => origin.user.clone(),
                Kind::ScreenVideo | Kind::ScreenAudio => screen_stream_id(&origin.user),
                Kind::Camera => camera_stream_id(&origin.user),
            },
            state: OutState::ToOpen,
            over: false,
            pt: None,
            seq_base: None,
            seq_last: None,
            seq_floor: 0,
            asks: Asks::default(),
            layer: None,
            sized: false,
            news: None,
            says: TokenBucket::new(SHOWN_AT_ONCE, 1.0 / MOVE_EVERY.as_secs_f64()),
            moved: None,
            moves: Asks::default(),
            counts: Vp8Counts::default(),
            told: false,
            carry: 0,
            sent_last: None,
            shift: 0,
            stamp_last: None,
            resumed: false,
        }
    }

    /// Whether a packet of one of several layers goes out on this track,
    /// for a viewer who has use for `want`.
    ///
    /// A viewer is sent one layer at a time and goes over to another only
    /// where that one begins a whole picture; until it does, the one they
    /// have goes on. Which one they are to have is the server's to say:
    /// what they asked for, and of what arrives the nearest to it.
    fn takes_layer(&mut self, sizes: &Sizes, want: Layer, now: Instant) -> Takes {
        // One that arrives late, or was only now asked for, is given a
        // moment: whoever looks at a text large is not shown it small
        // because that came first. A larger one than they asked for will do
        // sooner.
        let since = *self.moved.get_or_insert(now);
        let stood = now.saturating_duration_since(since);
        let ideal = sizes.all.nearest(want);
        let there = sizes.arriving.nearest(want);
        let waits = if there >= ideal {
            layers::WAIT_FOR_SMALLER
        } else {
            WAIT_FOR_WANTED
        };
        let aim = if self.layer.is_none() && stood < waits {
            ideal
        } else {
            there
        };
        let settled = self.layer == Some(sizes.layer);
        // The one they have is as good while nothing better arrives, and
        // changes come one after another, not all at once.
        if aim != Some(sizes.layer) || (!settled && self.layer.is_some() && stood < MOVE_EVERY) {
            return if settled { Takes::Goes } else { Takes::No };
        }
        if settled {
            return Takes::Goes;
        }
        if !sizes.begins {
            // For the first picture one was asked for already: where that
            // is lost it is as if the viewer asked again.
            let asks = match self.layer {
                Some(_) => self.moves.allow_within(now, Asks::LONGEST_MOVE),
                None => self.asks.allow(now),
            };
            return if asks { Takes::Waits } else { Takes::No };
        }
        self.count_on();
        self.counts.move_on();
        self.layer = Some(sizes.layer);
        self.sized = true;
        self.news = Some((sizes.layer, sizes.all));
        self.moved = Some(now);
        Takes::Goes
    }

    /// Nothing was sent on this track for a while: it begins anew with the
    /// layer that is wanted.
    fn stand_by(&mut self) {
        if self.layer.take().is_some() {
            self.moved = None;
            self.news = None;
        }
    }

    /// What its viewer is to be told now of the size they are sent. What
    /// they were told too often for waits ([`Engine::look_through`]), and
    /// what comes after it takes its place.
    fn tells(&mut self) -> Option<(Layer, Layers)> {
        self.news.take_if(|_| self.says.take())
    }

    /// What comes next counts from somewhere else, and goes out after what
    /// was sent.
    fn count_on(&mut self) {
        self.carry = self.sent_last.unwrap_or(self.carry);
        self.seq_base = None;
        self.seq_last = None;
        self.seq_floor = 0;
        self.resumed = true;
    }

    fn mid(&self) -> Option<Mid> {
        match self.state {
            OutState::ToOpen => None,
            OutState::Negotiating(m)
            | OutState::Open(m)
            | OutState::ToStop(m)
            | OutState::NegotiatingStop(m) => Some(m),
        }
    }
}

#[cfg(test)]
impl Peer {
    /// An m-line of this connection to hang a track on.
    fn screen_mid_for_test(&mut self) -> Mid {
        let mut change = self.rtc.sdp_api();
        let mid = change.add_media(MediaKind::Audio, Direction::SendOnly, None, None, None);
        let (_, pending) = change.apply().unwrap();
        // Left unanswered on purpose by the tests that use it; they call
        // `negotiate` directly afterwards.
        drop(pending);
        mid
    }
}

impl Peer {
    fn video(&mut self, video: Video) -> &mut VideoIn {
        match video {
            Video::Screen => &mut self.screen,
            Video::Camera => &mut self.camera,
        }
    }

    /// Whether a datagram from this peer is taken. One that would start
    /// yet another stream is not: the library keeps a little for every
    /// stream id it has seen and never lets go of it, so a peer sending
    /// each packet under a new id would fill memory at the speed of its
    /// uplink.
    ///
    /// `None` if not taken. Otherwise the id of the stream it would start,
    /// if any: that is counted only once a packet of it passes
    /// authentication ([`Peer::tried_stream`]). Whoever can forge this
    /// peer's address can send under new ids too, and must not use up what
    /// the peer may start.
    fn takes_stream(&mut self, data: &[u8], now: Instant) -> Option<Option<u32>> {
        let Some(ssrc) = rtp_ssrc(data) else {
            return Some(None);
        };
        if ssrc == 0 || self.streams.contains(&ssrc) {
            return Some(None);
        }
        let since = now.duration_since(self.streams_at).as_secs_f64();
        self.new_streams =
            (self.new_streams + since * NEW_STREAMS_PER_SECOND).min(NEW_STREAMS_AT_ONCE);
        self.streams_at = now;
        if self.new_streams < 1.0 || self.streams.len() >= MAX_STREAMS {
            return None;
        }
        Some(Some(ssrc))
    }

    /// Whether the library already keeps a stream of this id (one the
    /// client named in its offer).
    fn knows_stream(&mut self, ssrc: u32) -> bool {
        self.rtc.direct_api().stream_rx(&ssrc.into()).is_some()
    }

    /// After a datagram of a stream not yet counted went in. If it passed
    /// authentication (`heard`), the stream counts against the allowance
    /// from here on. If not, it is kept on trial: the library may have
    /// begun to keep something for it, and past [`ON_TRIAL`] such ids the
    /// oldest is let go of there too. `declared`: the library knew the id
    /// before, from the client's offer, and it is not ours to let go of.
    fn tried_stream(&mut self, ssrc: u32, declared: bool) {
        if self.heard {
            self.on_trial.retain(|s| *s != ssrc);
            self.new_streams = (self.new_streams - 1.0).max(0.0);
            self.streams.insert(ssrc);
            return;
        }
        if declared || self.on_trial.contains(&ssrc) {
            return;
        }
        self.on_trial.push_back(ssrc);
        if self.on_trial.len() > ON_TRIAL
            && let Some(oldest) = self.on_trial.pop_front()
        {
            self.rtc.direct_api().remove_stream_rx(oldest.into());
        }
    }

    fn kill(&mut self, reason: &str) {
        if self.close_reason.is_none() {
            self.close_reason = Some(reason.to_owned());
        }
        self.rtc.disconnect();
    }

    fn input(&mut self, input: Input<'_>) {
        if !self.rtc.is_alive() {
            return;
        }
        if let Err(e) = self.rtc.handle_input(input) {
            debug!("voice session {} input error: {e}", self.session);
            self.kill("protocol_error");
        }
    }

    /// Polls the connection until it asks to be woken later. Also reports
    /// whether something happened that may change other peers' tracks.
    fn poll(&mut self, socket: &UdpSocket, queue: &mut Vec<Propagated>) -> (Instant, bool) {
        let mut changed = false;
        loop {
            if !self.rtc.is_alive() {
                return (Instant::now(), changed);
            }
            match self.rtc.poll_output() {
                Ok(Output::Transmit(t)) => {
                    // Real-time media: if the socket is full, drop.
                    if socket.try_send_to(&t.contents, t.destination).is_err() {
                        self.fared.unsent = self.fared.unsent.saturating_add(1);
                    }
                }
                Ok(Output::Timeout(t)) => return (t, changed),
                Ok(Output::Event(event)) => match event {
                    RtcEvent::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                        self.kill("connection_lost");
                    }
                    RtcEvent::MediaAdded(media) => {
                        // The only m-line a client ever offers is its microphone.
                        if media.kind == MediaKind::Audio
                            && self.mid_in.is_none()
                            && !self.owns_mid(media.mid)
                        {
                            self.mid_in = Some(media.mid);
                            changed = true;
                        }
                    }
                    RtcEvent::PeerStats(s) => {
                        let passed_on = std::mem::take(&mut self.passed_on);
                        let lost = s.egress_loss_fraction.filter(|f| f.is_finite());
                        self.lost = match lost {
                            Some(part) if passed_on >= TELLING => {
                                (part.clamp(0.0, 1.0) * 100.0).round() as u8
                            }
                            _ => 0,
                        };
                        {
                            let mut all = self.stats.lock().unwrap_or_else(|e| e.into_inner());
                            let before = all.get(&self.session).copied().unwrap_or_default();
                            let secs = before
                                .at
                                .map(|at| s.timestamp.duration_since(at).as_secs_f64())
                                .filter(|secs| *secs > 0.0);
                            let rate = |now: u64, then: u64| {
                                secs.map_or(0, |secs| {
                                    (now.saturating_sub(then) as f64 / secs) as u64
                                })
                            };
                            // str0m counts from its own side: what it received is what they sent.
                            let link = Link {
                                rtt: s.rtt.or(s
                                    .selected_candidate_pair
                                    .as_ref()
                                    .and_then(|pair| pair.current_round_trip_time)),
                                loss_up: s.ingress_loss_fraction,
                                loss_down: s.egress_loss_fraction,
                                bytes_up: s.peer_bytes_rx,
                                bytes_down: s.peer_bytes_tx,
                                rate_up: rate(s.peer_bytes_rx, before.bytes_up),
                                rate_down: rate(s.peer_bytes_tx, before.bytes_down),
                                at: Some(s.timestamp),
                            };
                            // The one before stands until there is enough
                            // for the next.
                            if secs.is_none_or(|secs| secs >= RATES_OVER.as_secs_f64()) {
                                all.insert(self.session, link);
                            }
                            self.fared.second(&link);
                        }
                    }
                    RtcEvent::MediaEgressStats(s) => {
                        if let Some(out) = self
                            .outs
                            .iter()
                            .find(|o| o.kind.is_picture() && o.mid() == Some(s.mid))
                        {
                            debug!(
                                target: "streams",
                                "{} is sent {:?} of {} size={:?} bytes={} packets={} nacks={} plis={} loss={:?} rtt={:?}",
                                short(&self.user), out.kind, short(&out.user), out.layer,
                                s.bytes, s.packets, s.nacks, s.plis, s.loss, s.rtt,
                            );
                        }
                    }
                    RtcEvent::MediaIngressStats(s) => {
                        let shown = [&self.screen, &self.camera]
                            .into_iter()
                            .find(|v| matches!(v.state, InState::Open(mid, _) if mid == s.mid));
                        if let Some(shown) = shown {
                            debug!(
                                target: "streams",
                                "{} sends {:?} size={:?} bytes={} packets={} nacks={} plis={} loss={:?} jitter={} over={}",
                                short(&self.user), shown.video, s.rid,
                                s.bytes, s.packets, s.nacks, s.plis, s.loss, s.jitter, self.fared.over,
                            );
                        }
                    }
                    RtcEvent::RtpPacket(packet) => {
                        // Only what passed authentication gets here.
                        self.heard = true;
                        if packet.payload.len() <= MAX_RTP_PAYLOAD
                            && let Some((kind, layer, params)) = self.classify(&packet)
                        {
                            let fits = self.affords(
                                kind,
                                layer,
                                packet.payload.len().saturating_add(PACKET_OVERHEAD),
                                packet.timestamp,
                            );
                            if kind.is_picture() {
                                self.fared.came = self.fared.came.saturating_add(1);
                                self.fared.over = self.fared.over.saturating_add(u64::from(!fits));
                            }
                            if !fits {
                                continue;
                            }
                            queue.push(Propagated::Rtp {
                                session: self.session,
                                kind,
                                layer,
                                params,
                                packet: Box::new(packet),
                            });
                        }
                    }
                    RtcEvent::KeyframeRequest(request) => {
                        let wanted = self
                            .outs
                            .iter_mut()
                            .find(|o| o.kind.is_picture() && o.mid() == Some(request.mid));
                        // A viewer who keeps asking is a viewer whose
                        // connection cannot carry the stream; the others
                        // should not pay for that (`refused_anyway` says
                        // when a refused request is passed on all the same).
                        // One for a camera that is not looked at now is
                        // nobody's.
                        if let Some(out) = wanted
                            && let Some(video) = out.kind.of()
                            && let Some(want) = self.watching.get(&(out.origin, video))
                        {
                            self.fared.asked = self.fared.asked.saturating_add(1);
                            queue.push(Propagated::Keyframe {
                                origin: out.origin,
                                video,
                                layer: out.layer.unwrap_or(*want),
                                viewer: self.session,
                                rationed: !out.asks.allow(Instant::now()),
                            });
                        }
                    }
                    _ => {}
                },
                Err(e) => {
                    debug!("voice session {} poll error: {e}", self.session);
                    self.kill("protocol_error");
                }
            }
        }
    }

    /// Whether `mid` is an m-line the server added to this connection.
    fn owns_mid(&self, mid: Mid) -> bool {
        self.outs.iter().any(|o| o.mid() == Some(mid))
            || [&self.screen, &self.camera].iter().any(|shown| {
                matches!(shown.state,
                    InState::Negotiating(v, a) | InState::Open(v, a) if v == mid || a == Some(mid))
            })
    }

    /// Whether a packet is within what this peer may have passed on: of
    /// the layer it is of, and of the whole video.
    fn affords(&mut self, kind: Kind, layer: Option<Layer>, bytes: usize, now: Instant) -> bool {
        if let (Some(layer), Some(video)) = (layer, kind.of()) {
            let shown = self.video(video);
            if !shown.lanes[layer.index()].allow(bytes, now) {
                return false;
            }
            shown.heard.hear(layer, now);
        }
        self.budgets[kind.index()].allow(bytes, now)
    }

    /// Which of this peer's upstream tracks an incoming packet belongs to,
    /// and which layer of it, where it has several.
    fn classify(
        &mut self,
        packet: &RtpPacket,
    ) -> Option<(Kind, Option<Layer>, Option<PayloadParams>)> {
        let (mid, rid) = self
            .rtc
            .direct_api()
            .stream_rx(&packet.header.ssrc)
            .map(|stream| (stream.mid(), stream.rid()))?;
        if Some(mid) == self.mid_in {
            return Some((Kind::Voice, None, None));
        }
        let (shown, video, audio) =
            [&self.screen, &self.camera]
                .into_iter()
                .find_map(|shown| match shown.state {
                    InState::Open(v, a) if v == mid || a == Some(mid) => Some((shown, v, a)),
                    _ => None,
                })?;
        // A share that was stopped, by its owner or because they may no
        // longer share, is over at once, not when they get round to
        // answering the offer that takes its slots away.
        if !shown.want {
            return None;
        }
        let which = shown.video;
        let picture = match which {
            Video::Screen => Kind::ScreenVideo,
            Video::Camera => Kind::Camera,
        };
        if mid == video {
            // A client that was offered layers and answered without them
            // sends its picture as it is, under no name.
            let layer = match (shown.layers, rid) {
                (Some(all), Some(rid)) => Some(Layer::named(&rid).filter(|layer| all.has(*layer))?),
                _ => None,
            };
            let several = shown.layers.is_some();
            let pt = packet.header.payload_type;
            let params = self
                .rtc
                .codec_config()
                .params()
                .iter()
                .find(|p| p.pt() == pt)
                .copied()?;
            // Which it does is said by the first packet, and what comes the
            // other way after that is not of it.
            if several && !self.video(which).comes(layer.is_some()) {
                return None;
            }
            Some((picture, layer, Some(params)))
        } else if Some(mid) == audio {
            Some((Kind::ScreenAudio, None, None))
        } else {
            None
        }
    }

    /// Asks the sharer's encoder for a keyframe so a new viewer gets a
    /// picture, of the layer named where there are several. Throttled:
    /// several viewers often ask at once.
    fn request_keyframe(&mut self, video: Video, layer: Option<Layer>, now: Instant) {
        let shown = self.video(video);
        let InState::Open(mid, _) = shown.state else {
            return;
        };
        let last = match layer {
            Some(layer) => &mut shown.asked[layer.index()],
            None => &mut shown.last_keyframe_request,
        };
        if last.is_some_and(|t| now.duration_since(t) < Duration::from_millis(500)) {
            return;
        }
        let rid = layer.map(|layer| Rid::from(layer.name()));
        let mut api = self.rtc.direct_api();
        // Nothing of that layer came yet, or it comes under no name: then
        // there is one stream or none.
        let named = rid.is_some() && api.stream_rx_by_mid(mid, rid).is_some();
        let Some(stream) = api.stream_rx_by_mid(mid, rid.filter(|_| named)) else {
            return;
        };
        stream.request_keyframe(KeyframeRequestKind::Pli);
        let shown = self.video(video);
        shown.last_keyframe_request = Some(now);
        if let Some(layer) = layer {
            shown.asked[layer.index()] = Some(now);
        }
    }

    /// Brings this connection's tracks in line with what it should send and
    /// receive. Returns an SDP offer if something has to change.
    fn negotiate(&mut self, published: &[Published]) -> Option<String> {
        if self.pending.is_some() || !self.rtc.is_alive() {
            return None;
        }

        // Downstream: every voice in the channel, plus the screens and
        // cameras this peer chose to watch.
        let mut wanted: Vec<(&Published, Kind)> = Vec::new();
        for origin in published {
            if origin.session == self.session || origin.channel != self.channel {
                continue;
            }
            if origin.voice {
                wanted.push((origin, Kind::Voice));
            }
            if let Some(has_audio) = origin.screen
                && self.watching.contains_key(&(origin.session, Video::Screen))
            {
                wanted.push((origin, Kind::ScreenVideo));
                if has_audio {
                    wanted.push((origin, Kind::ScreenAudio));
                }
            }
            // Cameras are looked at for a moment and closed again, one after
            // the other. A line is never taken out of a connection
            // ([`MAX_LINES`]), so the track of one that is closed stays
            // while the camera is on, and carries nothing
            // ([`Peer::forward`]): opened again, it needs no new one.
            let kept = |o: &TrackOut| {
                o.origin == origin.session
                    && o.epoch == origin.epoch
                    && o.kind == Kind::Camera
                    && !o.over
                    && matches!(o.state, OutState::Negotiating(_) | OutState::Open(_))
            };
            if origin.camera
                && (self.watching.contains_key(&(origin.session, Video::Camera))
                    || self.outs.iter().any(kept))
            {
                wanted.push((origin, Kind::Camera));
            }
        }
        let is_wanted = |out: &TrackOut| {
            !out.over
                && wanted.iter().any(|(origin, kind)| {
                    origin.session == out.origin && origin.epoch == out.epoch && *kind == out.kind
                })
        };
        // Never offered and no longer wanted: forget. Open and no longer
        // wanted: stop.
        self.outs
            .retain(|o| o.state != OutState::ToOpen || is_wanted(o));
        for out in &mut self.outs {
            if let OutState::Open(mid) = out.state
                && !is_wanted(out)
            {
                out.state = OutState::ToStop(mid);
            }
        }
        for (origin, kind) in &wanted {
            let exists = self.outs.iter().any(|o| {
                o.origin == origin.session
                    && o.epoch == origin.epoch
                    && o.kind == *kind
                    && !o.over
                    && !matches!(o.state, OutState::ToStop(_) | OutState::NegotiatingStop(_))
            });
            if !exists {
                self.outs.push(TrackOut::new(origin, *kind));
            }
        }

        let changes = |shown: &VideoIn| shown.opens() || shown.closes();
        let outs_change = self
            .outs
            .iter()
            .any(|o| matches!(o.state, OutState::ToOpen | OutState::ToStop(_)));
        if !changes(&self.screen) && !changes(&self.camera) && !outs_change {
            return None;
        }
        let adding = self
            .outs
            .iter()
            .filter(|o| o.state == OutState::ToOpen)
            .map(|o| weight(o.kind.media()))
            .sum::<usize>()
            + [&self.screen, &self.camera]
                .into_iter()
                .filter(|shown| shown.opens())
                .map(VideoIn::lines)
                .sum::<usize>();
        // Not the same number for everyone: connections that began together
        // would otherwise all start over at the same moment.
        let most = MAX_LINES - stagger(self.session);
        if self.lines.saturating_add(adding) > most {
            // The client joins again and starts with none.
            self.kill("renegotiate");
            return None;
        }
        self.lines += adding;

        let mut change = self.rtc.sdp_api();
        for out in &mut self.outs {
            match out.state {
                OutState::ToOpen => {
                    let mid = change.add_media(
                        out.kind.media(),
                        Direction::SendOnly,
                        Some(out.stream_id.clone()),
                        None,
                        None,
                    );
                    out.state = OutState::Negotiating(mid);
                }
                OutState::ToStop(mid) => {
                    change.stop_media(mid);
                    out.state = OutState::NegotiatingStop(mid);
                }
                _ => {}
            }
        }
        for shown in [&mut self.screen, &mut self.camera] {
            if shown.opens() {
                let mut slot = |media, simulcast| {
                    change.add_media(media, Direction::RecvOnly, None, None, simulcast)
                };
                // Only who said that they can is offered to send several:
                // a browser takes such an offer as asked to.
                let several = shown.layers.map(|layers| Simulcast {
                    send: Vec::new(),
                    recv: layers
                        .iter()
                        .map(|layer| SimulcastLayer::new(layer.name()))
                        .collect(),
                });
                let video = slot(MediaKind::Video, several);
                let audio = shown.audio.then(|| slot(MediaKind::Audio, None));
                shown.state = InState::Negotiating(video, audio);
            } else if shown.closes() {
                if let InState::Open(video, audio) = shown.state {
                    change.stop_media(video);
                    if let Some(audio) = audio {
                        change.stop_media(audio);
                    }
                    self.ended
                        .extend([Some(video), audio].into_iter().flatten());
                }
                shown.state = InState::Stopping;
                shown.restart = false;
            }
        }

        let Some((offer, pending)) = change.apply() else {
            // Cannot happen after the checks above; if it does, the client
            // and we would disagree about the connection from here on.
            self.kill("negotiation_failed");
            return None;
        };
        self.pending = Some((pending, Instant::now()));
        Some(offer.to_sdp_string())
    }

    /// Lets go of what was received in slots that have ended. The word on
    /// which packets arrived names one of the streams there are, whichever
    /// comes first, and a browser does not listen to one that names a stream
    /// it has ended: it then takes its line for worse and worse, down to
    /// where a screen shared after a camera, or after another screen, gets
    /// next to nothing.
    fn forget_ended(&mut self) {
        let mut api = self.rtc.direct_api();
        let sizes = || Layer::ALL.map(|l| Some(Rid::from(l.name())));
        for &mid in &self.ended {
            for rid in sizes().into_iter().chain([None]) {
                while let Some(ssrc) = api.stream_rx_by_mid(mid, rid).map(|s| s.ssrc()) {
                    if !api.remove_stream_rx(ssrc) {
                        break;
                    }
                }
            }
        }
    }

    /// Applies the client's answer. Returns the videos this peer just
    /// started receiving and therefore needs a keyframe of, and which of its
    /// own that started again are open now.
    fn accept_answer(&mut self, sdp: &str) -> (Vec<(SessionId, Video, Layer)>, Vec<Video>) {
        let Some((pending, _)) = self.pending.take() else {
            return Default::default();
        };
        let result = modest(sdp)
            .then_some(sdp)
            .ok_or_else(|| "an answer that names too much".to_owned())
            .and_then(|sdp| SdpAnswer::from_sdp_string(sdp).map_err(|e| e.to_string()))
            .and_then(|answer| {
                self.rtc
                    .sdp_api()
                    .accept_answer(pending, answer)
                    .map_err(|e| e.to_string())
            });
        if let Err(e) = result {
            debug!("voice session {} bad answer: {e}", self.session);
            self.kill("negotiation_failed");
            return Default::default();
        }

        self.forget_ended();
        let mut need_keyframes = Vec::new();
        for out in &mut self.outs {
            if let OutState::Negotiating(mid) = out.state {
                out.state = OutState::Open(mid);
                if out.kind.is_picture()
                    && let Some(video) = out.kind.of()
                    && let Some(want) = self.watching.get(&(out.origin, video))
                {
                    need_keyframes.push((out.origin, video, *want));
                }
            }
        }
        self.outs
            .retain(|o| !matches!(o.state, OutState::NegotiatingStop(_)));
        let mut carried = Vec::new();
        for shown in [&mut self.screen, &mut self.camera] {
            shown.state = match shown.state {
                InState::Negotiating(video, audio) => {
                    // Unless it is to start again once more right away.
                    if !shown.restart && std::mem::take(&mut shown.carried) {
                        carried.push(shown.video);
                    }
                    // What came until now came on the slots of the last one.
                    shown.named = None;
                    InState::Open(video, audio)
                }
                InState::Stopping => InState::Off,
                state => state,
            };
        }
        (need_keyframes, carried)
    }

    /// Forwards one RTP packet from `origin` on the matching downstream track.
    fn forward(
        &mut self,
        (origin, epoch): (SessionId, u64),
        kind: Kind,
        sizes: Option<&Sizes>,
        params: Option<PayloadParams>,
        packet: &RtpPacket,
        now: Instant,
    ) -> Forwarded {
        // Whoever stopped watching is sent nothing more, also while the
        // offer that takes the track away has to wait for an answer.
        let want = match kind.of() {
            Some(video) => match self.watching.get(&(origin, video)) {
                Some(want) => *want,
                None => return Forwarded::Done,
            },
            None => Layer::High,
        };
        let Some(out) = self
            .outs
            .iter_mut()
            .find(|o| o.origin == origin && o.epoch == epoch && o.kind == kind && !o.over)
        else {
            return Forwarded::Done;
        };
        let OutState::Open(mid) = out.state else {
            return Forwarded::Done;
        };
        // Whatever is written to a connection that is not up yet waits in it
        // for as long as it takes, which a client can make forever.
        if !self.rtc.is_connected() {
            return Forwarded::Done;
        }

        // Payload type numbers are per connection; translate.
        let pt_in = packet.header.payload_type;
        let pt = match out.pt {
            Some((from, to)) if from == pt_in => to,
            _ => {
                let translated = match params {
                    Some(params) => video_pt(&self.rtc, mid, params),
                    None => opus_pt(&self.rtc, mid),
                };
                let Some(to) = translated else {
                    // This receiver cannot take the codec.
                    let news = kind.is_picture() && !out.told;
                    out.told = true;
                    return if news {
                        Forwarded::Stuck(mid)
                    } else {
                        Forwarded::Done
                    };
                };
                out.pt = Some((pt_in, to));
                to
            }
        };

        let mut payload = packet.payload.clone();
        // It came in several and comes in one from here on: whoever was told
        // which they are sent is told that too.
        if sizes.is_none() && std::mem::take(&mut out.sized) {
            out.layer = None;
            out.news = Some((Layer::High, Layers::HIGH));
        }
        if let Some(sizes) = sizes {
            match out.takes_layer(sizes, want, now) {
                Takes::Goes => {}
                Takes::Waits => return Forwarded::Waits,
                Takes::No => return Forwarded::Done,
            }
            if sizes.vp8
                && let Some(counted) = out.counts.rewrite(&payload)
            {
                payload = counted.into();
            }
        }

        let done = match out.tells() {
            Some((layer, layers)) => Forwarded::Tells(layer, layers),
            None => Forwarded::Done,
        };
        let Some(seq_no) = out.number(*packet.seq_no) else {
            return done;
        };
        let seq_no: SeqNo = seq_no.into();
        let time = out.stamp(packet.header.timestamp, kind.clock_rate(), now);

        // Only the audio level survives the hop; transport extensions are
        // specific to each connection.
        let ext = ExtensionValues {
            audio_level: packet.header.ext_vals.audio_level,
            voice_activity: packet.header.ext_vals.voice_activity,
            ..Default::default()
        };

        let mut api = self.rtc.direct_api();
        let Some(stream) = api.stream_tx_by_mid(mid, None) else {
            return done;
        };
        stream.write_rtp(
            RtpWrite::new(pt, seq_no, time, now, payload)
                .marker(packet.header.marker)
                // Lost video packets are worth resending; late audio is not.
                .nackable(kind.is_picture())
                .ext_vals(ext),
        );
        self.passed_on = self.passed_on.saturating_add(1);
        if kind.is_picture() {
            self.fared.went = self.fared.went.saturating_add(1);
        }
        done
    }

    /// The line in the log for a connection that carried pictures: how they
    /// fared, and on whose side it went wrong. No names and no titles.
    fn sum_up(&self) {
        let f = &self.fared;
        if f.up.max(f.down) < WORTH_A_LINE {
            return;
        }
        info!(
            target: "streams",
            "{} leaves voice after {} s: sent pictures for {} s ({} with loss, {} packets over the limit), \
             was sent some for {} s ({} with loss, {} whole pictures asked for), \
             longest way there and back {} ms, {} datagrams not taken by the system",
            short(&self.user), self.joined.elapsed().as_secs(), f.up, f.bad_up, f.over,
            f.down, f.bad_down, f.asked, f.worst_rtt.as_millis(), f.unsent,
        );
    }

    /// Which of `codecs` (video codecs of a sharer's connection) this
    /// connection could take on the m-line `mid`, named for the client.
    fn takes(&self, mid: Mid, codecs: &[PayloadParams]) -> Vec<String> {
        let mut names: Vec<String> = codecs
            .iter()
            .filter(|params| video_pt(&self.rtc, mid, **params).is_some())
            .filter_map(codec_name)
            .collect();
        names.dedup();
        names
    }
}

/// A packet of a video that comes in several layers: which it is of, which
/// there are, which arrive now, and whether a decoder can begin at it.
struct Sizes {
    layer: Layer,
    all: Layers,
    arriving: Layers,
    begins: bool,
    vp8: bool,
}

/// What becomes of such a packet on one viewer's track.
enum Takes {
    /// It goes out.
    Goes,
    /// The viewer is to have this layer and needs a whole picture of it.
    Waits,
    No,
}

/// What came of handing a packet to a viewer.
enum Forwarded {
    /// It was passed on, or was none of theirs.
    Done,
    /// They cannot take the codec it is in; said once of the m-line.
    Stuck(Mid),
    /// They are to be told which layer they are sent from here on, of which.
    Tells(Layer, Layers),
    /// A whole picture of its layer is needed for them.
    Waits,
}

/// How a video codec is named in [`Event::Codecs`].
fn codec_name(params: &PayloadParams) -> Option<String> {
    let spec = params.spec();
    match spec.codec {
        Codec::Vp8 => Some("VP8".into()),
        Codec::H264 => Some(format!(
            "H264 {:06x} {}",
            spec.format.profile_level_id.unwrap_or(0x42_00_1f),
            spec.format.packetization_mode.unwrap_or(0)
        )),
        _ => None,
    }
}

/// The payload type the remote side expects Opus on for the given m-line.
fn opus_pt(rtc: &Rtc, mid: Mid) -> Option<Pt> {
    let media = rtc.media(mid)?;
    let params = rtc.codec_config().params();
    media.remote_pts().iter().copied().find(|pt| {
        params
            .iter()
            .any(|p| p.pt() == *pt && p.spec().codec == Codec::Opus)
    })
}

/// The payload type on this connection for video encoded as `params`
/// describes, if the remote side accepted that codec on the m-line.
fn video_pt(rtc: &Rtc, mid: Mid, params: PayloadParams) -> Option<Pt> {
    let pt = rtc.codec_config().match_params(params)?.pt();
    rtc.media(mid)?.remote_pts().contains(&pt).then_some(pt)
}

#[cfg(test)]
#[path = "voice_clients.rs"]
mod clients;

#[cfg(test)]
mod tests {
    use super::*;

    const OFFER: &str = include_str!("../tests/fixtures/chrome_offer.sdp");

    async fn engine() -> Engine {
        let provider = str0m::crypto::from_feature_flags();
        let dtls_cert = provider.dtls_provider.generate_certificate().unwrap();
        provider.install_process_default();
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let addr = socket.local_addr().unwrap();
        let (events, _) = mpsc::unbounded_channel();
        Engine {
            stats: Arc::default(),
            socket: Arc::new(socket),
            candidates: vec![addr],
            peers: Vec::new(),
            events,
            dirty: false,
            queue: Vec::new(),
            dtls_cert,
            rates: Rates {
                screen: 2_500_000.0,
                camera: 312_500.0,
            },
            joins: 0,
            looked: Instant::now(),
        }
    }

    /// Deterministic mutations: cut, splice in hostile fragments, truncate,
    /// flip a byte.
    fn mutate(input: &str, seed: &mut u64) -> String {
        const JUNK: &[&str] = &[
            "",
            "\r\n",
            "a=",
            "m=video 9 UDP/TLS/RTP/SAVPF 96\r\n",
            "99999999999999999999",
            "-1",
            "a=mid:0\r\n",
            "a=group:BUNDLE 0 1 2\r\n",
            "a=ssrc-group:FID 1 2\r\n",
            "a=simulcast:send a;b\r\n",
            "a=rid:a send\r\n",
            "a=extmap:99999 x\r\n",
            "a=rtpmap:300 opus/0/0\r\n",
            "a=fmtp:111 x=1;x=1;x=1;x=1;x=1;x=1;x=1;x=1\r\n",
            "\u{10ffff}",
        ];
        let mut next = |n: usize| {
            *seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((*seed >> 33) as usize) % n.max(1)
        };
        let mut bytes = input.as_bytes().to_vec();
        for _ in 0..1 + next(4) {
            let pos = next(bytes.len());
            match next(4) {
                0 => {
                    let end = (pos + 1 + next(40)).min(bytes.len());
                    bytes.drain(pos..end);
                }
                1 => {
                    let junk = JUNK[next(JUNK.len())].as_bytes();
                    bytes.splice(pos..pos, junk.iter().copied());
                }
                2 => bytes.truncate(pos),
                _ => {
                    if let Some(b) = bytes.get_mut(pos) {
                        *b = next(256) as u8;
                    }
                }
            }
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }

    #[tokio::test]
    async fn a_real_browser_offer_is_accepted() {
        let mut engine = engine().await;
        let answer = engine.join(1, "u".into(), "c".into(), OFFER).unwrap();
        assert!(answer.contains("a=ice-lite"));
        assert!(answer.contains("opus"));
        assert_eq!(engine.peers.len(), 1);
    }

    /// A description names the streams and addresses a client has, a
    /// handful. One that names more is not parsed: each stream named would
    /// be kept and looked at on every step of the connection, without ever
    /// having sent a packet.
    #[tokio::test]
    async fn a_description_that_names_too_much_is_refused() {
        assert!(modest(OFFER));
        let named = |line: &dyn Fn(usize) -> String, n: usize| {
            let mut sdp = OFFER.to_owned();
            for i in 0..n {
                sdp.push_str(&line(i));
            }
            sdp
        };
        let stream = |i: usize| format!("a=ssrc:{} cname:x\r\n", 5000 + i);
        let group = |i: usize| format!("a=ssrc-group:FID {} {}\r\n", 7000 + 2 * i, 7001 + 2 * i);
        let candidate = |i: usize| {
            format!(
                "a=candidate:{i} 1 udp 1 192.0.2.1 {} typ host\r\n",
                1024 + i
            )
        };
        // The same line again and again names nothing more.
        assert!(modest(&named(&|_| stream(0), 5000)));
        assert!(modest(&named(&|_| candidate(0), 5000)));
        assert!(modest(&named(&stream, 8)));
        // Firefox names a stream in every section, also where it only
        // receives: a call with all its sections is still taken.
        assert!(modest(&named(&stream, 2 * MAX_LINES)));
        assert!(!modest(&named(&stream, MAX_SDP_STREAMS + 1)));
        assert!(!modest(&named(&group, MAX_SDP_STREAMS / 2 + 1)));
        assert!(!modest(&named(&candidate, MAX_SDP_CANDIDATES + 1)));
        // Layers: what a connection full of videos has, and not one line
        // that asks for thousands.
        let three = |_| "a=simulcast:send l;m;h\r\n".to_owned();
        assert!(modest(&named(&three, MAX_LINES / 4)));
        assert!(!modest(&named(&three, MAX_LINES)));
        let many: Vec<String> = (0..4000).map(|n| n.to_string()).collect();
        let many = format!("a=simulcast:recv {}\r\n", many.join(";"));
        assert!(!modest(&format!("{OFFER}{many}")));
        // Bare line feeds and carriage returns end a line as well.
        assert!(!modest(&named(&stream, 400).replace("\r\n", "\n")));
        assert!(!modest(&named(&stream, 400).replace("\r\n", "\r")));

        let mut engine = engine().await;
        let greedy = named(&stream, 4000);
        assert!(engine.join(1, "u".into(), "c".into(), &greedy).is_err());
        assert!(engine.peers.is_empty());
    }

    /// Whatever a client sends as SDP, the engine must reject or accept it,
    /// never crash: this is the part of the server that parses the most
    /// attacker-controlled input.
    #[tokio::test]
    async fn malformed_offers_and_answers_never_crash_the_engine() {
        let mut engine = engine().await;
        let mut seed = 42;
        let mut accepted = 0;
        for _ in 0..1500 {
            let offer = mutate(OFFER, &mut seed);
            if engine.join(1, "u".into(), "c".into(), &offer).is_ok() {
                accepted += 1;
                engine.drive();
            }
            engine.remove(1);
        }
        // The mutations are mild enough that a good share still parses, so
        // the code behind the parser is exercised too.
        assert!(
            accepted > 100,
            "only {accepted} mutated offers were accepted"
        );

        // A participant who asked to share a screen has a server offer
        // pending; feed it garbage answers.
        fn with_pending_offer(engine: &mut Engine) {
            engine.remove(1);
            engine.join(1, "a".into(), "c".into(), OFFER).unwrap();
            engine.handle_cmd(Cmd::VideoStart {
                video: Video::Screen,
                session: 1,
                audio: true,
                layers: None,
            });
            engine.drive();
            assert!(engine.peers[0].pending.is_some());
        }
        with_pending_offer(&mut engine);
        for _ in 0..800 {
            let answer = mutate(OFFER, &mut seed);
            engine.handle_cmd(Cmd::Answer {
                session: 1,
                sdp: answer,
            });
            engine.drive();
            // A bad answer ends the session, a tolerable one consumes the
            // offer; either way, set the stage again.
            if engine.peers.first().is_none_or(|p| p.pending.is_none()) {
                with_pending_offer(&mut engine);
            }
        }
    }

    /// An engine that tells what it emits.
    async fn engine_with_events() -> (Engine, mpsc::UnboundedReceiver<Event>) {
        let mut engine = engine().await;
        let (events, seen) = mpsc::unbounded_channel();
        engine.events = events;
        (engine, seen)
    }

    fn closed(seen: &mut mpsc::UnboundedReceiver<Event>) -> Vec<(SessionId, String)> {
        let mut out = Vec::new();
        while let Ok(event) = seen.try_recv() {
            if let Event::Closed {
                session, reason, ..
            } = event
            {
                out.push((session, reason));
            }
        }
        out
    }

    #[tokio::test]
    async fn a_connection_that_never_carries_anything_is_ended() {
        let (mut engine, mut seen) = engine_with_events().await;
        engine.join(1, "a".into(), "c".into(), OFFER).unwrap();
        engine.drive();
        assert_eq!(engine.peers.len(), 1, "given time to connect");
        // The offer was answered over the WebSocket and no packet ever
        // came: after the time allowed it is not kept.
        engine.peers[0].joined = Instant::now() - CONNECT_WITHIN;
        engine.drive();
        assert!(engine.peers.is_empty());
        assert_eq!(closed(&mut seen), [(1, "connection_lost".to_owned())]);
    }

    #[tokio::test]
    async fn an_offer_left_unanswered_ends_the_connection() {
        let (mut engine, mut seen) = engine_with_events().await;
        engine.join(1, "a".into(), "c".into(), OFFER).unwrap();
        engine.handle_cmd(Cmd::VideoStart {
            video: Video::Screen,
            session: 1,
            audio: false,
            layers: None,
        });
        engine.drive();
        let (_, since) = engine.peers[0].pending.as_mut().expect("an offer is out");
        *since = Instant::now() - ANSWER_WITHIN;
        engine.drive();
        assert!(engine.peers.is_empty());
        assert_eq!(closed(&mut seen), [(1, "negotiation_failed".to_owned())]);
    }

    #[tokio::test]
    async fn the_tracks_of_one_connection_have_an_end() {
        let (mut engine, mut seen) = engine_with_events().await;
        engine.join(1, "a".into(), "c".into(), OFFER).unwrap();
        engine.drive();
        // As many as allowed were added over time; the next ones do not fit.
        // (A screen with sound weighs five.)
        engine.peers[0].lines = MAX_LINES - 5;
        engine.handle_cmd(Cmd::VideoStart {
            video: Video::Screen,
            session: 1,
            audio: true,
            layers: None,
        });
        engine.drive();
        assert!(engine.peers.is_empty());
        assert_eq!(closed(&mut seen), [(1, "renegotiate".to_owned())]);
    }

    #[tokio::test]
    async fn a_person_has_one_connection_whatever_the_order_of_commands() {
        let (mut engine, _seen) = engine_with_events().await;
        let join = |session, user: &str| Cmd::Join {
            session,
            tag: 0,
            user: user.into(),
            channel: "c".into(),
            offer: OFFER.into(),
        };
        engine.handle_cmd(join(1, "a"));
        engine.handle_cmd(join(2, "b"));
        // The same person from another connection, with no leave in between.
        engine.handle_cmd(join(3, "a"));
        let sessions: Vec<SessionId> = engine.peers.iter().map(|p| p.session).collect();
        assert_eq!(sessions.len(), 2);
        assert!(
            sessions.contains(&2) && sessions.contains(&3),
            "{sessions:?}"
        );
    }

    #[tokio::test]
    async fn what_waits_for_someone_who_left_is_dropped() {
        let (mut engine, _seen) = engine_with_events().await;
        engine.join(1, "a".into(), "c".into(), OFFER).unwrap();
        engine.join(2, "b".into(), "c".into(), OFFER).unwrap();
        let origin = Published {
            session: 2,
            epoch: engine.peers[1].epoch,
            user: "b".into(),
            channel: "c".into(),
            voice: true,
            screen: None,
            camera: false,
        };
        engine.peers[0]
            .outs
            .push(TrackOut::new(&origin, Kind::Voice));
        // Session 2 leaves; its id comes back when the same connection
        // joins another channel, and must find nothing waiting for it here.
        engine.remove(2);
        assert!(engine.peers[0].outs.is_empty());
    }

    #[tokio::test]
    async fn a_connection_that_comes_back_is_not_the_one_that_left() {
        let (mut engine, _seen) = engine_with_events().await;
        engine.join(1, "a".into(), "c".into(), OFFER).unwrap();
        engine.join(2, "b".into(), "c".into(), OFFER).unwrap();
        let published = |engine: &Engine| Published {
            session: 2,
            epoch: engine.peers.iter().find(|p| p.session == 2).unwrap().epoch,
            user: "b".into(),
            channel: "c".into(),
            voice: true,
            screen: None,
            camera: false,
        };
        // Peer 1 has an open track for session 2 ...
        let mut out = TrackOut::new(&published(&engine), Kind::Voice);
        let mid = engine.peers[0].screen_mid_for_test();
        out.state = OutState::Open(mid);
        out.seq_base = Some(40_000);
        engine.peers[0].outs.push(out);
        // ... which leaves and joins again on the same session.
        engine.remove(2);
        engine.join(2, "b".into(), "c".into(), OFFER).unwrap();
        let again = published(&engine);
        engine.peers[0].negotiate(std::slice::from_ref(&again));
        // The old track is being stopped, and a new one is made for the new
        // connection: nothing of the old numbering is carried over.
        let outs = &engine.peers[0].outs;
        assert_eq!(outs.len(), 2, "one to stop, one to open");
        assert!(
            outs.iter()
                .any(|o| o.epoch != again.epoch && matches!(o.state, OutState::NegotiatingStop(_)))
        );
        assert!(outs.iter().any(|o| o.epoch == again.epoch
            && o.seq_base.is_none()
            && matches!(o.state, OutState::Negotiating(_))));
    }

    /// While someone is deafened they are sent no sound, and the sender's
    /// numbers run on. A receiver that sees them jump by 65536 or more
    /// decrypts nothing of that stream again (its count of wraps is off), so
    /// the one who talked through the pause stays silent for good.
    #[tokio::test]
    async fn a_long_pause_is_no_jump_in_the_numbers() {
        let (mut engine, _seen) = engine_with_events().await;
        engine.join(2, "b".into(), "c".into(), OFFER).unwrap();
        let published = Published {
            session: 2,
            epoch: engine.peers[0].epoch,
            user: "b".into(),
            channel: "c".into(),
            voice: true,
            screen: None,
            camera: false,
        };
        let mut out = TrackOut::new(&published, Kind::Voice);
        assert_eq!(out.number(5_000), Some(1));
        assert_eq!(out.number(5_001), Some(2));
        // Loss stays visible as a gap.
        assert_eq!(out.number(5_004), Some(5));
        // An hour of talk that was not forwarded.
        assert_eq!(out.number(185_004), Some(6));
        assert_eq!(out.number(185_005), Some(7));
        // What is older than the pause is not sent after it.
        assert_eq!(out.number(5_003), None);
        // A sender that makes every packet a jump gets a plain count.
        assert_eq!(out.number(u64::MAX), Some(8));
    }

    /// A datagram from a peer's address as `handle_datagram` takes it:
    /// whether it goes in, and if it does, whether it passed
    /// authentication (`heard`).
    fn offer_datagram(peer: &mut Peer, data: &[u8], now: Instant, heard: bool) -> bool {
        let Some(fresh) = peer.takes_stream(data, now) else {
            return false;
        };
        peer.heard = heard;
        if let Some(ssrc) = fresh {
            let declared = peer.knows_stream(ssrc);
            peer.tried_stream(ssrc, declared);
        }
        true
    }

    fn rtp(ssrc: u32) -> Vec<u8> {
        let mut packet = vec![0x80, 111, 0, 1, 0, 0, 0, 0];
        packet.extend(ssrc.to_be_bytes());
        packet
    }

    #[tokio::test]
    async fn a_peer_starts_only_so_many_streams() {
        let (mut engine, _seen) = engine_with_events().await;
        engine.join(1, "a".into(), "c".into(), OFFER).unwrap();
        let peer = &mut engine.peers[0];
        let now = Instant::now();
        let take = |peer: &mut Peer, data: &[u8], now| offer_datagram(peer, data, now, true);
        // Thirty-two at once, then no more new ones ...
        for ssrc in 1..=32 {
            assert!(take(peer, &rtp(ssrc), now), "{ssrc}");
        }
        assert!(!take(peer, &rtp(33), now));
        // ... while those it has go on, and so does what is not RTP.
        assert!(take(peer, &rtp(7), now));
        assert!(take(
            peer,
            &[0, 1, 0, 0, 0x21, 0x12, 0xa4, 0x42, 9, 9, 9, 9],
            now
        ));
        let mut rtcp = rtp(99);
        rtcp[1] = 200;
        assert!(take(peer, &rtcp, now));
        // Two seconds later one more may start.
        assert!(take(peer, &rtp(33), now + Duration::from_secs(2)));
        assert!(!take(peer, &rtp(34), now + Duration::from_secs(2)));
    }

    // fix-03: voice. R04-4: someone who forges a participant's address can
    // send datagrams that look like RTP under new stream ids. They do not
    // pass authentication, and must not use up the streams the participant
    // may start; nor may what the library keeps for them grow.
    #[tokio::test]
    async fn forged_streams_do_not_use_up_a_peers_allowance() {
        let (mut engine, _seen) = engine_with_events().await;
        engine.join(1, "a".into(), "c".into(), OFFER).unwrap();
        let peer = &mut engine.peers[0];
        let now = Instant::now();
        for ssrc in 1000..1040 {
            assert!(offer_datagram(peer, &rtp(ssrc), now, false), "{ssrc}");
        }
        assert!(peer.on_trial.len() <= ON_TRIAL, "{}", peer.on_trial.len());
        assert!(peer.streams.is_empty());
        // The participant's own new streams, which authenticate, all start.
        for ssrc in 1..=32 {
            assert!(offer_datagram(peer, &rtp(ssrc), now, true), "{ssrc}");
        }
        assert_eq!(peer.streams.len(), 32);
        assert!(!offer_datagram(peer, &rtp(33), now, true));
    }

    #[tokio::test]
    async fn what_breaks_one_connection_costs_that_connection() {
        let (mut engine, mut seen) = engine_with_events().await;
        engine.join(1, "a".into(), "c".into(), OFFER).unwrap();
        engine.join(2, "b".into(), "c".into(), OFFER).unwrap();
        // Something a participant sent makes the code handling it panic
        // (a number running over, say, now that this is checked).
        let out: Option<()> = contain(&mut engine.peers[0], |_| panic!("made up for the test"));
        assert_eq!(out, None);
        engine.drive();
        // That participant is disconnected and told to come again; the
        // other one noticed nothing.
        let left: Vec<SessionId> = engine.peers.iter().map(|p| p.session).collect();
        assert_eq!(left, [2]);
        assert_eq!(closed(&mut seen), [(1, "server_error".to_owned())]);
    }

    #[tokio::test]
    async fn a_share_that_stopped_is_watched_by_nobody() {
        let (mut engine, _seen) = engine_with_events().await;
        engine.join(1, "a".into(), "c".into(), OFFER).unwrap();
        engine.join(2, "b".into(), "c".into(), OFFER).unwrap();
        let watch = || Cmd::Watch {
            session: 1,
            origin: 2,
            video: Video::Screen,
            watch: true,
            layer: Layer::High,
        };
        // A screen nobody shares cannot be watched ahead of time.
        engine.handle_cmd(watch());
        assert!(engine.peers[0].watching.is_empty());
        engine.handle_cmd(Cmd::VideoStart {
            video: Video::Screen,
            session: 2,
            audio: false,
            layers: None,
        });
        engine.handle_cmd(watch());
        assert!(engine.peers[0].watching.contains_key(&(2, Video::Screen)));
        engine.handle_cmd(Cmd::VideoStop {
            session: 2,
            video: Video::Screen,
        });
        // The next share of 2 is not sent to 1 unasked.
        assert!(engine.peers[0].watching.is_empty());
    }

    #[test]
    fn an_empty_packet_is_not_free() {
        let now = Instant::now();
        let mut budget = Budget::new(AUDIO_RATE, now);
        let mut passed = 0;
        for _ in 0..100_000 {
            if budget.allow(PACKET_OVERHEAD, now) {
                passed += 1;
            }
        }
        // 640 kbit/s buys some 1250 packets with nothing in them, not any number.
        assert_eq!(passed, (AUDIO_RATE as usize) / PACKET_OVERHEAD);
    }

    #[test]
    fn screen_stream_ids_are_legal_and_reversible() {
        use schatter_proto::base64url;
        assert_eq!(base64url(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64url(b"fo"), "Zm8");
        assert_eq!(base64url(&[0xfb, 0xff]), "-_8");

        let user = "ab".repeat(32);
        let id = screen_stream_id(&user);
        assert!(id.len() <= 64, "stream ids are limited to 64 characters");
        assert!(
            id.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        );
        assert_eq!(id, format!("screen-{}", base64url(&[0xab; 32])));
    }

    #[test]
    fn a_viewer_who_keeps_asking_for_keyframes_waits_longer_each_time() {
        let start = Instant::now();
        let at = |secs: u64| start + Duration::from_secs(secs);
        let mut asks = Asks::default();
        // Asking twice a second for two minutes, as a viewer on a link
        // that cannot carry the stream does.
        let passed: Vec<u64> = (0..240)
            .filter(|half| asks.allow(start + Duration::from_millis(half * 500)))
            .map(|half| half / 2)
            .collect();
        assert_eq!(passed, [0, 2, 6, 14, 30, 60, 90]);
        // After a quiet minute the next request goes through at once, and
        // so does one two seconds later: a single lost picture costs nothing.
        assert!(asks.allow(at(180)));
        assert!(!asks.allow(at(181)));
        assert!(asks.allow(at(182)));
    }

    #[test]
    fn a_refused_keyframe_request_passes_when_the_loss_is_not_the_viewers_own() {
        let now = Instant::now();
        let ago = |ms: u64| Some(now - Duration::from_millis(ms));
        // The only viewer: nobody else pays, but not more often than every two seconds.
        assert!(refused_anyway(true, None, None, now));
        assert!(refused_anyway(true, None, ago(2000), now));
        assert!(!refused_anyway(true, None, ago(1900), now));
        // Among others: only when another viewer just asked as well.
        assert!(!refused_anyway(false, None, None, now));
        assert!(!refused_anyway(false, ago(2000), None, now));
        assert!(refused_anyway(false, ago(300), ago(5000), now));
        assert!(!refused_anyway(false, ago(300), ago(1000), now));
    }

    #[test]
    fn upstream_budget_caps_the_rate() {
        let start = Instant::now();
        let mut budget = Budget::new(1000.0, start);
        // A burst of one second's worth passes, then it is cut off.
        assert!(budget.allow(600, start));
        assert!(budget.allow(400, start));
        assert!(!budget.allow(1, start));
        // Half a second later, half the budget is back.
        let later = start + Duration::from_millis(500);
        assert!(budget.allow(500, later));
        assert!(!budget.allow(100, later));
    }

    // fix-03: voice.

    /// R24-5: people who joined together have neighbouring session
    /// numbers. Their connections must not start over a line apart, which
    /// is one join apart: the thresholds are spread.
    #[test]
    fn neighbouring_sessions_do_not_start_over_together() {
        let near = (1..=240u64)
            .filter(|n| stagger(*n).abs_diff(stagger(n + 1)) <= 1)
            .count();
        assert!(
            near < 60,
            "{near} of 240 neighbours start over within a line of each other"
        );
        // Still between 105 and 128 lines.
        assert!((0..10_000u64).all(|n| stagger(n) < 24));
        assert!((0..24).all(|k| (0..10_000u64).any(|n| stagger(n) == k)));
    }

    /// R04-3: a new capture on the tracks of the last goes out after what
    /// was sent, in its own numbers, and in whatever codec it comes in.
    #[test]
    fn a_new_capture_goes_on_where_the_last_ended() {
        let published = Published {
            session: 1,
            epoch: 1,
            user: "a".into(),
            channel: "c".into(),
            voice: true,
            screen: Some(true),
            camera: false,
        };
        let mut out = TrackOut::new(&published, Kind::ScreenVideo);
        assert_eq!(out.number(40_000), Some(1));
        assert_eq!(out.number(40_009), Some(10));
        out.pt = Some((Pt::from(96), Pt::from(102)));
        out.told = true;
        out.carry_on();
        // The new capture counts from somewhere else, lower too.
        assert_eq!(out.number(7), Some(11));
        assert_eq!(out.number(8), Some(12));
        assert_eq!(out.pt, None);
        assert!(!out.told);
        // Again, before anything of the last arrived: nothing is reused.
        out.carry_on();
        out.carry_on();
        assert_eq!(out.number(60_000), Some(13));
    }

    /// A capture stamps its packets from a start picked at random, so a new
    /// one is as often behind the last as ahead of it. A receiver takes a
    /// track for one run of time and throws away as old what is stamped
    /// earlier than what it had: the picture of the viewers who were there
    /// before the change stood still, every other time.
    #[test]
    fn a_new_capture_goes_on_in_time_where_the_last_ended() {
        let published = Published {
            session: 1,
            epoch: 1,
            user: "a".into(),
            channel: "c".into(),
            voice: true,
            screen: Some(true),
            camera: false,
        };
        let rate = Kind::ScreenVideo.clock_rate();
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        // Later, as a receiver counts in 32 bits.
        let later = |a: u32, b: u32| a != b && a.wrapping_sub(b) < 1 << 31;

        let mut out = TrackOut::new(&published, Kind::ScreenVideo);
        // One capture goes out as it is stamped, wherever it starts.
        assert_eq!(out.stamp(4_000_000_000, rate, at(0)), 4_000_000_000);
        assert_eq!(out.stamp(4_000_003_000, rate, at(33)), 4_000_003_000);
        // So does a packet that comes late, and it is not the last in time.
        assert_eq!(out.stamp(4_000_000_000, rate, at(40)), 4_000_000_000);

        // The next capture counts from far behind. Half a second after the
        // last picture its first one goes out, stamped half a second later.
        out.carry_on();
        let first = out.stamp(1_000, rate, at(533));
        assert_eq!(first, 4_000_003_000 + 45_000);
        // The packets of one picture share a stamp, and the next picture
        // keeps its distance.
        assert_eq!(out.stamp(1_000, rate, at(534)), first);
        assert_eq!(out.stamp(4_000, rate, at(566)), first + 3_000);

        // One that counts from far ahead goes on from here as well, and is
        // later than the last even when no time has passed at all.
        out.carry_on();
        let second = out.stamp(3_000_000_000, rate, at(566));
        assert_eq!(second, first + 3_001);
        // Twice before anything arrived is once.
        out.carry_on();
        out.carry_on();
        let third = out.stamp(77, rate, at(1_566));
        assert_eq!(third, second + 90_000);

        // The count runs over the end of its 32 bits like any other.
        let mut out = TrackOut::new(&published, Kind::ScreenVideo);
        assert_eq!(out.stamp(u32::MAX - 10, rate, at(0)), u32::MAX - 10);
        out.carry_on();
        let over = out.stamp(2_000_000_000, rate, at(1_000));
        assert_eq!(over, 89_989);
        assert!(later(over, u32::MAX - 10));
        assert_eq!(out.stamp(2_000_003_000, rate, at(1_033)), 92_989);

        // However long nothing went out (a viewer who was deafened hears
        // nothing of a share's sound), what comes next is later, not so far
        // on that it would count as earlier.
        let mut out = TrackOut::new(&published, Kind::ScreenAudio);
        let rate = Kind::ScreenAudio.clock_rate();
        assert_eq!(out.stamp(500, rate, at(0)), 500);
        out.carry_on();
        let next = out.stamp(3_000_000_000, rate, at(7 * 24 * 3_600_000));
        assert_eq!(next, 500 + (1 << 30));
        assert!(later(next, 500));

        // The stamp is the sender's to choose: none of them is a number
        // that runs over here, before or after a new capture.
        for (i, time) in [0, 1, 1 << 31, u32::MAX, 0, u32::MAX]
            .into_iter()
            .enumerate()
        {
            let before = out.stamp_last.map(|(last, _)| last);
            if i % 2 == 0 {
                out.carry_on();
            }
            let sent = out.stamp(time, rate, at(7 * 24 * 3_600_000 + i as u64));
            if i % 2 == 0 {
                assert!(before.is_some_and(|before| later(sent, before)));
            }
        }

        // A track nothing was sent on has nothing to go on from.
        let mut out = TrackOut::new(&published, Kind::ScreenVideo);
        out.carry_on();
        assert_eq!(out.stamp(123_456, 90_000, at(0)), 123_456);
        assert_eq!(out.stamp(126_456, 90_000, at(33)), 126_456);
    }

    /// R04-5: SDP waits for the engine only up to a cap; what it takes
    /// makes room again.
    #[test]
    fn sdp_waiting_for_the_engine_is_capped() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let handle = VoiceHandle {
            tx,
            stats: Arc::default(),
            queued: Arc::new(AtomicUsize::new(0)),
        };
        let answer = "a".repeat(128 * 1024);
        let mut sent = 0;
        while handle.has_room(answer.len()) {
            handle.send(Cmd::Answer {
                session: 1,
                sdp: answer.clone(),
            });
            sent += 1;
            assert!(sent <= 1000, "never full");
        }
        assert_eq!(sent, MAX_QUEUED_SDP / answer.len());
        // Small commands are not held back.
        assert!(handle.has_room(0));
        // The engine takes one: there is room for one more.
        let cmd = rx.try_recv().unwrap();
        handle.queued.fetch_sub(sdp_bytes(&cmd), Ordering::Relaxed);
        assert!(handle.has_room(answer.len()));
    }

    /// R04-6: what is not SDP is told apart before anyone hears of a join.
    #[test]
    fn an_offer_is_sdp() {
        assert!(is_offer(OFFER));
        assert!(!is_offer("x"));
        assert!(!is_offer(""));
    }
}
