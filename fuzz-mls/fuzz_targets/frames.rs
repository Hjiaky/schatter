//! A server as a sequence of frames: `src/sequence.rs`.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| schatter_fuzz_mls::sequence::play(data, false));
