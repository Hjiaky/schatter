//! What was written here and did not get through: it waits, with its text,
//! until it is sent again or let go of, also over a lost connection. The web
//! client does the same (`unsent` in `client/src/lib/server.svelte.ts`),
//! and the phone (`android/rust/src/chat.rs`).

use schatter_core::State;
use schatter_core::wire::{Frame, Message, Ready, Request};
use schatter_proto::is_enc_channel;

use super::i18n::t;
use super::{Pending, Server};

/// Messages of one server that may wait to be confirmed or sent again.
const MAX_UNSENT: usize = 100;
/// Messages asked for by id in one request: the most a server takes.
const IDS: usize = 50;

impl Server {
    /// One more is on its way. The oldest that failed makes room; where all
    /// are on their way the server is not keeping up, and is not given more.
    pub(super) fn wait_for(&mut self, message: Pending) -> bool {
        if self.pending.len() >= MAX_UNSENT {
            let Some(at) = self.pending.iter().position(|p| p.failed.is_some()) else {
                return false;
            };
            self.pending.remove(at);
        }
        self.pending.push(message);
        true
    }

    /// The server said everything (anew), over the same connection or
    /// another: what was read stays, unless it is another server, or the
    /// first time.
    pub(super) fn take_ready(&mut self, ready: Ready) {
        match &mut self.state {
            Some(state) if state.server.id == ready.server.id => {
                // Where something waits, there has to be a place to show it.
                state.hold(self.pending.iter().map(|p| p.channel.clone()));
                state.apply(&Frame::Ready(Box::new(ready)));
            }
            _ => {
                // Written to another server.
                self.pending.clear();
                self.state = Some(State::new(ready));
            }
        }
    }

    /// Connected again: nobody answers any more for what was on its way when
    /// the connection went. It may have got through all the same, which is
    /// asked here: what did not is not among the answers.
    pub(super) fn ask_for_unsent(&mut self) -> Vec<Request> {
        for p in &mut self.pending {
            if p.failed.is_none() {
                p.failed = Some(t("core.conn.lostMessage"));
            }
        }
        let Some(state) = &self.state else {
            return Vec::new();
        };
        // A channel that is gone has no place for it either.
        let known =
            |id: &str| state.channel(id).is_some() || state.dms.iter().any(|d| d.channel == id);
        self.pending.retain(|p| known(&p.channel));
        if !self.has("reply") {
            return Vec::new();
        }
        self.ask_for(false)
    }

    /// The same of encrypted channels, once the server has listed them on
    /// this connection: before that it gives nothing of them.
    pub(super) fn ask_for_sealed(&self) -> Vec<Request> {
        match self.has("reply") {
            true => self.ask_for(true),
            false => Vec::new(),
        }
    }

    fn ask_for(&self, encrypted: bool) -> Vec<Request> {
        let failed = self.pending.iter().filter(|p| p.failed.is_some());
        let mut channels: Vec<&str> = failed.map(|p| p.channel.as_str()).collect();
        channels.sort_unstable();
        channels.dedup();
        channels.retain(|c| is_enc_channel(c) == encrypted && self.readable(c));
        let mut asked = Vec::new();
        for channel in channels {
            let here = self.pending.iter().filter(|p| p.channel == channel);
            let ids: Vec<String> = here.map(|p| p.id.clone()).collect();
            asked.extend(ids.chunks(IDS).map(|ids| Request::MessagesGet {
                channel: channel.to_owned(),
                ids: ids.to_vec(),
            }));
        }
        asked
    }
}

/// These messages are on the server: one of `me` among what waits did get
/// through, and is not offered to be sent again beside itself. Another's
/// under the same id is not it, whatever the server says.
pub(super) fn got_through(pending: &mut Vec<Pending>, me: &str, messages: &[Message]) {
    if pending.is_empty() {
        return;
    }
    let is = |p: &Pending, m: &Message| m.id == p.id && m.channel == p.channel && m.author == me;
    pending.retain(|p| !messages.iter().any(|m| is(p, m)));
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use serde_json::json;

    use super::*;

    const ME: &str = "aa";
    const HER: &str = "bb";

    fn ready(server: &str, dms: &[&str]) -> Ready {
        let dms: Vec<_> = dms
            .iter()
            .map(|c| json!({ "channel": c, "peer": HER, "last_seq": 3, "read_seq": 3 }))
            .collect();
        serde_json::from_value(json!({
            "me": { "id": ME, "name": "Me", "role": "member" },
            "server": { "id": server, "name": "S", "features": ["msg2", "reply"] },
            "channels": [{ "id": "general", "name": "general", "kind": "text" }],
            "dms": dms,
        }))
        .unwrap()
    }

    fn waits(id: &str, channel: &str) -> Pending {
        Pending {
            id: id.into(),
            channel: channel.into(),
            text: format!("the words of {id}"),
            meta: None,
            at: Instant::now(),
            failed: None,
        }
    }

    fn message(id: &str, channel: &str, author: &str) -> Message {
        serde_json::from_value(json!({
            "seq": 1, "id": id, "channel": channel, "author": author,
            "content": "", "ts": 0, "at": 0, "sig": "",
        }))
        .unwrap()
    }

    fn left(s: &Server) -> Vec<&str> {
        s.pending.iter().map(|p| p.id.as_str()).collect()
    }

    #[test]
    fn what_did_not_get_through_waits_over_a_lost_connection() {
        let mut s = Server::new("https://s".into(), "S".into());
        s.take_ready(ready("s", &["talk"]));
        for (id, channel) in [
            ("1", "general"),
            ("2", "talk"),
            ("3", "gone"),
            ("4", "talk"),
        ] {
            assert!(s.wait_for(waits(id, channel)));
        }
        // The server lists the conversation no more: it stays all the same.
        s.take_ready(ready("s", &[]));
        let asked = s.ask_for_unsent();
        assert_eq!(left(&s), ["1", "2", "4"]);
        assert!(s.pending.iter().all(|p| p.failed.is_some()));
        assert_eq!(s.pending[1].text, "the words of 2");
        assert_eq!(s.state.as_ref().unwrap().dms.len(), 1);
        let asked: Vec<(String, Vec<String>)> = asked
            .into_iter()
            .map(|r| match r {
                Request::MessagesGet { channel, ids } => (channel, ids),
                other => panic!("{other:?}"),
            })
            .collect();
        let of = |channel: &str, ids: &[&str]| {
            (
                channel.to_owned(),
                ids.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>(),
            )
        };
        assert_eq!(asked, [of("general", &["1"]), of("talk", &["2", "4"])]);
        // One of them was there: it does not stand beside itself.
        let there = [
            message("1", "general", HER),
            message("2", "general", ME),
            message("4", "talk", ME),
        ];
        got_through(&mut s.pending, ME, &there);
        assert_eq!(left(&s), ["1", "2"]);
        // Another server has no use for any of it.
        s.take_ready(ready("another", &["talk"]));
        assert!(s.pending.is_empty());
    }

    #[test]
    fn what_waits_has_an_end() {
        let mut s = Server::new("https://s".into(), "S".into());
        s.take_ready(ready("s", &[]));
        for n in 0..MAX_UNSENT {
            assert!(s.wait_for(waits(&n.to_string(), "general")));
        }
        assert!(!s.wait_for(waits("more", "general")), "all on their way");
        assert_eq!(s.ask_for_unsent().len(), MAX_UNSENT.div_ceil(IDS));
        assert!(s.wait_for(waits("more", "general")));
        assert_eq!(s.pending.len(), MAX_UNSENT);
        assert_eq!((left(&s)[0], left(&s)[99]), ("1", "more"));
    }
}
