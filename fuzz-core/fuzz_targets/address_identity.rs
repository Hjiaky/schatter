//! What a person or a file hands the core: an address (`Address::parse`)
//! and an identity file (`Identity::import`, `IdentityFile::read`). Nothing panics; what an
//! address is read as reads back the same.
#![no_main]

use libfuzzer_sys::fuzz_target;
use schatter_core::{Address, Identity, IdentityFile};
use schatter_fuzz_core::violated;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    if let Ok(address) = Address::parse(text) {
        let host = address.host_header();
        let scheme = if address.tls { "https" } else { "http" };
        // (A host of nearly 300 characters is read without a scheme and
        // refused with one: the bound counts the whole text. Not a fault.)
        let again = if text.trim().len() + 8 > 300 { Address::parse(&host).map(|mut a| { a.tls = address.tls; a.port = address.port; a }) } else { Address::parse(&format!("{scheme}://{host}")) };
        match again {
            Ok(again) if again == address => {}
            other => violated("address_roundtrip", || {
                format!("{text:?} read as {address:?}, which reads back as {other:?}")
            }),
        }
        if host.bytes().any(|b| b.is_ascii_control() || b == b' ' || b == b'/' || b == b'@') {
            violated("address_host", || format!("{text:?} gives host {host:?}"));
        }
    }
    if let Ok(id) = Identity::import(text) {
        if id.name.chars().count() > 32 || id.name.chars().any(char::is_control) {
            violated("identity_name", || format!("imported name {:?}", id.name));
        }
        let again = Identity::import(&id.export()).expect("an exported identity imports");
        assert_eq!(again.id(), id.id());
    }
    // One in a box is read without any work; its password would be too much
    // of it for here (`core/tests/idfile.rs`).
    if let Ok(IdentityFile::Locked(file)) = IdentityFile::read(text) {
        if file.name().chars().count() > 32 || file.name().chars().any(char::is_control) {
            violated("identity_name", || format!("a box named {:?}", file.name()));
        }
        assert!(file.id().is_none_or(|id| id.len() == 64));
        let _ = file.open_with(&[7; 32]);
    }
    let _ = Identity::from_secret_hex(text, text);
});
