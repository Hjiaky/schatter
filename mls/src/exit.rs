//! The last look at whatever leaves a client (§4.6), by whoever made it: what
//! names an encrypted channel goes out only if its kind is on a short list,
//! and where it carries content, only sealed. The id alone decides, never
//! what a server says of the channel.
//!
//! `mls/tests/vectors/exit.json` holds every client to this.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use schatter_proto as proto;
use serde_json::{Map, Value};

use crate::message::Outer;
use crate::seal::whole;

/// What may name an encrypted channel, each with all the fields it has, and
/// carries nothing that was written. That a name, a topic, a reaction's emoji
/// and who is on the list are in the clear is decided (§6).
const BARE: [(&str, &[&str]); 13] = [
    ("acl_get", &["channel"]),
    ("delete", &["channel", "id", "ts", "sig"]),
    (
        "history",
        &["channel", "before", "after", "around", "limit"],
    ),
    ("messages_get", &["channel", "ids"]),
    ("mls_bad", &["channel", "generation", "epoch", "hash"]),
    (
        "mls_commit",
        &[
            "channel",
            "generation",
            "epoch",
            "commit",
            "info",
            "welcome",
            "act",
        ],
    ),
    ("mls_group", &["channel"]),
    ("mls_log", &["channel", "generation", "epoch"]),
    ("mls_packages", &["channel", "users"]),
    (
        "mls_restart",
        &["channel", "generation", "state", "sig", "act"],
    ),
    ("notify_set", &["scope", "level"]),
    ("react", &["channel", "id", "emoji", "on", "ts", "sig"]),
    ("read", &["channel", "seq"]),
];

/// The fields of what goes only sealed, and of an action: one that makes a
/// channel has the state of its group beside it.
const SEALED: [&str; 7] = ["channel", "id", "ts", "ttl", "content", "meta", "sig"];
const ACT: [&str; 6] = ["user", "id", "ts", "act", "sig", "state"];

/// Actions that may.
const ACTS: [&str; 4] = [
    "acl_set",
    "channel_create",
    "channel_delete",
    "channel_update",
];

/// Kinds whose `id` is that of something else: a message, an action, a file.
/// Of every other kind it may be a channel's.
const OWN_ID: [&str; 19] = [
    "act",
    "case_drop",
    "case_wear",
    "delete",
    "edit",
    "eph",
    "eph_cancel",
    "eph_piece",
    "file_begin",
    "file_cancel",
    "poke",
    "react",
    "reactions_get",
    "send",
    "sound_delete",
    "sound_update",
    "table_join",
    "table_leave",
    "table_send",
];

/// Fields that hold something else, which may look like a channel's id all
/// the same: other ids, and what a person wrote into a channel that is not
/// encrypted. Any field that is not here counts.
const OTHER: [&str; 20] = [
    "call", "claim", "code", "content", "data", "file", "host", "ids", "invite", "key", "meta",
    "name", "nonce", "re", "reason", "sdp", "sig", "text", "title", "topic",
];

/// Whether something in `map`, which is of the kind `kind`, is the id of an
/// encrypted channel.
fn names(kind: &str, map: &Map<String, Value>) -> bool {
    map.iter().any(|(key, value)| {
        let other = match key.as_str() {
            "id" => OWN_ID.contains(&kind),
            key => OTHER.contains(&key),
        };
        proto::is_enc_channel(key) || is_named(value, other)
    })
}

/// As [`names`], in a field that holds something `other`: that goes for a text
/// and a list of them, not for what has fields of its own.
fn is_named(value: &Value, other: bool) -> bool {
    match value {
        Value::String(text) => !other && proto::is_enc_channel(text),
        Value::Array(list) => list.iter().any(|v| is_named(v, other)),
        Value::Object(map) => names("", map),
        _ => false,
    }
}

/// Whether `map` has no field but these and its kind: another would carry
/// out what nobody looked at.
fn only(map: &Map<String, Value>, fields: &[&str]) -> bool {
    map.keys().all(|k| k == "t" || fields.contains(&k.as_str()))
}

fn text<'a>(map: &'a Map<String, Value>, key: &str) -> &'a str {
    map.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// Whether `frame`, as it would be sent, may go.
pub fn may_leave(frame: &Value) -> bool {
    let Value::Object(map) = frame else {
        return !is_named(frame, false);
    };
    let kind = text(map, "t");
    let named = names(kind, map);
    if kind == "act" || map.contains_key("act") {
        // Signed as text: read as what it says.
        let (said, fields) = match map.get("act") {
            Some(Value::Object(act)) => (act.get("act").and_then(Value::as_str), Some(act)),
            Some(act) => (act.as_str(), (kind == "act").then_some(map)),
            None => (None, None),
        };
        // Nobody takes what does not read, and nobody can say what is in it.
        let Some(act) = said.and_then(|a| serde_json::from_str::<Value>(a).ok()) else {
            return false;
        };
        let named = match &act {
            Value::Object(act) => names(text(act, "k"), act),
            act => is_named(act, false),
        } || named;
        if named && !(act.as_object().is_some_and(act_may) && fields.is_some_and(|f| only(f, &ACT)))
        {
            return false;
        }
    }
    if kind == "act" || !named {
        return true;
    }
    match kind {
        "send" | "eph" => only(map, &SEALED) && is_sealed(map, false),
        "edit" => only(map, &SEALED) && is_sealed(map, true),
        _ => BARE.iter().any(|(k, f)| *k == kind && only(map, f)),
    }
}

fn act_may(act: &Map<String, Value>) -> bool {
    let kind = text(act, "k");
    // Made as an encrypted one, or its id would be a promise nobody keeps.
    let encrypted = kind != "channel_create"
        || act.get("enc").and_then(whole) == Some(proto::CHANNEL_ENC.into());
    ACTS.contains(&kind) && encrypted
}

/// Whether the content is what a seal of ours can be, beside nothing but
/// what may stand outside. That it opens is the sealing's own business.
fn is_sealed(map: &Map<String, Value>, edit: bool) -> bool {
    let sealed = STANDARD.decode(text(map, "content"));
    Outer::read(text(map, "meta")).is_some_and(|o| o.of.is_some() == edit)
        && sealed.is_ok_and(|bytes| proto::sealed_len_ok(bytes.len()))
}

/// What goes out beside the frames once there are encrypted calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Media {
    Voice,
    Camera,
    Still,
    Screen,
    ScreenSound,
}

/// Whether media may go out into `channel`. In an encrypted one only sealed,
/// with one exception: the picture of a screen that its sharer `chose`, by a
/// press and for this one share, to send in the clear (§8).
pub fn media_may_leave(channel: &str, what: Media, sealed: bool, chose: bool) -> bool {
    !proto::is_enc_channel(channel) || sealed || (what == Media::Screen && chose)
}
