//! Holds this crate to `vectors/`, which every other party is held to too:
//! the rules, and a device that comes back after a while, as the web
//! client's WASM runs it as well (`client/scripts/mls.check.mjs`).
// Tests may end on what they did not expect; the code they test may not.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use common::*;
use schatter_mls::machine::{Came, Kind, Opened};
use schatter_mls::message::What;
use schatter_mls::wire::{Frame, State};
use schatter_mls::{Error, Machine, Outside, Place, Refused, RustCrypto, Status};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zeroize::Zeroizing;

fn parse<T: for<'a> Deserialize<'a>>(v: &Value) -> T {
    serde_json::from_value(v.clone()).unwrap()
}

#[test]
fn every_rule_allows_and_refuses() {
    let all: Value = serde_json::from_str(include_str!("vectors/rules.json")).unwrap();
    let crypto = RustCrypto::default();
    let text = |key: &str| all[key].as_str().unwrap();
    let place = Place::new(text("server"), text("channel"), 1).unwrap();
    for case in all["commits"].as_array().unwrap() {
        let state: State = parse(&all["groups"][case["group"].as_str().unwrap()]);
        let mut group = Outside::new(&crypto, place.clone(), &state).unwrap();
        let commit = STANDARD.decode(case["commit"].as_str().unwrap()).unwrap();
        let before = group.tree().unwrap();
        let refused: Option<Refused> = parse(&case["refused"]);
        let what = &case["what"];
        match (group.take(&crypto, &commit, None), refused) {
            (Ok(_), None) => assert_eq!(group.epoch(), 2, "{what}"),
            (Err(Error::Refused(why)), Some(refused)) => {
                assert_eq!(why, refused, "{what}");
                assert_eq!(
                    group.tree().unwrap(),
                    before,
                    "{what}: and nothing happened"
                );
            }
            (came, _) => panic!("{what}: {came:?}"),
        }
    }
}

/// A device out of `machine.json`: whose it is, and its disk.
#[derive(Serialize, Deserialize)]
struct Disk {
    person: u8,
    user: String,
    stored: BTreeMap<String, String>,
}

impl Disk {
    fn of(dev: &Dev) -> Self {
        let stored = dev.store.iter();
        Self {
            person: dev.person,
            user: user(dev.person),
            stored: stored
                .map(|(k, v)| (k.clone(), STANDARD.encode(v)))
                .collect(),
        }
    }

    fn open(&self, server: &str, now: i64) -> Machine {
        let stored = self.stored.iter();
        let stored = stored.map(|(k, v)| (k.clone(), Zeroizing::new(STANDARD.decode(v).unwrap())));
        let person = self.person;
        let signer = Box::new(move |text: &str| sign(person, text));
        Machine::open(server, &self.user, "native", stored, signer, now)
            .unwrap()
            .0
    }
}

#[derive(Serialize, Deserialize)]
struct Written {
    author: String,
    id: String,
    meta: String,
    content: String,
    kind: Kind,
    new: bool,
}

impl Written {
    fn came<'a>(&'a self, channel: &'a str) -> Came<'a> {
        Came {
            channel,
            author: &self.author,
            id: &self.id,
            meta: &self.meta,
            content: &self.content,
            kind: self.kind,
            new: self.new,
        }
    }
}

const ABOUT: &str = "A device of an encrypted channel (docs/design/channel-encryption.md) that was away: its disk, what the server then sends it in order, and where that leads, the same for whoever runs it. `keys` is what it stores last of the channel's keys, byte for byte, `code` what two people compare, `messages` with what comes of opening each. `other` is the disk of a second device at the end, to take what the first makes. The identity of person n has the secret key of 32 bytes n. Written by mls/tests/vectors.rs, and read there and by client/scripts/mls.check.mjs.";

