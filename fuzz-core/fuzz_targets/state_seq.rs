//! A hostile server as a sequence of frames of the right shape, applied to
//! one `State`: unknown ids, ids twice, deletes before creates, frames out
//! of order, pages of history far longer than a log, and the bulk needed to
//! reach every bound. After each frame the state is held to what the
//! architecture document promises (`check_state`), to what `apply` said it
//! changed, and to its size: a state may hold no more than a small multiple
//! of what was sent to it.
#![no_main]

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use arbitrary::Arbitrary;
use libfuzzer_sys::fuzz_target;
use schatter_core::State;
use schatter_core::wire::Frame;
use schatter_fuzz_core::{check_state, person, server_key, state_bytes, violated};
use schatter_proto as proto;
use serde_json::{Value, json};

/// A channel by number: a few names, so that frames meet the same ones.
fn ch(n: u16) -> String {
    match n % 4 {
        0 => format!("c{}", n % 16),
        1 => format!("d{}", n % 16),
        2 => format!("c{n}"),
        _ => format!("d{n}"),
    }
}

fn user(n: u8) -> String {
    if n < 200 {
        person(n).id().to_owned()
    } else {
        format!("{n:064x}")
    }
}

/// How many of something in bulk: mostly a few, one time in sixteen up to
/// `max`, which is past the bound it is there to reach.
fn bulk(n: u16, max: u16) -> u16 {
    if n >= 0xF000 { n % max } else { n % 64 }
}

fn msg_id(n: u16) -> String {
    format!("msg{n:017}")
}

#[derive(Arbitrary, Debug, Clone)]
struct Msg {
    ch: u16,
    seq: i32,
    id: u16,
    author: u8,
    content: u8,
    long: bool,
    meta: Option<u8>,
    signed: bool,
    edited: bool,
    reactions: Vec<(u8, u32)>,
    files: u8,
}

impl Msg {
    fn json(&self, channel: &str) -> Value {
        let id = msg_id(self.id);
        let content = if self.long {
            "x".repeat(usize::from(self.content) * 257)
        } else {
            format!("m{}", self.content)
        };
        let meta = self.meta.map(|m| format!("{{\"r\":{m}}}"));
        let author = person(self.author);
        let server = server_key().id();
        let ts = i64::from(self.seq);
        let sig = match (&meta, self.signed) {
            (_, false) => "ab".repeat(64),
            (None, true) => author.sign(&proto::message_payload(server, channel, &id, ts, &content)),
            (Some(meta), true) => author.sign(&proto::message_payload_v2(
                server, channel, &id, ts, meta, &content,
            )),
        };
        let reactions: Vec<Value> = self
            .reactions
            .iter()
            .map(|(e, n)| {
                let e = match e % 4 {
                    0 => String::new(),
                    1 => "e".repeat(usize::from(*e)),
                    _ => format!("e{e}"),
                };
                json!({"e": e, "n": n})
            })
            .collect();
        let files: Vec<Value> = (0..self.files % 8)
            .map(|f| json!({"id": format!("f{f}"), "h": "h", "n": "n"}))
            .collect();
        let mut m = json!({
            "seq": self.seq, "id": id, "channel": channel, "author": author.id(),
            "content": content, "ts": ts, "at": ts, "sig": sig,
            "reactions": reactions, "files": files,
        });
        if let Some(meta) = meta {
            m["meta"] = json!(meta);
        }
        if self.edited {
            m["edit"] = json!({"ts": ts + 1, "sig": "cd".repeat(64)});
        }
        m
    }
}

