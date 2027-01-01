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

/// What may name an encrypted channel and carries nothing that was written.
/// That a name, a topic, a reaction's emoji and who is on the list are in
/// the clear is decided (§6).
const BARE: [&str; 13] = [
    "acl_get",
    "delete",
    "history",
    "messages_get",
    "mls_bad",
    "mls_commit",
    "mls_group",
    "mls_log",
    "mls_packages",
    "mls_restart",
    "notify_set",
    "react",
    "read",
];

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
        !other && is_named(value)
    })
}

fn is_named(value: &Value) -> bool {
    match value {
        Value::String(text) => proto::is_enc_channel(text),
        Value::Array(list) => list.iter().any(is_named),
        Value::Object(map) => names("", map),
        _ => false,
    }
}

fn text<'a>(map: &'a Map<String, Value>, key: &str) -> &'a str {
    map.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// Whether `frame`, as it would be sent, may go.
pub fn may_leave(frame: &Value) -> bool {
    let Value::Object(map) = frame else {
        return true;
    };
    let kind = text(map, "t");
    if kind == "act" || map.contains_key("act") {
        // Signed as text: read as what it says.
        let act = match map.get("act") {
            Some(Value::String(act)) => serde_json::from_str(act).ok(),
            Some(act) => act
                .get("act")
                .and_then(Value::as_str)
                .and_then(|a| serde_json::from_str(a).ok()),
            None => None,
        };
        match act {
            Some(Value::Object(act)) if names(text(&act, "k"), &act) => {
                if !act_may(&act) {
                    return false;
                }
            }
            Some(_) => {}
            // Nobody takes it, and nobody can say what is in it.
            None => return false,
        }
    }
    if kind == "act" || !names(kind, map) {
        return true;
    }
    match kind {
        "send" | "eph" => is_sealed(map, false),
        "edit" => is_sealed(map, true),
        _ => BARE.contains(&kind),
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
