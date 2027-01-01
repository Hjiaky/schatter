//! What is unread, kept up between two logins. The server says it with a
//! login; from then on the core moves how far channels and conversations go
//! and were read, and what this client adds is here: where reading starts in
//! a channel the server has no position for, and how many messages wait that
//! call this person (`onMessage` and `onReady` in
//! `client/src/lib/server.svelte.ts`).

use std::collections::{BTreeMap, BTreeSet};

use schatter_core::State;
use schatter_core::wire::{Channel, ChannelKind, Frame, Message, Request};
use serde_json::Value;

#[derive(Default)]
pub(crate) struct Marks {
    blocked: BTreeSet<String>,
    /// Messages waiting in conversations. Only of conversations there are.
    pub(crate) dms: BTreeMap<String, u32>,
}

impl Marks {
    /// After a login or a `ready`: what is told the server for channels it
    /// has no position for. They count as read as far as they go, or the
    /// whole past of a channel would be unread the first time it is seen.
    pub(crate) fn login(&mut self, state: &mut State, blocked: &[String]) -> Vec<Request> {
        self.blocked = blocked.iter().cloned().collect();
        let dms = &state.dms;
        self.dms.retain(|id, _| {
            dms.iter()
                .any(|d| d.channel == *id && d.read_seq.unwrap_or(0) < d.last_seq)
        });
        let ids: Vec<String> = state.channels.iter().map(|c| c.id.clone()).collect();
        ids.iter().filter_map(|id| settle(state, id)).collect()
    }

    /// After the state took in `frame`. `seen`: the channel is on the screen
    /// at its newest message. Whether something changed, and what is told
    /// the server.
    pub(crate) fn frame(
        &mut self,
        state: &mut State,
        frame: &Frame,
        seen: impl Fn(&str) -> bool,
    ) -> (bool, Option<Request>) {
        match frame {
            Frame::Message { m } => (self.message(state, m, seen(&m.channel)), None),
            Frame::Read { channel, seq } => {
                let to_the_end = state
                    .dms
                    .iter()
                    .any(|d| d.channel == *channel && *seq >= d.last_seq);
                (to_the_end && self.dms.remove(channel).is_some(), None)
            }
            Frame::DmSettings { blocked, .. } => {
                self.blocked = blocked.iter().cloned().collect();
                (false, None)
            }
            Frame::Channel { channel } => {
                let told = settle(state, &channel.id);
                (told.is_some(), told)
            }
            _ => (false, None),
        }
    }

    fn message(&mut self, state: &mut State, m: &Message, seen: bool) -> bool {
        let me = state.me.id.clone();
        // Only what its author signed, and nothing of someone blocked: a
        // count they could raise would be theirs to ring.
        let counts = !seen && m.author != me && m.verified && !self.blocked.contains(&m.author);
        if state.dms.iter().any(|d| d.channel == m.channel) {
            if counts {
                let n = self.dms.entry(m.channel.clone()).or_default();
                *n = n.saturating_add(1);
            }
            return counts;
        }
        let Some(at) = state.channels.iter().position(|c| c.id == m.channel) else {
            return false;
        };
        if counts && pings(m, &me) && has_chat(state, &state.channels[at]) {
            let c = &mut state.channels[at];
            c.mentions = c.mentions.saturating_add(1);
            return true;
        }
        false
    }
}

/// Whether a channel is written in: a voice channel is where the server
/// lists `voice_text`.
fn has_chat(state: &State, c: &Channel) -> bool {
    c.kind != ChannelKind::Voice || state.server.has("voice_text")
}

/// Whether this person reads in a channel: an encrypted one is also listed
/// to admins who are not in it.
pub(crate) fn reads(c: &Channel) -> bool {
    !schatter_proto::is_enc_channel(&c.id) || c.can.iter().any(|can| can == "view")
}

/// Where reading starts in a channel the server has no position for.
fn settle(state: &mut State, id: &str) -> Option<Request> {
    let at = state.channels.iter().position(|c| c.id == id)?;
    let tell = state.server.has("read") && has_chat(state, &state.channels[at]);
    let c = &mut state.channels[at];
    if c.read_seq.is_some() {
        return None;
    }
    c.read_seq = Some(c.last_seq);
    (tell && reads(c)).then(|| Request::Read {
        channel: c.id.clone(),
        seq: c.last_seq,
    })
}

