//! Servers that lie, fork, hold back and are set back, members in league with
//! them, and ends nobody planned: written by somebody who did not write the
//! machine, against what docs/design/channel-encryption.md promises.
// Tests may end on what they did not expect; the code they test may not.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::*;
use schatter_mls::machine::{Kind, NotSealed, Opened};
use schatter_mls::message::What;
use schatter_mls::wire::{Frame, Head, Request};
use schatter_mls::{Event, Status};

const ID: &str = "message0000000000000";

/// "Names who is new to it, and writes nothing until its person says that
/// this is right" (§4.5): also where the server says twice that it lost the
/// commits.
#[test]
fn strangers_stay_strangers() {
    let mut w = World::with(&[1, 2, 3]);
    let c = w.channel.clone();
    w.offline(2);
    w.device(4);
    w.settle();
    w.let_in(0, &[4], &[1, 2, 3, 4]);
    w.server.forget_log(&c);
    w.online(2);
    w.settle();
    w.rest();
    let unproven = Status::Unproven {
        strangers: vec![user(4)],
    };
    assert_eq!(w.status(2), Some(unproven.clone()));
    // A yes while something else is on the screen is none to them.
    w.server.lie(
        2,
        Frame::MlsState(Head {
            channel: c.clone(),
            generation: 1,
            epoch: 0,
            mark: "0f".repeat(16),
            welcome: false,
        }),
    );
    let frame = w.server.next(2).unwrap();
    let _ = w.devs[2].machine.take(frame, w.now);
    assert!(matches!(w.status(2), Some(Status::Broken { .. })));
    assert!(w.devs[2].machine.accept(&c, &[user(4)], w.now).is_err());
    // Once more, and nobody has looked at the list yet.
    w.offline(2);
    let out = w.devs[0]
        .machine
        .name_keepers(&c, &[user(1), user(2)], w.now)
        .unwrap();
    w.done(0, out);
    w.settle();
    w.server.forget_log(&c);
    w.online(2);
    w.settle();
    w.rest();
    assert_eq!(w.status(2), Some(unproven));
    assert_eq!(
        w.seal(2, What::Message, ID, None, "x"),
        Err(NotSealed::Closed)
    );
}

/// A keeper who was not asked yet whether a group is the right one lets
/// nobody into it.
#[test]
fn nobody_is_let_into_what_is_unproven() {
    let mut w = World::with(&[1, 2, 3]);
    let c = w.channel.clone();
    let out = w.devs[0]
        .machine
        .name_keepers(&c, &[user(1), user(3)], w.now)
        .unwrap();
    w.done(0, out);
    w.settle();
    w.offline(2);
    w.device(4);
    w.settle();
    w.let_in(0, &[4], &[1, 2, 3, 4]);
    w.server.forget_log(&c);
    w.online(2);
    w.settle();
    w.rest();
    assert!(matches!(w.status(2), Some(Status::Unproven { .. })));
    let act = w.act(3, &[1, 2, 3, 4, 5]);
    let asked = w.devs[2].machine.let_in(&c, &[user(5)], act, w.now);
    assert!(asked.is_err(), "{asked:?}");
}

/// "Without whoever it saw removed since" (§4.5): a keeper's device that lost
/// its place and followed from outside saw Ada go. Its restart does not take
/// Ada along.
#[test]
fn a_restart_leaves_out_who_was_seen_to_go() {
    let mut w = World::with(&[1, 2, 3, 4]);
    let c = w.channel.clone();
    let out = w.devs[0]
        .machine
        .name_keepers(&c, &[user(1), user(2)], w.now)
        .unwrap();
    w.done(0, out);
    w.settle();
    w.pass(8 * DAY);
    w.offline(0);
    // One that nobody can take but its maker, and then 2 takes 4 out.
    let out = w.devs[2].machine.bad_commit(&c, |_| true, w.now);
    w.done(2, out);
    w.settle();
    w.rest();
    let act = w.act(2, &[1, 2, 3]);
    let out = w.devs[1]
        .machine
        .take_out(&c, &[user(4)], act, w.now)
        .unwrap();
    w.done(1, out);
    w.settle();
    w.rest();
    // The keeper is back. It gets the log, and its turn never comes.
    w.server.connect(0, &user(1));
    let mut out = w.devs[0].machine.connected(w.now);
    for _ in 0..50 {
        let mut send = std::mem::take(&mut out.send);
        send.retain(|r| !matches!(r, Request::MlsGroup { .. }));
        w.done(0, out);
        for request in send {
            let _ = w.server.take(0, request);
        }
        let Some(frame) = w.server.next(0) else {
            break;
        };
        out = w.devs[0].machine.take(frame, w.now);
    }
    let gone = w.devs[0]
        .told
        .iter()
        .any(|e| matches!(e, Event::Change { change, .. } if change.gone.contains(&user(4))));
    assert!(gone, "it saw it: {:?}", w.devs[0].told);
    assert!(
        w.devs[0]
            .told
            .contains(&Event::Missed { channel: c.clone() }),
        "it lost its place"
    );
    let with = w.devs[0].machine.restart_with(&c, &[]).unwrap();
    assert!(!with.contains(&user(4)), "it was seen to go");
}

