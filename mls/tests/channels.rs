//! What a channel lives through, with every device run by the machine a
//! client runs, and the server in memory.
// Tests may end on what they did not expect; the code they test may not.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::*;
use schatter_mls::machine::{Kind, NotSealed, Opened, Shut, Why};
use schatter_mls::message::What;
use schatter_mls::testing::Refusal;
use schatter_mls::wire::{Frame, Request};
use schatter_mls::{Event, Status};
use std::collections::BTreeSet;

#[test]
fn people_come_write_and_go() {
    let mut w = World::with(&[1, 2, 2, 3]);
    assert_eq!(w.refused, []);
    w.agree(&[0, 1, 2, 3]);
    // Somebody later, who has nothing of before.
    let id = "before00000000000000";
    let before = w.seal(1, What::Message, id, None, "before").unwrap();
    let late = w.device(4);
    w.settle();
    assert_eq!(w.status(late), None);
    w.let_in(0, &[4], &[1, 2, 3, 4]);
    w.agree(&[0, 1, 2, 3, late]);
    let opened = w.open_as(late, 1, id, &before, Kind::Message, false);
    assert_eq!(opened, Opened::Shut { why: Shut::NoKey });
    let opened = w.open_as(0, 1, id, &before, Kind::Message, false);
    assert!(matches!(opened, Opened::Open { .. }));
    // An edit closes to whoever lacks the message's own epoch.
    let Opened::Open { written, .. } = opened else {
        unreachable!()
    };
    let edit = w
        .seal(1, What::Edit { of: written }, id, None, "after")
        .unwrap();
    let opened = w.open_as(3, 1, id, &edit, Kind::Edit, true);
    assert!(
        matches!(opened, Opened::Open { ref text, .. } if text == "after"),
        "{opened:?}"
    );
    let opened = w.open_as(late, 1, id, &edit, Kind::Edit, true);
    assert_eq!(opened, Opened::Shut { why: Shut::Author });
    // A new device of somebody who is in comes by itself.
    let second = w.device(3);
    w.settle();
    w.rest();
    w.agree(&[0, 1, 2, 3, late, second]);
    // Taken out by the server's word: nobody writes until it is done.
    let c = w.channel.clone();
    let act = w.act(1, &[1, 2, 3]);
    w.server.remove(&c, &user(4), Some(act));
    w.settle();
    w.rest();
    assert!(!w.server.rooms[&c].group.roster().unwrap().has(&user(4)));
    w.agree(&[0, 1, 2, 3, second]);
    // The server tells them nothing more; the client has the signed action.
    let out = w.devs[late].machine.ended(&w.channel.clone(), w.now);
    w.done(late, out);
    assert_eq!(w.status(late), Some(Status::Closed));
}

/// What is signed has to say that somebody goes, or nobody is taken out.
#[test]
fn a_removal_says_who_goes() {
    let mut w = World::with(&[1, 2, 3, 4, 5]);
    let c = w.channel.clone();
    let mut said = |by: u8, act: serde_json::Value| {
        let (id, act) = ("act00000000000000000x".to_owned(), act.to_string());
        let payload = schatter_proto::act_payload(&w.server.id, &id, w.now, &act);
        let (user, ts, sig) = (Some(user(by)), w.now, sign(by, &payload));
        let act = Some(schatter_mls::wire::Act {
            user,
            id,
            ts,
            act,
            sig,
        });
        for device in 0..5 {
            let (channel, users, act) = (c.clone(), vec![self::user(3)], act.clone());
            let due = Frame::MlsDue {
                channel,
                users,
                devices: vec![],
                act,
            };
            w.server.lie(device, due);
        }
        // The server's own list has to say so too, or it takes no commit.
        w.server
            .rooms
            .get_mut(&c)
            .unwrap()
            .list
            .remove(&self::user(3));
        w.settle();
        w.rest();
        w.server.rooms[&c]
            .group
            .roster()
            .unwrap()
            .has(&self::user(3))
    };
    let list = |channel: &str, perm: &str, people: &[u8]| {
        let people: Vec<String> = people.iter().map(|p| format!("u:{}", user(*p))).collect();
        serde_json::json!({"k": "acl_set", "channel": channel, "perm": perm, "subjects": people})
    };
    let here = "c4".repeat(16);
    for act in [
        list(&here, "view", &[1, 2, 3, 4, 5]),
        list(&"c5".repeat(16), "view", &[1, 2, 4, 5]),
        list(&here, "send", &[1, 2, 4, 5]),
        serde_json::json!({"k": "kick", "user": user(4)}),
        serde_json::json!({"k": "leave"}),
        serde_json::json!({"k": "role", "user": user(3), "role": "member"}),
    ] {
        assert!(said(1, act.clone()), "{act}");
    }
    assert!(!said(3, serde_json::json!({"k": "leave"})));
}

