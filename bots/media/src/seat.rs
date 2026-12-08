//! A bot's place in a voice channel: joined, deafened, sharing if it
//! shows a picture, and joined again by itself when the call goes.
//!
//! The core does not rejoin (`docs/ARCHITECTURE.md` → "The Rust core");
//! a bot that plays all evening must. A call that broke, or that the
//! server started over (`renegotiate`), is joined again after a wait
//! that doubles (1 s up to 30 s), and a share is started again; a call
//! ended on purpose (removed, moved to another device, no access, the
//! channel gone) is not. After [`MAX_TRIES`] tries in a row that did not
//! stay up for [`STAYED`], the seat gives up.
//!
//! A bot that plays never listens, so the seat deafens itself as soon as it
//! has joined: the server then adds no line for whoever arrives (it ends
//! a connection that has too many, `docs/ARCHITECTURE.md` → "Voice"), and
//! sends it no sound. Each join and each share costs the member's `voice`
//! budget (10, then one per 10 s), which the waits stay within.
//!
//! The seat is driven by the bot's own loop: every frame of the session
//! is shown to [`Seat::signal`], and [`Seat::next`] is polled in the same
//! `select!` as everything else. `next` may be dropped at any await and
//! picked up again: nothing it holds is lost.

use std::time::{Duration, Instant};

use schatter_core::Handle;
use schatter_core::voice::{Call, VideoCodec, VoiceEvent};
use schatter_core::wire::{Frame, Request};
use tokio::task::JoinHandle;

use crate::clock::samples_between;

/// Tries in a row before the seat gives up.
pub const MAX_TRIES: u32 = 8;
/// A call up this long counts as one that worked: the tries start over.
pub const STAYED: Duration = Duration::from_secs(30);
/// How long a share may take to be set up once the call is up.
pub const SHARE_WITHIN: Duration = Duration::from_secs(10);
/// The first wait before joining again, doubled each try up to [`MOST_WAIT`].
const FIRST_WAIT: Duration = Duration::from_secs(1);
const MOST_WAIT: Duration = Duration::from_secs(30);

