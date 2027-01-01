//! What the design named as untried (§10, "Not tried"), tried.
// Tests may end on what they did not expect; the code they test may not.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Instant;

use ed25519_dalek::{Signer, SigningKey};
use schatter_proto as proto;

use crate::device::{Device, check_package};
use crate::group::{Fault, Founding, Made, Member, Outside, Place, Wish, With};
use crate::store::{Provider, Shelf};
use crate::testing::Liar;
use crate::wire::{Restart, State, unpack};
use crate::{Error, Refused, RustCrypto};

pub(crate) const NOW: i64 = 1_800_000_000_000;
pub(crate) fn server() -> String {
    "5e".repeat(32)
}
pub(crate) fn channel() -> String {
    "c4".repeat(16)
}

pub(crate) struct Dev {
    pub id: SigningKey,
    pub device: Device,
    pub shelf: Shelf,
    pub package: String,
}

pub(crate) fn dev(crypto: &Arc<RustCrypto>, person: u8) -> Dev {
    let id = SigningKey::from_bytes(&[person; 32]);
    let user = hex::encode(id.verifying_key().to_bytes());
    let device = Device::new(&server(), &user, "native", NOW, &|s| {
        hex::encode(id.sign(s.as_bytes()).to_bytes())
    })
    .unwrap();
    let p = Provider::new(crypto);
    let package = crate::wire::Bytes64::from(&*device.package(&p, NOW).unwrap()).0;
    Dev {
        id,
        device,
        shelf: p.shelf,
        package,
    }
}

/// The server's half: the group from outside, the last info, the log.
pub(crate) struct Srv {
    crypto: Arc<RustCrypto>,
    pub out: Outside,
    pub info: Vec<u8>,
    log: Vec<Vec<u8>>,
    sizes: (usize, usize, usize),
}
impl Srv {
    pub fn new(crypto: &Arc<RustCrypto>, place: Place, state: &State) -> Self {
        let out = Outside::new(crypto, place, state).unwrap();
        Self {
            crypto: crypto.clone(),
            out,
            info: unpack(&state.info, 1 << 20).unwrap(),
            log: vec![],
            sizes: (0, 0, 0),
        }
    }
    pub fn take(&mut self, m: &Made) -> Result<(), Error> {
        self.out.take(
            &self.crypto,
            &m.commit,
            Some(With {
                info: &m.info,
                welcome: m.welcome.as_deref(),
                now: NOW,
            }),
        )?;
        self.info = m.info.clone();
        self.log.push(m.commit.clone());
        self.sizes.0 = self.sizes.0.max(m.commit.len());
        self.sizes.1 = self.sizes.1.max(m.info.len());
        self.sizes.2 = self.sizes.2.max(m.welcome.as_ref().map_or(0, |w| w.len()));
        Ok(())
    }
    pub fn state(&self) -> State {
        State {
            info: self.info.as_slice().into(),
            tree: self.out.tree().unwrap().as_slice().into(),
        }
    }
}

fn text_key(m: &Member) -> [u8; 32] {
    *m.export::<32>("schatter-text-v1").unwrap()
}

/// `n` devices of `n.div_ceil(2)` people, let in 32 at a time.
pub(crate) fn grown(
    crypto: &Arc<RustCrypto>,
    n: usize,
    generation: u32,
) -> (Vec<Dev>, Vec<Member>, Srv) {
    let devs: Vec<Dev> = (0..n).map(|i| dev(crypto, 1 + (i / 2) as u8)).collect();
    let place = Place::new(&server(), &channel(), generation).unwrap();
    let (k, state) = Member::create(crypto, &devs[0].device, place.clone(), NOW).unwrap();
    let mut srv = Srv::new(crypto, place, &state);
    let mut members = vec![k];
    let_in(crypto, &devs, &mut members, &mut srv);
    (devs, members, srv)
}

