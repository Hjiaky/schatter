//! Voice engine: a selective forwarding unit (SFU) on a single UDP port.
//!
//! Every participant has one WebRTC connection to the server carrying their
//! microphone upstream and one downstream track per other participant in the
//! channel. The server never decodes or mixes audio: Opus RTP packets are
//! forwarded as they arrive, so the added latency is one network hop.
//!
//! The engine is sans-IO ([`str0m`]) and owns all connections on one task.
//! It knows nothing about WebSockets or permissions; it receives [`Cmd`]s and
//! emits [`Event`]s keyed by session id.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use str0m::change::{SdpAnswer, SdpOffer, SdpPendingOffer};
use str0m::format::Codec;
use str0m::media::{Direction, MediaKind, Mid, Pt};
use str0m::net::{Protocol, Receive};
use str0m::rtp::{ExtensionValues, RtpPacket, RtpWrite, SeqNo};
use str0m::{Candidate, Event as RtcEvent, IceConnectionState, Input, Output, Rtc};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tracing::{debug, info, warn};

pub type SessionId = u64;

#[derive(Debug)]
pub enum Cmd {
    Join {
        session: SessionId,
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
    /// Deafened participants are not sent any audio.
    SetDeafened {
        session: SessionId,
        deafened: bool,
    },
}

#[derive(Debug)]
pub enum Event {
    /// Answer to the offer in [`Cmd::Join`].
    Answer { session: SessionId, sdp: String },
    /// Server-initiated renegotiation.
    Offer { session: SessionId, sdp: String },
    /// The connection ended without a [`Cmd::Leave`].
    Closed { session: SessionId, reason: String },
}

#[derive(Clone)]
pub struct VoiceHandle {
    tx: mpsc::UnboundedSender<Cmd>,
}

impl VoiceHandle {
    pub fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(cmd);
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

/// Binds the UDP socket and spawns the engine task.
pub async fn start(
    port: u16,
    ips: Vec<IpAddr>,
    events: mpsc::UnboundedSender<Event>,
) -> Result<VoiceHandle> {
    str0m::crypto::from_feature_flags().install_process_default();

    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port))
        .await
        .with_context(|| format!("binding voice UDP port {port}"))?;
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
    let engine = Engine {
        socket: Arc::new(socket),
        candidates,
        peers: Vec::new(),
        events,
    };
    tokio::spawn(engine.run(rx));
    Ok(VoiceHandle { tx })
}

struct Engine {
    socket: Arc<UdpSocket>,
    /// Advertised addresses. The first one doubles as the nominal local
    /// address of every datagram: all candidates share the one socket.
    candidates: Vec<SocketAddr>,
    peers: Vec<Peer>,
    events: mpsc::UnboundedSender<Event>,
}

struct Peer {
    session: SessionId,
    user: String,
    channel: String,
    rtc: Rtc,
    /// A server offer the client has not answered yet.
    pending: Option<SdpPendingOffer>,
    /// The m-line carrying this peer's microphone, once negotiated.
    mid_in: Option<Mid>,
    outs: Vec<TrackOut>,
    deafened: bool,
    close_reason: Option<String>,
}

