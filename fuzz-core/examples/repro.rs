//! Plain reproductions of the findings of review 22, without libFuzzer:
//! `cargo run --release --example repro -- <name>` from `fuzz-core/`.
//! Each prints what it measured; none of them needs a nightly compiler.

use std::time::Instant;

use schatter_core::State;
use schatter_core::wire::Frame;
use serde_json::json;

const SERVER: &str = "5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e";
const ME: &str = "abababababababababababababababababababababababababababababababab";

fn frame(v: serde_json::Value) -> Frame {
    Frame::parse(&v.to_string()).expect("a frame")
}

fn ready(channels: Vec<serde_json::Value>, dms: Vec<serde_json::Value>) -> Frame {
    frame(json!({"t": "ready", "me": {"id": ME, "name": "me", "role": "member"},
        "server": {"id": SERVER, "name": "S"}, "channels": channels, "dms": dms}))
}

fn state(channels: usize, dms: usize) -> State {
    let channels = (0..channels)
        .map(|i| json!({"id": format!("c{i}"), "name": "n", "kind": "text", "position": i}))
        .collect();
    let dms = (0..dms)
        .map(|i| json!({"channel": format!("d{i}"), "peer": ME}))
        .collect();
    let Frame::Ready(r) = ready(channels, dms) else { unreachable!() };
    State::new(*r)
}

fn message(channel: &str, seq: i64, content: &str) -> Frame {
    frame(json!({"t": "message", "m": {"seq": seq, "id": format!("msg{seq:017}"),
        "channel": channel, "author": ME, "content": content, "ts": seq, "at": seq, "sig": "ab"}}))
}

fn rss_mb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
        })
        .unwrap_or(0)
        / 1024
}

fn main() {
    let which = std::env::args().nth(1).unwrap_or_default();
    match which.as_str() {
        // R22-1: the log has an end in messages, not in bytes.
        "log-bytes" => {
            let mut s = state(1, 0);
            let content = "x".repeat(4 * 1024 * 1024);
            let before = rss_mb();
            for seq in 0..400 {
                s.apply(&message("c0", seq, &content));
            }
            println!(
                "400 messages of 4 MB in one channel: {} kept, RSS {} MB -> {} MB",
                s.log("c0").unwrap().messages.len(),
                before,
                rss_mb()
            );
        }
        // R22-2: a message brings its own reactions, as many as it likes.
        "reactions" => {
            let mut s = state(1, 0);
            let reactions: Vec<_> = (0..10_000)
                .map(|i| json!({"e": format!("{}", "e".repeat(200)) + &i.to_string(), "n": 1}))
                .collect();
            s.apply(&frame(json!({"t": "message", "m": {"seq": 1, "id": "msg00000000000000001",
                "channel": "c0", "author": ME, "content": "x", "ts": 1, "at": 1, "sig": "ab",
                "reactions": reactions}})));
            let m = &s.log("c0").unwrap().messages[0];
            println!(
                "kinds of reaction kept on one message: {} (MAX_REACTIONS = {}), longest {} bytes (MAX_EMOJI = {})",
                m.reactions.len(),
                schatter_core::state::MAX_REACTIONS,
                m.reactions.iter().map(|r| r.e.len()).max().unwrap_or(0),
                schatter_core::state::MAX_EMOJI
            );
        }
        // R22-3: `purged` walks every log against every conversation.
        "purged" => {
            let mut s = state(2000, 10_000);
            for i in 0..2000 {
                s.apply(&message(&format!("c{i}"), 1, "x"));
            }
            for i in 0..10_000 {
                s.apply(&message(&format!("d{i}"), 1, "x"));
            }
            let purged = frame(json!({"t": "purged", "user": "00", "since_seq": 0}));
            let start = Instant::now();
            for _ in 0..10 {
                s.apply(&purged);
            }
            println!(
                "a purged frame of {} bytes takes {:?} each",
                json!({"t": "purged", "user": "00", "since_seq": 0}).to_string().len(),
                start.elapsed() / 10
            );
            // The same for `ready` again, which keeps logs of channels still there.
            let Frame::Ready(r) = ready(
                (0..2000).map(|i| json!({"id": format!("c{i}"), "name": "n", "kind": "text"})).collect(),
                (0..10_000).map(|i| json!({"channel": format!("d{i}"), "peer": ME})).collect(),
            ) else { unreachable!() };
            let again = Frame::Ready(r);
            let start = Instant::now();
            for _ in 0..3 {
                s.apply(&again);
            }
            println!("a ready again with 12000 logs takes {:?} each", start.elapsed() / 3);
        }
        // R22-4: a ready that lists a channel or a conversation twice.
        "twice" => {
            let r = ready(
                vec![
                    json!({"id": "c0", "name": "one", "kind": "text"}),
                    json!({"id": "c0", "name": "two", "kind": "voice"}),
                ],
                vec![json!({"channel": "d0", "peer": ME}), json!({"channel": "d0", "peer": SERVER})],
            );
            let Frame::Ready(r) = r else { unreachable!() };
            let mut s = State::new(*r);
            println!("channels: {:?}", s.channels.iter().map(|c| (&c.id, &c.name, c.kind)).collect::<Vec<_>>());
            println!("dms: {:?}", s.dms.iter().map(|d| (&d.channel, &d.peer[..4])).collect::<Vec<_>>());
            s.apply(&frame(json!({"t": "channel", "channel": {"id": "c0", "name": "renamed", "kind": "text"}})));
            println!("after a channel frame: {:?}", s.channels.iter().map(|c| (&c.id, &c.name)).collect::<Vec<_>>());
        }
        _ => eprintln!("which: log-bytes | reactions | purged | twice"),
    }
}
