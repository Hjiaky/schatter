#![no_main]
use libfuzzer_sys::fuzz_target;
use schatter_fuzz_native::{leveldb, scratch, unpack};

fuzz_target!(|data: &[u8]| {
    let dir = scratch("leveldb");
    unpack(data, &dir);
    let limits = leveldb::Limits::default();
    if let Ok(read) = leveldb::read(&dir, b"", limits) {
        assert!(read.len() <= limits.keys);
        assert!(read.values().all(|v| v.len() <= limits.value));
    }
    let _ = leveldb::snappy(data, 1 << 20);
});
