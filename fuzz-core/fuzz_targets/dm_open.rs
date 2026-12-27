//! What a server hands on as a sealed text or file (`dm::Conversation`), and
//! the file a program keeps of whom it seals to (`Pins`). Nothing panics;
//! what was sealed opens as it was and as nothing else.
#![no_main]

use std::sync::OnceLock;

use arbitrary::Arbitrary;
use base64::Engine as _;
use libfuzzer_sys::fuzz_target;
use schatter_core::dm::{Conversation, Purpose};
use schatter_core::{Identity, Pins};
use schatter_fuzz_core::violated;

const SERVER: &str = "5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e";

#[derive(Arbitrary, Debug)]
struct Input {
    /// A text as it comes, and bytes to be put in base64.
    any: String,
    raw: Vec<u8>,
    size: u64,
    id: String,
    meta: String,
    text: String,
    nonce: [u8; 24],
    /// Which bit of the sealed text is turned.
    bit: usize,
    pins: String,
}

/// Who it is, the other's id, and what they have between them.
fn talk() -> &'static (String, String, Conversation) {
    static TALK: OnceLock<(String, String, Conversation)> = OnceLock::new();
    TALK.get_or_init(|| {
        let me = Identity::from_secret([1; 32], "");
        let peer = Identity::from_secret([2; 32], "").id().to_owned();
        let talk = Conversation::new(&me, SERVER, &peer).expect("two keys");
        (me.id().to_owned(), peer, talk)
    })
}

fuzz_target!(|i: Input| {
    let (me, peer, talk) = talk();
    let b64 = base64::engine::general_purpose::STANDARD;
    let open = |what, author: &str, content: &str| talk.open(what, author, &i.id, content);
    let _ = open(Purpose::Message, me, &i.any);
    let _ = open(Purpose::Message, me, &b64.encode(&i.raw));
    let _ = talk.open_file(me, &i.id, 0, i.size, &i.raw);
    let sealed = talk.seal_with(Purpose::Message, me, &i.id, &i.meta, &i.text, i.nonce);
    if let Some(sealed) = sealed {
        // What a server would not take of anyone does not open either.
        let fair = i.meta.len() <= 4096 && !i.text.contains('\0');
        let inside = fair.then(|| (i.meta.clone(), i.text.clone()));
        if open(Purpose::Message, me, &sealed) != inside {
            violated("dm_round", || "a sealed text did not open as it was".into());
        }
        let mut raw = b64.decode(&sealed).expect("base64");
        if !schatter_proto::sealed_len_ok(raw.len()) {
            violated("dm_length", || format!("{} bytes", raw.len()));
        }
        let at = i.bit % (raw.len() * 8);
        raw[at / 8] ^= 1 << (at % 8);
        let others = [
            open(Purpose::Edit, me, &sealed),
            open(Purpose::Message, peer, &sealed),
            open(Purpose::Message, me, &b64.encode(&raw)),
        ];
        if others.iter().any(Option::is_some) {
            violated("dm_forged", || "it opens as what it is not".into());
        }
    }
    let pins = Pins::read(&i.pins);
    if Pins::read(&pins.text()).text() != pins.text() {
        violated("dm_pins", || "what is kept is not read back".into());
    }
});
