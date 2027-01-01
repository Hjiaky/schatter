//! Commits and states no client makes, put together by hand and signed by who
//! sends them: what the library does not build cannot be asked of it.
// Tests may end on what they did not expect; the code they test may not.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use std::sync::Arc;
use std::time::{Duration, Instant};

use openmls::group::MlsGroup;
use openmls::prelude::{LeafNodeParameters, Proposal, ProposalIn};
use openmls_traits::signatures::Signer as _;

use crate::device::Device;
use crate::group::{Made, Member, Outside, Place, Wish, With, join_config};
use crate::proofs::{Dev, NOW, Srv, channel, dev, grown, one_group, server};
use crate::store::Provider;
use crate::testing::{behind, string};
use crate::wire::{read_info, read_tree};
use crate::{Error, MAX_COMMIT, Refused, RustCrypto};

fn sign(device: &Device, label: &str, content: &[u8]) -> Vec<u8> {
    let label = format!("MLS 1.0 {label}");
    device
        .sign(&[behind(label.as_bytes()), behind(content)].concat())
        .unwrap()
}

const SIGNATURE: usize = 2 + 64;
const TAG: usize = 1 + 48;

/// `commit` with other proposals and other data beside it, signed by
/// `device`. Its tags are those of the old one: only a member can tell.
fn other(
    commit: &[u8],
    device: &Device,
    context: &[u8],
    aad: &[u8],
    proposals: impl Fn(&[u8]) -> Vec<u8>,
) -> Vec<u8> {
    let (_, id) = string(commit, 4);
    let sender = id + 8;
    let member = commit[sender] == 1;
    let before = sender + if member { 5 } else { 1 };
    let (_, after) = string(commit, before);
    assert_eq!(commit[after], 3, "a commit");
    let (from, to) = string(commit, after + 1);
    let tags = if member { 2 * TAG } else { TAG };
    let end = commit.len() - tags - SIGNATURE;
    let mut out = [
        &commit[..before],
        &behind(aad),
        &commit[after..=after],
        &behind(&proposals(&commit[from..to])),
        &commit[to..end],
    ]
    .concat();
    let sig = sign(
        device,
        "FramedContentTBS",
        &[out.as_slice(), context].concat(),
    );
    out.extend(behind(&sig));
    out.extend_from_slice(&commit[commit.len() - tags..]);
    out
}

fn remove(at: u32) -> Vec<u8> {
    [&[1, 0, 3][..], &at.to_be_bytes()].concat()
}

/// The server's look at a commit, without what comes with it.
fn seen(srv: &Srv, crypto: &RustCrypto, commit: &[u8]) -> Result<crate::Change, Error> {
    let mut out = Outside::new(crypto, srv.out.place().clone(), &srv.state()).unwrap();
    out.take(crypto, commit, None)
}

