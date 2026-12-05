//! What the fuzz targets share: seed frames, keys to sign with, and the
//! checks a [`State`] has to pass after every frame.
//!
//! A check that has already found its bug can be switched off, so the
//! fuzzer looks past it: `FUZZ_SKIP=name,name`. The names are those that
//! [`violated`] is called with.

pub mod seeds;

use std::collections::HashSet;
use std::sync::OnceLock;

use schatter_core::Identity;
use schatter_core::state::{MAX_CHANNELS, MAX_DMS, MAX_EMOJI, MAX_LOG, MAX_MEMBERS, MAX_REACTIONS};
use schatter_core::wire::Message;
use schatter_core::State;

/// The server in every made-up `ready`.
pub fn server_key() -> &'static Identity {
    static KEY: OnceLock<Identity> = OnceLock::new();
    KEY.get_or_init(|| Identity::from_secret([0x5e; 32], "server"))
}

/// Eight people with keys, so that the fuzzer can sign as them.
pub fn people() -> &'static [Identity] {
    static KEYS: OnceLock<Vec<Identity>> = OnceLock::new();
    KEYS.get_or_init(|| {
        (1..=8u8)
            .map(|i| Identity::from_secret([i; 32], &format!("p{i}")))
            .collect()
    })
}

pub fn person(n: u8) -> &'static Identity {
    let all = people();
    &all[usize::from(n) % all.len()]
}

fn skipped() -> &'static HashSet<String> {
    static SKIP: OnceLock<HashSet<String>> = OnceLock::new();
    SKIP.get_or_init(|| {
        std::env::var("FUZZ_SKIP")
            .unwrap_or_default()
            .split(',')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect()
    })
}

/// A rule of the core does not hold. Panics (the fuzzer's crash) unless
/// that rule is in `FUZZ_SKIP`.
#[track_caller]
pub fn violated(name: &str, what: impl FnOnce() -> String) {
    if !skipped().contains(name) {
        panic!("[{name}] {}", what());
    }
}

/// Bytes a message holds, roughly: its strings.
pub fn message_bytes(m: &Message) -> usize {
    m.id.len()
        + m.channel.len()
        + m.author.len()
        + m.content.len()
        + m.meta.as_ref().map_or(0, String::len)
        + m.sig.len()
        + m.edit.as_ref().map_or(0, |e| e.sig.len())
        + m.reactions.iter().map(|r| r.e.len() + 8).sum::<usize>()
        + m.files.iter().map(|f| f.id.len() + f.h.len() + f.n.len()).sum::<usize>()
        + 64
}

/// Bytes a state holds, roughly, counting the logs of `ids`.
pub fn state_bytes<'a>(state: &State, ids: impl Iterator<Item = &'a String>) -> usize {
    let channels: usize = state
        .channels
        .iter()
        .map(|c| c.id.len() + c.name.len() + c.topic.len() + c.can.iter().map(String::len).sum::<usize>() + 64)
        .sum();
    let members: usize = state
        .members
        .values()
        .map(|m| 2 * m.id.len() + m.name.len() + m.groups.iter().map(String::len).sum::<usize>() + 64)
        .sum();
    let voice: usize = state
        .voice
        .values()
        .map(|v| 2 * v.user.len() + v.viewers.iter().map(String::len).sum::<usize>() + v.title.as_ref().map_or(0, String::len) + 64)
        .sum();
    let dms: usize = state.dms.iter().map(|d| d.channel.len() + d.peer.len() + 32).sum();
    let logs: usize = ids
        .filter_map(|id| state.log(id))
        .map(|log| log.messages.iter().map(message_bytes).sum::<usize>())
        .sum();
    channels + members + voice + dms + logs
}

/// What the architecture document promises of a [`State`], whatever a
/// server sent: every bound, and logs that are in order, one message per
/// id, of their own channel, and only of channels that are known.
pub fn check_state<'a>(state: &State, ids: impl Iterator<Item = &'a String>) {
    if state.channels.len() > MAX_CHANNELS {
        violated("channels_bound", || format!("{} channels", state.channels.len()));
    }
    if state.dms.len() > MAX_DMS {
        violated("dms_bound", || format!("{} dms", state.dms.len()));
    }
    if state.members.len() > MAX_MEMBERS {
        violated("members_bound", || format!("{} members", state.members.len()));
    }
    if state.voice.len() > MAX_MEMBERS {
        violated("voice_bound", || format!("{} in voice", state.voice.len()));
    }
    for v in state.voice.values() {
        let kept = v.title.as_deref();
        if kept.is_some_and(|t| !v.screen || !schatter_proto::screen_title_ok(t)) {
            violated("voice_title", || format!("a title that cannot be: {kept:?}"));
        }
    }
    let mut seen = HashSet::new();
    for c in &state.channels {
        if !seen.insert(c.id.as_str()) {
            violated("channel_twice", || format!("channel {:?} is listed twice", c.id));
        }
    }
    let mut seen = HashSet::new();
    for d in &state.dms {
        if !seen.insert(d.channel.as_str()) {
            violated("dm_twice", || format!("dm {:?} is listed twice", d.channel));
        }
    }
    for w in state.channels.windows(2) {
        if (w[0].position, &w[0].id) > (w[1].position, &w[1].id) {
            violated("channel_order", || "channels out of order".into());
        }
    }
    for id in ids {
        let Some(log) = state.log(id) else { continue };
        let known = state.channels.iter().any(|c| c.id == *id)
            || state.dms.iter().any(|d| d.channel == *id);
        if !known {
            violated("log_of_unknown", || format!("a log for unknown channel {id:?}"));
        }
        if log.messages.len() > MAX_LOG {
            violated("log_bound", || format!("{} messages in {id:?}", log.messages.len()));
        }
        let mut ids = HashSet::new();
        for m in &log.messages {
            if !ids.insert(m.id.as_str()) {
                violated("message_twice", || format!("message {:?} twice in {id:?}", m.id));
            }
            if m.channel != *id {
                violated("message_elsewhere", || {
                    format!("message of {:?} in the log of {id:?}", m.channel)
                });
            }
            if m.reactions.len() > MAX_REACTIONS {
                violated("reactions_bound", || {
                    format!("{} kinds of reaction on one message", m.reactions.len())
                });
            }
            if m.reactions.iter().any(|r| r.e.is_empty() || r.e.len() > MAX_EMOJI) {
                violated("emoji_bound", || "a reaction longer than MAX_EMOJI kept".into());
            }
        }
        for w in log.messages.windows(2) {
            if w[0].seq > w[1].seq {
                violated("log_order", || format!("log of {id:?} out of order"));
            }
        }
    }
}