/// A downstream track: audio of `origin` forwarded to the owning peer.
struct TrackOut {
    origin: SessionId,
    origin_user: String,
    state: OutState,
    pt: Option<Pt>,
    /// Sequence number of the first forwarded packet, to rebase onto a stream
    /// that starts near zero for this receiver.
    seq_base: Option<u64>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum OutState {
    ToOpen,
    Negotiating(Mid),
    Open(Mid),
    ToStop(Mid),
    NegotiatingStop(Mid),
}

/// Something a peer produced that concerns other peers.
enum Propagated {
    TrackOpen {
        session: SessionId,
    },
    Rtp {
        session: SessionId,
        packet: Box<RtpPacket>,
    },
}

const MAX_BATCH: usize = 64;

impl Engine {
    async fn run(mut self, mut rx: mpsc::UnboundedReceiver<Cmd>) {
        let socket = self.socket.clone();
        let mut buf = vec![0u8; 2000];
        loop {
            let deadline = self.drive();
            let sleep = tokio::time::sleep_until(deadline.into());
            tokio::select! {
                cmd = rx.recv() => match cmd {
                    Some(cmd) => self.handle_cmd(cmd),
                    None => break,
                },
                res = socket.recv_from(&mut buf) => {
                    match res {
                        Ok((n, source)) => self.handle_datagram(source, &buf[..n]),
                        Err(e) => debug!("voice socket recv: {e}"),
                    }
                    // Drain what is already queued before doing a full drive.
                    for _ in 1..MAX_BATCH {
                        match socket.try_recv_from(&mut buf) {
                            Ok((n, source)) => self.handle_datagram(source, &buf[..n]),
                            Err(_) => break,
                        }
                    }
                }
                _ = sleep => {}
            }
            let now = Instant::now();
            for peer in &mut self.peers {
                peer.input(Input::Timeout(now));
            }
        }
    }

    fn handle_cmd(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Join {
                session,
                user,
                channel,
                offer,
            } => {
                // A session has at most one voice connection.
                self.remove(session);
                match self.join(session, user, channel, &offer) {
                    Ok(answer) => self.emit(Event::Answer {
                        session,
                        sdp: answer,
                    }),
                    Err(e) => {
                        warn!("voice join failed for session {session}: {e:#}");
                        self.emit(Event::Closed {
                            session,
                            reason: "negotiation_failed".into(),
                        });
                    }
                }
            }
            Cmd::Answer { session, sdp } => {
                if let Some(peer) = self.peers.iter_mut().find(|p| p.session == session) {
                    peer.accept_answer(&sdp);
                }
            }
            Cmd::Leave { session } => self.remove(session),
            Cmd::SetDeafened { session, deafened } => {
                if let Some(peer) = self.peers.iter_mut().find(|p| p.session == session) {
                    peer.deafened = deafened;
                }
            }
        }
    }

    fn join(
        &mut self,
        session: SessionId,
        user: String,
        channel: String,
        offer: &str,
    ) -> Result<String> {
        let mut rtc = Rtc::builder()
            .set_ice_lite(true)
            .set_rtp_mode(true)
            .clear_codecs()
            .enable_opus(true, false)
            .build(Instant::now());
        for addr in &self.candidates {
            let candidate = Candidate::host(*addr, "udp").context("creating host candidate")?;
            rtc.add_local_candidate(candidate);
        }
        let offer = SdpOffer::from_sdp_string(offer).context("parsing offer")?;
        let answer = rtc
            .sdp_api()
            .accept_offer(offer)
            .context("accepting offer")?;

        // Subscribe the newcomer to everyone already talking in the channel.
        let outs = self
            .peers
            .iter()
            .filter(|p| p.channel == channel && p.mid_in.is_some())
            .map(|p| TrackOut::new(p.session, p.user.clone()))
            .collect();

        self.peers.push(Peer {
            session,
            user,
            channel,
            rtc,
            pending: None,
            mid_in: None,
            outs,
            deafened: false,
            close_reason: None,
        });
        Ok(answer.to_sdp_string())
    }

    fn remove(&mut self, session: SessionId) {
        if let Some(idx) = self.peers.iter().position(|p| p.session == session) {
            let mut peer = self.peers.swap_remove(idx);
            peer.rtc.disconnect();
        }
        // Downstream tracks of this peer are stopped by `negotiate`.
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
        if let Some(peer) = self.peers.iter_mut().find(|p| p.rtc.accepts(&input)) {
            peer.input(input);
        }
    }

