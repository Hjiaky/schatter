//! A server as a sequence: real frames of the group and of one it made
//! itself, in any order, under any number, dropped, twice, with time passing
//! and the person pressing. The device answers a frame with a few at most,
//! comes back from its disk, and never writes for the puppet before its
//! person said yes.

use std::collections::BTreeMap;

use schatter_mls::message::What;
use schatter_mls::wire::{Act, Frame, Request};
use schatter_mls::{Out, Status};
use zeroize::Zeroizing;

use crate::{FIXTURE, PUPPET, common, disk, machine};

fn number(frame: &mut Frame, g: u32, e: u64) {
    match frame {
        Frame::MlsGroup {
            generation, epoch, ..
        }
        | Frame::MlsLog {
            generation, epoch, ..
        }
        | Frame::MlsCommit {
            generation, epoch, ..
        }
        | Frame::MlsWelcome {
            generation, epoch, ..
        }
        | Frame::MlsStale {
            generation, epoch, ..
        } => (*generation, *epoch) = (g, e),
        Frame::MlsState(head) => (head.generation, head.epoch) = (g, e),
        Frame::MlsReady { channels, .. } => {
            for head in channels {
                (head.generation, head.epoch) = (g, e);
            }
        }
        Frame::MlsRestart { restart, .. } => restart.generation = g,
        _ => {}
    }
}

fn name(frame: &mut Frame, as_: &str) {
    match frame {
        Frame::MlsStale { mark, .. } => mark.replace_range(.., as_),
        Frame::MlsState(head) => head.mark.replace_range(.., as_),
        Frame::MlsReady { channels, .. } => {
            for head in channels {
                head.mark.replace_range(.., as_);
            }
        }
        _ => {}
    }
}

/// Plays one: whose device, then four bytes for each step. `say` prints them.
pub fn play(data: &[u8], say: bool) {
    let Some((who, rest)) = data.split_first() else {
        return;
    };
    let at = usize::from(*who) % FIXTURE.disks.len();
    let mut store: BTreeMap<String, Zeroizing<Vec<u8>>> = disk(at);
    let mut m = machine(at, store.clone()).unwrap();
    let c = &FIXTURE.channel;
    let mut now = FIXTURE.now;
    let puppet = common::user(PUPPET);
    let act = Act {
        user: None,
        id: "act00000000000000000".into(),
        ts: 0,
        act: "{}".into(),
        sig: "".into(),
    };
    let mut accepted = false;
    let mut sent = None;
    let mut asked = (1, 1);
    m.connected(now);
    for op in rest.chunks_exact(4).take(64) {
        let (n, x) = (usize::from(op[1]), op[2]);
        let mut out = Out::default();
        match op[0] % 16 {
            kind @ 0..10 => {
                let from = if kind < 4 {
                    &FIXTURE.honest
                } else {
                    &FIXTURE.own
                };
                let mut frame = from[n % from.len()].clone();
                if x >= 128 {
                    number(&mut frame, u32::from(x >> 4 & 7), u64::from(x & 15));
                    // With the name of the group the device is in: a server
                    // that lies says what suits it.
                    if let Some(mark) = m.mark(c) {
                        name(&mut frame, &mark);
                    }
                }
                if let Frame::MlsLog {
                    generation,
                    epoch,
                    commits,
                    cut,
                    ..
                } = &mut frame
                    && op[3] & 1 != 0
                {
                    commits.clear();
                    *cut = op[3] & 2 != 0;
                    // An answer to what was asked, or none counts.
                    (*generation, *epoch) = asked;
                }
                out = m.take(frame, now);
            }
            10 => {
                now += i64::from(x)
                    * if op[3] & 1 == 0 {
                        common::SECOND
                    } else {
                        common::DAY
                    };
                out = m.tick(now);
            }
            11 => {
                m.disconnected();
                out = m.connected(now);
            }
            12 => {
                let (sealed, more) =
                    m.seal(c, What::Message, "message0000000000000", None, "x", now);
                out = more;
                if sealed.is_ok() && !accepted {
                    let (roster, _) = m.readers(c).unwrap();
                    assert!(!roster.has(&puppet), "sealed for the puppet");
                }
            }
            13 => {
                if op[3] & 1 != 0 {
                    // As a new device.
                    store.remove("device");
                }
                m = machine(at, store.clone()).expect("what it wrote down reads");
                out = m.connected(now);
            }
            14 => {
                let user = [common::user(x % 5)];
                let pressed = match op[3] % 5 {
                    0 => m.let_in(c, &user, act.clone(), now),
                    1 => m.take_out(c, &user, act.clone(), now),
                    2 => m.name_keepers(c, &user, now),
                    3 => m.restart(c, &user, None, now),
                    _ => Ok(m.refused(c, now)),
                };
                out = pressed.unwrap_or_default();
            }
            // What the device sent last is what counts.
            15 if op[3] != 7 => {
                if let Some(frame) = sent.take() {
                    out = m.take(frame, now);
                }
            }
            _ if op[3] == 7 => {
                // The person looks at who is named, and says yes to them.
                if let Some(Status::Unproven { strangers }) = m.status(c) {
                    accepted |= strangers.contains(&puppet);
                    out = m.accept(c, &strangers, now).expect("those who were named");
                }
            }
            _ => {}
        }
        if say {
            println!("{op:?}: {:?}, sends {}", m.status(c), out.send.len());
        }
        assert!(out.send.len() <= 4, "{} requests", out.send.len());
        for request in out.send {
            if let Request::MlsLog {
                generation, epoch, ..
            } = &request
            {
                asked = (*generation, *epoch);
            }
            if let Request::MlsCommit {
                channel,
                generation,
                epoch,
                commit,
                ..
            } = request
            {
                sent = Some(Frame::MlsCommit {
                    channel,
                    generation,
                    epoch,
                    commit,
                });
            }
        }
        let copied = out.tell.contains(&schatter_mls::Event::Copied);
        for put in out.store {
            match put.value {
                Some(value) => store.insert(put.key, value),
                None => store.remove(&put.key),
            };
        }
        if copied {
            store.remove("device");
            m = machine(at, store.clone()).expect("what it wrote down reads");
            m.connected(now);
        }
        if m.status(c) == Some(Status::Open) && !accepted {
            let (roster, _) = m.readers(c).unwrap();
            assert!(!roster.has(&puppet), "open with the puppet in it");
        }
    }
}