#[derive(Arbitrary, Debug)]
enum Op {
    Ready {
        channels: Vec<(u16, i8, bool)>,
        dms: Vec<u16>,
        members: Vec<u8>,
        voice: Vec<(u8, Option<u16>)>,
        other_server: bool,
        other_me: bool,
    },
    Channel {
        ch: u16,
        position: i32,
        can: bool,
        voice: bool,
    },
    ChannelDeleted(u16),
    Dm {
        ch: u16,
        peer: u8,
    },
    Message(Msg),
    History {
        ch: u16,
        start: i32,
        count: u16,
        step: i8,
        ids: u16,
        foreign: bool,
        more: bool,
        more_after: bool,
        sample: Msg,
    },
    Edited {
        ch: u16,
        id: u16,
        by: u8,
        signed: bool,
        content: u8,
    },
    Deleted {
        ch: u16,
        id: u16,
    },
    Purged {
        user: u8,
        since: i32,
    },
    FileChanged {
        ch: u16,
        id: u16,
        files: u8,
    },
    Reaction {
        ch: u16,
        id: u16,
        user: u8,
        emoji: u8,
        on: bool,
    },
    Member {
        id: u8,
        gone: bool,
        name: u8,
    },
    Members(u16),
    VoiceState {
        user: u8,
        ch: Option<u16>,
    },
    Read {
        ch: u16,
        seq: i32,
    },
    Server {
        other: bool,
    },
    /// Bulk, to reach the bounds: so many channels, conversations, members.
    ManyChannels(u16),
    ManyDms(u16),
    ManyMembers(u16),
    ManyMessages {
        ch: u16,
        count: u16,
        sample: Msg,
    },
    /// A frame of any other shape.
    Raw(String),
}

struct Run {
    state: State,
    me: String,
    ids: BTreeSet<String>,
    sent: usize,
}

impl Run {
    fn ready(&self, op: &Op) -> Value {
        Self::ready_json(&self.me, op)
    }

    fn ready_json(me: &str, op: &Op) -> Value {
        let Op::Ready {
            channels,
            dms,
            members,
            voice,
            other_server,
            other_me,
        } = op
        else {
            unreachable!()
        };
        let server = if *other_server { person(7).id() } else { server_key().id() };
        let me = if *other_me { person(6).id() } else { me };
        json!({
            "t": "ready",
            "me": {"id": me, "name": "Me", "role": "owner"},
            "server": {"id": server, "name": "S"},
            "channels": channels.iter().map(|(c, p, v)| json!({
                "id": ch(*c), "name": "n", "kind": if *v { "voice" } else { "text" },
                "position": p, "can": ["view"]})).collect::<Vec<_>>(),
            "dms": dms.iter().map(|d| json!({"channel": ch(*d), "peer": user(0)})).collect::<Vec<_>>(),
            "members": members.iter().map(|m| json!({"id": user(*m), "name": "n", "role": "member"})).collect::<Vec<_>>(),
            "voice": voice.iter().map(|(u, c)| json!({"user": user(*u), "channel": c.map(ch)})).collect::<Vec<_>>(),
        })
    }

