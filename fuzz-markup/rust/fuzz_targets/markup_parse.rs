#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // A server sends text as UTF-8 JSON strings; what is not UTF-8 never
    // reaches the parser, so it is read lossily rather than skipped.
    let s = String::from_utf8_lossy(data);
    markup_fuzz::check(&s);
});
