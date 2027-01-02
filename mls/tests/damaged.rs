//! Whatever a server, a member or a disk hands in damaged: nothing ends the
//! program, and nothing of it counts.
// Tests may end on what they did not expect; the code they test may not.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use common::*;
use schatter_mls::wire::{Bytes64, Frame, Head, Request};
use schatter_mls::{Machine, Outside, RustCrypto, Status};
use zeroize::Zeroizing;

/// Copies of `bytes`: every `step`th byte changed, cut off and made longer.
fn damaged(bytes: &[u8], step: usize) -> Vec<Vec<u8>> {
    let mut all = Vec::new();
    for at in (0..bytes.len()).step_by(step) {
        for with in [0x01, 0x80, 0xff] {
            let mut copy = bytes.to_vec();
            copy[at] ^= with;
            all.push(copy);
        }
        all.push(bytes[..at].to_vec());
    }
    all.push([bytes, &[0]].concat());
    all.push([bytes, bytes].concat());
    all
}

fn bytes(text: &Bytes64) -> Vec<u8> {
    STANDARD.decode(&text.0).unwrap()
}

fn again(w: &World, at: usize) -> Machine {
    let dev = &w.devs[at];
    let person = dev.person;
    let stored = dev.store.iter().map(|(k, v)| (k.clone(), v.clone()));
    let signer = Box::new(move |text: &str| sign(person, text));
    Machine::open(&w.server.id, &user(person), "native", stored, signer, w.now)
        .unwrap()
        .0
}

fn listed(w: &World, generation: u32, epoch: u64, welcome: bool) -> Frame {
    let channel = w.channel.clone();
    let head = Head {
        channel,
        generation,
        epoch,
        mark: w
            .server
            .rooms
            .get(&w.channel)
            .map_or(String::new(), |r| r.group.mark().unwrap()),
        welcome,
    };
    Frame::MlsReady {
        devices: vec![],
        channels: vec![head],
    }
}

/// A commit: whoever follows from outside takes one with a damaged tag at
/// most (what only a member can check), and a member takes none.
#[test]
fn a_commit() {
    let mut w = World::with(&[1, 2, 3]);
    let c = w.channel.clone();
    w.pass(8 * DAY);
    let (_, out) = w.devs[1].machine.seal(
        &c,
        schatter_mls::message::What::Message,
        "x0000000000000000000",
        None,
        "x",
        w.now,
    );
    let Some(Request::MlsCommit { commit, epoch, .. }) = out.send.last() else {
        panic!()
    };
    let whole = bytes(commit);
    let place = w.server.rooms[&c].group.place().clone();
    let state = w.server.rooms[&c].state();
    let crypto = RustCrypto::default();
    let mut outside = Outside::new(&crypto, place.clone(), &state).unwrap();
    let mut taken = 0;
    for (n, bad) in damaged(&whole, 41).into_iter().enumerate() {
        if outside.take(&crypto, &bad, None).is_ok() {
            taken += 1;
            outside = Outside::new(&crypto, place.clone(), &state).unwrap();
        }
        if n % 8 == 0 {
            let mut machine = again(&w, 2);
            machine.connected(w.now);
            machine.take(listed(&w, 1, *epoch, false), w.now);
            assert_eq!(machine.status(&c), Some(Status::Open));
            let commit = Bytes64::from(&bad[..]);
            let frame = Frame::MlsCommit {
                channel: c.clone(),
                generation: 1,
                epoch: *epoch,
                commit,
            };
            machine.take(frame, w.now);
            assert_ne!(machine.status(&c), Some(Status::Open), "{n}");
        }
    }
    assert!(taken <= 9, "the two tags are 97 bytes: {taken}");
    assert!(outside.take(&crypto, &whole, None).is_ok());
}

/// A welcome, the tree with it and the public state: in, or not in, and
/// never halfway.
#[test]
fn a_welcome_and_a_state() {
    let mut w = World::with(&[1, 2]);
    let new = w.device(3);
    w.settle();
    let act = w.act(1, &[1, 2, 3]);
    let c = w.channel.clone();
    let out = w.devs[0]
        .machine
        .let_in(&c, &[user(3)], act, w.now)
        .unwrap();
    w.done(0, out);
    // The keeper's half of it alone.
    while let Some(frame) = w.server.next(0) {
        let out = w.devs[0].machine.take(frame, w.now);
        w.done(0, out);
    }
    let mut frames = Vec::new();
    while let Some(frame) = w.server.next(new) {
        frames.push(frame);
    }
    let Some(Frame::MlsWelcome {
        generation,
        epoch,
        welcome,
        tree,
        ..
    }) = frames
        .iter()
        .find(|f| matches!(f, Frame::MlsWelcome { .. }))
    else {
        panic!();
    };
    let come = |welcome: &[u8], tree: &[u8]| {
        let mut machine = again(&w, new);
        machine.connected(w.now);
        machine.take(listed(&w, *generation, *epoch, true), w.now);
        let frame = Frame::MlsWelcome {
            channel: c.clone(),
            generation: *generation,
            epoch: *epoch,
            welcome: welcome.into(),
            tree: tree.into(),
        };
        machine.take(frame, w.now);
        machine.status(&c)
    };
    let (good, tree) = (bytes(welcome), bytes(tree));
    assert_eq!(come(&good, &tree), Some(Status::Open));
    for bad in damaged(&good, 37) {
        assert_ne!(come(&bad, &tree), Some(Status::Open));
    }
    for bad in damaged(&tree, 211) {
        assert_ne!(come(&good, &bad), Some(Status::Open));
    }
    let place = w.server.rooms[&c].group.place().clone();
    let state = w.server.rooms[&c].state();
    let crypto = RustCrypto::default();
    for bad in damaged(&bytes(&state.info), 7) {
        let state = schatter_mls::wire::State {
            info: bad.as_slice().into(),
            ..state.clone()
        };
        assert!(Outside::new(&crypto, place.clone(), &state).is_err());
    }
}

