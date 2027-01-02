//! A welcome, and the tree with it, to a device that was let in.
#![no_main]
use libfuzzer_sys::fuzz_target;
use schatter_fuzz_mls::{FIXTURE, disk, machine};
use schatter_mls::wire::{Bytes64, Frame, Head};

fuzz_target!(|data: &[u8]| {
    let Some((how, rest)) = data.split_first() else {
        return;
    };
    let real = FIXTURE.honest.iter().find_map(|f| match f {
        Frame::MlsWelcome {
            generation,
            epoch,
            welcome,
            tree,
            ..
        } => Some((*generation, *epoch, welcome, tree)),
        _ => None,
    });
    let (generation, epoch, welcome, tree) = real.unwrap();
    let (welcome, tree) = match how & 1 {
        0 => (Bytes64::from(rest), tree.clone()),
        _ => (welcome.clone(), Bytes64::from(rest)),
    };
    // One that was never in: it has a device alone.
    let last = FIXTURE.disks.len() - 1;
    let mut disk = disk(last);
    disk.retain(|key, _| key == "device");
    let mut machine = machine(last, disk).unwrap();
    machine.connected(FIXTURE.now);
    let head = Head {
        channel: FIXTURE.channel.clone(),
        generation,
        epoch,
        mark: String::new(),
        welcome: true,
    };
    machine.take(Frame::MlsState(head), FIXTURE.now);
    let frame = Frame::MlsWelcome {
        channel: FIXTURE.channel.clone(),
        generation,
        epoch,
        welcome,
        tree,
    };
    let out = machine.take(frame, FIXTURE.now);
    assert!(out.send.len() <= 3);
    // For the seeds: the real one is taken (`LET_IN=1`).
    if std::env::var_os("LET_IN").is_some() {
        println!("{:?}", machine.status(&FIXTURE.channel));
    }
});
