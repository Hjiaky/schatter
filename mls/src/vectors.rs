//! Writes `tests/vectors/groups.json`: groups, commits to them and whether
//! each is allowed, and the stored state of a device with what comes next.
//! Only from in here can commits be made that no client of ours makes.
//!
//! ```text
//! cargo test -p schatter-mls --lib -- --ignored write_the_vectors
//! ```
//!
//! They are made with chance, so every run gives others; `tests/vectors.rs`
//! holds this crate to those that are there, `build.sh` the web client's
//! WASM.
// Tests may end on what they did not expect; the code they test may not.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use std::collections::BTreeSet;
use std::sync::Arc;

use ed25519_dalek::{Signer as _, SigningKey};
use openmls::prelude::*;
use schatter_proto as proto;
use serde_json::{Value, json};

use crate::device::{Device, check_package, lifetime, suite};
use crate::group::{Made, Member, Outside, Place, Wish};
use crate::rules;
use crate::store::{Provider, Shelf};
use crate::wire::{Bytes64, State, pack};
use crate::{KEEPERS, Refused, RustCrypto, Statement};

const NOW: i64 = 1_800_000_000_000;

fn server() -> String {
    "5e".repeat(32)
}

fn identity(person: u8) -> SigningKey {
    SigningKey::from_bytes(&[person; 32])
}

fn user(person: u8) -> String {
    hex::encode(identity(person).verifying_key().to_bytes())
}

struct Dev {
    device: Device,
    shelf: Shelf,
    package: KeyPackage,
}

fn packed(crypto: &Arc<RustCrypto>, device: Device) -> Dev {
    let provider = Provider::new(crypto);
    let package = Bytes64::from(&*device.package(&provider, NOW).unwrap());
    // As it stands, sound or not: what is wrong with it is for the rules.
    let bytes = crate::wire::unpack(&package, crate::MAX_PACKAGE).unwrap();
    let package: KeyPackageIn = crate::wire::exact(&bytes).unwrap();
    let policy = LeafNodeLifetimePolicy::VerifyAt(NOW as u64 / 1000);
    let package = package
        .validate_with_lifetime_policy(&**crypto, ProtocolVersion::Mls10, policy)
        .unwrap();
    Dev {
        device,
        shelf: provider.shelf,
        package,
    }
}

fn device(person: u8) -> Device {
    let sign = |text: &str| hex::encode(identity(person).sign(text.as_bytes()).to_bytes());
    Device::new(&server(), &user(person), "native", NOW, &sign).unwrap()
}

fn dev(crypto: &Arc<RustCrypto>, person: u8) -> Dev {
    packed(crypto, device(person))
}

struct Case {
    crypto: Arc<RustCrypto>,
    members: Vec<(Dev, Member)>,
    outside: Outside,
    info: Vec<u8>,
}

impl Case {
    fn state(&self) -> State {
        State {
            info: self.info.as_slice().into(),
            tree: self.outside.tree().unwrap().as_slice().into(),
        }
    }

    /// The first two people keep it.
    fn new(crypto: &Arc<RustCrypto>, people: &[u8]) -> Self {
        let place = Place::new(&server(), &"c4".repeat(16), 1).unwrap();
        let first = dev(crypto, people[0]);
        let (mut group, state) = Member::create(crypto, &first.device, place.clone(), NOW).unwrap();
        let mut outside = Outside::new(crypto, place.clone(), &state).unwrap();
        let others: Vec<Dev> = people[1..].iter().map(|p| dev(crypto, *p)).collect();
        let wish = Wish {
            add: others.iter().map(|d| d.package.clone()).collect(),
            keepers: Some([user(people[0]), user(people[1])].into()),
            ..Wish::default()
        };
        let made = group.commit(&first.device, wish).unwrap();
        group.confirm().unwrap();
        outside.take(crypto, &made.commit, None).unwrap();
        let tree = outside.tree().unwrap();
        let welcome = made.welcome.unwrap();
        let mut members = vec![(first, group)];
        for d in others {
            let (shelf, place) = (d.shelf.copy(), place.clone());
            let (m, _) =
                Member::welcomed(crypto, &d.device, place, shelf, &welcome, &tree).unwrap();
            members.push((d, m));
        }
        Self {
            crypto: crypto.clone(),
            members,
            outside,
            info: made.info,
        }
    }