    /// Runs every connection until it has nothing more to do and returns when
    /// the engine next needs to wake up.
    fn drive(&mut self) -> Instant {
        loop {
            self.negotiate();

            let mut deadline = Instant::now() + Duration::from_millis(250);
            let mut queue = Vec::new();
            for peer in &mut self.peers {
                let t = peer.poll(&self.socket, &mut queue);
                deadline = deadline.min(t);
            }

            self.reap();

            if queue.is_empty() {
                return deadline;
            }
            for item in queue {
                self.propagate(item);
            }
        }
    }

    fn propagate(&mut self, item: Propagated) {
        match item {
            Propagated::TrackOpen { session } => {
                let Some(origin) = self.peers.iter().find(|p| p.session == session) else {
                    return;
                };
                let (channel, user) = (origin.channel.clone(), origin.user.clone());
                for peer in &mut self.peers {
                    if peer.session != session
                        && peer.channel == channel
                        && !peer.outs.iter().any(|o| o.origin == session)
                    {
                        peer.outs.push(TrackOut::new(session, user.clone()));
                    }
                }
            }
            Propagated::Rtp { session, packet } => {
                let Some(channel) = self
                    .peers
                    .iter()
                    .find(|p| p.session == session)
                    .map(|p| p.channel.clone())
                else {
                    return;
                };
                let now = Instant::now();
                for peer in &mut self.peers {
                    if peer.session != session && peer.channel == channel && !peer.deafened {
                        peer.forward(session, &packet, now);
                    }
                }
            }
        }
    }

    /// Starts an SDP renegotiation for every peer whose set of downstream
    /// tracks changed and who is not already mid-negotiation.
    fn negotiate(&mut self) {
        let publishing: HashSet<SessionId> = self
            .peers
            .iter()
            .filter(|p| p.mid_in.is_some())
            .map(|p| p.session)
            .collect();

        let mut offers = Vec::new();
        for peer in &mut self.peers {
            if let Some(sdp) = peer.negotiate(&publishing) {
                offers.push(Event::Offer {
                    session: peer.session,
                    sdp,
                });
            }
        }
        for offer in offers {
            self.emit(offer);
        }
    }

    fn reap(&mut self) {
        let mut i = 0;
        while i < self.peers.len() {
            if self.peers[i].rtc.is_alive() {
                i += 1;
                continue;
            }
            let peer = self.peers.swap_remove(i);
            debug!("voice session {} closed", peer.session);
            self.emit(Event::Closed {
                session: peer.session,
                reason: peer
                    .close_reason
                    .unwrap_or_else(|| "connection_lost".into()),
            });
        }
    }

    fn emit(&self, event: Event) {
        let _ = self.events.send(event);
    }
}

impl TrackOut {
    fn new(origin: SessionId, origin_user: String) -> Self {
        Self {
            origin,
            origin_user,
            state: OutState::ToOpen,
            pt: None,
            seq_base: None,
        }
    }
}

impl Peer {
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

