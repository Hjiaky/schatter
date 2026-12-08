//! Who said what. Every message, edit, reaction, poke, press, deletion and action
//! carries its maker's signature; these check them. A [`crate::Session`]
//! does so for everything that passes through it.
//!
//! A signed string is lines, and only its last field may hold a line
//! break. Whoever signs keeps to that; a server need not. So every field
//! that stands before the last is held to one line here ([`lines`]) before
//! a signature counts: otherwise a server could move the first lines of
//! someone's text into `meta`, or into the id and the time, and what is
//! left would still pass as signed.

use schatter_proto as proto;

use crate::wire::{AuditEntry, Edit, Ephemeral, Message, Reaction};

// What goes into a signed string is held to the form the server holds a
// sender to before it is checked: an id is an id, a channel or a meta is
// one line, a time is one a sender may name. Otherwise the same bytes cut
// along other lines (an id that takes the time, a time that takes the first
// line of the text) would pass as what the author signed.

/// A field of a signed string that is not the last: one line.
fn line(field: &str) -> bool {
    !field.contains(['\n', '\r'])
}

/// A channel as a signed string names it: one line, of a sensible length.
fn channel_ok(channel: &str) -> bool {
    !channel.is_empty() && channel.len() <= MAX_CHANNEL_LEN && line(channel)
}

/// A time a sender may name.
fn time(ts: i64) -> bool {
    (0..=proto::MAX_TIME_MS).contains(&ts)
}

/// Longest channel id taken into a signed string. The server's are 24 hex
/// digits.
const MAX_CHANNEL_LEN: usize = 64;

/// Whether `m.author` signed this message as it is: its text, or the edit
/// that replaced it.
pub fn message(server_id: &str, m: &Message) -> bool {
    if let Some(edit) = &m.edit {
        return edited(
            server_id,
            &m.author,
            &m.channel,
            &m.id,
            &m.content,
            m.meta.as_deref(),
            edit,
        );
    }
    if !line(server_id)
        || !channel_ok(&m.channel)
        || !proto::valid_id(&m.id)
        || !time(m.ts)
        || m.meta.as_deref().is_some_and(|meta| !line(meta))
    {
        return false;
    }
    let payload = match &m.meta {
        None => proto::message_payload(server_id, &m.channel, &m.id, m.ts, &m.content),
        Some(meta) => {
            proto::message_payload_v2(server_id, &m.channel, &m.id, m.ts, meta, &m.content)
        }
    };
    proto::verify(&m.author, &payload, &m.sig)
}

/// Whether `author` signed the edit that gives the message this text.
pub fn edited(
    server_id: &str,
    author: &str,
    channel: &str,
    id: &str,
    content: &str,
    meta: Option<&str>,
    edit: &Edit,
) -> bool {
    let meta = meta.unwrap_or("");
    if !line(server_id)
        || !channel_ok(channel)
        || !proto::valid_id(id)
        || !time(edit.ts)
        || !line(meta)
    {
        return false;
    }
    let payload = proto::edit_payload(server_id, channel, id, edit.ts, meta, content);
    proto::verify(author, &payload, &edit.sig)
}

/// Whether `user` signed adding (`on`) or taking back this reaction.
#[allow(clippy::too_many_arguments)]
pub fn reaction(
    server_id: &str,
    channel: &str,
    id: &str,
    user: &str,
    emoji: &str,
    on: bool,
    ts: i64,
    sig: &str,
) -> bool {
    if !line(server_id) || !channel_ok(channel) || !proto::valid_id(id) || !time(ts) {
        return false;
    }
    let payload = proto::react_payload(server_id, channel, id, ts, on, emoji);
    proto::verify(user, &payload, sig)
}

/// The same for an entry of the list of who reacted (always `on`).
pub fn reaction_item(server_id: &str, channel: &str, id: &str, r: &Reaction) -> bool {
    reaction(
        server_id, channel, id, &r.user, &r.emoji, true, r.ts, &r.sig,
    )
}

/// Whether `from` signed this poke, for `to` and nobody else.
pub fn poke(
    server_id: &str,
    to: &str,
    from: &str,
    id: &str,
    ts: i64,
    text: &str,
    sig: &str,
) -> bool {
    if !line(server_id) || !line(to) || !proto::valid_id(id) || !time(ts) {
        return false;
    }
    proto::verify(from, &proto::poke_payload(server_id, to, id, ts, text), sig)
}

