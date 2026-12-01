//! Who said what. Every message, edit, reaction, poke, deletion and action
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

/// Whether each of these is one line, as a field before the last has to be.
fn lines(fields: &[&str]) -> bool {
    fields.iter().all(|f| proto::one_line(f))
}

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
    if !lines(&[&m.channel, &m.id, m.meta.as_deref().unwrap_or("")]) {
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
    if !lines(&[channel, id, meta.unwrap_or("")]) {
        return false;
    }
    let payload = proto::edit_payload(server_id, channel, id, edit.ts, meta.unwrap_or(""), content);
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
    if !lines(&[channel, id]) {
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
    lines(&[to, id]) && proto::verify(from, &proto::poke_payload(server_id, to, id, ts, text), sig)
}

/// Whether `by` signed the deletion of this message.
pub fn deleted(server_id: &str, channel: &str, id: &str, by: &str, ts: i64, sig: &str) -> bool {
    lines(&[channel, id])
        && proto::verify(by, &proto::delete_payload(server_id, channel, id, ts), sig)
}

/// Whether the actor signed this entry of the audit log; `None` where it
/// carries no signature of its own.
pub fn audit(server_id: &str, e: &AuditEntry) -> Option<bool> {
    let sig = e.sig.as_deref()?;
    Some(
        lines(&[&e.id])
            && proto::verify(
                &e.actor,
                &proto::act_payload(server_id, &e.id, e.ts, &e.act),
                sig,
            ),
    )
}

/// Whether `e.author` signed this ephemeral message as it is: its text,
/// its files, and how long it is to be shown.
pub fn ephemeral(server_id: &str, e: &Ephemeral) -> bool {
    if !lines(&[&e.channel, &e.id, e.meta.as_deref().unwrap_or("")]) {
        return false;
    }
    let payload = proto::ephemeral_payload(
        server_id,
        &e.channel,
        &e.id,
        e.ts,
        e.ttl,
        e.meta.as_deref().unwrap_or(""),
        &e.content,
    );
    proto::verify(&e.author, &payload, &e.sig)
}
