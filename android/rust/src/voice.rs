//! The voice call: what is asked of it, what it says, and the doors for
//! sound and pictures, which do not go through JSON.
//!
//! The recorder and the player are Android's, which has the phone's own
//! echo canceller and knows where sound goes. They hand over and fetch
//! 48 kHz samples ([`Sound`]); everything between is here: gate, Opus, the
//! call of the core, the jitter queues and the mixer. The pictures of a
//! watched screen go to Kotlin as encoded frames for the phone's decoder.
//!
//! NOT BUILT YET: what is here is the shape the rest of the app is written
//! against (package "voice engine").

use schatter_core::wire::Frame;
use serde::{Deserialize, Serialize};

use crate::engine::{Out, Worker};

/// Samples in 20 ms of one channel at 48 kHz: what is handed over at once.
pub const FRAME: usize = 960;

#[derive(Debug, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Cmd {
    Join {
        server: String,
        channel: String,
        #[serde(default)]
        muted: bool,
    },
    Leave,
    Mute {
        on: bool,
    },
    /// Hears nobody, and says nothing.
    Deafen {
        on: bool,
    },
    /// Watches someone's screen, or stops.
    Watch {
        user: String,
        on: bool,
    },
    /// How loud someone is: 1 as they are, 2 at most; `screen` for the
    /// sound of what they share.
    Volume {
        user: String,
        #[serde(default)]
        screen: bool,
        gain: f32,
    },
    /// What of the microphone is sent (`native/crates/gate`).
    Gate {
        /// `open` or `voice`, or `push` for push to talk.
        mode: String,
        /// Noise is taken out.
        suppress: bool,
        /// How far above silence a voice starts, in dB.
        threshold: f32,
    },
    /// Push to talk: held.
    Talk {
        on: bool,
    },
    /// A picture of a watched screen could not be decoded.
    Keyframe {
        user: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Idle,
    Connecting,
    Connected,
    Reconnecting,
}

#[derive(Debug, Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Update {
    /// The call as it is now; told whenever any of it changes. The app
    /// records and plays while it is not `idle`.
    Call {
        status: Status,
        server: String,
        channel: String,
        muted: bool,
        deafened: bool,
        /// Whose screens are watched.
        watching: Vec<String>,
        /// Why it ended, a key of `client/src/locales`.
        #[serde(skip_serializing_if = "Option::is_none")]
        why: Option<&'static str>,
    },
    /// Who is speaking, one's own id included; five times a second at most
    /// and only when it changed.
    Speaking { users: Vec<String> },
    /// How the connection does, once a second.
    Link {
        rtt: Option<f32>,
        loss_up: Option<f32>,
        loss_down: Option<f32>,
    },
}

/// The doors for sound and pictures: cheap to clone, never waits.
#[derive(Clone, Default)]
pub struct Sound {
    /// The soundboard and the tones. What is sent goes through its `send`
    /// after the gate, what is heard through its `hear` after the mixer.
    pub board: crate::sounds::Board,
}

/// One encoded picture of a watched screen.
pub struct Picture {
    pub user: String,
    /// `video/x-vnd.on2.vp8` or `video/avc`.
    pub mime: &'static str,
    pub key: bool,
    pub data: Vec<u8>,
}

impl Sound {
    pub fn new() -> Self {
        Self::default()
    }

    /// 20 ms from the microphone, one channel, −1 to 1.
    pub fn mic(&self, _samples: &[f32]) {}

    /// Fills `out` (two channels, one after the other in turn) with what is
    /// to be heard now.
    pub fn speaker(&self, out: &mut [f32]) {
        out.fill(0.0);
        self.board.hear(out, false);
    }

    /// The next picture of a watched screen, if one is there in time.
    pub fn picture(&self, _within: std::time::Duration) -> Option<Picture> {
        None
    }
}

/// The call's side of the worker.
pub(crate) struct Voice {
    _out: Out,
    _sound: Sound,
}

/// What the call tells the worker.
pub(crate) enum Event {}

impl Voice {
    pub(crate) fn new(out: Out, sound: Sound) -> Self {
        Self {
            _out: out,
            _sound: sound,
        }
    }

    /// Whether a frame was the call's.
    pub(crate) fn signal(&mut self, _server: &str, _frame: &Frame) -> bool {
        false
    }

    pub(crate) async fn next(&mut self) -> Event {
        std::future::pending().await
    }
}

impl Worker {
    pub(crate) async fn voice_command(&mut self, _cmd: Cmd) {}

    pub(crate) async fn voice_event(&mut self, event: Event) {
        match event {}
    }

    /// A server is connected (again): a call that was on it goes on.
    pub(crate) async fn voice_up(&mut self, _server: &str) {}

    /// A server will not come back by itself: a call on it ends.
    pub(crate) async fn voice_server_gone(&mut self, _server: &str) {}
}