/// Whoever joins by itself puts nobody else out, in whatever order it says
/// so and however often (§9, rule 4). The library builds no such commit.
#[test]
fn a_joiner_puts_nobody_else_out() {
    let crypto = Arc::new(RustCrypto::default());
    // By place: 0 and 1 are the first person's, 2 and 3 the second's, 4 and 5
    // the third's.
    let (devs, mut members, srv) = grown(&crypto, 6, 1);
    let context = srv.out.context().unwrap();
    let place = srv.out.place().clone();
    // A new device of the third person, and one that had a place.
    let new = dev(&crypto, 3);
    for joiner in [&new, &devs[4]] {
        let (_, made) =
            Member::joining(&crypto, &joiner.device, place.clone(), &srv.state()).unwrap();
        let by_hand = |proposals: &dyn Fn(&[u8]) -> Vec<u8>| {
            let commit = other(&made.commit, &joiner.device, &context, &[], proposals);
            seen(&srv, &crypto, &commit)
        };
        // The hand is right: unchanged it is taken.
        assert!(by_hand(&|all| all.to_vec()).is_ok());
        for at in 0..6 {
            let own = at == 4 && joiner.device.statement == devs[4].device.statement;
            let more = by_hand(&|all| [all, &remove(at)].concat());
            let first = by_hand(&|all| [&remove(at), all].concat());
            assert!(more.is_err() && first.is_err(), "{at}: {more:?} {first:?}");
            if !own {
                // Its own place stays, or another's goes instead.
                let init = |all: &[u8]| all[..all.len() - 7].to_vec();
                if joiner.device.statement == devs[4].device.statement {
                    let instead = by_hand(&|all| [init(all), remove(at)].concat());
                    assert!(instead.is_err(), "{at}: {instead:?}");
                    assert!(by_hand(&init).is_err(), "twice in the group");
                }
            }
        }
        let all = by_hand(&|all| (0..6).fold(all.to_vec(), |all, at| [all, remove(at)].concat()));
        assert!(all.is_err());
    }
    // All of those the library refuses: it takes one removal at most, and a
    // joiner who frees a place has to be signed for that place. Where another
    // place was free before, further left, one removal is sound to it whoever
    // goes, and the rule alone stands in the way.
    for places in [&[3][..], &[4, 5], &[3, 4, 5]] {
        let commit = putting_out(&crypto, &srv, &devs[2], places);
        assert!(seen(&srv, &crypto, &commit).is_err(), "{places:?}");
    }
    let mut srv = srv;
    let wish = Wish {
        remove: vec![0],
        ..Wish::default()
    };
    let gone = members[1].commit(&devs[1].device, wish).unwrap();
    srv.take(&gone).unwrap();
    for at in [1, 2, 3, 4, 5] {
        let commit = putting_out(&crypto, &srv, &new, &[at]);
        let no = Some(Error::Refused(Refused::Stranger));
        assert_eq!(seen(&srv, &crypto, &commit).err(), no, "{at}");
    }
    let alone = putting_out(&crypto, &srv, &new, &[]);
    assert!(seen(&srv, &crypto, &alone).is_ok());
}

/// A joining, sound to the library, that puts out whoever is at `places`.
fn putting_out(crypto: &Arc<RustCrypto>, srv: &Srv, joiner: &Dev, places: &[u32]) -> Vec<u8> {
    let provider = Provider::new(crypto);
    let leaf = LeafNodeParameters::builder()
        .with_capabilities(crate::device::capabilities())
        .build();
    let outs = places
        .iter()
        .map(|at| crate::wire::exact::<ProposalIn>(&remove(*at)[1..]).unwrap())
        .map(|p| match p {
            ProposalIn::Remove(out) => Proposal::Remove(out),
            _ => panic!(),
        });
    let (_, bundle) = MlsGroup::external_commit_builder()
        .with_ratchet_tree(read_tree(&srv.out.tree().unwrap()).unwrap())
        .with_config(join_config())
        .skip_lifetime_validation()
        .build_group(
            &provider,
            read_info(&srv.info).unwrap(),
            joiner.device.credential().unwrap(),
        )
        .unwrap()
        .leaf_node_parameters(leaf)
        .add_proposals(outs)
        .load_psks(&provider.shelf)
        .unwrap()
        .build(&**crypto, &**crypto, &joiner.device, |_| true)
        .unwrap_or_else(|e| panic!("{places:?}: {e:?}"))
        .finalize(&provider)
        .unwrap();
    crate::wire::pack(bundle.commit()).unwrap()
}

/// Data beside a commit means nothing to anybody and would be kept by all.
#[test]
fn nothing_stands_beside_a_commit() {
    let crypto = Arc::new(RustCrypto::default());
    let (devs, mut members, srv) = grown(&crypto, 4, 1);
    let context = srv.out.context().unwrap();
    let made = members[2].commit(&devs[2].device, Wish::default()).unwrap();
    let with = |aad: &[u8]| {
        let commit = other(&made.commit, &devs[2].device, &context, aad, |all| {
            all.to_vec()
        });
        seen(&srv, &crypto, &commit)
    };
    assert!(with(&[]).is_ok());
    let no = Err(Error::Refused(Refused::Content));
    assert_eq!(with(b"x"), no);
    assert_eq!(with(&vec![7; 200_000]), no);
}

