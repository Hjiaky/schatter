//! A message in an encrypted channel (§5): what stands outside, what it is
//! bound to, and when one is taken.

use schatter_proto as proto;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::keys::At;
use crate::seal::{self, answers, object, whole};

/// What of a `meta` is content and goes inside: whom it mentions, and the
/// commands of a bot.
const INNER: [&str; 4] = ["all", "at", "cmds", "here"];

/// What is sealed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Message,
    /// An edit of a message that was written at `of`.
    Edit {
        of: At,
    },
    Ephemeral,
}

/// The `meta` outside: all a server learns beside the size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outer {
    pub at: At,
    /// The name of that epoch's key, in hex.
    pub key: String,
    /// Of an edit: where the message was written.
    pub of: Option<At>,
    /// The message it answers.
    pub re: Option<String>,
}

impl Outer {
    /// Reads one. Nothing else may stand beside what it has, so a client
    /// that puts more there would show the server more: refused. For a
    /// server as well, which holds a sender to it.
    pub fn read(meta: &str) -> Option<Self> {
        let map = object(meta)?;
        let known = ["enc", "ep", "g", "k", "oep", "og", "re"];
        if map.keys().any(|k| !known.contains(&k.as_str()))
            || map.get("enc").and_then(whole) != Some(proto::CHANNEL_ENC.into())
        {
            return None;
        }
        let at = |g: &str, ep: &str| {
            Some(At {
                generation: u32::try_from(map.get(g).and_then(whole)?).ok()?,
                epoch: map.get(ep).and_then(whole)?,
            })
        };
        let of = match (map.get("og"), map.get("oep")) {
            (None, None) => None,
            _ => Some(at("og", "oep")?),
        };
        let re = match map.get("re") {
            None => None,
            Some(Value::String(id)) if proto::valid_id(id) => Some(id.clone()),
            Some(_) => return None,
        };
        let key = map.get("k").and_then(Value::as_str)?;
        let at = at("g", "ep")?;
        if !proto::is_hex(key, 32) || of.is_some_and(|of| of > at) {
            return None;
        }
        Some(Self {
            at,
            key: key.to_owned(),
            of,
            re,
        })
    }

    /// As it goes out: one line, its keys in order.
    pub fn text(&self) -> String {
        let mut map = Map::new();
        map.insert("enc".into(), proto::CHANNEL_ENC.into());
        map.insert("g".into(), self.at.generation.into());
        map.insert("ep".into(), self.at.epoch.into());
        map.insert("k".into(), self.key.as_str().into());
        if let Some(of) = self.of {
            map.insert("og".into(), of.generation.into());
            map.insert("oep".into(), of.epoch.into());
        }
        if let Some(re) = &self.re {
            map.insert("re".into(), re.as_str().into());
        }
        Value::Object(map).to_string()
    }
}

/// A `meta` in two: which message it answers, for outside, and what goes
/// inside. `None` where it has something that has no place in an encrypted
/// channel, a file above all: left out without a word, it would be lost.
pub(crate) fn split(meta: Option<&str>) -> Option<(Option<String>, String)> {
    let mut map = match meta {
        None => Map::new(),
        Some(meta) => object(meta)?,
    };
    let re = match map.remove("re") {
        None => None,
        Some(Value::String(id)) if proto::valid_id(&id) => Some(id),
        Some(_) => return None,
    };
    let inner = seal::inner(&mut map, &INNER);
    map.is_empty().then_some((re, inner))
}

/// The two together again.
pub(crate) fn join(outer: &str, inner: &str) -> Option<Option<String>> {
    let mut outer = object(outer)?;
    outer.retain(|key, _| key == "re");
    debug_assert!(answers(&outer).is_some() || outer.is_empty());
    seal::joined(&outer, inner, &INNER)
}

/// What a seal is bound to, so that it opens as nothing else, under no other
/// id, name, channel or epoch.
pub(crate) fn bound(
    server: &str,
    channel: &str,
    what: What,
    at: At,
    author: &str,
    id: &str,
) -> String {
    let to = |purpose: &str| {
        format!(
            "{purpose}\n{server}\n{channel}\n{}\n{}\n{author}\n{id}",
            at.generation, at.epoch
        )
    };
    match what {
        What::Message => to("schatter-ch-msg-v1"),
        What::Edit { of } => format!(
            "{}\n{}\n{}",
            to("schatter-ch-edit-v1"),
            of.generation,
            of.epoch
        ),
        What::Ephemeral => to("schatter-ch-eph-v1"),
    }
}

/// Which messages of a history, oldest first, stand where they can: one
/// whose epoch is lower than that of a message before it was put there
/// later, by somebody who had an old key (§4.4).
pub fn in_order(history: &[At]) -> Vec<bool> {
    let mut highest = None;
    history
        .iter()
        .map(|at| {
            let stands = highest.is_none_or(|h| h <= *at);
            highest = highest.max(Some(*at));
            stands
        })
        .collect()
}