/// Whether `from` pressed `button` of the message `msg` in `channel`, as
/// the press `id` made at `ts`. Every field is held to the form a server
/// holds a presser to before the signature counts.
#[allow(clippy::too_many_arguments)]
pub fn press(
    server_id: &str,
    channel: &str,
    msg: &str,
    button: &str,
    id: &str,
    ts: i64,
    from: &str,
    sig: &str,
) -> bool {
    if !line(server_id)
        || !channel_ok(channel)
        || !proto::valid_id(msg)
        || !proto::panel::valid_id(button)
        || !proto::valid_id(id)
        || !time(ts)
    {
        return false;
    }
    let payload = proto::press_payload(server_id, channel, msg, button, id, ts);
    proto::verify(from, &payload, sig)
}

/// Whether `by` signed the deletion of this message.
pub fn deleted(server_id: &str, channel: &str, id: &str, by: &str, ts: i64, sig: &str) -> bool {
    if !line(server_id) || !channel_ok(channel) || !proto::valid_id(id) || !time(ts) {
        return false;
    }
    proto::verify(by, &proto::delete_payload(server_id, channel, id, ts), sig)
}

/// Whether the actor stands behind this entry of the audit log.
///
/// - `Some(true)`: the actor signed it. Most actions carry the actor's
///   signature of their own; a moderator's deletion of someone else's
///   message carries, inside `act`, the moderator's signature over the
///   deletion, and that is what is checked.
/// - `Some(false)`: a signature that does not match, or a deletion whose
///   signature inside is missing, malformed or someone else's.
/// - `None`: no signature at all. Only the server says the actor did this
///   (a server of an older version logged actions unsigned), so whoever
///   shows it must not show it as the actor's word.
pub fn audit(server_id: &str, e: &AuditEntry) -> Option<bool> {
    if let Some(sig) = e.sig.as_deref() {
        return Some(
            line(server_id)
                && proto::valid_id(&e.id)
                && time(e.ts)
                && proto::verify(
                    &e.actor,
                    &proto::act_payload(server_id, &e.id, e.ts, &e.act),
                    sig,
                ),
        );
    }
    let act: serde_json::Value = serde_json::from_str(&e.act).ok()?;
    if act.get("k").and_then(|k| k.as_str()) != Some("message_delete") {
        return None;
    }
    let field = |name: &str| act.get(name).and_then(|v| v.as_str());
    let signed = match (
        field("channel"),
        field("id"),
        act.get("ts").and_then(|v| v.as_i64()),
        field("sig"),
    ) {
        // The time shown is the entry's: it has to be the one signed.
        (Some(channel), Some(id), Some(ts), Some(sig)) if ts == e.ts => {
            deleted(server_id, channel, id, &e.actor, ts, sig)
        }
        _ => false,
    };
    Some(signed)
}

/// Whether `e.author` signed this ephemeral message as it is: its text,
/// its files, and how long it is to be shown.
pub fn ephemeral(server_id: &str, e: &Ephemeral) -> bool {
    let meta = e.meta.as_deref().unwrap_or("");
    if !line(server_id)
        || !channel_ok(&e.channel)
        || !proto::valid_id(&e.id)
        || !time(e.ts)
        || !line(meta)
    {
        return false;
    }
    let payload =
        proto::ephemeral_payload(server_id, &e.channel, &e.id, e.ts, e.ttl, meta, &e.content);
    proto::verify(&e.author, &payload, &e.sig)
}

/// Longest list of commands taken into a signed string: four times what a
/// server takes from a bot.
const MAX_COMMANDS_LEN: usize = 4 * schatter_proto::command::MAX_LIST_BYTES;

/// Whether `bot` signed this list of commands for this server at `ts`.
pub fn commands(server_id: &str, bot: &str, ts: i64, commands: &str, sig: &str) -> bool {
    line(server_id)
        && proto::is_hex(bot, 64)
        && time(ts)
        && commands.len() <= MAX_COMMANDS_LEN
        && line(commands)
        && proto::verify(bot, &proto::commands_payload(server_id, ts, commands), sig)
}