/// The last thing sealed in a commit's path, made longer by `more`. What is
/// sealed to a member is that member's alone to look at.
fn padded(content: &[u8], more: usize) -> Vec<u8> {
    let (_, proposals) = string(content, 0);
    assert_eq!(content[proposals], 1, "there is a path");
    let over = |at: usize, n: usize| (0..n).fold(at, |at, _| string(content, at).1);
    // A leaf that came with a commit: two keys, a credential, what it can do,
    // the hash of its parent, extensions, a signature.
    let from = over(over(proposals + 1, 2) + 2, 6);
    assert_eq!(content[from], 3);
    let leaf = over(from + 1, 3);
    let (mut node, end) = string(content, leaf);
    let first = node;
    // The last node: its key, and what is sealed for it.
    loop {
        let sealed = over(node, 1);
        let (to, next) = string(content, sealed);
        if next < end {
            node = next;
            continue;
        }
        let mut one = to;
        while over(one, 2) < next {
            one = over(one, 2);
        }
        let text = over(one, 1);
        let (from, _) = string(content, text);
        let text = [&content[from..next], &vec![7; more]].concat();
        let all = [&content[to..over(one, 1)], &behind(&text)].concat();
        let nodes = [&content[first..sealed], &behind(&all)].concat();
        return [&content[..leaf], &behind(&nodes)].concat();
    }
}

/// A joining can be as large as a commit may be, whatever it is for, and the
/// server cannot see that it says nothing: 64 of those are the 16 MB it keeps
/// of a channel. What a member may add is a matter of bytes, not of times.
#[test]
fn a_joining_of_256_kb() {
    let crypto = Arc::new(RustCrypto::default());
    let (devs, _, srv) = grown(&crypto, 4, 1);
    let place = srv.out.place().clone();
    let (_, made) = Member::joining(&crypto, &devs[2].device, place, &srv.state()).unwrap();
    let context = srv.out.context().unwrap();
    let (_, id) = string(&made.commit, 4);
    let end = made.commit.len() - TAG - SIGNATURE;
    // Behind sender, no data, and the kind.
    let head = id + 8 + 3;
    let more = MAX_COMMIT - made.commit.len() - 8;
    let mut commit = [&made.commit[..head], &padded(&made.commit[head..end], more)].concat();
    let sig = sign(
        &devs[2].device,
        "FramedContentTBS",
        &[&commit[..], &context].concat(),
    );
    commit.extend(behind(&sig));
    commit.extend_from_slice(&made.commit[made.commit.len() - TAG..]);
    println!("{} bytes", commit.len());
    let took = seen(&srv, &crypto, &commit);
    assert!(took.is_ok(), "{took:?}: the docs say that it is taken");
}

/// How long a server works on the worst there is. Generous, for a machine
/// under load and a build without optimisation: what fails here is out by far.
#[test]
fn the_largest_commit_costs_little() {
    let crypto = Arc::new(RustCrypto::default());
    let (devs, mut members, srv) = grown(&crypto, 40, 1);
    let context = srv.out.context().unwrap();
    let made = members[2].commit(&devs[2].device, Wish::default()).unwrap();
    let room = MAX_COMMIT - made.commit.len() - 8;
    let t = Instant::now();
    seen(&srv, &crypto, &made.commit).unwrap();
    println!("a plain one: {:?}", t.elapsed());
    let adds = {
        let (package, _) =
            crate::check_package(&*crypto, &server(), &dev(&crypto, 90).package, NOW).unwrap();
        [vec![1, 0, 1], crate::wire::pack(&package).unwrap()].concat()
    };
    let many: [(&str, Vec<u8>); 7] = [
        ("one place, again and again", remove(5)),
        ("a place nobody has", remove(u32::MAX)),
        ("one package, again and again", adds),
        // By a hash nobody knows.
        ("by reference", [&[2, 48][..], &[7; 48]].concat()),
        ("the smallest reference", vec![2, 0]),
        // Extensions: none.
        ("lists of keepers", vec![1, 0, 7, 0]),
        ("a kind nobody knows", vec![1, 0x0a, 0x0a, 0]),
    ];
    for (what, one) in many {
        let n = room / one.len();
        let commit = other(&made.commit, &devs[2].device, &context, &[], |_| {
            one.repeat(n)
        });
        assert!(commit.len() <= MAX_COMMIT);
        let t = Instant::now();
        let took = seen(&srv, &crypto, &commit);
        let t = t.elapsed();
        println!("{n} of {what}: {t:?}, {:?}", took.as_ref().err());
        assert!(took.is_err());
        assert!(t < Duration::from_secs(5), "{what}: {t:?}");
    }
    let distinct = other(&made.commit, &devs[2].device, &context, &[], |_| {
        (0..room as u32 / 7).flat_map(|n| remove(n + 100)).collect()
    });
    let t = Instant::now();
    let took = seen(&srv, &crypto, &distinct);
    println!("places there are not: {:?}, {took:?}", t.elapsed());
    assert!(took.is_err() && t.elapsed() < Duration::from_secs(5));
}

