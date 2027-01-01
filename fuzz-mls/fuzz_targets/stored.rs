//! What a disk gives back: of a device, a group, its keys. What reads is
//! used, as on any other day.
#![no_main]
use libfuzzer_sys::fuzz_target;
use schatter_fuzz_mls::{FIXTURE, common, disk, listed, machine};
use schatter_mls::message::What;
use zeroize::Zeroizing;

fuzz_target!(|data: &[u8]| {
    let Some((how, rest)) = data.split_first() else {
        return;
    };
    let c = &FIXTURE.channel;
    let key = [
        "device".to_owned(),
        format!("group/{c}"),
        format!("keys/{c}"),
    ][usize::from(how & 3) % 3]
        .clone();
    let mut disk = disk(0);
    disk.insert(key, Zeroizing::new(rest.to_vec()));
    let Some(mut machine) = machine(0, disk) else {
        return;
    };
    let now = FIXTURE.now;
    machine.connected(now);
    machine.take(listed(FIXTURE.epoch, false), now);
    for frame in FIXTURE.honest.iter().take(4) {
        machine.take(frame.clone(), now);
    }
    let _ = machine.readers(c);
    let _ = machine.restart_with(c, &[]);
    let (_, _) = machine.seal(c, What::Message, "message0000000000000", None, "x", now);
    machine.tick(now + 31 * common::DAY);
});