/// The connection breaks before a restart arrives. The device finds out, and
/// does not ask in a circle.
#[test]
fn a_restart_that_never_arrived() {
    let mut w = World::with(&[1, 2]);
    let c = w.channel.clone();
    let out = w.devs[0].machine.restart(&c, &[], None, w.now).unwrap();
    for put in out.store {
        w.devs[0].store.insert(put.key, put.value.unwrap());
    }
    w.crash(0);
    w.online(0);
    let mut asked = 0;
    for _ in 0..200 {
        let Some(frame) = w.server.next(0) else {
            break;
        };
        let out = w.devs[0].machine.take(frame, w.now);
        asked += out.send.len();
        w.done(0, out);
    }
    assert!(asked < 20, "{asked} requests in no time");
    w.settle();
    w.rest();
    w.agree(&[0, 1]);
}

/// A device was away while commits went out of the log, a new keeper was
/// named in them, and that one restarted the group. The server is honest.
#[test]
fn a_restart_by_a_keeper_it_never_heard_of() {
    let mut w = World::with(&[1, 2, 3]);
    let c = w.channel.clone();
    w.offline(2);
    let out = w.devs[0]
        .machine
        .name_keepers(&c, &[user(1), user(2)], w.now)
        .unwrap();
    w.done(0, out);
    w.settle();
    w.server.forget_log(&c);
    let act = w.act(2, &[1, 2, 3]);
    let out = w.devs[1]
        .machine
        .restart(&c, &[], Some(act), w.now)
        .unwrap();
    w.done(1, out);
    w.settle();
    w.rest();
    w.agree(&[0, 1]);
    for _ in 0..3 {
        w.online(2);
        w.settle();
        w.rest();
        w.offline(2);
    }
    w.online(2);
    w.settle();
    w.rest();
    assert!(
        matches!(
            w.status(2),
            Some(Status::Open | Status::Unproven { .. } | Status::Waiting { .. })
        ),
        "{:?}",
        w.status(2)
    );
    assert!(w.server.rooms[&c].group.roster().unwrap().has(&user(3)));
}

/// What a server that lied once left behind does not outlast it: a group of
/// generation 4294967295 is none that anybody ever gets back from.
#[test]
fn a_generation_out_of_all_reason() {
    let mut w = World::with(&[1, 2, 3]);
    let c = w.channel.clone();
    let head = |generation| {
        Frame::MlsState(Head {
            channel: w.channel.clone(),
            generation,
            epoch: 0,
            mark: "0f".repeat(16),
            welcome: false,
        })
    };
    // The server says that it is there, and so the keeper restarts.
    let lie = head(u32::MAX - 1);
    w.server.lie(0, lie);
    w.settle();
    let sent = w.devs[0].machine.restart(&c, &[], None, w.now);
    let Ok(out) = sent else { return };
    for request in &out.send {
        if let Request::MlsRestart { generation, .. } = request {
            assert!(*generation < 10_000, "signed for {generation}");
        }
    }
}

