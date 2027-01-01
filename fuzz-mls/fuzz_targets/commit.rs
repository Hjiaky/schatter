//! A commit, as it comes and as one of the group would have signed it: to
//! the server, which hands it a member to follow, and to a device. Whatever
//! is taken has to leave a group that holds to the rules.
#![no_main]
use libfuzzer_sys::fuzz_target;
use schatter_fuzz_mls::{CRYPTO, FIXTURE, common, disk, listed, machine, outside, signed_commit};
use schatter_mls::wire::{Bytes64, Frame};

fuzz_target!(|data: &[u8]| {
    let Some((how, rest)) = data.split_first() else {
        return;
    };
    let at = usize::from(how >> 2) % FIXTURE.disks.len();
    let commit = match how & 3 {
        0 => rest.to_vec(),
        1 => signed_commit(at, true, rest),
        _ => signed_commit(at, false, rest),
    };
    let mut group = outside();
    let before = group.roster().unwrap();
    if let Ok(change) = group.take(&CRYPTO, &commit, None) {
        let roster = group.roster().expect("one of ours");
        assert!(roster.devices.len() <= 200 && roster.people().len() <= 100);
        assert!(roster.keepers.iter().all(|k| roster.has(k)));
        // Only a keeper lets anybody in.
        let new = roster.people().into_iter().any(|p| !before.has(p));
        assert!(!new || before.keepers.contains(&change.by.user));
        assert!(before.has(&change.by.user));
        assert!(!change.joined || change.removed.is_empty());
        assert!(roster.devices.values().all(|d| d.holds(&FIXTURE.server)));
    }
    if how & 0x80 != 0 && commit.len() < 64 * 1024 {
        let mut member = machine(0, disk(0)).unwrap();
        member.connected(FIXTURE.now);
        member.take(listed(FIXTURE.epoch, false), FIXTURE.now);
        let frame = Frame::MlsCommit {
            channel: FIXTURE.channel.clone(),
            generation: 1,
            epoch: FIXTURE.epoch,
            commit: Bytes64::from(&commit[..]),
        };
        member.take(frame, FIXTURE.now);
        if let Some((roster, _)) = member.readers(&FIXTURE.channel) {
            assert!(!roster.has(&common::user(schatter_fuzz_mls::PUPPET)));
        }
    }
});
