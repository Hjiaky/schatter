//! The signature checks with whatever a server puts in the fields: keys and
//! signatures that are no hex, of any length, texts with line breaks. They
//! answer, never panic, and never say yes to what nobody signed.
#![no_main]

use arbitrary::Arbitrary;
use libfuzzer_sys::fuzz_target;
use schatter_core::verify;
use schatter_core::wire::{AuditEntry, Edit, Ephemeral, Message, Reaction};
use schatter_fuzz_core::{person, violated};

#[derive(Arbitrary, Debug)]
struct Input {
    server: String,
    channel: String,
    id: String,
    author: String,
    content: String,
    meta: Option<String>,
    ts: i64,
    sig: String,
    edit: Option<(i64, String)>,
    on: bool,
    ttl: u32,
    /// Sign the fields as person n, so that the check can say yes.
    signer: Option<u8>,
}

fuzz_target!(|i: Input| {
    let mut m = Message {
        seq: 0,
        id: i.id.clone(),
        channel: i.channel.clone(),
        author: i.author.clone(),
        content: i.content.clone(),
        meta: i.meta.clone(),
        ts: i.ts,
        at: 0,
        sig: i.sig.clone(),
        edit: i.edit.clone().map(|(ts, sig)| Edit { ts, sig }),
        reactions: vec![],
        ping: false,
        files: vec![],
        verified: false,
        seal: Default::default(),
        shut: None,
        epoch: None,
    };
    if let Some(n) = i.signer {
        let p = person(n);
        m.author = p.id().to_owned();
        m.edit = None;
        let payload = match &m.meta {
            None => schatter_proto::message_payload(&i.server, &m.channel, &m.id, m.ts, &m.content),
            Some(meta) => schatter_proto::message_payload_v2(&i.server, &m.channel, &m.id, m.ts, meta, &m.content),
        };
        m.sig = p.sign(&payload);
        // A signature over fields the rules refuse (an empty channel, an id
        // that is no id, a time nobody may name, a line break before the
        // last field) is honest and does not count, by design.
        let fits = schatter_proto::one_line(&i.server)
            && !m.channel.is_empty()
            && m.channel.len() <= 64
            && schatter_proto::one_line(&m.channel)
            && schatter_proto::valid_id(&m.id)
            && (0..=schatter_proto::MAX_TIME_MS).contains(&m.ts)
            && m.meta.as_deref().is_none_or(schatter_proto::one_line);
        if fits && !verify::message(&i.server, &m) {
            violated("verify_honest", || "an honest signature does not verify".into());
        }
        // The same signature for another channel or text says no.
        let mut other = m.clone();
        other.content.push('x');
        if verify::message(&i.server, &other) {
            violated("verify_forged", || format!("a changed message verifies: {other:?}"));
        }
        let mut other = m.clone();
        other.channel.push('x');
        if verify::message(&i.server, &other) {
            violated("verify_forged", || format!("a moved message verifies: {other:?}"));
        }
    } else if verify::message(&i.server, &m) {
        violated("verify_forged", || format!("an unsigned message verifies: {m:?}"));
    }
    let r = Reaction { user: i.author.clone(), emoji: i.content.clone(), ts: i.ts, sig: i.sig.clone() };
    let _ = verify::reaction(&i.server, &i.channel, &i.id, &i.author, &i.content, i.on, i.ts, &i.sig);
    let _ = verify::reaction_item(&i.server, &i.channel, &i.id, &r);
    let _ = verify::poke(&i.server, &i.channel, &i.author, &i.id, i.ts, &i.content, &i.sig);
    let _ = verify::deleted(&i.server, &i.channel, &i.id, &i.author, i.ts, &i.sig);
    let _ = verify::audit(&i.server, &AuditEntry {
        seq: 0, id: i.id.clone(), actor: i.author.clone(), ts: i.ts, at: 0,
        act: i.content.clone(), sig: Some(i.sig.clone()), verified: None,
    });
    let _ = verify::ephemeral(&i.server, &Ephemeral {
        id: i.id, channel: i.channel, author: i.author, ts: i.ts, ttl: i.ttl,
        content: i.content, meta: i.meta, sig: i.sig, at: 0,
        seal: Default::default(), parts: None,
    });
});
