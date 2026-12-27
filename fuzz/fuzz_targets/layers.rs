//! `layers.rs`: what is read out of the packets of a video that comes in
//! several sizes, and the counts that are written into them. The first byte
//! picks the codec, the second when the size changes; the rest is packets,
//! each behind its length.
#![no_main]

use libfuzzer_sys::fuzz_target;
use schatter_server::layers::{Vp8Counts, begins_whole_picture};
use str0m::format::Codec;

fuzz_target!(|data: &[u8]| {
    let [codec, moves, packets @ ..] = data else {
        return;
    };
    let mut rest = packets;
    let codec = if codec & 1 == 0 {
        Codec::Vp8
    } else {
        Codec::H264
    };
    let mut counts = Vp8Counts::default();
    let mut n = 0u32;
    while let [len, tail @ ..] = rest {
        let (packet, more) = tail.split_at(tail.len().min(usize::from(*len)));
        rest = more;
        let _ = begins_whole_picture(codec, packet);
        if moves >> (n % 8) & 1 == 1 {
            counts.move_on();
        }
        n += 1;
        if let Some(sent) = counts.rewrite(packet) {
            // As long as it was or one byte longer (a short count that
            // grows), and beginning a picture where it did.
            assert!((packet.len()..=packet.len() + 1).contains(&sent.len()));
            assert_eq!(
                begins_whole_picture(Codec::Vp8, &sent),
                begins_whole_picture(Codec::Vp8, packet)
            );
        }
    }
});
