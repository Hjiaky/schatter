//! Real WebRTC peers (str0m, as in `server/tests/rtc.rs`): one that sits in
//! a voice channel and counts the m-lines the server puts in its offers,
//! and one that goes in and out as fast as its budget lets it.

use std::net::{Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use futures_util::StreamExt;
use serde_json::{Value, json};
use str0m::change::{SdpAnswer, SdpOffer, SdpPendingOffer};
use str0m::media::{Direction, MediaKind};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, Input, Output, Rtc};
use tokio::net::UdpSocket;
use tokio_tungstenite::tungstenite::Message;

use crate::client::Client;

pub struct VoicePeer {
    pub c: Client,
    rtc: Rtc,
    socket: UdpSocket,
    local: SocketAddr,
    pending: Option<SdpPendingOffer>,
    pub connected: bool,
    /// m-lines in the last offer or answer from the server.
    pub lines: usize,
    pub offers: usize,
    /// (seconds since start, reason, lines at that moment)
    pub closed: Vec<(f64, String, usize)>,
    pub errors: Vec<Value>,
    pub answered: bool,
    pub frames: usize,
}

impl VoicePeer {
    pub async fn new(c: Client) -> Result<VoicePeer> {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let local = socket.local_addr()?;
        Ok(VoicePeer {
            c,
            rtc: fresh_rtc(local),
            socket,
            local,
            pending: None,
            connected: false,
            lines: 0,
            offers: 0,
            closed: Vec::new(),
            errors: Vec::new(),
            answered: false,
            frames: 0,
        })
    }

    pub async fn join(&mut self, channel: &str) -> Result<()> {
        self.rtc = fresh_rtc(self.local);
        self.connected = false;
        self.answered = false;
        let mut change = self.rtc.sdp_api();
        change.add_media(MediaKind::Audio, Direction::SendOnly, None, None, None);
        let (offer, pending) = change.apply().context("offer")?;
        self.pending = Some(pending);
        self.c
            .send(&json!({"t": "voice_join", "channel": channel, "sdp": offer.to_sdp_string()}))
            .await
    }

    pub async fn leave(&mut self) -> Result<()> {
        self.pending = None;
        self.connected = false;
        self.c.send(&json!({"t": "voice_leave"})).await
    }

    /// Runs signalling and ICE for `time`.
    pub async fn run(&mut self, time: Duration, t0: Instant) -> Result<()> {
        let end = tokio::time::Instant::now() + time;
        let mut buf = vec![0u8; 2000];
        loop {
            let wake = self.poll();
            if tokio::time::Instant::now() >= end {
                return Ok(());
            }
            let wake = tokio::time::Instant::from_std(wake).min(end);
            tokio::select! {
                r = self.socket.recv_from(&mut buf) => {
                    let (n, source) = r?;
                    if let Ok(recv) = Receive::new(Protocol::Udp, source, self.local, &buf[..n]) {
                        let _ = self.rtc.handle_input(Input::Receive(Instant::now(), recv));
                    }
                }
                frame = self.c.ws.next() => {
                    let frame = frame.context("ws closed")??;
                    if let Message::Text(text) = frame {
                        self.frames += 1;
                        let v: Value = serde_json::from_str(text.as_str())?;
                        self.signal(v, t0).await?;
                    }
                }
                _ = tokio::time::sleep_until(wake) => {
                    let _ = self.rtc.handle_input(Input::Timeout(Instant::now()));
                }
            }
        }
    }

    fn poll(&mut self) -> Instant {
        loop {
            match self.rtc.poll_output() {
                Ok(Output::Timeout(at)) => return at,
                Ok(Output::Transmit(t)) => {
                    let _ = self.socket.try_send_to(&t.contents, t.destination);
                }
                Ok(Output::Event(Event::Connected)) => self.connected = true,
                Ok(Output::Event(_)) => {}
                Err(_) => return Instant::now() + Duration::from_millis(50),
            }
        }
    }

    async fn signal(&mut self, v: Value, t0: Instant) -> Result<()> {
        match v["t"].as_str() {
            Some("voice_answer") => {
                let sdp = v["sdp"].as_str().unwrap_or("");
                self.lines = count_lines(sdp);
                if let (Some(p), Ok(a)) = (self.pending.take(), SdpAnswer::from_sdp_string(sdp)) {
                    let _ = self.rtc.sdp_api().accept_answer(p, a);
                }
                self.answered = true;
            }
            Some("voice_offer") => {
                let sdp = v["sdp"].as_str().unwrap_or("");
                self.offers += 1;
                self.lines = count_lines(sdp);
                if let Ok(offer) = SdpOffer::from_sdp_string(sdp)
                    && let Ok(answer) = self.rtc.sdp_api().accept_offer(offer)
                {
                    self.c
                        .send(&json!({"t": "voice_sdp", "sdp": answer.to_sdp_string()}))
                        .await?;
                }
            }
            Some("voice_closed") => {
                let reason = v["reason"].as_str().unwrap_or("").to_owned();
                self.closed
                    .push((t0.elapsed().as_secs_f64(), reason, self.lines));
                self.connected = false;
            }
            Some("error") => self.errors.push(v),
            _ => {}
        }
        Ok(())
    }
}

fn fresh_rtc(local: SocketAddr) -> Rtc {
    let mut rtc = Rtc::builder()
        .clear_codecs()
        .enable_opus(true, false)
        .enable_vp8(true)
        .enable_h264(true)
        .build(Instant::now());
    rtc.add_local_candidate(Candidate::host(local, "udp").unwrap());
    rtc
}

fn count_lines(sdp: &str) -> usize {
    sdp.lines().filter(|l| l.starts_with("m=")).count()
}
