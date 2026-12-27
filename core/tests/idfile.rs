//! Identity files, held to the vectors the web client is held to as well
//! (`identity-files.json`, `client/scripts/idfile.check.mjs`): each side
//! opens what the other wrote, and writes the same bytes.

#![allow(clippy::unwrap_used, clippy::panic)]

use schatter_core::idfile::{self, Cost, Locked, Problem};
use schatter_core::{Identity, IdentityFile};
use serde_json::Value;

fn vectors() -> Value {
    serde_json::from_str(include_str!("identity-files.json")).unwrap()
}

fn text<'a>(of: &'a Value, key: &str) -> &'a str {
    of[key].as_str().unwrap_or_else(|| panic!("{key} in {of}"))
}

fn bytes<const N: usize>(of: &Value, key: &str) -> [u8; N] {
    hex::decode(text(of, key)).unwrap().try_into().unwrap()
}

fn locked(file: &str) -> Locked {
    match IdentityFile::read(file) {
        Ok(IdentityFile::Locked(locked)) => locked,
        other => panic!("{other:?}: {file}"),
    }
}

#[test]
fn a_file_under_a_password_opens_and_is_written_to_the_same_bytes() {
    for v in vectors()["password"].as_array().unwrap() {
        let what = text(v, "what");
        let secret = text(v, "secret");
        let file = locked(&v["file"].to_string());
        let own = Identity::from_secret_hex(secret, text(v, "name")).unwrap();
        assert_eq!(file.id(), Some(own.id()), "{what}");
        assert_eq!(file.keyring(), None);
        let also = v["also"].as_array().unwrap().iter();
        for password in also.chain([&v["password"]]).map(|p| p.as_str().unwrap()) {
            let opened = file.open(password).unwrap();
            assert_eq!(opened.secret_hex(), secret, "{what}");
            assert_eq!(opened.name, own.name, "{what}");
            let n = |key: &str| v[key].as_u64().unwrap() as u32;
            let cost = Cost {
                m: n("m"),
                t: n("t"),
                p: n("p"),
            };
            let made = own
                .locked_with(password, cost, bytes(v, "salt"), bytes(v, "nonce"))
                .unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&made).unwrap(),
                v["file"],
                "{what}"
            );
        }
    }
}

#[test]
fn a_file_of_a_keyring_opens_with_its_key_and_with_no_password() {
    for v in vectors()["keyring"].as_array().unwrap() {
        let file = locked(&v["file"].to_string());
        let kdf = &v["file"]["kdf"];
        assert_eq!(
            file.keyring(),
            Some((text(kdf, "service"), text(kdf, "entry")))
        );
        let opened = file.open_with(&bytes(v, "key")).unwrap();
        assert_eq!(opened.secret_hex(), text(v, "secret"));
        assert_eq!(opened.name, text(v, "name"));
        assert_eq!(file.open("12345678").unwrap_err(), Problem::Keyring);
        assert_eq!(file.open_with(&[0; 32]).unwrap_err(), Problem::Password);
    }
}

#[test]
fn what_is_no_such_file_is_refused_and_says_why() {
    let vectors = vectors();
    for v in vectors["refused"].as_array().unwrap() {
        let why = IdentityFile::read(text(v, "text")).unwrap_err();
        assert_eq!(why.words(), text(v, "why"), "{}", text(v, "what"));
    }
    for v in vectors["shut"].as_array().unwrap() {
        let why = locked(text(v, "text")).open(text(v, "password"));
        let why = why.unwrap_err().words();
        assert_eq!(why, text(v, "why"), "{}", text(v, "what"));
    }
}

#[test]
fn an_identity_goes_out_under_a_password_and_comes_back() {
    let own = Identity::generate("Olivia").unwrap();
    let password = "a password of mine";
    let file = own.export_locked(password).unwrap();
    assert!(!file.contains(&own.secret_hex()));
    assert!(idfile::looks_like_identity(&file));
    // It does not go in as a file without one.
    assert!(Identity::import(&file).is_err());
    let read = locked(&file);
    assert!(!format!("{read:?}").contains(&own.secret_hex()));
    assert_eq!(read.open(password).unwrap().id(), own.id());
    assert_eq!(read.open("another one").unwrap_err(), Problem::Password);
    assert_eq!(read.open("").unwrap_err(), Problem::Password);
    // Each file has a salt and a nonce of its own.
    let again: Value = serde_json::from_str(&own.export_locked(password).unwrap()).unwrap();
    let first: Value = serde_json::from_str(&file).unwrap();
    assert_ne!(again["nonce"], first["nonce"]);
    assert_ne!(again["kdf"]["salt"], first["kdf"]["salt"]);
}

#[test]
fn a_password_is_neither_too_short_nor_cut() {
    let own = Identity::generate("").unwrap();
    for (password, why) in [
        ("", Problem::TooShort),
        ("1234567", Problem::TooShort),
        // Seven characters, whatever they take in bytes.
        ("ü\u{1f511}üüüüü", Problem::TooShort),
        (&"x".repeat(257), Problem::TooLong),
        // One character that becomes eighteen.
        (&"\u{fdfa}".repeat(15), Problem::TooLong),
        (&"x".repeat(10_000_000), Problem::TooLong),
    ] {
        assert_eq!(idfile::password_ok(password), Err(why));
        assert_eq!(own.export_locked(password).unwrap_err(), why);
    }
    assert_eq!(idfile::password_ok("12345678"), Ok(()));
    assert_eq!(idfile::password_ok(&"x".repeat(256)), Ok(()));
}

/// However many are opened at once, one is worked out at a time: together
/// they take the memory of one.
#[cfg(target_os = "linux")]
#[test]
fn many_files_opened_at_once_take_the_memory_of_one() {
    let most = || {
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let line = status.lines().find(|l| l.starts_with("VmHWM:")).unwrap();
        let kb = line.split_whitespace().nth(1).unwrap();
        kb.parse::<u64>().unwrap() / 1024
    };
    let before = most();
    let own = Identity::generate("Olivia").unwrap();
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| own.export_locked("a password of mine").unwrap());
        }
    });
    let more = most().saturating_sub(before);
    assert!(more < 200, "{more} MiB for eight of 64");
}