/// Lets in everybody behind those in `members`, by the first.
fn let_in(crypto: &Arc<RustCrypto>, devs: &[Dev], members: &mut Vec<Member>, srv: &mut Srv) {
    while members.len() < devs.len() {
        let next = &devs[members.len()..devs.len().min(members.len() + 32)];
        let add = next
            .iter()
            .map(|d| {
                check_package(&**crypto, &server(), &d.package, NOW)
                    .unwrap()
                    .0
            })
            .collect();
        let made = members[0]
            .commit(
                &devs[0].device,
                Wish {
                    add,
                    ..Wish::default()
                },
            )
            .unwrap();
        srv.take(&made).unwrap();
        members[0].confirm().unwrap();
        for m in &mut members[1..] {
            m.take(&made.commit).unwrap();
        }
        let tree = srv.out.tree().unwrap();
        for d in next {
            let place = srv.out.place().clone();
            let (m, _) = Member::welcomed(
                crypto,
                &d.device,
                place,
                d.shelf.copy(),
                made.welcome.as_ref().unwrap(),
                &tree,
            )
            .unwrap();
            members.push(m);
        }
    }
}

pub(crate) fn one_group(members: &[Member], srv: &Srv) {
    let keys: BTreeSet<_> = members.iter().map(text_key).collect();
    assert_eq!(keys.len(), 1, "everybody has the same key");
    assert!(members.iter().all(|m| m.same(&srv.out)));
}

/// The third, and with every seal broken as well.
#[test]
fn a_commit_that_is_good_for_some() {
    let crypto = Arc::new(RustCrypto::default());
    let (devs, mut members, mut srv) = grown(&crypto, 12, 1);
    one_group(&members, &srv);
    // Settle, so that seals go to whole branches too.
    for i in 0..members.len() {
        let made = members[i].commit(&devs[i].device, Wish::default()).unwrap();
        srv.take(&made).unwrap();
        for (j, m) in members.iter_mut().enumerate() {
            if i == j {
                m.confirm().unwrap();
            } else {
                m.take(&made.commit).unwrap();
            }
        }
    }
    one_group(&members, &srv);
    for all in [false, true] {
        let first = std::sync::Mutex::new(None);
        let liar = Liar(&crypto, |pk: &[u8]| {
            all || first
                .lock()
                .unwrap()
                .get_or_insert(pk[..8].to_vec())
                .as_slice()
                == &pk[..8]
        });
        let bad = members[5]
            .commit_by(&liar, &devs[5].device, Wish::default(), true)
            .unwrap();
        srv.take(&bad).expect("a server cannot see it");
        members[5].confirm().unwrap();
        let mut lost = vec![];
        for i in 0..members.len() {
            if i == 5 {
                continue;
            }
            let before = text_key(&members[i]);
            match members[i].take(&bad.commit) {
                Ok(_) => assert_eq!(text_key(&members[i]), text_key(&members[5])),
                Err(f) => {
                    assert_eq!(f, Fault::Bad);
                    assert_eq!(text_key(&members[i]), before);
                    lost.push(i);
                }
            }
        }
        println!("all={all}: lost {lost:?}");
        assert_eq!(lost.len() == 11, all);
        assert!(!lost.is_empty());
        // Each joins again by itself; the others follow.
        for (n, &i) in lost.iter().enumerate() {
            // It followed from outside since its last good state, under the rules.
            let mut seen = Outside::new(
                &crypto,
                srv.out.place().clone(),
                &members[i].state(&devs[i].device).unwrap(),
            )
            .unwrap();
            for c in &srv.log[members[i].epoch() as usize..] {
                seen.take(&crypto, c, None).unwrap();
            }
            let offered = Outside::new(&crypto, srv.out.place().clone(), &srv.state()).unwrap();
            assert_eq!(offered.tree().unwrap(), seen.tree().unwrap());
            let (joined, made) = Member::joining(
                &crypto,
                &devs[i].device,
                srv.out.place().clone(),
                &srv.state(),
            )
            .unwrap();
            srv.take(&made).unwrap();
            members[i] = joined;
            for (j, other) in members.iter_mut().enumerate() {
                if j != i && !lost[n..].contains(&j) {
                    other.take(&made.commit).unwrap();
                }
            }
        }
        one_group(&members, &srv);
    }
}

