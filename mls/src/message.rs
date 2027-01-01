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

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "0123456789abcdef0123456789abcdef";

    fn at(generation: u32, epoch: u64) -> At {
        At { generation, epoch }
    }

    #[test]
    fn what_stands_outside() {
        let outer = Outer {
            at: at(1, 17),
            key: KEY.into(),
            of: Some(at(1, 3)),
            re: Some("message0000000000000".into()),
        };
        let text = outer.text();
        assert_eq!(
            text,
            format!(
                r#"{{"enc":2,"ep":17,"g":1,"k":"{KEY}","oep":3,"og":1,"re":"message0000000000000"}}"#
            )
        );
        assert_eq!(Outer::read(&text), Some(outer));
        let plain = format!(r#"{{"enc":2,"g":1,"ep":17,"k":"{KEY}"}}"#);
        assert!(Outer::read(&plain).is_some());
        for (from, to) in [
            ("2", "1"),
            (r#""g":1"#, r#""g":4294967296"#),
            (r#""g":1"#, r#""g":-1"#),
            (r#""g":1,"#, ""),
            ("17", "1.5"),
            ("17", "1e300"),
            (KEY, "0123"),
            (KEY, &KEY.to_uppercase()),
            ("}", r#","at":[]}"#),
            ("}", r#","re":4}"#),
            ("}", r#","re":"x"}"#),
            ("}", r#","og":1}"#),
            // Written after it was edited.
            ("}", r#","og":2,"oep":0}"#),
            ("}", ""),
        ] {
            let changed = plain.replacen(from, to, 1);
            assert_eq!(Outer::read(&changed), None, "{changed}");
        }
        // JavaScript does not tell 17.0 from 17.
        assert_eq!(
            Outer::read(&plain.replace("17", "17.0")).map(|o| o.at),
            Some(at(1, 17))
        );
    }

    #[test]
    fn a_meta_in_two() {
        let meta = r#"{"re":"message0000000000000","at":["x"],"cmds":["/a"]}"#;
        let (re, inner) = split(Some(meta)).unwrap();
        assert_eq!(re.as_deref(), Some("message0000000000000"));
        assert_eq!(inner, r#"{"at":["x"],"cmds":["/a"]}"#);
        assert_eq!(split(None), Some((None, String::new())));
        // Not left out without a word.
        assert_eq!(split(Some(r#"{"files":[]}"#)), None);
        assert_eq!(split(Some(r#"{"game":{}}"#)), None);
        assert_eq!(split(Some("x")), None);
        let outer = format!(r#"{{"enc":2,"g":1,"ep":1,"k":"{KEY}","re":"message0000000000000"}}"#);
        let joined = join(&outer, r#"{"at":["x"],"files":[],"re":"other"}"#).unwrap();
        assert_eq!(
            joined.as_deref(),
            Some(r#"{"at":["x"],"re":"message0000000000000"}"#)
        );
    }

    /// Bound to all that says what it is.
    #[test]
    fn what_a_seal_is_bound_to() {
        let of = |what, at| bound("s", "c", what, at, "a", "i");
        assert_eq!(
            of(What::Message, at(1, 2)),
            "schatter-ch-msg-v1\ns\nc\n1\n2\na\ni"
        );
        assert_eq!(
            of(What::Ephemeral, at(1, 2)),
            "schatter-ch-eph-v1\ns\nc\n1\n2\na\ni"
        );
        let edit = of(What::Edit { of: at(1, 2) }, at(3, 4));
        assert_eq!(edit, "schatter-ch-edit-v1\ns\nc\n3\n4\na\ni\n1\n2");
    }

    #[test]
    fn a_history_rises() {
        let all = [
            at(1, 1),
            at(1, 3),
            at(1, 2),
            at(1, 3),
            at(2, 0),
            at(1, 9),
            at(2, 0),
        ];
        assert_eq!(in_order(&all), [true, true, false, true, true, false, true]);
    }
}