/// A removal of one device ends nothing for its person: the phone is in, the
/// laptop was away for 90 days and is taken off (§4.1: "it joins by itself if
/// another of theirs is in"). Its history stays.
#[test]
fn a_device_that_was_away_comes_back() {
    let mut w = World::with(&[1, 2, 2]);
    let c = w.channel.clone();
    let before = w.seal(0, What::Message, ID, None, "before").unwrap();
    let laptop = 2;
    let key = w.devs[laptop].machine.device().key.clone();
    w.offline(laptop);
    w.server.lie(
        0,
        Frame::MlsDue {
            channel: c.clone(),
            users: vec![],
            devices: vec![key.clone()],
            act: None,
        },
    );
    // The server of the tests takes a removal from a keeper as it is.
    w.settle();
    w.rest();
    let roster = w.server.rooms[&c].group.roster().unwrap();
    assert!(roster.devices.values().all(|d| d.key != key));
    assert!(roster.has(&user(2)));
    w.online(laptop);
    w.settle();
    w.rest();
    w.agree(&[0, 1, laptop]);
    w.pass(40 * DAY);
    w.rest();
    let opened = w.open_as(laptop, 0, ID, &before, Kind::Message, false);
    assert!(matches!(opened, Opened::Open { .. }), "{opened:?}");
}

/// The server was set back, and went on with a device that was behind until
/// its epoch had the same number again. It is another group all the same.
#[test]
fn the_same_number_is_not_the_same_group() {
    let mut w = World::with(&[1, 2, 3]);
    let c = w.channel.clone();
    let backup = w.server.backup(&c);
    w.offline(2);
    let fresh = |w: &mut World, at: usize| {
        w.pass(8 * DAY);
        let _ = w.seal(at, What::Message, ID, None, "x");
        w.settle();
    };
    fresh(&mut w, 0);
    w.agree(&[0, 1]);
    w.server.restore(backup);
    w.offline(0);
    w.offline(1);
    w.online(2);
    fresh(&mut w, 2);
    assert_eq!(w.server.rooms[&c].at().epoch, 2);
    w.online(0);
    w.settle();
    w.rest();
    assert_ne!(w.code(0), w.code(2), "two groups");
    assert!(
        !matches!(w.status(0), Some(Status::Open)),
        "it writes where nobody reads"
    );
    // A keeper mends it, and both are in one group again.
    let out = w.devs[0].machine.restart(&c, &[], None, w.now).unwrap();
    w.done(0, out);
    w.settle();
    w.online(1);
    w.settle();
    w.rest();
    w.agree(&[0, 1, 2]);
    // Where the server leaves the name out, that is no frame.
    let at = serde_json::json!({
        "t": "mls_stale", "channel": c, "generation": 1, "epoch": 2,
    });
    assert!(serde_json::from_value::<Frame>(at).is_err());
}

/// Whoever was taken out is shown nothing else: an old welcome, played again
/// by the server, brings nobody back into a group that went on.
#[test]
fn an_old_welcome_opens_no_door() {
    let mut w = World::with(&[1, 2]);
    let c = w.channel.clone();
    let late = w.device(3);
    w.settle();
    let act = w.act(1, &[1, 2, 3]);
    let out = w.devs[0]
        .machine
        .let_in(&c, &[user(3)], act, w.now)
        .unwrap();
    w.done(0, out);
    while let Some(frame) = w.server.next(0) {
        let out = w.devs[0].machine.take(frame, w.now);
        w.done(0, out);
    }
    let mut welcome = None;
    while let Some(frame) = w.server.next(late) {
        if matches!(frame, Frame::MlsWelcome { .. }) {
            welcome = Some(frame.clone());
        }
        let out = w.devs[late].machine.take(frame, w.now);
        w.done(late, out);
    }
    w.settle();
    w.agree(&[0, 1, late]);
    let out = w.devs[late].machine.ended(&c, w.now);
    w.done(late, out);
    assert_eq!(w.status(late), Some(Status::Closed));
    w.server.lie(late, welcome.unwrap());
    w.settle();
    assert_ne!(w.status(late), Some(Status::Open));
}

/// A server's own group, made of people's public key packages and one
/// puppet: the puppet is named, and reads nothing however often the server
/// says that commits were lost.
#[test]
fn a_puppet_reads_nothing() {
    let mut w = World::with(&[1, 2, 3]);
    let c = w.channel.clone();
    // The device of 3 stands in for the package the server has of them.
    let mut other = World::with(&[9, 1, 2, 3]);
    other.pass(8 * DAY);
    let _ = other.seal(0, What::Message, ID, None, "x");
    other.settle();
    w.pass(8 * DAY);
    for at in 1..4 {
        other.offline(at);
    }
    for at in 0..3 {
        w.offline(at);
    }
    for round in 0..3 {
        other.server.forget_log(&c);
        // The server of the tests speaks to one world at a time.
        other.offline(0);
        std::mem::swap(&mut w.server, &mut other.server);
        w.online(2);
        w.settle();
        w.rest();
        assert_eq!(
            w.status(2),
            Some(Status::Unproven {
                strangers: vec![user(9)]
            }),
            "{round}"
        );
        assert_eq!(
            w.seal(2, What::Message, ID, None, "secret"),
            Err(NotSealed::Closed)
        );
        w.offline(2);
        std::mem::swap(&mut w.server, &mut other.server);
        // The puppet takes the next step, and the log is lost once more.
        other.now = w.now;
        other.online(0);
        other.settle();
        other.pass(8 * DAY);
        let _ = other.seal(0, What::Message, ID, None, "x");
        other.settle();
        w.pass(8 * DAY);
    }
}