#[test]
#[ignore = "writes the vector anew"]
fn write_the_machine() {
    let mut w = World::with(&[1, 2, 3]);
    let mut messages: Vec<(Written, Value)> = Vec::new();
    let mut write =
        |w: &mut World, at: usize, n: u32, what: What, meta: Option<&str>, text: &str| {
            let id = format!("vector{n:014}");
            let sealed = w.seal(at, what, &id, meta, text).unwrap();
            messages.push((
                Written {
                    author: user(w.devs[at].person),
                    id,
                    meta: sealed.meta,
                    content: sealed.content,
                    kind: match what {
                        What::Message => Kind::Message,
                        What::Edit { .. } => Kind::Edit,
                        What::Ephemeral => Kind::Ephemeral,
                    },
                    new: false,
                },
                Value::Null,
            ));
        };
    write(&mut w, 1, 1, What::Message, None, "before it went away");
    let first = w.server.rooms[&w.channel].at();
    w.offline(2);
    let subject = Disk::of(&w.devs[2]);
    w.pass(DAY);
    w.device(4);
    w.settle();
    w.let_in(0, &[4], &[1, 2, 3, 4]);
    let mention = format!(r#"{{"at":["{}"],"re":"vector00000000000001"}}"#, user(3));
    write(&mut w, 1, 2, What::Message, Some(&mention), "Grüße, 🦀");
    write(
        &mut w,
        1,
        1,
        What::Edit { of: first },
        None,
        "before it went away, edited",
    );
    let c = w.channel.clone();
    let act = w.act(1, &[1, 2, 3]);
    let out = w.devs[0]
        .machine
        .take_out(&c, &[user(4)], act, w.now)
        .unwrap();
    w.done(0, out);
    w.settle();
    let out = w.devs[0].machine.restart(&c, &[], None, w.now).unwrap();
    w.done(0, out);
    w.settle();
    w.rest();
    write(&mut w, 0, 3, What::Message, None, "begun anew");
    write(&mut w, 0, 4, What::Ephemeral, None, "passing by");
    // Back: every frame it is sent, and what it says to them.
    w.now += DAY;
    w.server.tick(w.now);
    let now = w.now;
    w.online(2);
    let mut frames = Vec::new();
    while let Some(frame) = w.server.next(2) {
        frames.push(frame.clone());
        let out = w.devs[2].machine.take(frame, now);
        w.done(2, out);
    }
    assert_eq!(w.status(2), Some(Status::Open));
    let wrong = |from: &Written, change: fn(&mut Written)| {
        let mut copy: Written = parse(&serde_json::to_value(from).unwrap());
        change(&mut copy);
        (copy, Value::Null)
    };
    let more = [
        wrong(&messages[1].0, |m| m.author = user(2).replace('1', "2")),
        wrong(&messages[1].0, |m| m.author = user(1)),
        wrong(&messages[1].0, |m| m.id = "vector00000000000009".into()),
        wrong(&messages[0].0, |m| m.new = true),
        wrong(&messages[3].0, |m| {
            m.meta = m.meta.replace(r#""k":""#, r#""k":"0"#)
        }),
        wrong(&messages[3].0, |m| {
            m.meta = m.meta.replace(r#""g":2"#, r#""g":3"#)
        }),
        wrong(&messages[3].0, |m| m.meta = "{}".into()),
        wrong(&messages[3].0, |m| m.content = "AAAA".into()),
    ];
    messages.extend(more);
    for (m, opened) in &mut messages {
        *opened = serde_json::to_value(w.devs[2].machine.open_message(m.came(&c))).unwrap();
    }
    let messages: Vec<Value> = messages
        .into_iter()
        .map(|(m, opened)| json!({ "message": m, "opened": opened }))
        .collect();
    let keys = format!("keys/{c}");
    w.settle();
    let out = json!({
        "about": ABOUT,
        "server": w.server.id,
        "channel": c,
        "now": now,
        "device": subject,
        "frames": frames,
        "keys": STANDARD.encode(&w.devs[2].store[&keys]),
        "code": w.code(2),
        "messages": messages,
        "other": Disk::of(&w.devs[0]),
    });
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors/machine.json");
    std::fs::write(path, serde_json::to_string_pretty(&out).unwrap() + "\n").unwrap();
}

/// It does what it did when the vector was written: a state that an older
/// build of this stored still leads on (§12, "Order").
#[test]
fn a_device_comes_back() {
    let all: Value = serde_json::from_str(include_str!("vectors/machine.json")).unwrap();
    let (server, channel) = (
        all["server"].as_str().unwrap(),
        all["channel"].as_str().unwrap(),
    );
    let now = all["now"].as_i64().unwrap();
    let mut machine = parse::<Disk>(&all["device"]).open(server, now);
    let mut keys = None;
    machine.connected(now);
    for frame in all["frames"].as_array().unwrap() {
        for put in machine.take(parse::<Frame>(frame), now).store {
            if put.key == format!("keys/{channel}") {
                keys = put.value;
            }
        }
    }
    assert_eq!(machine.status(channel), Some(Status::Open));
    assert_eq!(
        STANDARD.encode(keys.unwrap()),
        all["keys"].as_str().unwrap()
    );
    assert_eq!(
        machine.readers(channel).unwrap().1,
        all["code"].as_str().unwrap()
    );
    let mut open = 0;
    for case in all["messages"].as_array().unwrap() {
        let message: Written = parse(&case["message"]);
        let opened = machine.open_message(message.came(channel));
        open += usize::from(matches!(opened, Opened::Open { .. }));
        assert_eq!(serde_json::to_value(opened).unwrap(), case["opened"]);
    }
    assert_eq!(open, 5);
}

/// What the web client's WASM made out of `machine.json` is taken here:
/// `build.sh --check` runs this after it.
#[test]
#[ignore = "needs what client/scripts/mls.check.mjs made"]
fn what_the_wasm_made() {
    let made = std::env::var("SCHATTER_WASM_MADE").unwrap();
    let made: Value = serde_json::from_str(&std::fs::read_to_string(made).unwrap()).unwrap();
    let all: Value = serde_json::from_str(include_str!("vectors/machine.json")).unwrap();
    let (server, channel) = (
        all["server"].as_str().unwrap(),
        all["channel"].as_str().unwrap(),
    );
    let now = made["now"].as_i64().unwrap();
    let mut other = parse::<Disk>(&all["other"]).open(server, now);
    let message: Written = parse(&made["message"]);
    let Opened::Open { text, .. } = other.open_message(message.came(channel)) else {
        panic!();
    };
    assert_eq!(text, "from the browser");
    let frame: Frame = parse(&made["commit"]);
    other.connected(now);
    let head = json!({ "t": "mls_ready", "devices": [], "channels": [{
        "channel": channel, "generation": made["commit"]["generation"], "epoch": made["commit"]["epoch"],
        "mark": other.mark(channel),
    }] });
    other.take(parse(&head), now);
    other.take(frame, now);
    assert_eq!(other.status(channel), Some(Status::Open));
    assert_eq!(
        other.readers(channel).unwrap().1,
        made["code"].as_str().unwrap()
    );
}
