//! `schatter-proto`: the signed strings and the small parsers both server
//! and core take from there. Properties checked besides "no panic":
//! - `verify` accepts what was signed and nothing with a byte changed;
//! - `screen_stream_user` inverts `screen_stream_id`, and only one
//!   spelling names a user;
//! - `dm_channel_id` is symmetric and always 24 hex digits;
//! - two different tuples of fields that pass the server's own checks
//!   (no newline in any field but the last) never produce the same signed
//!   string within one payload kind.
#![no_main]

use arbitrary::Arbitrary;
use ed25519_dalek::{Signer, SigningKey};
use libfuzzer_sys::fuzz_target;
use schatter_proto as p;

#[derive(Arbitrary, Debug)]
struct Input {
    key: [u8; 32],
    server: String,
    a: String,
    b: String,
    c: String,
    d: String,
    ts: i64,
    ts2: i64,
    ttl: u32,
    on: bool,
    n: u64,
    flip: u16,
    sig: String,
    stream: String,
    bytes: Vec<u8>,
}

fuzz_target!(|i: Input| {
    // Pure functions: none may panic on anything.
    let payloads = [
        p::server_proof_payload(&i.a, &i.b),
        p::auth_payload(&i.server, &i.a, &i.b),
        p::message_payload(&i.server, &i.a, &i.b, i.ts, &i.c),
        p::message_payload_v2(&i.server, &i.a, &i.b, i.ts, &i.d, &i.c),
        p::ephemeral_payload(&i.server, &i.a, &i.b, i.ts, i.ttl, &i.d, &i.c),
        p::edit_payload(&i.server, &i.a, &i.b, i.ts, &i.d, &i.c),
        p::react_payload(&i.server, &i.a, &i.b, i.ts, i.on, &i.c),
        p::delete_payload(&i.server, &i.a, &i.b, i.ts),
        p::act_payload(&i.server, &i.a, i.ts, &i.c),
        p::game_payload(&i.server, &i.a, &i.b, i.n, &i.c),
        p::poke_payload(&i.server, &i.a, &i.b, i.ts, &i.c),
        p::press_payload(&i.server, &i.a, &i.b, &i.d, &i.c, i.ts),
        p::commands_payload(&i.server, i.ts, &i.c),
    ];
    let _ = p::is_hex(&i.a, i.a.len());
    let _ = p::valid_id(&i.a);
    let _ = p::verify(&i.a, &i.c, &i.sig);
    let _ = p::base64url(&i.bytes);

    // Signatures: what is signed verifies, a changed byte does not.
    let key = SigningKey::from_bytes(&i.key);
    let id = hex::encode(key.verifying_key().to_bytes());
    for payload in &payloads {
        let sig = hex::encode(key.sign(payload.as_bytes()).to_bytes());
        assert!(p::verify(&id, payload, &sig));
        let mut changed = payload.clone().into_bytes();
        if !changed.is_empty() {
            let at = usize::from(i.flip) % changed.len();
            changed[at] ^= 1;
            if let Ok(changed) = String::from_utf8(changed) {
                assert!(
                    !p::verify(&id, &changed, &sig),
                    "a changed payload verified"
                );
            }
        }
        // Upper-case hex is a different spelling and is refused.
        assert!(!p::verify(&id.to_uppercase(), payload, &sig) || id == id.to_uppercase());
    }

    // Screen stream ids.
    let user = hex::encode(i.key);
    let stream = p::screen_stream_id(&user);
    assert!(stream.len() <= 64, "stream id too long: {stream}");
    assert_eq!(p::screen_stream_user(&stream), Some(user));
    if let Some(user) = p::screen_stream_user(&i.stream) {
        assert!(p::is_hex(&user, 64));
        assert_eq!(
            p::screen_stream_id(&user),
            i.stream,
            "two spellings of one user"
        );
    }
    // Any string as user (the server only passes hex ids, but the function is public).
    let _ = p::screen_stream_id(&i.a);

    // Conversations.
    let dm = p::dm_channel_id(&i.server, &i.a, &i.b);
    assert_eq!(dm, p::dm_channel_id(&i.server, &i.b, &i.a));
    assert!(p::is_hex(&dm, p::DM_CHANNEL_ID_LEN));

    // Injectivity of signed strings under the server's own field rules.
    let clean = |s: &str| !s.contains('\n');
    if clean(&i.server) && clean(&i.a) && clean(&i.b) && clean(&i.d) {
        let one = p::message_payload_v2(&i.server, &i.a, &i.b, i.ts, &i.d, &i.c);
        let two = p::message_payload_v2(&i.server, &i.b, &i.a, i.ts2, &i.d, &i.c);
        if one == two {
            assert!(i.a == i.b && i.ts == i.ts2);
        }
        let one = p::act_payload(&i.server, &i.a, i.ts, &i.c);
        let two = p::act_payload(&i.server, &i.b, i.ts2, &i.d);
        if one == two {
            assert!(i.a == i.b && i.ts == i.ts2 && i.c == i.d);
        }
    }
});
