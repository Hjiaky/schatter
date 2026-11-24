//! Who said what. Every message, edit, reaction, poke, deletion and action
//! carries its maker's signature; these check them. A [`crate::Session`]
//! does so for everything that passes through it.

use schatter_proto as proto;

use crate::wire::{AuditEntry, Edit, Ephemeral, Message, Reaction};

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
    proto::verify(from, &proto::poke_payload(server_id, to, id, ts, text), sig)
}

/// Whether `by` signed the deletion of this message.
pub fn deleted(server_id: &str, channel: &str, id: &str, by: &str, ts: i64, sig: &str) -> bool {
    proto::verify(by, &proto::delete_payload(server_id, channel, id, ts), sig)
}

/// Whether the actor signed this entry of the audit log; `None` where it
/// carries no signature of its own.
pub fn audit(server_id: &str, e: &AuditEntry) -> Option<bool> {
    let sig = e.sig.as_deref()?;
    Some(proto::verify(
        &e.actor,
        &proto::act_payload(server_id, &e.id, e.ts, &e.act),
        sig,
    ))
}

/// Whether `e.author` signed this ephemeral message as it is: its text,
/// its files, and how long it is to be shown.
pub fn ephemeral(server_id: &str, e: &Ephemeral) -> bool {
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