/// A founder alone in a tree of nothing: an empty place is one byte, so a
/// state that is let in by its bytes has room for half a million of them, and
/// every look at it and every step from there on would hash them all.
#[test]
fn a_group_begins_small() {
    let crypto = Arc::new(RustCrypto::default());
    let founder = dev(&crypto, 1);
    let place = Place::new(&server(), &channel(), 1).unwrap();
    let (_, state) = Member::create(&crypto, &founder.device, place.clone(), NOW).unwrap();
    for height in [0, 1, 7, 8, 9, 18] {
        let signs = |said: &[u8]| founder.device.sign(said).unwrap();
        let state = crate::testing::empty_places(&state, height, &signs);
        let t = Instant::now();
        let took = Outside::new(&crypto, place.clone(), &state);
        println!("{height}: {:?}, {took:?}", t.elapsed());
        // As wide as a group of 200 is, and no wider.
        assert_eq!(took.is_ok(), height <= 8, "{height}");
        assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
    }
}

/// The key to join with is one nobody has the other half of: a member signs
/// that, and nobody can see it. Whoever joins next is the one whose commit
/// does not open. It mends itself like any other commit that is no good.
#[test]
fn a_key_to_join_with_that_is_none() {
    let crypto = Arc::new(RustCrypto::default());
    let (devs, mut members, mut srv) = grown(&crypto, 6, 1);
    let made = members[5].commit(&devs[5].device, Wish::default()).unwrap();
    // The info of this group, and of another: same lengths, another key.
    let (_, mut others, _) = grown(&crypto, 1, 1);
    let strange = others[0]
        .commit(&dev(&crypto, 1).device, Wish::default())
        .map(|m| m.info);
    drop(strange);
    let info = &made.info;
    let end = info.len() - SIGNATURE;
    // Behind the key come the tag and who signed: 1 + 48 and 4 bytes.
    let last = end - 4 - TAG - 1;
    let mut forged = info[..end].to_vec();
    forged[last - 40] ^= 1;
    // What is signed begins behind version and kind of the message.
    let sig = sign(&devs[5].device, "GroupInfoTBS", &forged[4..]);
    forged.extend(behind(&sig));
    let bad = Made {
        info: forged,
        ..made.clone()
    };
    srv.take(&bad).expect("nobody outside can tell");
    for m in &mut members[..5] {
        m.take(&made.commit).unwrap();
    }
    members[5].confirm().unwrap();
    one_group(&members, &srv);
    // An honest device joins, and is out of step with everybody.
    let new = dev(&crypto, 2);
    let place = srv.out.place().clone();
    let (joined, commit) =
        Member::joining(&crypto, &new.device, place.clone(), &srv.state()).unwrap();
    srv.take(&commit).unwrap();
    for m in &mut members {
        assert!(m.take(&commit.commit).is_err());
    }
    // What it left behind is sound: the others come in again one by one.
    let mut all = vec![joined];
    for d in &devs {
        let (m, made) = Member::joining(&crypto, &d.device, place.clone(), &srv.state()).unwrap();
        srv.take(&made).unwrap();
        for o in &mut all {
            o.take(&made.commit).unwrap();
        }
        all.push(m);
    }
    one_group(&all, &srv);
}

/// What came with it is looked at by time: nothing here is `With` a clock of
/// its own.
#[test]
fn a_commit_of_the_largest_kind_is_taken_once() {
    let crypto = Arc::new(RustCrypto::default());
    let (devs, mut members, mut srv) = grown(&crypto, 3, 1);
    let made = members[1].commit(&devs[1].device, Wish::default()).unwrap();
    srv.take(&made).unwrap();
    let with = With {
        info: &made.info,
        welcome: None,
        now: NOW,
    };
    assert!(srv.out.take(&crypto, &made.commit, Some(with)).is_err());
}