/// Writes down the first `puts` things of `out`, as far as the program got,
/// and ends it. Whether it was sent makes no difference: that is later.
fn cut_short(w: &mut World, at: usize, out: schatter_mls::Out, puts: usize) {
    for put in out.store.into_iter().take(puts) {
        match put.value {
            Some(value) => w.devs[at].store.insert(put.key, value),
            None => w.devs[at].store.remove(&put.key),
        };
    }
    w.crash(at);
    w.online(at);
    w.settle();
    w.rest();
}

/// The program ends between any two things it writes down, at any frame of a
/// device's life: let in, following, committing, coming back. It is in the
/// group afterwards, and has lost no key it had.
#[test]
fn a_crash_between_any_two_writes() {
    let mut tried = 0;
    for step in 0..40 {
        for puts in 0..4 {
            let mut w = World::with(&[1, 2]);
            let c = w.channel.clone();
            let late = w.device(3);
            w.settle();
            let mut count = 0;
            // Hands the frames out as `settle` does, and stops at one.
            let mut run = |w: &mut World| -> bool {
                loop {
                    let mut any = false;
                    for at in 0..w.devs.len() {
                        let Some(frame) = w.server.next(at) else {
                            continue;
                        };
                        any = true;
                        let out = w.devs[at].machine.take(frame, w.now);
                        if at == late && !out.store.is_empty() {
                            count += 1;
                            if count == step + 1 && puts <= out.store.len() {
                                cut_short(w, at, out, puts);
                                return true;
                            }
                        }
                        w.done(at, out);
                    }
                    if !any {
                        return false;
                    }
                }
            };
            let act = w.act(1, &[1, 2, 3]);
            let out = w.devs[0]
                .machine
                .let_in(&c, &[user(3)], act, w.now)
                .unwrap();
            w.done(0, out);
            let mut hit = run(&mut w);
            let mut first = None;
            for turn in 0..3 {
                if hit {
                    break;
                }
                first = first.or_else(|| w.seal(0, What::Message, ID, None, "first").ok());
                w.now += 8 * DAY;
                w.server.now = w.now;
                let who = [0, late, 1][turn];
                let _ = w.seal(who, What::Message, ID, None, "x");
                hit = run(&mut w);
            }
            if !hit {
                continue;
            }
            tried += 1;
            w.agree(&[0, 1, late]);
            if let Some(first) = first {
                let opened = w.open_as(late, 0, ID, &first, Kind::Message, false);
                assert!(
                    matches!(opened, Opened::Open { .. }),
                    "{step}/{puts}: {opened:?}"
                );
            }
        }
    }
    assert!(tried > 10, "{tried}");
}

/// What is no commit at all costs nobody the texts of an epoch: the device
/// is where it was once the server is well.
#[test]
fn garbage_costs_nothing() {
    let mut w = World::with(&[1, 2]);
    let c = w.channel.clone();
    let code = w.code(1);
    let commit = schatter_mls::wire::Bytes64("AAAA".into());
    w.server.lie(
        1,
        Frame::MlsCommit {
            channel: c.clone(),
            generation: 1,
            epoch: 1,
            commit,
        },
    );
    w.settle();
    assert_ne!(w.status(1), Some(Status::Open));
    w.offline(1);
    w.online(1);
    w.settle();
    w.agree(&[0, 1]);
    assert_eq!(w.code(1), code);
    assert!(!w.devs[1].told.contains(&Event::Missed { channel: c }));
}

