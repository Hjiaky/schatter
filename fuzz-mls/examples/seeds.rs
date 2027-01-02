//! Writes `fixture.json` and the seeds of every target: `cargo run --release
//! --example seeds` from `fuzz-mls/`. With `--keep`, only the seeds, out of
//! the fixture there is.

use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use schatter_fuzz_mls::common::*;
use schatter_fuzz_mls::{FIXTURE, Fixture, PUPPET, bytes, content};
use schatter_mls::message::What;
use schatter_mls::wire::{Frame, Request};

const ID: &str = "message0000000000000";

fn write(target: &str, name: &str, data: &[u8]) {
    let dir = format!("corpus/{target}");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(format!("{dir}/{name}"), data).unwrap();
}

/// Lets the world settle and notes what the device at `at` is sent.
fn settle(w: &mut World, at: usize, note: &mut Vec<Frame>) {
    loop {
        let mut any = false;
        for n in 0..w.devs.len() {
            let Some(frame) = w.server.next(n) else {
                continue;
            };
            any = true;
            if n == at {
                note.push(frame.clone());
            }
            let out = w.devs[n].machine.take(frame, w.now);
            w.done(n, out);
        }
        if !any {
            return;
        }
    }
}

fn answers(w: &mut World, at: usize, note: &mut Vec<Frame>) {
    let c = w.channel.clone();
    for request in [
        Request::MlsGroup { channel: c.clone() },
        Request::MlsLog {
            channel: c.clone(),
            generation: 1,
            epoch: 1,
        },
        Request::MlsLog {
            channel: c.clone(),
            generation: 1,
            epoch: 2,
        },
        Request::MlsPackages {
            channel: c.clone(),
            users: (1..6).map(user).collect(),
        },
    ] {
        w.server.tick(w.server.now + 60 * SECOND);
        let _ = w.server.take(at, request);
        while let Some(frame) = w.server.next(at) {
            note.push(frame);
        }
    }
}

/// A life in short: written in, a device comes, somebody is let in and out,
/// keys are renewed, a keeper named, the group begun anew.
fn life(w: &mut World, at: usize, note: &mut Vec<Frame>) {
    let c = w.channel.clone();
    w.device(2);
    settle(w, at, note);
    w.device(4);
    settle(w, at, note);
    let act = w.act(w.devs[0].person, &[w.devs[0].person, 1, 2, 3, 4]);
    let now = w.now;
    let out = w.devs[0].machine.let_in(&c, &[user(4)], act, now).unwrap();
    w.done(0, out);
    settle(w, at, note);
    answers(w, at, note);
    let keepers = [user(w.devs[0].person), user(2)];
    let out = w.devs[0].machine.name_keepers(&c, &keepers, now).unwrap();
    w.done(0, out);
    settle(w, at, note);
    let act = w.act(w.devs[0].person, &[w.devs[0].person, 1, 2, 3]);
    let out = w.devs[0]
        .machine
        .take_out(&c, &[user(4)], act, now)
        .unwrap();
    w.done(0, out);
    settle(w, at, note);
    answers(w, at, note);
    let out = w.devs[0].machine.restart(&c, &[], None, now).unwrap();
    w.done(0, out);
    settle(w, at, note);
    answers(w, at, note);
}