#[test]
fn a_keeper_takes_out_and_names() {
    let mut w = World::with(&[1, 2, 3]);
    let c = w.channel.clone();
    let (two, three) = (user(2), user(3));
    // Who is no keeper cannot even ask.
    let act = w.act(2, &[1, 2]);
    assert!(
        w.devs[1]
            .machine
            .take_out(&c, std::slice::from_ref(&three), act, w.now)
            .is_err()
    );
    let out = w.devs[0]
        .machine
        .name_keepers(&c, &[user(1), two.clone()], w.now)
        .unwrap();
    w.done(0, out);
    w.settle();
    w.agree(&[0, 1, 2]);
    let act = w.act(2, &[1, 2]);
    let out = w.devs[1]
        .machine
        .take_out(&c, &[three], act, w.now)
        .unwrap();
    w.done(1, out);
    w.settle();
    w.agree(&[0, 1]);
    assert_eq!(w.refused, []);
    // A keeper who goes is off the keepers' list with the same commit.
    w.server.remove(&c, &two, None);
    w.settle();
    w.agree(&[0]);
    let (roster, _) = w.devs[0].machine.readers(&c).unwrap();
    assert_eq!(roster.keepers.into_iter().collect::<Vec<_>>(), [user(1)]);
}

#[test]
fn offline_for_weeks() {
    let mut w = World::with(&[1, 2, 3]);
    w.offline(2);
    let mut written = Vec::new();
    for week in 0..5 {
        w.pass(8 * DAY);
        // An old epoch is not written in: the writer makes a new one first.
        let id = format!("week{week:016}");
        // (In one week its own keys are a month old, and it did so already.)
        if week != 3 {
            let sealed = w.seal(1, What::Message, &id, None, "x");
            assert_eq!(sealed, Err(NotSealed::Wait), "{week}");
            w.settle();
        }
        let sealed = w.seal(1, What::Message, &id, None, "x").unwrap();
        w.server.say(1, &w.channel.clone(), &sealed.meta).unwrap();
        written.push((id, sealed));
    }
    w.online(2);
    w.settle();
    w.rest();
    w.agree(&[0, 1, 2]);
    for (id, sealed) in written {
        let opened = w.open_as(2, 1, &id, &sealed, Kind::Message, false);
        assert!(matches!(opened, Opened::Open { .. }), "{opened:?}");
        // Under an epoch that is over, nothing is new.
        let opened = w.open_as(2, 1, &id, &sealed, Kind::Message, true);
        assert!(matches!(
            opened,
            Opened::Open { .. } | Opened::Shut { why: Shut::Old }
        ));
    }
}

/// Everybody commits at once: one wins, the others see whether theirs is
/// still needed.
#[test]
fn all_at_once() {
    let mut w = World::with(&[1, 2, 3, 4, 5]);
    w.pass(8 * DAY);
    for at in 0..5 {
        let _ = w.seal(at, What::Message, "at0000000000000000000", None, "x");
    }
    w.settle();
    assert!(w.refused.iter().any(|(_, why)| *why == Refusal::Stale));
    w.rest();
    w.agree(&[0, 1, 2, 3, 4]);
}

/// The program ends at every point between writing down and being answered.
#[test]
fn a_crash_is_made_good() {
    for taken in [true, false] {
        let mut w = World::with(&[1, 2]);
        w.pass(8 * DAY);
        let c = w.channel.clone();
        let (sealed, out) =
            w.devs[1]
                .machine
                .seal(&c, What::Message, "crash000000000000000", None, "x", w.now);
        assert_eq!(sealed, Err(NotSealed::Wait));
        // Written down; sent or not; no answer.
        for put in out.store {
            w.devs[1].store.insert(put.key, put.value.unwrap());
        }
        if taken {
            let [Request::MlsCommit { .. }] = &out.send[..] else {
                panic!()
            };
            w.server.take(1, out.send[0].clone()).unwrap();
        }
        w.crash(1);
        w.online(1);
        w.settle();
        w.rest();
        w.agree(&[0, 1]);
    }
    // A device that was joining.
    for taken in [true, false] {
        let mut w = World::with(&[1, 2]);
        let second = w.device(2);
        // Up to the commit it would join with.
        let commit = loop {
            let frame = w.server.next(second).unwrap();
            let out = w.devs[second].machine.take(frame, w.now);
            for put in out.store {
                w.devs[second].store.insert(put.key, put.value.unwrap());
            }
            if let Some(commit) = out
                .send
                .iter()
                .find(|r| matches!(r, Request::MlsCommit { .. }))
            {
                break commit.clone();
            }
            for request in out.send {
                w.server.take(second, request).unwrap();
            }
        };
        if taken {
            w.server.take(second, commit).unwrap();
        }
        w.crash(second);
        w.online(second);
        w.settle();
        w.rest();
        w.agree(&[0, 1, second]);
    }
}