    fn by(&mut self, at: usize, wish: Wish) -> Made {
        let crypto = self.crypto.clone();
        let (dev, group) = &mut self.members[at];
        let made = group.commit_by(&*crypto, &dev.device, wish, false).unwrap();
        group.cancel().unwrap();
        made
    }

    /// A commit by the library alone, with what our own never holds.
    fn raw(
        &mut self,
        at: usize,
        list: Option<Extensions<GroupContext>>,
        leaf: LeafNodeParameters,
    ) -> Vec<u8> {
        let (dev, group) = &mut self.members[at];
        let (group, provider) = group.raw();
        let list = list.unwrap_or_else(|| group.extensions().clone());
        let bundle = group
            .commit_builder()
            .force_self_update(true)
            .leaf_node_parameters(leaf)
            .propose_group_context_extensions(list)
            .unwrap()
            .load_psks(&provider.shelf)
            .unwrap()
            .build(&*provider.crypto, &*provider.crypto, &dev.device, |_| true)
            .unwrap()
            .stage_commit(provider)
            .unwrap();
        group.clear_pending_commit(&provider.shelf).unwrap();
        pack(bundle.commit()).unwrap()
    }

    /// Comes in by itself, with a further proposal and another leaf.
    fn join(&self, dev: &Dev, capabilities: Capabilities) -> Vec<u8> {
        let provider = Provider::new(&self.crypto);
        let state = self.state();
        let bytes = |b: &Bytes64| crate::wire::unpack(b, 1 << 20).unwrap();
        let (_, bundle) = MlsGroup::external_commit_builder()
            .with_ratchet_tree(crate::wire::read_tree(&bytes(&state.tree)).unwrap())
            .leaf_node_lifetime_policy(LeafNodeLifetimePolicy::Skip)
            .build_group(
                &provider,
                crate::wire::read_info(&bytes(&state.info)).unwrap(),
                dev.device.credential().unwrap(),
            )
            .unwrap()
            .leaf_node_parameters(
                LeafNodeParameters::builder()
                    .with_capabilities(capabilities)
                    .build(),
            )
            .load_psks(&provider.shelf)
            .unwrap()
            .build(&*provider.crypto, &*provider.crypto, &dev.device, |_| true)
            .unwrap()
            .finalize(&provider)
            .unwrap();
        pack(bundle.commit()).unwrap()
    }
}

fn add(devs: &[&Dev]) -> Wish {
    Wish {
        add: devs.iter().map(|d| d.package.clone()).collect(),
        ..Wish::default()
    }
}

fn keepers(people: &[u8]) -> Option<BTreeSet<String>> {
    Some(people.iter().map(|p| user(*p)).collect())
}