/// What the seat is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    /// Heard: a voice.
    Speak,
    /// Seen: a screen share in these codecs, with sound or without.
    Share {
        audio: bool,
        codecs: Vec<VideoCodec>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SeatEvent {
    /// Media may be sent from here on (for a share: its slots are set up).
    /// Comes again after every rejoin.
    Up,
    /// The call went; the seat joins again by itself.
    Down { why: String },
    /// The call ended for good: joining again would not change it, or it
    /// did not work [`MAX_TRIES`] times. The seat does nothing more.
    Gone { why: String },
    /// The server asks for a whole picture (someone started watching).
    Keyframe,
}

pub struct Seat {
    handle: Handle,
    channel: String,
    mode: Mode,
    call: Option<Call>,
    joining: Option<JoinHandle<schatter_core::Result<Call>>>,
    rejoin_at: Option<tokio::time::Instant>,
    /// Until when the share has to be set up, once the call is up.
    share_by: Option<tokio::time::Instant>,
    tries: u32,
    up_since: Option<Instant>,
    /// When the current call came up: what its stamps count from.
    epoch: Option<Instant>,
    ready: bool,
    gone: bool,
}

/// Whether a call that ended so is worth joining again: it broke, or the
/// server started it over. Everything else is someone's decision.
pub fn worth_again(why: &str) -> bool {
    matches!(
        why,
        "renegotiate"
            | "connection_lost"
            | "protocol_error"
            | "negotiation_failed"
            | "server_error"
            | "timeout"
            | "overrun"
            | "too many offers"
            | "the share did not come up"
    ) || why.starts_with("the connection")
        || why.starts_with("the server's")
        || why.starts_with("the engine")
}

impl Seat {
    /// Starts joining `channel`. The first [`SeatEvent::Up`] says it is in.
    pub fn join(handle: &Handle, channel: &str, mode: Mode) -> Self {
        let mut seat = Self {
            handle: handle.clone(),
            channel: channel.to_owned(),
            mode,
            call: None,
            joining: None,
            rejoin_at: None,
            share_by: None,
            tries: 0,
            up_since: None,
            epoch: None,
            ready: false,
            gone: false,
        };
        seat.start_joining();
        seat
    }

    pub fn channel(&self) -> &str {
        &self.channel
    }

    /// Whether media sent now goes out.
    pub fn ready(&self) -> bool {
        self.ready
    }

    /// Shows the seat a frame of the session; returns whether it was voice
    /// signalling, which the seat then dealt with.
    pub fn signal(&self, frame: &Frame) -> bool {
        self.call.as_ref().is_some_and(|call| call.signal(frame))
    }

    fn start_joining(&mut self) {
        let handle = self.handle.clone();
        let channel = self.channel.clone();
        let codecs = match &self.mode {
            Mode::Speak => vec![VideoCodec::H264],
            Mode::Share { codecs, .. } => codecs.clone(),
        };
        self.joining = Some(tokio::spawn(async move {
            Call::join_with_video(&handle, &channel, &codecs).await
        }));
    }

    /// The call went: join again later, or give up.
    fn lost(&mut self, why: String) -> SeatEvent {
        self.call = None;
        self.ready = false;
        self.share_by = None;
        self.epoch = None;
        if self.up_since.take().is_some_and(|t| t.elapsed() >= STAYED) {
            self.tries = 0;
        }
        if !worth_again(&why) {
            self.gone = true;
            return SeatEvent::Gone { why };
        }
        if self.tries >= MAX_TRIES {
            self.gone = true;
            return SeatEvent::Gone {
                why: format!("{why}, {MAX_TRIES} times in a row"),
            };
        }
        let wait = FIRST_WAIT
            .saturating_mul(2u32.saturating_pow(self.tries))
            .min(MOST_WAIT);
        self.tries += 1;
        self.rejoin_at = Some(tokio::time::Instant::now() + wait);
        SeatEvent::Down { why }
    }

    /// The next thing to tell the bot. Joining again happens in here.
    pub async fn next(&mut self) -> SeatEvent {
        loop {
            if self.gone {
                return std::future::pending().await;
            }
            if let Some(joining) = &mut self.joining {
                let joined = joining.await;
                self.joining = None;
                match joined {
                    Ok(Ok(call)) => {
                        self.call = Some(call);
                        // Deaf at once, before anyone else arrives.
                        let handle = self.handle.clone();
                        tokio::spawn(async move {
                            let _ = handle
                                .request(Request::VoiceState {
                                    muted: false,
                                    deafened: true,
                                })
                                .await;
                        });
                    }
                    Ok(Err(e)) => return self.lost(format!("the connection: {e}")),
                    Err(_) => return self.lost("the engine failed".into()),
                }
                continue;
            }
            if let Some(at) = self.rejoin_at {
                tokio::time::sleep_until(at).await;
                self.rejoin_at = None;
                self.start_joining();
                continue;
            }
            let Some(call) = &mut self.call else {
                // Neither joining nor in: cannot be, but must not spin.
                self.gone = true;
                return SeatEvent::Gone {
                    why: "not in a call".into(),
                };
            };
            let share_by = self.share_by;
            let event = tokio::select! {
                event = call.next() => event,
                _ = async {
                    match share_by {
                        Some(at) => tokio::time::sleep_until(at).await,
                        None => std::future::pending().await,
                    }
                } => {
                    if let Some(call) = self.call.take() {
                        tokio::spawn(call.leave());
                    }
                    return self.lost("the share did not come up".into());
                }
            };
            match event {
                Some(VoiceEvent::Connected) => match &self.mode {
                    Mode::Speak => return self.up(),
                    Mode::Share { audio, .. } => {
                        let audio = *audio;
                        self.share_by = Some(tokio::time::Instant::now() + SHARE_WITHIN);
                        let handle = self.handle.clone();
                        tokio::spawn(async move {
                            let _ = handle.request(Request::ScreenStart { audio }).await;
                        });
                    }
                },
                Some(VoiceEvent::ScreenReady { .. }) => return self.up(),
                Some(VoiceEvent::ScreenEnded) => {
                    // Ended by the server (silenced, say): start over, which
                    // finds out whether the share is still allowed.
                    if let Some(call) = self.call.take() {
                        tokio::spawn(call.leave());
                    }
                    return self.lost("the share did not come up".into());
                }
                Some(VoiceEvent::KeyframeWanted) => return SeatEvent::Keyframe,
                Some(VoiceEvent::Closed(why)) => return self.lost(why),
                None => return self.lost("connection_lost".into()),
                // Deaf: nothing heard is wanted.
                Some(_) => {}
            }
        }
    }

    fn up(&mut self) -> SeatEvent {
        let now = Instant::now();
        self.ready = true;
        self.share_by = None;
        self.epoch = Some(now);
        self.up_since = Some(now);
        SeatEvent::Up
    }

    /// The stamp of a frame due at `due`: samples since the call came up.
    fn stamp(&self, due: Instant) -> Option<u64> {
        self.epoch
            .filter(|_| self.ready)
            .map(|epoch| samples_between(epoch, due))
    }

    /// One Opus frame of the voice, due at `due` by the bot's clock: a
    /// pause in the clock is a pause in the stamps.
    pub fn send_voice(&self, frame: &[u8], samples: u32, due: Instant) {
        if let (Some(call), Some(at), Mode::Speak) = (&self.call, self.stamp(due), &self.mode) {
            call.send_voice_at(frame, samples, at);
        }
    }

    /// One Opus frame of the share's sound, due at `due`.
    pub fn send_screen_audio(&self, frame: &[u8], samples: u32, due: Instant) {
        if let (Some(call), Some(at), Mode::Share { audio: true, .. }) =
            (&self.call, self.stamp(due), &self.mode)
        {
            call.send_screen_audio_at(frame, samples, at);
        }
    }

    /// One picture of the share.
    pub fn send_screen_video(&self, codec: VideoCodec, frame: &[u8]) {
        if let (Some(call), true, Mode::Share { .. }) = (&self.call, self.ready, &self.mode) {
            call.send_screen_video(codec, frame);
        }
    }

    /// Leaves the channel.
    pub async fn leave(mut self) {
        if let Some(joining) = self.joining.take() {
            joining.abort();
            // A call that was made after all is dropped, which leaves.
            if let Ok(Ok(call)) = joining.await {
                call.leave().await;
            }
        }
        if let Some(call) = self.call.take() {
            call.leave().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_broke_is_joined_again() {
        for why in [
            "renegotiate",
            "connection_lost",
            "the connection: x",
            "timeout",
        ] {
            assert!(worth_again(why), "{why}");
        }
        for why in [
            "kicked",
            "moved",
            "no_access",
            "channel_deleted",
            "left",
            "banned",
        ] {
            assert!(!worth_again(why), "{why}");
        }
    }
}