    fn frames(&mut self, op: &Op) -> Vec<Value> {
        match op {
            Op::Ready { .. } => vec![self.ready(op)],
            Op::Channel { ch: c, position, can, voice } => vec![json!({"t": "channel", "channel": {
                "id": ch(*c), "name": "n", "kind": if *voice { "voice" } else { "text" },
                "position": position, "can": if *can { json!(["send"]) } else { json!([]) }}})],
            Op::ChannelDeleted(c) => vec![json!({"t": "channel_deleted", "id": ch(*c)})],
            Op::Dm { ch: c, peer } => {
                vec![json!({"t": "dm", "dm": {"channel": ch(*c), "peer": user(*peer)}})]
            }
            Op::Message(m) => vec![json!({"t": "message", "m": m.json(&ch(m.ch))})],
            Op::History { ch: c, start, count, step, ids, foreign, more, more_after, sample } => {
                let channel = ch(*c);
                let count = usize::from(bulk(*count, 5000));
                let mut messages = Vec::with_capacity(count);
                for i in 0..count {
                    let mut m = sample.clone();
                    m.seq = start.wrapping_add((i as i32).wrapping_mul(i32::from(*step)));
                    m.id = if *ids == 0 { i as u16 } else { (i as u16) % *ids };
                    m.content = i as u8;
                    m.long = false;
                    m.signed = m.signed && i < 4;
                    m.reactions.truncate(2);
                    let at = if *foreign && i % 3 == 0 { ch(c.wrapping_add(1)) } else { channel.clone() };
                    messages.push(m.json(&at));
                }
                vec![json!({"t": "history", "channel": channel, "messages": messages,
                            "more": more, "more_after": more_after})]
            }
            Op::Edited { ch: c, id, by, signed, content } => {
                let channel = ch(*c);
                let id = msg_id(*id);
                let content = format!("e{content}");
                let sig = if *signed {
                    person(*by).sign(&proto::edit_payload(server_key().id(), &channel, &id, 9, "", &content))
                } else {
                    "ab".repeat(64)
                };
                vec![json!({"t": "edited", "channel": channel, "id": id, "content": content,
                            "edit": {"ts": 9, "sig": sig}})]
            }
            Op::Deleted { ch: c, id } => vec![json!({"t": "deleted", "channel": ch(*c),
                "id": msg_id(*id), "by": user(0), "ts": 1, "sig": "ab"})],
            Op::Purged { user: u, since } => {
                vec![json!({"t": "purged", "user": user(*u), "since_seq": since})]
            }
            Op::FileChanged { ch: c, id, files } => vec![json!({"t": "file_changed",
                "channel": ch(*c), "msg": msg_id(*id),
                "files": (0..*files % 16).map(|f| json!({"id": format!("f{f}"), "h": "h", "n": "n"})).collect::<Vec<_>>()})],
            Op::Reaction { ch: c, id, user: u, emoji, on } => {
                let e = if emoji % 8 == 0 { "e".repeat(usize::from(*emoji)) } else { format!("e{emoji}") };
                vec![json!({"t": "reaction", "channel": ch(*c), "id": msg_id(*id),
                    "user": user(*u), "emoji": e, "on": on, "ts": 1, "sig": "ab"})]
            }
            Op::Member { id, gone, name } => vec![json!({"t": "member", "member": {
                "id": user(*id), "name": format!("n{name}"), "role": "member", "gone": gone}})],
            Op::Members(n) => vec![json!({"t": "members", "members": (0..*n).map(|i| json!({
                "id": format!("{i:064x}"), "name": "n", "gone": true})).collect::<Vec<_>>()})],
            // What the share is called follows from who it is, so that the
            // inputs found so far still read as they did: none, one as it
            // should be, and ones that cannot be.
            Op::VoiceState { user: u, ch: c } => vec![json!({"t": "voice_state",
                "state": {"user": user(*u), "channel": c.map(ch), "screen": u % 2 == 0,
                    "title": match u % 8 {
                        0 | 1 => Value::Null,
                        2 | 3 => json!("Factorio"),
                        4 => json!("x".repeat(usize::from(*u) * 300)),
                        5 => json!("exe.\u{202E}gpj"),
                        6 => json!(" two\nlines "),
                        _ => json!(7),
                    }}})],
            Op::Read { ch: c, seq } => vec![json!({"t": "read", "channel": ch(*c), "seq": seq})],
            Op::Server { other } => vec![json!({"t": "server", "server": {
                "id": if *other { person(7).id() } else { server_key().id() }, "name": "S2"}})],
            Op::ManyChannels(n) => (0..bulk(*n, 2500))
                .map(|i| json!({"t": "channel", "channel": {"id": format!("c{i}"), "name": "n",
                    "kind": "text", "position": -i32::from(i)}}))
                .collect(),
            Op::ManyDms(n) => (0..bulk(*n, 12000))
                .map(|i| json!({"t": "dm", "dm": {"channel": format!("d{i}"), "peer": user(1)}}))
                .collect(),
            Op::ManyMembers(n) => (0..bulk(*n, 5000))
                .map(|i| json!({"t": "member", "member": {"id": format!("{i:064x}"),
                    "name": "n", "role": "member"}}))
                .collect(),
            Op::ManyMessages { ch: c, count, sample } => {
                let channel = ch(*c);
                (0..bulk(*count, 2500))
                    .map(|i| {
                        let mut m = sample.clone();
                        m.seq = m.seq.wrapping_add(i32::from(i));
                        m.id = m.id.wrapping_add(i);
                        m.long = false;
                        m.signed = m.signed && i < 4;
                        json!({"t": "message", "m": m.json(&channel)})
                    })
                    .collect()
            }
            Op::Raw(text) => serde_json::from_str(text).into_iter().collect(),
        }
    }