/// A server that once named more channels than there can be does not keep a
/// device from those there are.
#[test]
fn names_that_came_to_nothing_are_forgotten() {
    let mut w = World::new();
    w.device(1);
    w.settle();
    for n in 0..200 {
        let channel = format!("{n:032x}");
        w.server.lie(
            0,
            Frame::MlsState(Head {
                channel,
                generation: 1,
                epoch: 1,
                mark: "0f".repeat(16),
                welcome: false,
            }),
        );
    }
    while let Some(frame) = w.server.next(0) {
        let _ = w.devs[0].machine.take(frame, w.now);
    }
    w.offline(0);
    w.online(0);
    w.settle();
    assert_eq!(w.devs[0].machine.channels().count(), 0);
    w.make(&[1]);
    w.agree(&[0]);
}

/// "Live and call keys go with their epoch" (§7). Somebody takes a device
/// some time after it was let in, with its disk, and the server recorded what
/// it passed on.
#[test]
fn what_passed_by_is_gone() {
    let mut w = World::with(&[1, 2]);
    let c = w.channel.clone();
    let late = w.device(3);
    w.settle();
    let act = w.act(1, &[1, 2, 3]);
    let out = w.devs[0]
        .machine
        .let_in(&c, &[user(3)], act, w.now)
        .unwrap();
    w.done(0, out);
    while let Some(frame) = w.server.next(0) {
        let out = w.devs[0].machine.take(frame, w.now);
        w.done(0, out);
    }
    let mut recorded = None;
    while let Some(frame) = w.server.next(late) {
        if matches!(frame, Frame::MlsWelcome { .. }) {
            recorded = Some(frame.clone());
        }
        let out = w.devs[late].machine.take(frame, w.now);
        w.done(late, out);
    }
    w.settle();
    let said = w.seal(0, What::Ephemeral, ID, None, "passing").unwrap();
    // Eight days later. The device wrote nothing, and has made no keys of its
    // own: that the package is gone has to be enough, whether it connected
    // again or not.
    w.pass(8 * DAY);
    let _ = w.seal(0, What::Message, ID, None, "x");
    w.settle();
    w.pass(120 * SECOND);
    let opened = w.open_as(late, 0, ID, &said, Kind::Ephemeral, false);
    assert!(matches!(opened, Opened::Shut { .. }));
    // The thief leaves out what says that the channel went on.
    w.devs[late].store.retain(|key, _| key == "device");
    w.crash(late);
    let machine = &mut w.devs[late].machine;
    machine.connected(w.now);
    let Some(Frame::MlsWelcome { epoch, .. }) = &recorded else {
        panic!()
    };
    let head = Head {
        channel: c.clone(),
        generation: 1,
        epoch: *epoch,
        mark: "0f".repeat(16),
        welcome: true,
    };
    machine.take(
        Frame::MlsReady {
            devices: vec![],
            channels: vec![head],
        },
        w.now,
    );
    machine.take(recorded.unwrap(), w.now);
    let opened = w.open_as(late, 0, ID, &said, Kind::Ephemeral, false);
    assert!(!matches!(opened, Opened::Open { .. }), "{opened:?}");
}

/// The program ends between the joining and the word that it counts, which
/// the server can wait for: the puppet is named all the same. (Found by
/// `fuzz-mls`, `frames`.)
#[test]
fn a_puppet_is_named_after_a_reload() {
    // And where the device is begun anew in that very moment.
    for renewed in [false, true] {
        let mut w = World::with(&[1, 2, 3]);
        let c = w.channel.clone();
        let mut other = World::with(&[9, 1, 2, 3]);
        other.pass(8 * DAY);
        let _ = other.seal(0, What::Message, ID, None, "x");
        other.settle();
        other.server.forget_log(&c);
        for at in 0..4 {
            other.offline(at);
        }
        w.pass(8 * DAY);
        for at in 0..3 {
            w.offline(at);
        }
        std::mem::swap(&mut w.server, &mut other.server);
        w.online(2);
        let epoch = w.server.rooms[&c].at().epoch;
        while let Some(frame) = w.server.next(2) {
            let out = w.devs[2].machine.take(frame, w.now);
            w.done(2, out);
            if w.server.rooms[&c].at().epoch > epoch {
                break;
            }
        }
        if renewed {
            w.devs[2].store.remove("device");
        }
        w.crash(2);
        w.online(2);
        w.settle();
        w.rest();
        assert_eq!(
            w.status(2),
            Some(Status::Unproven {
                strangers: vec![user(9)]
            })
        );
    }
}

