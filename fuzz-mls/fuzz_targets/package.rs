//! A key package, as anybody can hand one in.
#![no_main]
use libfuzzer_sys::fuzz_target;
use schatter_fuzz_mls::{CRYPTO, FIXTURE};
use schatter_mls::check_package;
use schatter_mls::wire::Bytes64;

fuzz_target!(|data: &[u8]| {
    let package = Bytes64::from(data);
    if let Ok((_, by)) = check_package(&*CRYPTO, &FIXTURE.server, &package, FIXTURE.now) {
        assert!(by.holds(&FIXTURE.server));
    }
    // As the text it comes in, too.
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = check_package(&*CRYPTO, &FIXTURE.server, text, FIXTURE.now);
    }
});
