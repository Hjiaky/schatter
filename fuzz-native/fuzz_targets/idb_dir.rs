#![no_main]
use libfuzzer_sys::fuzz_target;
use schatter_fuzz_native::{idb, scratch, unpack};

fuzz_target!(|data: &[u8]| {
    let root = scratch("idb");
    let db = root.join("IndexedDB/app_schatter_0.indexeddb.leveldb");
    unpack(data, &db);
    if let Ok(found) = idb::read(&root) {
        assert!(found.sounds.len() <= 1024);
    }
});