/// The second. Everybody but the maker of a commit joins again, one after the other.
#[test]
fn a_hundred_and_ninety_nine_join_again() {
    let crypto = Arc::new(RustCrypto::default());
    // As many as there can be, where the build is fast enough for it.
    let n = if cfg!(debug_assertions) { 66 } else { 200 };
    let t = Instant::now();
    // Following every change with every one of 200 is 40 000 commits: some
    // stand for all once they are in.
    let devs: Vec<Dev> = (0..n).map(|i| dev(&crypto, 1 + (i / 2) as u8)).collect();
    let place = Place::new(&server(), &channel(), 1).unwrap();
    let (mut k, state) = Member::create(&crypto, &devs[0].device, place.clone(), NOW).unwrap();
    let mut srv = Srv::new(&crypto, place.clone(), &state);
    for next in devs[1..].chunks(32) {
        let add = next
            .iter()
            .map(|d| {
                check_package(&*crypto, &server(), &d.package, NOW)
                    .unwrap()
                    .0
            })
            .collect();
        let made = k
            .commit(
                &devs[0].device,
                Wish {
                    add,
                    ..Wish::default()
                },
            )
            .unwrap();
        srv.take(&made).unwrap();
        k.confirm().unwrap();
    }
    println!(
        "grown in {:?}, tree {}, commit {}, info {}, welcome {}",
        t.elapsed(),
        srv.out.tree().unwrap().len(),
        srv.sizes.0,
        srv.sizes.1,
        srv.sizes.2
    );
    let bad = k
        .commit_by(
            &Liar(&crypto, |_: &[u8]| true),
            &devs[0].device,
            Wish::default(),
            true,
        )
        .unwrap();
    println!("bad commit {} bytes", bad.commit.len());
    srv.take(&bad).unwrap();
    k.confirm().unwrap();
    let mut inside = vec![k];
    let t = Instant::now();
    let mut largest = (0, 0);
    let mut slow = std::time::Duration::ZERO;
    for (i, d) in devs.iter().enumerate().skip(1) {
        let one = Instant::now();
        let state = srv.state();
        largest.1 = largest.1.max(srv.out.tree().unwrap().len());
        let (m, made) = Member::joining(&crypto, &d.device, place.clone(), &state).unwrap();
        largest.0 = largest.0.max(made.commit.len());
        let st = Instant::now();
        srv.take(&made).unwrap();
        slow = slow.max(st.elapsed());
        for other in &mut inside {
            other.take(&made.commit).unwrap();
        }
        if i % 40 == 1 {
            inside.push(m);
        }
        if i % 66 == 1 {
            println!(
                "{i}: {:?} a turn, commit {}",
                one.elapsed(),
                made.commit.len()
            );
        }
    }
    println!(
        "199 in {:?}; largest commit {}, tree {}; slowest take at the server {slow:?}",
        t.elapsed(),
        largest.0,
        largest.1
    );
    one_group(&inside, &srv);
    assert_eq!(srv.out.roster().unwrap().devices.len(), n);
}

/// The first. After a backup was put back: server at an older epoch, with somebody
/// back on it who was taken out since.
#[test]
fn a_keeper_restarts() {
    let crypto = Arc::new(RustCrypto::default());
    let (devs, mut members, mut srv) = grown(&crypto, 9, 1);
    let backup = (srv.state(), srv.out.epoch());
    let old_key = text_key(&members[0]);
    // The last person goes.
    let made = members[0]
        .commit(
            &devs[0].device,
            Wish {
                remove: vec![8],
                ..Wish::default()
            },
        )
        .unwrap();
    srv.take(&made).unwrap();
    members[0].confirm().unwrap();
    for (i, m) in members.iter_mut().enumerate().skip(1) {
        assert_eq!(m.take(&made.commit).unwrap().1, i == 8);
    }
    members.pop();
    // Set back.
    let back = Outside::new(&crypto, srv.out.place().clone(), &backup.0).unwrap();
    assert_eq!(back.epoch(), backup.1);
    assert!(back.epoch() < members[0].epoch());
    let gone = &devs[8].device.statement.user;
    assert!(back.roster().unwrap().has(gone) && !members[0].roster().has(gone));
    // The keeper begins anew from what it has; generation above its own.
    let place = Place::new(&server(), &channel(), 2).unwrap();
    let (k, state) = Member::create(&crypto, &devs[0].device, place.clone(), NOW).unwrap();
    let said = proto::group_payload(&server(), &channel(), 2, &Founding::hash(&state).unwrap());
    let restart = Restart {
        user: devs[0].device.statement.user.clone(),
        generation: 2,
        state: state.clone(),
        sig: hex::encode(devs[0].id.sign(said.as_bytes()).to_bytes()),
    };
    // The server and every member look at it.
    let seen = Founding::check(&crypto, &server(), &channel(), &restart).unwrap();
    assert!(back.roster().unwrap().keepers.contains(&restart.user));
    assert!(members[3].roster().keepers.contains(&restart.user));
    let mut srv = Srv::new(&crypto, place.clone(), &state);
    let mut new = vec![k];
    let_in(&crypto, &devs[..8], &mut new, &mut srv);
    one_group(&new, &srv);
    let mut seen = seen;
    for c in &srv.log {
        seen.take(&crypto, c, None).unwrap();
    }
    assert!(new[7].same(&seen));
    assert_ne!(text_key(&new[0]), old_key);
    // Whoever was taken out does not get in by the old package or by itself.
    let (_, m) = Member::joining(&crypto, &devs[8].device, place.clone(), &srv.state()).unwrap();
    assert_eq!(srv.take(&m), Err(Error::Refused(Refused::Stranger)));
    // Nor does a member who is no keeper begin a group.
    let forged = Restart {
        user: devs[2].device.statement.user.clone(),
        ..restart
    };
    assert!(Founding::check(&crypto, &server(), &channel(), &forged).is_err());
}