/// What is sealed opens, or is not sealed: a text nobody could open is not
/// sent. (Found by `fuzz-mls`, `message`.)
#[test]
fn what_is_sealed_opens() {
    let mut w = World::with(&[1]);
    let long = format!(r#"{{"at":["{}"]}}"#, "x".repeat(4090));
    for (meta, text) in [(None, "a\0b"), (Some(long.as_str()), "x")] {
        let sealed = w.seal(0, What::Message, ID, meta, text);
        assert_eq!(sealed, Err(NotSealed::Invalid));
    }
}

/// Between its own group and the next lie the server shows the real one:
/// the puppet was seen before, and nobody said yes to it then. (Found by
/// `fuzz-mls`, `frames`.)
#[test]
fn a_puppet_seen_before_is_no_acquaintance() {
    let mut w = World::with(&[1, 2, 3]);
    let c = w.channel.clone();
    let mut other = World::with(&[9, 1, 2, 3]);
    let on = |o: &mut World, steps: usize| {
        for _ in 0..steps {
            o.pass(8 * DAY);
            let _ = o.seal(0, What::Message, ID, None, "x");
            o.settle();
        }
        o.server.forget_log(&c);
    };
    for at in 1..4 {
        other.offline(at);
    }
    w.offline(2);
    // His own group is ahead of the real one, each time.
    on(&mut other, 6);
    on(&mut w, 2);
    let look = |w: &mut World, other: &mut World| {
        for at in 0..2 {
            w.offline(at);
        }
        other.offline(0);
        std::mem::swap(&mut w.server, &mut other.server);
        w.online(2);
        w.settle();
        w.rest();
        let status = w.status(2);
        w.offline(2);
        std::mem::swap(&mut w.server, &mut other.server);
        other.now = w.now;
        other.online(0);
        other.settle();
        for at in 0..2 {
            w.online(at);
        }
        w.settle();
        status
    };
    let named = Some(Status::Unproven {
        strangers: vec![user(9)],
    });
    assert_eq!(look(&mut w, &mut other), named);
    // The real one, behind that by its number: the server says that it is
    // ahead and that commits were lost, and then hands over its state.
    w.server.connect(2, &user(3));
    w.devs[2].online = true;
    let out = w.devs[2].machine.connected(w.now);
    w.done(2, out);
    let Some(Frame::MlsReady { mut channels, .. }) = w.server.next(2) else {
        panic!("a list")
    };
    channels[0].epoch = 99;
    let ready = Frame::MlsReady {
        devices: vec![],
        channels,
    };
    let asked = w.devs[2].machine.take(ready, w.now).send;
    let Some(Request::MlsLog { epoch, .. }) = asked.last() else {
        panic!("{asked:?}")
    };
    let lost = Frame::MlsLog {
        channel: c.clone(),
        generation: 1,
        epoch: *epoch,
        commits: vec![],
        cut: true,
        restart: None,
    };
    let out = w.devs[2].machine.take(lost, w.now);
    w.done(2, out);
    w.settle();
    w.rest();
    // Nobody there is new to him.
    assert_eq!(w.status(2), Some(Status::Open));
    w.agree(&[0, 1]);
    w.offline(2);
    on(&mut other, 2);
    assert_eq!(look(&mut w, &mut other), named);
}

/// A server gives two halves of a group different commits (§3): neither
/// opens what the other writes, each says that the channel is split, and
/// being handed the other half's commits brings nobody over.
#[test]
fn a_fork_leaks_nothing() {
    let mut w = World::with(&[1, 2, 3, 4]);
    let c = w.channel.clone();
    let backup = w.server.backup(&c);
    let half = |w: &mut World, here: [usize; 2]| {
        for at in here {
            w.online(at);
        }
        w.pass(8 * DAY);
        let _ = w.seal(here[0], What::Message, ID, None, "x");
        w.settle();
        w.agree(&here);
        let said = w.seal(here[0], What::Message, ID, None, "ours").unwrap();
        let log = Request::MlsLog {
            channel: w.channel.clone(),
            generation: 1,
            epoch: 1,
        };
        w.server.take(here[0], log).unwrap();
        let log = w.server.next(here[0]).unwrap();
        for at in here {
            w.offline(at);
        }
        (said, log)
    };
    for at in 0..4 {
        w.offline(at);
    }
    let (one, first) = half(&mut w, [0, 1]);
    w.server.restore(backup);
    let (two, _) = half(&mut w, [2, 3]);
    assert_ne!(w.code(0), w.code(2));
    let split = Opened::Shut {
        why: schatter_mls::machine::Shut::Split,
    };
    for (reader, writer, said) in [(2, 0, &one), (3, 0, &one), (0, 2, &two), (1, 2, &two)] {
        for new in [true, false] {
            let opened = w.open_as(reader, writer, ID, said, Kind::Message, new);
            assert_eq!(opened, split, "{reader} of {writer}");
        }
    }
    // The first half's commit, once more at the second one's epoch.
    let Frame::MlsLog { commits, .. } = first else {
        panic!("its log")
    };
    w.online(3);
    w.settle();
    let code = w.code(3);
    let epoch = w.server.rooms[&c].at().epoch;
    for epoch in [epoch, epoch - 1] {
        let commit = commits[0].clone();
        let frame = Frame::MlsCommit {
            channel: c.clone(),
            generation: 1,
            epoch,
            commit,
        };
        w.server.lie(3, frame);
        w.settle();
    }
    assert!(!matches!(w.status(3), Some(Status::Open)));
    w.offline(3);
    w.online(2);
    w.online(3);
    w.settle();
    w.agree(&[2, 3]);
    assert_eq!(w.code(3), code);
}

/// A removal that is owed and a press at the same time: the removal goes
/// first, and the press still has its signed list.
#[test]
fn a_press_keeps_its_list() {
    for letting_in in [true, false] {
        let mut w = World::with(&[1, 2, 3]);
        let c = w.channel.clone();
        let new = w.device(4);
        w.settle();
        // Asked to take 3 out, and it does not know yet.
        let out = w.act(1, &[1, 2]);
        w.server.remove(&c, &user(3), Some(out));
        let due = w.server.next(0).unwrap();
        assert!(matches!(due, Frame::MlsDue { .. }));
        let first = w.devs[0].machine.take(due, w.now);
        // The press comes before the answer.
        let pressed = match letting_in {
            true => {
                let act = w.act(1, &[1, 2, 4]);
                w.devs[0].machine.let_in(&c, &[user(4)], act, w.now)
            }
            false => {
                let act = w.act(1, &[1]);
                w.devs[0].machine.take_out(&c, &[user(2)], act, w.now)
            }
        };
        w.done(0, first);
        w.done(0, pressed.unwrap());
        w.settle();
        w.rest();
        assert_eq!(w.refused, []);
        let roster = w.server.rooms[&c].group.roster().unwrap();
        assert!(!roster.has(&user(3)));
        assert_eq!(roster.has(&user(4)), letting_in);
        assert_eq!(roster.has(&user(2)), letting_in);
        if letting_in {
            w.agree(&[0, 1, new]);
        }
    }
}

/// A slow server answers what was asked twice, twice: the second answer is
/// about a generation that is over for this device by then.
#[test]
fn the_second_answer_is_dropped() {
    let mut w = World::with(&[1, 2, 3]);
    let c = w.channel.clone();
    w.offline(2);
    let out = w.devs[0].machine.restart(&c, &[], None, w.now).unwrap();
    w.done(0, out);
    w.settle();
    w.rest();
    w.server.connect(2, &user(3));
    w.devs[2].online = true;
    let out = w.devs[2].machine.connected(w.now);
    w.done(2, out);
    // Every question about the log goes out twice.
    while let Some(frame) = w.server.next(2) {
        let out = w.devs[2].machine.take(frame, w.now);
        for request in &out.send {
            if matches!(request, Request::MlsLog { .. }) {
                let _ = w.server.take(2, request.clone());
            }
        }
        w.done(2, out);
        assert!(!matches!(w.status(2), Some(Status::Broken { .. })));
    }
    w.rest();
    w.agree(&[0, 1, 2]);
}

/// A yes is to those who were shown. Whoever comes into a group that nobody
/// said yes to, let in by whoever keeps it there, is somebody to look at.
#[test]
fn a_yes_is_to_whom_was_shown() {
    let mut w = World::with(&[1, 2, 3]);
    let c = w.channel.clone();
    w.offline(2);
    w.device(4);
    w.device(5);
    w.settle();
    w.let_in(0, &[4], &[1, 2, 3, 4]);
    w.server.forget_log(&c);
    w.online(2);
    w.settle();
    w.rest();
    w.let_in(0, &[5], &[1, 2, 3, 4, 5]);
    w.rest();
    let now = w.now;
    let machine = &mut w.devs[2].machine;
    let both = vec![user(4), user(5)];
    let strangers = both.clone();
    assert_eq!(machine.status(&c), Some(Status::Unproven { strangers }));
    assert!(machine.accept(&c, &[user(4)], now).is_err());
    assert!(matches!(machine.status(&c), Some(Status::Unproven { .. })));
    let out = machine.accept(&c, &both, now).unwrap();
    w.done(2, out);
    w.agree(&[0, 1, 2]);
}

/// Two programs on one device's state, as with a copied profile: whoever
/// commits cannot be followed by the other. One of them gives way and is a
/// new device from then on; neither is shut out, and they do not take each
/// other's place without end.
#[test]
fn twins_do_not_end_each_other() {
    let mut w = World::with(&[1, 2]);
    let c = w.channel.clone();
    // A copy of the second device's disk.
    w.devs.push(Dev {
        person: 2,
        machine: World::with(&[2]).devs.remove(0).machine,
        store: w.devs[1].store.clone(),
        told: vec![],
        online: false,
    });
    w.crash(2);
    // Both at once, for an hour in which nobody writes.
    w.online(1);
    w.online(2);
    w.settle();
    let before = w.server.rooms[&c].at().epoch;
    for _ in 0..40 {
        w.rest();
    }
    let commits = w.server.rooms[&c].at().epoch - before;
    assert!(commits < 5, "{commits} commits in an hour");
    w.pass(8 * DAY);
    let _ = w.seal(1, What::Message, ID, None, "x");
    w.settle();
    w.rest();
    w.agree(&[0, 1, 2]);
    let keys = [1, 2].map(|at| w.devs[at].machine.device().key.clone());
    assert_ne!(keys[0], keys[1], "one of them gave way");
    let copied = |d: &Dev| d.told.iter().filter(|e| **e == Event::Copied).count();
    assert_eq!(copied(&w.devs[1]) + copied(&w.devs[2]), 1);
    w.offline(1);
    w.offline(2);
    for round in 0..6 {
        for at in [1, 2] {
            w.online(at);
            w.settle();
            w.rest();
            w.pass(8 * DAY);
            let _ = w.seal(at, What::Message, ID, None, "x");
            w.settle();
            w.rest();
            println!(
                "{round} {at}: {:?} {:?}",
                w.status(at),
                w.server.rooms[&c].at()
            );
            assert_ne!(w.status(at), Some(Status::Closed), "{round} {at}");
            w.offline(at);
        }
    }
}

/// A first joining whose answer brings several epochs at once, and the
/// program ends with the keys written and the rest not: nothing says any
/// more whom its person knows, and so everybody is to be looked at.
#[test]
fn keys_ahead_of_everything_else() {
    let mut w = World::with(&[1, 2]);
    let c = w.channel.clone();
    let new = w.device(2);
    // Up to its own joining, which the server takes.
    while let Some(frame) = w.server.next(new) {
        let out = w.devs[new].machine.take(frame, w.now);
        let joins = |r: &Request| matches!(r, Request::MlsCommit { .. });
        let done = out.send.iter().any(joins);
        w.done(new, out);
        if done {
            break;
        }
    }
    w.offline(new);
    w.settle();
    for keepers in [vec![user(1), user(2)], vec![user(1)]] {
        let machine = &mut w.devs[0].machine;
        let out = machine.name_keepers(&c, &keepers, w.now).unwrap();
        w.done(0, out);
        w.settle();
    }
    w.server.connect(new, &user(2));
    w.devs[new].online = true;
    let out = w.devs[new].machine.connected(w.now);
    w.done(new, out);
    let mut cut = false;
    while let Some(frame) = w.server.next(new) {
        let mut out = w.devs[new].machine.take(frame, w.now);
        let keys = out.store.iter().position(|p| p.key == format!("keys/{c}"));
        if let Some(at) = keys {
            out.store.truncate(at + 1);
            out.send.clear();
            cut = true;
        }
        w.done(new, out);
        if cut {
            break;
        }
    }
    assert!(cut && w.devs[new].store.contains_key(&format!("group/{c}")));
    w.crash(new);
    w.online(new);
    w.settle();
    w.rest();
    let strangers = vec![user(1)];
    assert_eq!(w.status(new), Some(Status::Unproven { strangers }));
}