/// The server no longer has the commits since this device was here: it comes
/// in again, and who is new since is named before it writes.
#[test]
fn where_the_log_is_gone() {
    let mut w = World::with(&[1, 2, 3]);
    w.offline(2);
    w.device(4);
    w.settle();
    w.let_in(0, &[4], &[1, 2, 3, 4]);
    let c = w.channel.clone();
    w.server.forget_log(&c);
    w.online(2);
    w.settle();
    w.rest();
    assert_eq!(
        w.status(2),
        Some(Status::Unproven {
            strangers: vec![user(4)]
        })
    );
    assert_eq!(
        w.seal(2, What::Message, "x0000000000000000000", None, "x"),
        Err(NotSealed::Closed)
    );
    assert!(
        w.devs[2]
            .told
            .contains(&Event::Missed { channel: c.clone() })
    );
    let out = w.devs[2].machine.accept(&c, &[user(4)], w.now).unwrap();
    w.done(2, out);
    w.agree(&[0, 1, 2, 3]);
}

/// A device that its person removed, or that does not read any more, begins as
/// a new one: whom nobody said yes to is asked about there as before, though
/// the keys it kept are from a time when they were in already.
#[test]
fn to_begin_anew_is_no_yes() {
    let mut w = World::with(&[1, 2, 3]);
    w.offline(2);
    w.device(4);
    w.settle();
    w.let_in(0, &[4], &[1, 2, 3, 4]);
    let c = w.channel.clone();
    w.server.forget_log(&c);
    w.online(2);
    w.settle();
    w.rest();
    let asked = Some(Status::Unproven {
        strangers: vec![user(4)],
    });
    assert_eq!(w.status(2), asked);
    let (keys, old) = (
        w.devs[2].machine.reads_from(&c),
        w.devs[2].machine.device().key.clone(),
    );
    // Twice: it is no way around it either time.
    for _ in 0..2 {
        w.devs[2].store.remove("device");
        w.crash(2);
        w.online(2);
        w.settle();
        w.rest();
        assert_eq!(w.status(2), asked);
        assert_eq!(
            w.seal(2, What::Message, "x0000000000000000000", None, "x"),
            Err(NotSealed::Closed)
        );
    }
    assert_ne!(w.devs[2].machine.device().key, old);
    assert_eq!(w.devs[2].machine.reads_from(&c), keys);
    let out = w.devs[2].machine.accept(&c, &[user(4)], w.now).unwrap();
    w.done(2, out);
    w.agree(&[0, 1, 2, 3]);
}

/// The entry of a channel is gone or does not read, and its keys are there:
/// who was still to be looked at is not known any more, so everybody is.
#[test]
fn keys_alone_know_nobody() {
    for damaged in [false, true] {
        let mut w = World::with(&[1, 2, 3]);
        let c = w.channel.clone();
        // A second epoch: before it nobody can have been new.
        w.device(4);
        w.settle();
        w.let_in(0, &[4], &[1, 2, 3, 4]);
        let keys = w.devs[2].machine.reads_from(&c);
        let entry = format!("group/{c}");
        match damaged {
            true => drop(w.devs[2].store.insert(entry, vec![1, 2, 3].into())),
            false => drop(w.devs[2].store.remove(&entry)),
        }
        w.crash(2);
        w.online(2);
        w.settle();
        w.rest();
        let Some(Status::Unproven { strangers }) = w.status(2) else {
            panic!("{:?}", w.status(2));
        };
        assert_eq!(
            strangers.into_iter().collect::<BTreeSet<_>>(),
            BTreeSet::from([user(1), user(2), user(4)])
        );
        assert_eq!(w.devs[2].machine.reads_from(&c), keys);
        let out = w.devs[2]
            .machine
            .accept(&c, &[user(1), user(2), user(4)], w.now)
            .unwrap();
        w.done(2, out);
        w.agree(&[0, 1, 2, 3]);
    }
}