    /// Polls the connection until it asks to be woken later.
    fn poll(&mut self, socket: &UdpSocket, queue: &mut Vec<Propagated>) -> Instant {
        loop {
            if !self.rtc.is_alive() {
                return Instant::now();
            }
            match self.rtc.poll_output() {
                Ok(Output::Transmit(t)) => {
                    // Voice is real-time: if the socket is full, drop.
                    let _ = socket.try_send_to(&t.contents, t.destination);
                }
                Ok(Output::Timeout(t)) => return t,
                Ok(Output::Event(event)) => match event {
                    RtcEvent::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                        self.kill("connection_lost");
                    }
                    RtcEvent::MediaAdded(media) => {
                        if media.kind == MediaKind::Audio
                            && self.mid_in.is_none()
                            && !self.outs.iter().any(|o| o.mid() == Some(media.mid))
                        {
                            self.mid_in = Some(media.mid);
                            queue.push(Propagated::TrackOpen {
                                session: self.session,
                            });
                        }
                    }
                    RtcEvent::RtpPacket(packet) => {
                        queue.push(Propagated::Rtp {
                            session: self.session,
                            packet: Box::new(packet),
                        });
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

    fn negotiate(&mut self, publishing: &HashSet<SessionId>) -> Option<String> {
        if self.pending.is_some() || !self.rtc.is_alive() {
            return None;
        }

        // Tracks whose source is gone: stop them, or forget them if they were
        // never offered.
        self.outs
            .retain(|o| o.state != OutState::ToOpen || publishing.contains(&o.origin));
        for out in &mut self.outs {
            if let OutState::Open(mid) = out.state
                && !publishing.contains(&out.origin)
            {
                out.state = OutState::ToStop(mid);
            }
        }

        if !self
            .outs
            .iter()
            .any(|o| matches!(o.state, OutState::ToOpen | OutState::ToStop(_)))
        {
            return None;
        }

        let mut change = self.rtc.sdp_api();
        for out in &mut self.outs {
            match out.state {
                OutState::ToOpen => {
                    // The stream id tells the receiving client whose voice
                    // this track carries.
                    let mid = change.add_media(
                        MediaKind::Audio,
                        Direction::SendOnly,
                        Some(out.origin_user.clone()),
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

        let Some((offer, pending)) = change.apply() else {
            // Nothing was actually changed; roll the states back.
            for out in &mut self.outs {
                out.state = match out.state {
                    OutState::Negotiating(_) => OutState::ToOpen,
                    OutState::NegotiatingStop(mid) => OutState::ToStop(mid),
                    s => s,
                };
            }
            return None;
        };
        self.pending = Some(pending);
        Some(offer.to_sdp_string())
    }

    fn accept_answer(&mut self, sdp: &str) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        let result = SdpAnswer::from_sdp_string(sdp)
            .map_err(|e| e.to_string())
            .and_then(|answer| {
                self.rtc
                    .sdp_api()
                    .accept_answer(pending, answer)
                    .map_err(|e| e.to_string())
            });
        if let Err(e) = result {
            debug!("voice session {} bad answer: {e}", self.session);
            self.kill("negotiation_failed");
            return;
        }
        for out in &mut self.outs {
            if let OutState::Negotiating(mid) = out.state {
                out.state = OutState::Open(mid);
            }
        }
        self.outs
            .retain(|o| !matches!(o.state, OutState::NegotiatingStop(_)));
    }

    /// Forwards one RTP packet from `origin` on the matching downstream track.
    fn forward(&mut self, origin: SessionId, packet: &RtpPacket, now: Instant) {
        let Some(out) = self.outs.iter_mut().find(|o| o.origin == origin) else {
            return;
        };
        let OutState::Open(mid) = out.state else {
            return;
        };

        if out.pt.is_none() {
            out.pt = opus_pt(&self.rtc, mid);
        }
        let Some(pt) = out.pt else {
            return;
        };

        // Keep gaps (so the receiver conceals loss) but start near zero.
        let seq_in: u64 = *packet.seq_no;
        let base = *out.seq_base.get_or_insert(seq_in);
        let Some(offset) = seq_in.checked_sub(base) else {
            return; // older than the first packet we forwarded
        };
        let seq_no: SeqNo = (offset + 1).into();

        // Only the audio level survives the hop; transport extensions are
        // specific to each connection.
        let ext = ExtensionValues {
            audio_level: packet.header.ext_vals.audio_level,
            voice_activity: packet.header.ext_vals.voice_activity,
            ..Default::default()
        };

        let mut api = self.rtc.direct_api();
        let Some(stream) = api.stream_tx_by_mid(mid, None) else {
            return;
        };
        stream.write_rtp(
            RtpWrite::new(
                pt,
                seq_no,
                packet.header.timestamp,
                now,
                packet.payload.clone(),
            )
            .marker(packet.header.marker)
            .ext_vals(ext),
        );
    }
}

impl TrackOut {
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