/// The disk: what does not read is not used, and the keys count by
/// themselves.
#[test]
fn a_disk() {
    let w = World::with(&[1, 2]);
    let c = w.channel.clone();
    let open = |key: &str, value: Vec<u8>| {
        let mut store = w.devs[1].store.clone();
        store.insert(key.to_owned(), Zeroizing::new(value));
        let signer = Box::new(move |text: &str| sign(2, text));
        Machine::open(&w.server.id, &user(2), "native", store, signer, w.now)
    };
    for key in [
        "device".to_owned(),
        format!("group/{c}"),
        format!("keys/{c}"),
    ] {
        let whole = w.devs[1].store[&key].to_vec();
        let step = whole.len() / 90 + 1;
        for bad in damaged(&whole, step) {
            if let Ok((mut machine, _)) = open(&key, bad) {
                machine.connected(w.now);
                machine.take(listed(&w, 1, 1, false), w.now);
                machine.tick(w.now + DAY);
                let _ = machine.readers(&c);
            }
        }
    }
    // Names nobody gave, and lengths that are none.
    for key in ["", "group/", "group/x", "keys/../x", "other"] {
        assert!(open(key, vec![0xff; 64]).is_ok());
    }
    for bytes in [vec![], vec![0xff; 8], vec![0xff; 4096]] {
        assert!(open("device", bytes.clone()).is_err());
        assert!(open(&format!("keys/{c}"), bytes.clone()).is_ok());
        assert!(open(&format!("group/{c}"), bytes).is_ok());
    }
}

/// Frames with numbers and lists nobody would send, in any order.
#[test]
fn frames_that_make_no_sense() {
    let mut w = World::with(&[1, 2]);
    let c = w.channel.clone();
    let other = "ab".repeat(12);
    let junk = Bytes64("A".repeat(4000));
    let state = schatter_mls::wire::State {
        info: junk.clone(),
        tree: junk.clone(),
    };
    let restart = schatter_mls::wire::Restart {
        user: "x".into(),
        generation: u32::MAX,
        state: state.clone(),
        sig: "y".into(),
    };
    for channel in [c.clone(), other, String::new(), "d4".repeat(16)] {
        for (generation, epoch) in [(1, 1), (0, 0), (1, u64::MAX), (u32::MAX, u64::MAX), (2, 0)] {
            let head = Head {
                channel: channel.clone(),
                generation,
                epoch,
                mark: "0f".repeat(16),
                welcome: true,
            };
            let (channel, commits) = (channel.clone(), vec![junk.clone(); 40]);
            let frames = [
                Frame::MlsState(head.clone()),
                Frame::MlsGroup {
                    channel: channel.clone(),
                    generation,
                    epoch,
                    mark: String::new(),
                    state: state.clone(),
                },
                Frame::MlsLog {
                    channel: channel.clone(),
                    generation,
                    epoch,
                    commits,
                    cut: false,
                    restart: Some(restart.clone()),
                },
                Frame::MlsLog {
                    channel: channel.clone(),
                    generation,
                    epoch,
                    commits: vec![],
                    cut: true,
                    restart: None,
                },
                Frame::MlsCommit {
                    channel: channel.clone(),
                    generation,
                    epoch,
                    commit: junk.clone(),
                },
                Frame::MlsWelcome {
                    channel: channel.clone(),
                    generation,
                    epoch,
                    welcome: junk.clone(),
                    tree: junk.clone(),
                },
                Frame::MlsDue {
                    channel: channel.clone(),
                    users: vec!["x".into(); 1000],
                    devices: vec![user(1); 1000],
                    act: None,
                },
                Frame::MlsStale {
                    channel: channel.clone(),
                    generation,
                    epoch,
                    mark: String::new(),
                },
                Frame::MlsRestart {
                    channel: channel.clone(),
                    restart: restart.clone(),
                },
                Frame::MlsPackages {
                    channel: channel.clone(),
                    packages: vec![
                        schatter_mls::wire::Package {
                            user: user(2),
                            package: junk.clone()
                        };
                        300
                    ],
                },
                Frame::MlsBad {
                    channel,
                    generation,
                    epoch,
                    hash: "z".into(),
                    user: "z".into(),
                },
                Frame::MlsReady {
                    devices: vec![],
                    channels: vec![head; 500],
                },
            ];
            for frame in frames {
                let out = w.devs[1].machine.take(frame, w.now);
                // It answers a frame with a few of its own, never with many.
                assert!(out.send.len() <= 3, "{:?}", out.send);
                w.devs[1].machine.tick(w.now + 60_000);
            }
        }
    }
    // The times themselves.
    for now in [i64::MIN, -1, 0, i64::MAX] {
        w.devs[1].machine.tick(now);
        w.devs[1].machine.connected(now);
        w.devs[1]
            .machine
            .take(listed(&World::new(), 1, 1, false), now);
    }
    assert!(w.devs[1].machine.channels().count() <= 100);
}

/// A server names more channels than there can be.
#[test]
fn channels_have_an_end() {
    let mut w = World::with(&[1]);
    for n in 0..500 {
        let head = Head {
            channel: format!("{n:032x}"),
            generation: 1,
            epoch: 1,
            mark: String::new(),
            welcome: false,
        };
        w.devs[0].machine.take(Frame::MlsState(head), w.now);
    }
    assert_eq!(w.devs[0].machine.channels().count(), 100);
    assert!(w.devs[0].machine.readers(&w.channel.clone()).is_some());
}