/// What is sent along with a commit belongs to it, or the server takes
/// neither (§9, rule 8).
#[test]
fn what_comes_with_a_commit_is_its_own() {
    let crypto = Arc::new(RustCrypto::default());
    let (devs, mut members, mut srv) = grown(&crypto, 3, 1);
    let new = dev(&crypto, 50);
    let (package, _) = check_package(&*crypto, &server(), &new.package, NOW).unwrap();
    let fresh = members[1].commit(&devs[1].device, Wish::default()).unwrap();
    let wish = Wish {
        add: vec![package],
        ..Wish::default()
    };
    let adds = members[0].commit(&devs[0].device, wish).unwrap();
    let at = srv.out.epoch();
    let tree = srv.out.tree().unwrap();
    let wrong = [
        // The info of another commit, of the epoch before, damaged, none.
        Made {
            info: fresh.info.clone(),
            ..adds.clone()
        },
        Made {
            info: srv.info.clone(),
            ..adds.clone()
        },
        Made {
            info: vec![],
            ..adds.clone()
        },
        Made {
            info: [&adds.info[..], &[0]].concat(),
            ..adds.clone()
        },
        // Somebody is added and not welcomed, or welcomed and not added.
        Made {
            welcome: None,
            ..adds.clone()
        },
        Made {
            welcome: adds.welcome.clone(),
            ..fresh.clone()
        },
        Made {
            welcome: Some(vec![1, 2, 3]),
            ..adds.clone()
        },
    ];
    for (n, made) in wrong.iter().enumerate() {
        assert_eq!(srv.take(made), Err(Error::Invalid), "{n}");
        assert_eq!(
            (srv.out.epoch(), srv.out.tree().unwrap()),
            (at, tree.clone())
        );
    }
    for at in 0..adds.info.len() {
        let mut made = adds.clone();
        made.info[at] ^= 1;
        assert!(srv.take(&made).is_err(), "byte {at} of the info");
    }
    srv.take(&adds).unwrap();
    // A key package that has run out is the server's to refuse, and no
    // matter to who takes the commit a year later.
    let late = With {
        info: &adds.info,
        welcome: adds.welcome.as_deref(),
        now: NOW + 100 * 24 * 3600 * 1000,
    };
    let (_, members, srv) = grown(&crypto, 2, 1);
    drop(members);
    let mut out = srv.out;
    assert!(out.take(&crypto, &adds.commit, Some(late)).is_err());
    assert!(check_package(&*crypto, &server(), &new.package, late.now).is_err());
}

#[test]
fn a_commit_adds_no_more_than_fit() {
    let crypto = Arc::new(RustCrypto::default());
    let (devs, mut members, _) = grown(&crypto, 1, 1);
    let many: Vec<_> = (0..33).map(|n| dev(&crypto, 100 + n)).collect();
    let add = |n: usize| Wish {
        add: many[..n]
            .iter()
            .map(|d| {
                check_package(&*crypto, &server(), &d.package, NOW)
                    .unwrap()
                    .0
            })
            .collect(),
        ..Wish::default()
    };
    let refused = Err(Error::Refused(Refused::Bounds));
    assert_eq!(members[0].commit(&devs[0].device, add(33)), refused);
    assert!(members[0].commit(&devs[0].device, add(32)).is_ok());
}
