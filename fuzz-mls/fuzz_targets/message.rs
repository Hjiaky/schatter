//! A message: `meta`, `content`, author and id, as they come and honestly
//! sealed. And the exit, over any frame.
#![no_main]
use std::cell::RefCell;

use libfuzzer_sys::fuzz_target;
use schatter_fuzz_mls::{FIXTURE, common, disk, listed, machine};
use schatter_mls::machine::{Came, Kind, Machine, Opened};
use schatter_mls::message::What;

thread_local! {
    static MACHINE: RefCell<Machine> = RefCell::new({
        let mut m = machine(0, disk(0)).unwrap();
        m.connected(FIXTURE.now);
        m.take(listed(FIXTURE.epoch, false), FIXTURE.now);
        m
    });
}

fuzz_target!(|data: &[u8]| {
    let Some((how, rest)) = data.split_first() else {
        return;
    };
    let text = String::from_utf8_lossy(rest);
    let (meta, content) = text.split_once('\n').unwrap_or((&text, ""));
    let kind = [Kind::Message, Kind::Edit, Kind::Ephemeral][usize::from(how & 3) % 3];
    let author = common::user(1 + (how >> 6));
    let id = "message0000000000000";
    let channel = &FIXTURE.channel;
    MACHINE.with_borrow_mut(|machine| {
        let came = Came {
            channel,
            author: &author,
            id,
            meta,
            content,
            kind,
            new: how & 4 != 0,
        };
        let real = |m: &(u8, String, String, String)| m.2 == meta && m.3 == content;
        if matches!(machine.open_message(came), Opened::Open { .. }) {
            assert!(FIXTURE.messages.iter().any(real), "nobody sealed it");
        }
        // What was sealed opens as the same.
        let meta = (how & 8 != 0).then_some(meta);
        let (sealed, _) = machine.seal(channel, What::Message, id, meta, content, FIXTURE.now);
        if let Ok(sealed) = sealed {
            let me = common::user(FIXTURE.disks[0].0);
            let came = Came {
                channel,
                author: &me,
                id,
                meta: &sealed.meta,
                content: &sealed.content,
                kind: Kind::Message,
                new: true,
            };
            let Opened::Open { text, .. } = machine.open_message(came) else {
                panic!("it does not open again");
            };
            assert_eq!(text, content);
            let frame = serde_json::json!({
                "t": "send", "channel": channel, "id": id, "ts": 1, "sig": "",
                "meta": sealed.meta, "content": sealed.content,
            });
            assert!(schatter_mls::exit::may_leave(&frame));
        }
    });
    // Whatever names the channel, wherever, says nothing in a field of its
    // own: what goes is of a known kind with known fields.
    if let Ok(serde_json::Value::Object(mut frame)) = serde_json::from_str(&text) {
        let _ = schatter_mls::exit::may_leave(&frame.clone().into());
        frame.insert("channel".into(), channel.as_str().into());
        frame.insert("secret".into(), "hello".into());
        assert!(!schatter_mls::exit::may_leave(&frame.into()));
    }
});