/// A backup of the server is put back: who was removed is on its list again.
#[test]
fn the_server_is_set_back() {
    let mut w = World::with(&[1, 2, 3, 4]);
    let c = w.channel.clone();
    let backup = w.server.backup(&c);
    let act = w.act(1, &[1, 2, 3]);
    let out = w.devs[0]
        .machine
        .take_out(&c, &[user(4)], act, w.now)
        .unwrap();
    w.done(0, out);
    w.settle();
    w.agree(&[0, 1, 2]);
    let old = w
        .seal(1, What::Message, "old00000000000000000", None, "x")
        .unwrap();
    w.server.restore(backup);
    for at in 0..4 {
        w.devs[at].machine.disconnected();
        w.online(at);
    }
    w.settle();
    for at in 0..3 {
        assert_eq!(w.status(at), Some(Status::Broken { why: Why::SetBack }));
        assert!(
            w.seal(at, What::Message, "x0000000000000000000", None, "x")
                .is_err()
        );
    }
    assert_eq!(w.devs[1].machine.restart_with(&c, &[]), None, "no keeper");
    let with = w.devs[0].machine.restart_with(&c, &[]).unwrap();
    assert_eq!(with.len(), 3);
    let act = w.act(1, &[1, 2, 3]);
    let out = w.devs[0]
        .machine
        .restart(&c, &[], Some(act), w.now)
        .unwrap();
    w.done(0, out);
    w.settle();
    w.rest();
    w.agree(&[0, 1, 2]);
    assert!(!w.server.rooms[&c].group.roster().unwrap().has(&user(4)));
    assert!(matches!(
        w.open_as(2, 1, "old00000000000000000", &old, Kind::Message, false),
        Opened::Open { .. }
    ));
    assert_ne!(w.code(3), w.code(0), "alone with what it had");
}

/// Somebody is offline while the group is begun anew, and comes back.
#[test]
fn a_restart_reaches_who_was_away() {
    let mut w = World::with(&[1, 2, 3]);
    let c = w.channel.clone();
    w.offline(2);
    // It crashed between as well.
    w.crash(2);
    let out = w.devs[0].machine.restart(&c, &[], None, w.now).unwrap();
    w.done(0, out);
    w.crash(0);
    w.online(0);
    w.settle();
    w.rest();
    w.agree(&[0, 1]);
    w.online(2);
    w.settle();
    w.rest();
    w.agree(&[0, 1, 2]);
    assert!(
        w.devs[2]
            .told
            .iter()
            .any(|e| matches!(e, Event::Restarted { by, .. } if *by == user(1)))
    );
    let mine = w.devs[2].machine.reads_from(&c);
    assert!(mine.is_some_and(|at| at.generation == 1), "{mine:?}");
    // Each line says which epoch it led to, in order, and the last is now.
    let lines: Vec<_> = w.devs[2]
        .told
        .iter()
        .filter_map(|e| match e {
            Event::Change { at, .. } | Event::Restarted { at, .. } => Some(*at),
            _ => None,
        })
        .collect();
    assert!(lines.is_sorted(), "{lines:?}");
    assert_eq!(lines.last(), Some(&w.server.rooms[&c].at()));
}

/// Run by its own [`schatter_mls::Out::wake`], with a server that says
/// nothing any more: it asks again now and then, and not in a circle.
#[test]
fn it_wakes_when_there_is_something_to_do() {
    // Nothing to do; behind; with keys that are to be renewed. What gets no
    // answer is asked for again after half a minute.
    let asks = 2 * 24 * 60 + 20;
    for (behind, days, most) in [(false, 1, 5), (true, 1, asks), (false, 31, asks)] {
        let mut w = World::with(&[1, 2]);
        if behind {
            let at = w.server.rooms[&w.channel].at();
            let head = schatter_mls::wire::Head {
                channel: w.channel.clone(),
                generation: at.generation,
                epoch: at.epoch + 1,
                mark: "0f".repeat(16),
                welcome: false,
            };
            w.server.lie(1, Frame::MlsState(head));
        }
        w.settle();
        let mut now = w.now + days * DAY;
        let end = now + DAY;
        let (mut wakes, mut sent) = (0, 0);
        while now < end {
            let out = w.devs[1].machine.tick(now);
            wakes += 1;
            sent += out.send.len();
            let Some(wake) = out.wake else { break };
            assert!(wake > now);
            now = wake;
        }
        assert!(wakes <= most, "{wakes} times in a day");
        assert!(sent <= wakes, "{sent}");
    }
}