/// Whether a message calls `me`: the server says so, or its author did.
pub(crate) fn pings(m: &Message, me: &str) -> bool {
    if m.ping {
        return true;
    }
    let meta = m
        .meta
        .as_deref()
        .and_then(|s| serde_json::from_str::<Value>(s).ok());
    meta.is_some_and(|meta| {
        meta["all"] == true
            || meta["here"] == true
            || meta["at"]
                .as_array()
                .is_some_and(|at| at.iter().take(20).any(|v| v.as_str() == Some(me)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(v: Value) -> Frame {
        serde_json::from_value(v).unwrap()
    }

    fn state() -> State {
        State::new(serde_json::from_value(serde_json::json!({
            "server": { "id": "s", "name": "S", "open": false, "version": "1", "features": ["read"] },
            "me": { "id": "gus", "name": "Gus", "role": "member", "online": true },
            "members": [], "voice": [],
            "channels": [
                { "id": "a", "name": "a", "kind": "text", "last_seq": 5 },
                { "id": "v", "name": "v", "kind": "voice" }
            ],
            "dms": [{ "channel": "d", "peer": "mei", "last_seq": 1, "read_seq": 1 }]
        })).unwrap())
    }

    fn message(channel: &str, author: &str, verified: bool) -> Frame {
        let Frame::Message { mut m } = frame(serde_json::json!({ "t": "message", "m": {
            "seq": 9, "id": "m", "channel": channel, "author": author, "content": "x",
            "ts": 1, "at": 1, "sig": "", "ping": true
        }})) else {
            panic!("not a message")
        };
        m.verified = verified;
        Frame::Message { m }
    }

    #[test]
    fn a_channel_seen_for_the_first_time_is_read_as_far_as_it_goes() {
        let (mut marks, mut state) = (Marks::default(), state());
        let told = marks.login(&mut state, &[]);
        // Not of the voice channel: nothing is written in it here.
        assert_eq!(told.len(), 1);
        assert_eq!(
            state
                .channels
                .iter()
                .find(|c| c.id == "a")
                .unwrap()
                .read_seq,
            Some(5)
        );
        assert!(marks.login(&mut state, &[]).is_empty());
    }

    #[test]
    fn what_a_server_makes_up_raises_no_count() {
        let (mut marks, mut state) = (Marks::default(), state());
        marks.login(&mut state, &["troll".into()]);
        let count = |state: &State, marks: &Marks| {
            state.channels.iter().map(|c| c.mentions).sum::<u32>() + marks.dms.values().sum::<u32>()
        };
        for (channel, author, verified) in [
            ("a", "mei", false),
            ("a", "troll", true),
            ("a", "gus", true),
            ("d", "troll", true),
            ("v", "mei", true),
            ("nowhere", "mei", true),
        ] {
            marks.frame(&mut state, &message(channel, author, verified), |_| false);
            assert_eq!(count(&state, &marks), 0, "{channel} {author}");
        }
        marks.frame(&mut state, &message("a", "mei", true), |_| true);
        assert_eq!(count(&state, &marks), 0, "on the screen");
        marks.frame(&mut state, &message("a", "mei", true), |_| false);
        marks.frame(&mut state, &message("d", "mei", true), |_| false);
        assert_eq!(count(&state, &marks), 2);
        marks.frame(
            &mut state,
            &frame(serde_json::json!({ "t": "read", "channel": "nowhere", "seq": 9 })),
            |_| false,
        );
        assert_eq!(marks.dms.len(), 1);
    }

    #[test]
    fn a_conversation_counts_until_it_is_read_to_its_end() {
        let (mut marks, mut state) = (Marks::default(), state());
        marks.login(&mut state, &[]);
        // As the engine does it: the core first, which moves the positions.
        let take = |marks: &mut Marks, state: &mut State, frame: Frame, seen: bool| {
            state.apply(&frame);
            marks.frame(state, &frame, |_| seen).0
        };
        let read = |seq: i64| frame(serde_json::json!({ "t": "read", "channel": "d", "seq": seq }));
        assert!(take(
            &mut marks,
            &mut state,
            message("d", "mei", true),
            false
        ));
        assert_eq!((state.dms[0].last_seq, marks.dms["d"]), (9, 1));
        // One's own, one on the screen and one nobody signed wait for nobody.
        for (author, verified, seen) in [
            ("gus", true, false),
            ("mei", true, true),
            ("mei", false, false),
        ] {
            assert!(!take(
                &mut marks,
                &mut state,
                message("d", author, verified),
                seen
            ));
        }
        assert_eq!(marks.dms["d"], 1);
        assert!(!take(&mut marks, &mut state, read(8), false));
        assert_eq!(marks.dms["d"], 1, "something is left");
        // A login that says it is still unread keeps the count, one that
        // says it was read, on another device, does not.
        marks.login(&mut state, &[]);
        assert_eq!(marks.dms["d"], 1);
        assert!(take(&mut marks, &mut state, read(9), false));
        assert!(marks.dms.is_empty());
        assert!(!take(&mut marks, &mut state, read(9), false), "nothing new");
        take(&mut marks, &mut state, message("d", "mei", true), false);
        state.dms.clear();
        marks.login(&mut state, &[]);
        assert!(marks.dms.is_empty(), "no conversation, no count");
    }
}