/// Places: 0 and 1 are the keepers Ada (1) and Mo (2), 2 is Eve (3), 3 Eve's
/// second device.
#[test]
#[ignore = "writes the vectors anew"]
fn write_the_vectors() {
    let crypto = Arc::new(RustCrypto::default());
    let mut case = Case::new(&crypto, &[1, 2, 3, 3]);
    let state = case.state();
    let mut cases: Vec<Value> = Vec::new();
    let mut note = |what: &str, refused: Option<Refused>, commit: &[u8]| {
        cases.push(json!({
            "what": what, "refused": refused, "group": "four", "commit": Bytes64::from(commit),
        }));
    };
    let c = &mut case;
    let crypto = &crypto;
    let new = dev(crypto, 4);
    let more = dev(crypto, 3);
    let plain = || LeafNodeParameters::builder().build();
    let ours = crate::device::capabilities;

    note(
        "a keeper lets somebody in",
        None,
        &c.by(0, add(&[&new])).commit,
    );
    note(
        "a member adds a device of somebody who is in",
        None,
        &c.by(2, add(&[&more])).commit,
    );
    note("fresh keys", None, &c.by(3, Wish::default()).commit);
    note(
        "a member takes a device out",
        None,
        &c.by(
            2,
            Wish {
                remove: vec![3],
                ..Wish::default()
            },
        )
        .commit,
    );
    note(
        "a member takes a keeper out, and off the list",
        None,
        &c.by(
            2,
            Wish {
                remove: vec![1],
                keepers: keepers(&[1]),
                ..Wish::default()
            },
        )
        .commit,
    );
    note(
        "a keeper names another",
        None,
        &c.by(
            1,
            Wish {
                keepers: keepers(&[1, 2, 3]),
                ..Wish::default()
            },
        )
        .commit,
    );
    note(
        "a keeper steps down",
        None,
        &c.by(
            1,
            Wish {
                keepers: keepers(&[1]),
                ..Wish::default()
            },
        )
        .commit,
    );
    note(
        "a new device of somebody who is in comes by itself",
        None,
        &c.join(&more, ours()),
    );
    let eve = Dev {
        device: device(3),
        ..dev(crypto, 3)
    };
    note("another one", None, &c.join(&eve, ours()));
    let again = c.join(&c.members[2].0, ours());
    note(
        "a device that lost its state comes back in its own place",
        None,
        &again,
    );

    let no = Some(Refused::NotKeeper);
    note(
        "a member lets somebody in",
        no,
        &c.by(2, add(&[&new])).commit,
    );
    note(
        "a member lets somebody in beside a device of its own",
        no,
        &c.by(2, add(&[&more, &new])).commit,
    );
    let no = Some(Refused::Stranger);
    note(
        "somebody who is not in comes by themselves",
        no,
        &c.join(&new, ours()),
    );
    // (The library makes no joining that puts anybody else out; it looks for
    // the place by the device's key.)
    let taken = Device::read(&mut crate::blob::Reader(&saved(&c.members[3].0.device))).unwrap();
    let key = taken.statement.key.clone();
    let said = proto::device_payload(&server(), &key, "native", NOW);
    let statement = Statement {
        user: user(2),
        sig: hex::encode(identity(2).sign(said.as_bytes()).to_bytes()),
        ..taken.statement.clone()
    };
    let taken = packed(crypto, taken.claiming(statement));
    note(
        "a device of one person in the place it had as another's",
        no,
        &c.join(&taken, ours()),
    );
    let no = Some(Refused::Keepers);
    note(
        "a member makes itself a keeper",
        no,
        &c.by(
            2,
            Wish {
                keepers: keepers(&[1, 2, 3]),
                ..Wish::default()
            },
        )
        .commit,
    );
    note(
        "a member takes a keeper off the list who stays",
        no,
        &c.by(
            2,
            Wish {
                keepers: keepers(&[1]),
                ..Wish::default()
            },
        )
        .commit,
    );
    note(
        "a member takes one keeper out and both off the list",
        no,
        &c.by(
            2,
            Wish {
                remove: vec![1],
                keepers: keepers(&[]),
                ..Wish::default()
            },
        )
        .commit,
    );
    note(
        "a keeper who is not in the group",
        no,
        &c.by(
            0,
            Wish {
                keepers: keepers(&[1, 2, 4]),
                ..Wish::default()
            },
        )
        .commit,
    );
    note(
        "a keeper is taken out and stays on the list",
        no,
        &c.by(
            0,
            Wish {
                remove: vec![1],
                ..Wish::default()
            },
        )
        .commit,
    );
    let no = Some(Refused::Statement);
    let of = |device: Device, statement: Statement| packed(crypto, device.claiming(statement));
    let stolen = device(4);
    let statement = Statement {
        user: user(3),
        ..stolen.statement.clone()
    };
    let stolen = of(stolen, statement);
    note(
        "a keeper adds a device whose identity did not sign for it",
        no,
        &c.by(0, add(&[&stolen])).commit,
    );
    note("it comes by itself", no, &c.join(&stolen, ours()));
    let other = device(3);
    let said = proto::device_payload(&"5f".repeat(32), &other.statement.key, "native", NOW);
    let sig = hex::encode(identity(3).sign(said.as_bytes()).to_bytes());
    let statement = Statement {
        sig,
        ..other.statement.clone()
    };
    note(
        "a statement for another server",
        no,
        &c.join(&of(other, statement), ours()),
    );
    let no = Some(Refused::Content);
    let list = |more: Extension| {
        let mut all = rules::keepers_extension(&keepers(&[1, 2]).unwrap()).unwrap();
        all.add(more).unwrap();
        Some(all)
    };
    let sender = ExternalSender::new(
        c.members[0].0.device.credential().unwrap().signature_key,
        c.members[0].0.device.credential().unwrap().credential,
    );
    let senders = list(Extension::ExternalSenders(vec![sender]));
    note(
        "a keeper lets somebody outside propose",
        no,
        &c.raw(0, senders, plain()),
    );
    let odd = {
        let list = Extension::Unknown(KEEPERS, UnknownExtension(vec![7; 33]));
        let all = rules::keepers_extension(&BTreeSet::new()).unwrap();
        let first = all.iter().next().unwrap().clone();
        let all = Extensions::from_vec(vec![first, list]).unwrap();
        Some(all)
    };
    note(
        "a list of keepers that is none",
        no,
        &c.raw(0, odd, plain()),
    );
    let me = c.members[2].0.device.credential().unwrap();
    let as_mo = Statement {
        user: user(2),
        ..c.members[2].0.device.statement.clone()
    };
    let claim = Device::credential(&device(3).claiming(as_mo))
        .unwrap()
        .credential;
    let leaf = LeafNodeParameters::builder()
        .with_credential_with_key(CredentialWithKey {
            credential: claim,
            signature_key: me.signature_key,
        })
        .build();
    note(
        "a member goes on as somebody else",
        no,
        &c.raw(2, None, leaf),
    );
    let wide = Capabilities::new(
        Some(&[ProtocolVersion::Mls10]),
        Some(&[suite()]),
        Some(&[
            ExtensionType::Unknown(KEEPERS),
            ExtensionType::LastResort,
            ExtensionType::ApplicationId,
        ]),
        None,
        Some(&[CredentialType::Basic]),
    );
    note(
        "a leaf that says more than ours do",
        no,
        &c.join(&more, wide),
    );
    let crowd: Vec<Dev> = (0..9).map(|_| dev(crypto, 3)).collect();
    let crowd: Vec<&Dev> = crowd.iter().collect();
    note(
        "an eleventh device",
        Some(Refused::Bounds),
        &c.by(0, add(&crowd)).commit,
    );

    // A package that is not marked for being used again is no person's word
    // either: the server and the keeper hold it to the same.
    let provider = Provider::new(crypto);
    let once = device(4);
    let bundle = KeyPackage::builder()
        .key_package_lifetime(lifetime(NOW))
        .leaf_node_capabilities(ours())
        .build(suite(), &provider, &once, once.credential().unwrap())
        .unwrap();
    let wish = Wish {
        add: vec![bundle.key_package().clone()],
        ..Wish::default()
    };
    note(
        "a key package for one use",
        Some(Refused::Statement),
        &c.by(0, wish).commit,
    );
    let bad = pack(bundle.key_package()).unwrap();
    assert!(check_package(&**crypto, &server(), &Bytes64::from(&*bad), NOW).is_err());

    let out = json!({
        "about": "Commits to an encrypted channel's group, and whether the rules allow them (docs/design/channel-encryption.md, 9). `refused` is null or the rule: content, statement, not_keeper, stranger, keepers, bounds. Every party has to come to the same. Each commit goes out from the group as `groups` has it. In it are, by place: 0 and 1 the keepers, 2 a third person, 3 that person's second device. Written by mls/src/vectors.rs.",
        "server": server(),
        "channel": "c4".repeat(16),
        "generation": 1,
        "groups": { "four": state },
        "commits": cases,
    });
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors/rules.json");
    std::fs::write(path, serde_json::to_string_pretty(&out).unwrap() + "\n").unwrap();
}

fn saved(device: &Device) -> Vec<u8> {
    let mut out = crate::blob::Writer::new();
    device.save(&mut out);
    out.done().to_vec()
}