/// Whoever waits to be let in again reads what they could read before.
#[test]
fn waiting_closes_nothing() {
    let mut w = World::with(&[1, 2]);
    let c = w.channel.clone();
    let id = "before00000000000000";
    let before = w.seal(0, What::Message, id, None, "before").unwrap();
    let out = w.devs[0]
        .machine
        .restart(&c, &[user(2)], None, w.now)
        .unwrap();
    w.done(0, out);
    w.settle();
    w.rest();
    assert_eq!(w.status(1), Some(Status::Waiting { keeper: true }));
    let opened = w.open_as(1, 0, id, &before, Kind::Message, false);
    assert!(matches!(opened, Opened::Open { .. }), "{opened:?}");
    let after = "after000000000000000";
    let sealed = w.seal(0, What::Message, after, None, "after").unwrap();
    let opened = w.open_as(1, 0, after, &sealed, Kind::Message, true);
    assert_eq!(opened, Opened::Later);
}

/// A server makes a group of its own, or lets somebody in by its own word.
#[test]
fn a_server_that_lies() {
    // A restart by who is no keeper, with the server in league.
    let mut w = World::with(&[1, 2, 3]);
    let c = w.channel.clone();
    let mut other = World::with(&[2, 3]);
    let state = other.devs[0]
        .machine
        .create(&"c5".repeat(16), w.now)
        .unwrap()
        .0;
    let restart = schatter_mls::wire::Restart {
        user: user(2),
        generation: 2,
        sig: String::new(),
        state,
    };
    w.server.lie(
        0,
        Frame::MlsRestart {
            channel: c.clone(),
            restart: restart.clone(),
        },
    );
    w.settle();
    w.server.lie(
        0,
        Frame::MlsLog {
            channel: c.clone(),
            generation: 1,
            epoch: 1,
            commits: vec![],
            cut: false,
            restart: Some(restart),
        },
    );
    w.settle();
    assert_ne!(w.status(0), Some(Status::Open));
    assert_eq!(w.status(1), Some(Status::Open));
    // It is well again once the server is.
    w.offline(0);
    w.online(0);
    w.settle();
    w.rest();
    w.agree(&[0, 1, 2]);
    // A commit that is garbage, and one of another group.
    for commit in ["AAAA".to_owned(), "x".to_owned(), String::new()] {
        let at = w.server.rooms[&c].at();
        let commit = schatter_mls::wire::Bytes64(commit);
        w.server.lie(
            1,
            Frame::MlsCommit {
                channel: c.clone(),
                generation: 1,
                epoch: at.epoch,
                commit,
            },
        );
        w.settle();
        assert_ne!(w.status(1), Some(Status::Open));
        w.offline(1);
        w.online(1);
        w.settle();
        w.rest();
        w.agree(&[0, 1, 2]);
    }
}

/// One commit opens for some and not for others; then one for nobody but
/// its maker. Everybody comes in again, one at a time.
#[test]
fn a_bad_commit() {
    for everybody in [false, true] {
        let mut w = World::with(&[1, 2, 3, 4, 5, 6, 7, 8]);
        let c = w.channel.clone();
        // It is due, or a server would not take it.
        w.pass(8 * DAY);
        let first = std::sync::Mutex::new(None);
        let broken = |pk: &[u8]| {
            let mut first = first.lock().unwrap();
            everybody || *first.get_or_insert(pk[..8].to_vec()) == pk[..8]
        };
        let out = w.devs[5].machine.bad_commit(&c, broken, w.now);
        w.done(5, out);
        w.settle();
        w.rest();
        w.agree(&[0, 1, 2, 3, 4, 5, 6, 7]);
        let missed = |d: &Dev| d.told.contains(&Event::Missed { channel: c.clone() });
        let missed = w.devs.iter().filter(|d| missed(d)).count();
        assert_eq!(missed == 7, everybody, "{missed}");
        assert!(missed > 0);
        // The keeper hears of it, and of whom.
        assert!(
            w.devs[0]
                .told
                .iter()
                .any(|e| matches!(e, Event::Bad { by: Some(by), .. } if *by == user(6)))
        );
        assert_eq!(w.refused, []);
    }
}

/// A whole crowd at the line (§4.5), by the machine.
#[test]
fn a_crowd_joins_again() {
    let people: Vec<u8> = (1..=24).collect();
    let mut w = World::with(&people);
    let c = w.channel.clone();
    w.pass(8 * DAY);
    let out = w.devs[0].machine.bad_commit(&c, |_| true, w.now);
    w.done(0, out);
    w.settle();
    w.rest();
    assert_eq!(w.refused, []);
    w.agree(&(0..24).collect::<Vec<_>>());
}
