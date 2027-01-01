//! A group's public state: the info as it comes or signed by a member, and
//! the tree. To a server that is asked for a channel, and to a device.
#![no_main]
use libfuzzer_sys::fuzz_target;
use schatter_fuzz_mls::{CRYPTO, FIXTURE, behind, bytes, place, sign};
use schatter_mls::wire::{Bytes64, State};
use schatter_mls::{Founding, Outside};

fuzz_target!(|data: &[u8]| {
    let Some((how, rest)) = data.split_first() else {
        return;
    };
    let info = match how & 3 {
        0 => rest.to_vec(),
        // Without version and kind, and without the signature.
        1 => {
            let at = usize::from(how >> 2) % FIXTURE.disks.len();
            let sig = sign(at, "GroupInfoTBS", rest);
            [&[0, 1, 0, 4][..], rest, &behind(&sig)].concat()
        }
        _ => bytes(&FIXTURE.state.info),
    };
    let tree = if how & 2 == 0 {
        FIXTURE.state.tree.clone()
    } else {
        Bytes64::from(rest)
    };
    let state = State {
        info: Bytes64::from(&info[..]),
        tree,
    };
    let _ = Founding::hash(&state);
    if let Ok(group) = Outside::new(&CRYPTO, place(), &state) {
        let roster = group.roster().expect("one of ours");
        assert!(roster.devices.len() <= 200 && roster.keepers.iter().all(|k| roster.has(k)));
        assert!(roster.devices.values().all(|d| d.holds(&FIXTURE.server)));
        group.tree().unwrap();
    }
});
