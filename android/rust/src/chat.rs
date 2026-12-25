//! Messages: what is said, and the logs that are open.

use std::collections::BTreeSet;

use schatter_core::new_id;
use schatter_core::state::{Changed, Log};
use schatter_core::wire::{Frame, Message, Request};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::engine::{self, Worker, refusal};
use crate::pure;

/// Messages asked for at a time.
const PAGE: u32 = 60;

#[derive(Debug, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Cmd {
    /// The channel is on the screen: its log is told from now on.
    Open { server: String, channel: String },
    /// It no longer is.
    Close { server: String, channel: String },
    /// Older (`before`) or newer messages than those held.
    More {
        server: String,
        channel: String,
        #[serde(default)]
        newer: bool,
    },
    /// The messages around one.
    Around {
        server: String,
        channel: String,
        id: String,
    },
    /// Back to the newest.
    Newest { server: String, channel: String },
    /// Says something. `id` is made by [`crate::pure`]'s caller, so that a
    /// message can be shown before the server has it; an `error` frame with
    /// it as `ref` says that it was refused.
    Say {
        server: String,
        channel: String,
        #[serde(default)]
        id: Option<String>,
        content: String,
        #[serde(default)]
        meta: Option<String>,
    },
    Edit {
        server: String,
        channel: String,
        id: String,
        content: String,
        #[serde(default)]
        meta: Option<String>,
    },
    Delete {
        server: String,
        channel: String,
        id: String,
    },
    React {
        server: String,
        channel: String,
        id: String,
        emoji: String,
        on: bool,
    },
    /// Read up to here.
    Read {
        server: String,
        channel: String,
        seq: i64,
    },
}

#[derive(Debug, Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
// Written out at once: a box would cost an allocation each and buy nothing.
#[allow(clippy::large_enum_variant)]
pub enum Update {
    /// An open log, whole.
    Log {
        server: String,
        channel: String,
        messages: Vec<Shown>,
        more_before: bool,
        more_after: bool,
        /// Whether a page of it has come: before that, empty says nothing.
        loaded: bool,
    },
    /// A message came, in any channel: for notifications and tones.
    Came { server: String, message: Shown },
}

/// A message with what drawing it needs.
#[derive(Debug, Serialize)]
pub struct Shown {
    #[serde(flatten)]
    pub message: Message,
    /// The text as a tree ([`pure::markup`]).
    pub blocks: Value,
    /// Buttons a bot put under it.
    pub commands: Vec<String>,
}

/// What a connection remembers for its chat.
#[derive(Default)]
pub(crate) struct Conn {
    /// The channels on the screen.
    open: BTreeSet<String>,
    /// Open logs that changed since they were told.
    changed: BTreeSet<String>,
}

impl Conn {
    pub(crate) fn dirty(&self) -> bool {
        !self.changed.is_empty()
    }

    /// The channels on the screen that show their newest message.
    pub(crate) fn at_newest(&self, state: &schatter_core::State) -> Vec<String> {
        let newest = |c: &&String| state.log(c).is_none_or(|log| !log.more_after);
        self.open.iter().filter(newest).cloned().collect()
    }
}

/// The most logs told at once: what is on a screen, and a little more.
const MAX_OPEN: usize = 4;