    /// Applies one frame. `careful`: also hold `apply` to what it says it
    /// changed, which costs a copy of the state; bulk frames skip it.
    fn step(&mut self, frame: Value, careful: bool) {
        let text = frame.to_string();
        self.sent += text.len();
        let Ok(frame) = Frame::parse(&text) else { return };
        // The ids this frame names, so that their logs are looked at.
        for key in ["channel", "id"] {
            if let Some(id) = frame_field(&frame, key) {
                if self.ids.len() < 20_000 {
                    self.ids.insert(id);
                }
            }
        }
        let before = careful.then(|| self.state.clone());
        let (server_before, me_before) = (self.state.server.id.clone(), self.state.me.id.clone());
        let start = Instant::now();
        let changed = self.state.apply(&frame);
        let took = start.elapsed();
        if server_before != self.state.server.id || me_before != self.state.me.id {
            violated("identity_changed", || format!("server or me changed by {}", brief(&text)));
        }
        if took > Duration::from_millis(500) {
            violated("slow_frame", || format!("one frame took {took:?}: {}", &text[..text.len().min(200)]));
        }
        let Some(before) = before else { return };
        let after = &self.state;
        if !changed.all {
            if before.channels != after.channels && !changed.channels {
                violated("changed_channels", || format!("channels changed unsaid by {}", brief(&text)));
            }
            if before.dms != after.dms && !changed.channels {
                violated("changed_dms", || format!("dms changed unsaid by {}", brief(&text)));
            }
            if before.members != after.members && !changed.members {
                violated("changed_members", || format!("members changed unsaid by {}", brief(&text)));
            }
            if before.voice != after.voice && !changed.voice {
                violated("changed_voice", || format!("voice changed unsaid by {}", brief(&text)));
            }
            if before.server != after.server && !changed.server {
                violated("changed_server", || format!("server changed unsaid by {}", brief(&text)));
            }
            // The logs this frame names; a frame that names none (ready,
            // purged) may touch them all.
            let named: Vec<String> = ["channel", "id"].iter().filter_map(|k| frame_field(&frame, k)).collect();
            let logs_changed = if named.is_empty() {
                self.ids.iter().any(|id| before.log(id) != after.log(id))
            } else {
                named.iter().any(|id| before.log(id) != after.log(id))
            };
            if logs_changed && !changed.messages {
                violated("changed_messages", || format!("a log changed unsaid by {}", brief(&text)));
            }
        }
    }
}

fn brief(text: &str) -> &str {
    let mut end = text.len().min(300);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn frame_field(frame: &Frame, key: &str) -> Option<String> {
    match (frame, key) {
        (Frame::Message { m }, "channel") => Some(m.channel.clone()),
        (Frame::History { channel, .. }, "channel")
        | (Frame::Edited { channel, .. }, "channel")
        | (Frame::Deleted { channel, .. }, "channel")
        | (Frame::FileChanged { channel, .. }, "channel")
        | (Frame::Reaction { channel, .. }, "channel")
        | (Frame::Read { channel, .. }, "channel") => Some(channel.clone()),
        (Frame::ChannelDeleted { id, .. }, "id") => Some(id.clone()),
        (Frame::Channel { channel }, "id") => Some(channel.id.clone()),
        (Frame::Dm { dm }, "channel") => Some(dm.channel.clone()),
        _ => None,
    }
}

fuzz_target!(|ops: Vec<Op>| {
    let me = person(0).id().to_owned();
    let first = Op::Ready {
        channels: vec![(0, 1, false), (4, 2, false), (8, 3, true)],
        dms: vec![1, 5],
        members: vec![0, 1, 2],
        voice: vec![],
        other_server: false,
        other_me: false,
    };
    let ready = Run::ready_json(&me, &first);
    let Ok(Frame::Ready(ready)) = Frame::parse(&ready.to_string()) else {
        unreachable!()
    };
    let mut run = Run {
        state: State::new(*ready),
        me,
        ids: BTreeSet::new(),
        sent: 0,
    };
    for id in ["c0", "c4", "c8", "d1", "d5"] {
        run.ids.insert(id.to_owned());
    }
    for op in ops.iter().take(64) {
        let frames = run.frames(op);
        let careful = frames.len() == 1;
        for frame in frames {
            run.step(frame, careful);
        }
        check_state(&run.state, run.ids.iter());
    }
    // A state holds no more than what was sent to it, give or take.
    let held = state_bytes(&run.state, run.ids.iter());
    if held > 4 * run.sent + (1 << 20) {
        violated("amplified", || format!("{held} bytes held after {} sent", run.sent));
    }
});