fn make() -> Fixture {
    let mut w = World::with(&[1, 2, 3]);
    let c = w.channel.clone();
    let mut messages = Vec::new();
    for at in 0..3 {
        for what in [What::Message, What::Ephemeral] {
            let s = w
                .seal(at, what, ID, Some(r#"{"at":["x"]}"#), "hello")
                .unwrap();
            messages.push((w.devs[at].person, ID.to_owned(), s.meta, s.content));
        }
    }
    let disk = |d: &Dev| -> BTreeMap<String, String> {
        d.store
            .iter()
            .map(|(k, v)| (k.clone(), STANDARD.encode(v)))
            .collect()
    };
    let real = w.devs[2].store["device"].clone();
    let disks = w.devs.iter().map(|d| (d.person, disk(d))).collect();
    let (state, at) = (w.server.rooms[&c].state(), w.server.rooms[&c].at());
    let mark = w.server.rooms[&c].group.mark().unwrap();
    let mut honest = vec![schatter_fuzz_mls::listed_in(&c, at.epoch, &mark, false)];
    life(&mut w, 2, &mut honest);

    // The server's own, with the device of 3 on its real disk: its package is
    // all that takes, and that is public.
    let mut o = World::new();
    o.device(PUPPET);
    for person in [1, 2] {
        o.device(person);
    }
    o.settle();
    let three = o.device(3);
    o.offline(three);
    o.server.disconnect(three);
    o.devs[three].store = BTreeMap::from([("device".to_owned(), real)]);
    o.crash(three);
    o.online(three);
    o.settle();
    o.make(&[PUPPET, 1, 2, 3]);
    let mut own = vec![schatter_fuzz_mls::listed_in(&c, 9, "", false)];
    // Well ahead of the real one, in steps.
    for keepers in [[PUPPET, 2], [PUPPET, 1]].repeat(3) {
        let now = o.now;
        let named = o.devs[0].machine.name_keepers(&c, &keepers.map(user), now);
        o.done(0, named.unwrap());
        settle(&mut o, 3, &mut own);
        answers(&mut o, 3, &mut own);
    }
    life(&mut o, 3, &mut own);
    let packages = own
        .iter()
        .chain(&honest)
        .filter_map(|f| match f {
            Frame::MlsPackages { packages, .. } => Some(packages.clone()),
            _ => None,
        })
        .flatten()
        .collect();
    let (server, now) = (w.server.id.clone(), w.now);
    Fixture {
        server,
        channel: c,
        now,
        state,
        epoch: at.epoch,
        mark,
        disks,
        honest,
        own,
        packages,
        messages,
    }
}

fn main() {
    if !std::env::args().any(|a| a == "--keep") {
        let text = serde_json::to_string(&make()).unwrap();
        println!("fixture.json: {} bytes", text.len());
        std::fs::write("fixture.json", text + "\n").unwrap();
        println!("now the seeds of it: cargo run --release --example seeds -- --keep");
        return;
    }
    let f = &*FIXTURE;
    let rules: serde_json::Value =
        serde_json::from_str(include_str!("../../mls/tests/vectors/rules.json")).unwrap();
    for (n, frame) in f.honest.iter().chain(&f.own).enumerate() {
        match frame {
            Frame::MlsCommit { commit, .. } => {
                let commit = bytes(commit);
                let (joins, inside) = content(&commit);
                write("commit", &format!("raw-{n}"), &[&[0], &commit[..]].concat());
                for at in 0..3u8 {
                    let how = at << 2 | if joins { 1 } else { 2 };
                    write(
                        "commit",
                        &format!("in-{n}-{at}"),
                        &[&[how], &inside[..]].concat(),
                    );
                    write(
                        "commit",
                        &format!("to-{n}-{at}"),
                        &[&[how | 0x80], &inside[..]].concat(),
                    );
                }
            }
            Frame::MlsGroup { state, .. } => {
                let (info, tree) = (bytes(&state.info), bytes(&state.tree));
                write("state", &format!("info-{n}"), &[&[0], &info[..]].concat());
                write(
                    "state",
                    &format!("said-{n}"),
                    &[&[1], &info[4..info.len() - 66]].concat(),
                );
                write("state", &format!("tree-{n}"), &[&[2], &tree[..]].concat());
            }
            Frame::MlsWelcome { welcome, tree, .. } => {
                write(
                    "welcome",
                    &format!("in-{n}"),
                    &[&[0], &bytes(welcome)[..]].concat(),
                );
                write(
                    "welcome",
                    &format!("tree-{n}"),
                    &[&[1], &bytes(tree)[..]].concat(),
                );
            }
            _ => {}
        }
    }
    let state = (bytes(&f.state.info), bytes(&f.state.tree));
    write("state", "info", &[&[0], &state.0[..]].concat());
    write(
        "state",
        "said",
        &[&[1], &state.0[4..state.0.len() - 66]].concat(),
    );
    write("state", "tree", &[&[2], &state.1[..]].concat());
    for (n, case) in rules["commits"].as_array().unwrap().iter().enumerate() {
        let commit = STANDARD.decode(case["commit"].as_str().unwrap()).unwrap();
        let (joins, inside) = content(&commit);
        let how = if joins { 1 } else { 2 };
        write(
            "commit",
            &format!("rule-{n}"),
            &[&[how], &inside[..]].concat(),
        );
    }
    for (n, package) in f.packages.iter().enumerate() {
        write("package", &format!("{n}"), &bytes(&package.package));
    }
    for (_, disk) in &f.disks {
        for (key, value) in disk {
            let how = ["d", "g", "k"]
                .iter()
                .position(|k| key.starts_with(k))
                .unwrap() as u8;
            let value = STANDARD.decode(value).unwrap();
            write(
                "stored",
                &format!("{how}-{}", value.len()),
                &[&[how], &value[..]].concat(),
            );
        }
    }
    for (n, (by, _, meta, content)) in f.messages.iter().enumerate() {
        let how = (by - 1) << 6 | if n % 2 == 1 { 2 } else { 0 };
        write(
            "message",
            &format!("{n}"),
            &[&[how], format!("{meta}\n{content}").as_bytes()].concat(),
        );
        write(
            "message",
            &format!("plain-{n}"),
            &[&[how | 8], &b"{\"at\":[\"x\"]}\nhello"[..]].concat(),
        );
    }
    write(
        "message",
        "frame",
        b"\0{\"t\":\"send\",\"channel\":\"x\",\"act\":\"{}\"}",
    );
    // The log is gone, here is the group, and the joining counts: once for
    // each state of the server's own group, and for each two of them.
    let log = f.own.iter().position(|f| matches!(f, Frame::MlsLog { .. }));
    let log = log.unwrap() as u8;
    let lost = |at: usize| -> Option<Vec<u8>> {
        let Frame::MlsGroup {
            generation, epoch, ..
        } = &f.own[at]
        else {
            return None;
        };
        let number = 128 | (*generation as u8) << 4 | (*epoch as u8 & 15);
        Some(
            [
                [11, 0, 0, 0],
                [5, 0, number, 0],
                [5, log, 0, 3],
                [5, at as u8, 0, 0],
                [15, 0, 0, 0],
                [12, 0, 0, 0],
            ]
            .concat(),
        )
    };
    for (a, one) in (0..f.own.len()).filter_map(|at| Some((at, lost(at)?))) {
        write("frames", &format!("lost-{a}"), &[&[2], &one[..]].concat());
        for (b, two) in (a..f.own.len()).filter_map(|at| Some((at, lost(at)?))) {
            write(
                "frames",
                &format!("lost-{a}-{b}"),
                &[&[2], &one[..], &two[..]].concat(),
            );
        }
    }
    // Its own, the real one, and its own again.
    let show = |pile: &[Frame], kind: u8| -> Vec<Vec<u8>> {
        let groups = pile.iter().enumerate();
        let groups = groups.filter(|(_, f)| matches!(f, Frame::MlsGroup { generation: 1, .. }));
        groups
            .map(|(at, _)| {
                // Said to be ahead of wherever the device is.
                let ahead = 128 | 1 << 4 | 15;
                [
                    [11, 0, 0, 0],
                    [5, 0, ahead, 0],
                    [5, log, 0, 3],
                    [kind, at as u8, 0, 0],
                    [15, 0, 0, 0],
                    [12, 0, 0, 0],
                ]
                .concat()
            })
            .collect()
    };
    let (own, real) = (show(&f.own, 5), show(&f.honest, 0));
    for (a, one) in own.iter().enumerate() {
        for (r, between) in real.iter().enumerate() {
            for (b, two) in own.iter().enumerate().skip(a) {
                let all = [&[2], &one[..], &between[..], &two[..]].concat();
                write("frames", &format!("between-{a}-{r}-{b}"), &all);
            }
        }
    }
    // In the order they came, for each device; then to and fro between the
    // two groups.
    for who in 0..3u8 {
        let (mut real, mut false_one, mut both) = (vec![who], vec![who], vec![who]);
        for n in 0..f.honest.len().max(f.own.len()) as u8 {
            real.extend([0, n, 0, 0]);
            false_one.extend([5, n, 0, 0]);
            both.extend([
                0, n, 0, 0, 5, n, 0, 3, 11, 0, 0, 0, 12, 0, 0, 0, 10, 31, 0, 0,
            ]);
        }
        write("frames", &format!("real-{who}"), &real);
        write("frames", &format!("false-{who}"), &false_one);
        write("frames", &format!("both-{who}"), &both);
        for first in 0..f.own.len() as u8 {
            write(
                "frames",
                &format!("at-{who}-{first}"),
                &[&[who], &both[1 + 20 * usize::from(first.min(20))..]].concat(),
            );
        }
    }
}