impl Worker {
    pub(crate) async fn chat_command(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Open { server, channel } => {
                let Some(conn) = self.conns.get_mut(&server) else {
                    return;
                };
                while conn.chat.open.len() >= MAX_OPEN && !conn.chat.open.contains(&channel) {
                    conn.chat.open.pop_first();
                }
                conn.chat.open.insert(channel.clone());
                conn.chat.changed.insert(channel.clone());
                let loaded = conn.state.as_mut().is_some_and(|state| {
                    state.use_log(&channel);
                    state.log(&channel).is_some_and(|log| log.loaded)
                });
                self.flush_soon();
                if !loaded {
                    self.page(&server, &channel, None, None, None);
                }
            }
            Cmd::Close { server, channel } => {
                if let Some(conn) = self.conns.get_mut(&server) {
                    conn.chat.open.remove(&channel);
                    conn.chat.changed.remove(&channel);
                }
            }
            Cmd::More {
                server,
                channel,
                newer,
            } => {
                let Some(log) = self.log(&server, &channel) else {
                    return;
                };
                let edge = if newer {
                    log.more_after.then(|| log.messages.last()).flatten()
                } else {
                    log.more_before.then(|| log.messages.first()).flatten()
                };
                if let Some(seq) = edge.map(|m| m.seq) {
                    let (before, after) = if newer {
                        (None, Some(seq))
                    } else {
                        (Some(seq), None)
                    };
                    self.page(&server, &channel, before, after, None);
                }
            }
            Cmd::Around {
                server,
                channel,
                id,
            } => {
                self.forget(&server, &channel);
                self.page(&server, &channel, None, None, Some(id));
            }
            Cmd::Newest { server, channel } => {
                self.forget(&server, &channel);
                self.page(&server, &channel, None, None, None);
            }
            Cmd::Say {
                server,
                channel,
                id,
                content,
                meta,
            } => {
                let id = id.or_else(|| new_id().ok());
                let (Some(handle), Some(id)) = (self.handle(&server), id) else {
                    return;
                };
                let done = handle
                    .say_as(&id, &channel, &content, meta.as_deref())
                    .await;
                if let Err(e) = done {
                    self.out.tell(refusal(&server, Some(id), &e)).await;
                }
            }
            Cmd::Edit {
                server,
                channel,
                id,
                content,
                meta,
            } => {
                if let Some(handle) = self.handle(&server)
                    && let Err(e) = handle.edit(&channel, &id, &content, meta.as_deref()).await
                {
                    self.out.tell(refusal(&server, Some(id), &e)).await;
                }
            }
            Cmd::Delete {
                server,
                channel,
                id,
            } => {
                if let Some(handle) = self.handle(&server)
                    && let Err(e) = handle.delete(&channel, &id).await
                {
                    self.out.tell(refusal(&server, Some(id), &e)).await;
                }
            }
            Cmd::React {
                server,
                channel,
                id,
                emoji,
                on,
            } => {
                if let Some(handle) = self.handle(&server)
                    && let Err(e) = handle.react(&channel, &id, &emoji, on).await
                {
                    self.out.tell(refusal(&server, Some(id), &e)).await;
                }
            }
            Cmd::Read {
                server,
                channel,
                seq,
            } => {
                if let Some(handle) = self.handle(&server) {
                    let _ = handle.request(Request::Read { channel, seq }).await;
                }
            }
        }
    }

    fn log(&self, server: &str, channel: &str) -> Option<&Log> {
        self.conns.get(server)?.state.as_ref()?.log(channel)
    }

    fn forget(&mut self, server: &str, channel: &str) {
        if let Some(state) = self.conns.get_mut(server).and_then(|c| c.state.as_mut()) {
            state.clear_log(channel);
            state.use_log(channel);
        }
    }

    fn page(
        &self,
        server: &str,
        channel: &str,
        before: Option<i64>,
        after: Option<i64>,
        around: Option<String>,
    ) {
        if let Some(handle) = self.handle(server) {
            let request = Request::History {
                channel: channel.to_owned(),
                before,
                after,
                around,
                limit: Some(PAGE),
            };
            tokio::spawn(async move { handle.request(request).await });
        }
    }

    /// Connected again: what is open may have missed something, so it is
    /// read anew from its newest message.
    pub(crate) async fn chat_up(&mut self, server: &str) {
        let open: Vec<String> = self
            .conns
            .get(server)
            .map(|c| c.chat.open.iter().cloned().collect())
            .unwrap_or_default();
        for channel in open {
            self.forget(server, &channel);
            self.page(server, &channel, None, None, None);
        }
    }

    pub(crate) async fn chat_frame(&mut self, server: &str, frame: &Frame, changed: Changed) {
        let Some(conn) = self.conns.get_mut(server) else {
            return;
        };
        if changed.messages || changed.all {
            // Which log a frame changed it says itself; for the rest, all.
            let of = match frame {
                Frame::Message { m } => Some(m.channel.as_str()),
                Frame::History { channel, .. }
                | Frame::Messages { channel, .. }
                | Frame::Edited { channel, .. }
                | Frame::Deleted { channel, .. }
                | Frame::Reaction { channel, .. }
                | Frame::FileChanged { channel, .. } => Some(channel.as_str()),
                _ => None,
            };
            for channel in &conn.chat.open {
                if of.is_none_or(|of| of == channel) {
                    conn.chat.changed.insert(channel.clone());
                }
            }
            if conn.chat.dirty() {
                self.flush_soon();
            }
        }
        if let Frame::Message { m } = frame
            && let Some(state) = self.conns.get(server).and_then(|c| c.state.as_ref())
        {
            let update = Update::Came {
                server: server.to_owned(),
                message: shown(state, m),
            };
            self.out.tell(engine::Update::Chat(update)).await;
        }
    }

    pub(crate) async fn chat_flush(&mut self, server: &str) {
        let Some(conn) = self.conns.get_mut(server) else {
            return;
        };
        let changed = std::mem::take(&mut conn.chat.changed);
        let Some(state) = &conn.state else { return };
        let mut logs = Vec::new();
        for channel in changed {
            let empty = Log::default();
            let log = state.log(&channel).unwrap_or(&empty);
            logs.push(Update::Log {
                server: server.to_owned(),
                messages: log.messages.iter().map(|m| shown(state, m)).collect(),
                more_before: log.more_before,
                more_after: log.more_after,
                loaded: log.loaded,
                channel,
            });
        }
        for log in logs {
            self.out.tell(engine::Update::Chat(log)).await;
        }
    }
}

fn shown(state: &schatter_core::State, m: &Message) -> Shown {
    Shown {
        blocks: pure::markup(&m.content),
        commands: state.commands_of(m),
        message: m.clone(),
    }
}
