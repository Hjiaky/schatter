//! `manifest::read`: what a module says about itself, read from a file that
//! is anyone's bytes (`docs/design/apps-proposal.md` §4.3). Modules are
//! built here by hand, byte by byte.

use std::time::{Duration, Instant};

use schatter_game::manifest::{self, About, MAX_SECTION};
use schatter_game::{POOL, SCHROTTDRIFT, ends};

const HEADER: &[u8] = b"\0asm\x01\0\0\0";
const GOOD: &str = r#"{"v": 1, "name": "Whiteboard", "seats": [1, 8], "about": "Draw together."}"#;

fn leb(mut n: u32) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let byte = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(byte);
            return out;
        }
        out.push(byte | 0x80);
    }
}

/// A section: its id, its length, its bytes.
fn section(id: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![id];
    out.extend(leb(body.len() as u32));
    out.extend_from_slice(body);
    out
}

/// A custom section: a name, then whatever it holds.
fn custom(name: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut body = leb(name.len() as u32);
    body.extend_from_slice(name);
    body.extend_from_slice(payload);
    section(0, &body)
}

fn app(json: &str) -> Vec<u8> {
    custom(b"schatter-app", json.as_bytes())
}

fn module(sections: &[Vec<u8>]) -> Vec<u8> {
    let mut out = HEADER.to_vec();
    for s in sections {
        out.extend_from_slice(s);
    }
    out
}

fn with(json: &str) -> Option<About> {
    manifest::read(&module(&[app(json)]))
}

fn whiteboard() -> About {
    About {
        name: "Whiteboard".into(),
        min: 1,
        max: 8,
        about: "Draw together.".into(),
    }
}

/// A real module, compiled from text, with sections of its own.
fn real() -> Vec<u8> {
    wat::parse_str(
        r#"(module
            (memory (export "memory") 1)
            (func (export "frame") (param i32) (result i32) i32.const 0))"#,
    )
    .unwrap()
}

#[test]
fn a_good_section_reads() {
    assert_eq!(with(GOOD), Some(whiteboard()));
    // `about` may be left out, or be null.
    let none = About {
        about: String::new(),
        ..whiteboard()
    };
    assert_eq!(
        with(r#"{"v":1,"name":"Whiteboard","seats":[1,8]}"#),
        Some(none.clone())
    );
    assert_eq!(
        with(r#"{"v":1,"name":"Whiteboard","seats":[1,8],"about":null}"#),
        Some(none)
    );
    // Keys it does not know are left aside, in any order.
    assert_eq!(
        with(
            r#"{"about":"Draw together.","later":{"x":[1,2]},"seats":[1,8],"name":"Whiteboard","v":1}"#
        ),
        Some(whiteboard())
    );
    // Words outside ASCII are characters, not bytes.
    let name = "é".repeat(32);
    let about = "ü".repeat(128);
    let json = format!(r#"{{"v":1,"name":"{name}","seats":[16,16],"about":"{about}"}}"#);
    assert_eq!(
        with(&json),
        Some(About {
            name,
            min: 16,
            max: 16,
            about
        })
    );
    // Escapes are what they stand for.
    assert_eq!(
        with(r#"{"v":1,"name":"\u0057hite\u0062oard","seats":[1,8],"about":"Draw together."}"#),
        Some(whiteboard())
    );
}

#[test]
fn the_games_that_came_with_the_program_say_nothing() {
    // Neither committed module has the section. That is what keeps them
    // listed from `GAMES` (their name and players are in that line), and
    // their bytes and hash the same as the web client's.
    assert_eq!(manifest::read(POOL), None);
    assert_eq!(manifest::read(SCHROTTDRIFT), None);
    // With the section added after their own, each would say it.
    for game in [POOL, SCHROTTDRIFT] {
        let mut with_words = game.to_vec();
        with_words.extend(app(GOOD));
        assert_eq!(manifest::read(&with_words), Some(whiteboard()));
    }
}

#[test]
fn the_section_is_found_among_others() {
    let mut wasm = real();
    assert_eq!(manifest::read(&wasm), None);
    wasm.extend(custom(b"name", b"\0\x01x"));
    wasm.extend(custom(b"producers", b""));
    wasm.extend(custom(b"schatter-ap", GOOD.as_bytes()));
    wasm.extend(custom(b"schatter-app2", GOOD.as_bytes()));
    wasm.extend(app(GOOD));
    assert_eq!(manifest::read(&wasm), Some(whiteboard()));
    // Before the module's own sections, too.
    let mut first = HEADER.to_vec();
    first.extend(app(GOOD));
    first.extend_from_slice(&real()[8..]);
    assert_eq!(manifest::read(&first), Some(whiteboard()));
}

#[test]
fn only_the_first_section_of_that_name_counts() {
    let good = app(GOOD);
    let other = app(r#"{"v":1,"name":"Other","seats":[2,2]}"#);
    assert_eq!(
        manifest::read(&module(&[good.clone(), other])),
        Some(whiteboard())
    );
    // A first one that does not read is the answer: a second is not
    // looked at.
    for bad in [
        app(r#"{"v":2,"name":"Whiteboard","seats":[1,8]}"#),
        app(""),
        app("not json"),
    ] {
        assert_eq!(manifest::read(&module(&[bad, good.clone()])), None);
    }
}

#[test]
fn a_file_that_is_not_webassembly_1_says_nothing() {
    let section = app(GOOD);
    assert_eq!(manifest::read(b""), None);
    assert_eq!(manifest::read(&HEADER[..7]), None);
    assert_eq!(manifest::read(HEADER), None);
    for header in [
        b"\0asm\x02\0\0\0".as_slice(),
        b"\0asm\x0d\0\x01\0", // a component
        b"\0ASM\x01\0\0\0",
        b"asm\0\x01\0\0\0",
    ] {
        let mut wasm = header.to_vec();
        wasm.extend_from_slice(&section);
        assert_eq!(manifest::read(&wasm), None);
    }
}

#[test]
fn lengths_that_lie_are_refused() {
    let good = app(GOOD);
    // A LEB128 of six bytes, even of a small number.
    let mut wasm = HEADER.to_vec();
    wasm.extend([0x01, 0x80, 0x80, 0x80, 0x80, 0x80, 0x00]);
    wasm.extend_from_slice(&good);
    assert_eq!(manifest::read(&wasm), None);
    // Five bytes whose last has bits past 32.
    let mut wasm = HEADER.to_vec();
    wasm.extend([0x01, 0x80, 0x80, 0x80, 0x80, 0x10]);
    wasm.extend_from_slice(&good);
    assert_eq!(manifest::read(&wasm), None);
    // Five bytes that are a length of 0 are a length of 0.
    let mut wasm = HEADER.to_vec();
    wasm.extend([0x01, 0x80, 0x80, 0x80, 0x80, 0x00]);
    wasm.extend_from_slice(&good);
    assert_eq!(manifest::read(&wasm), Some(whiteboard()));
    // A LEB128 that the file ends in.
    let mut wasm = HEADER.to_vec();
    wasm.extend([0x01, 0x80, 0x80]);
    assert_eq!(manifest::read(&wasm), None);
    // A section of 4 GB, and one a byte longer than what is left.
    let mut wasm = HEADER.to_vec();
    wasm.extend([0x00, 0xff, 0xff, 0xff, 0xff, 0x0f]);
    wasm.extend_from_slice(&good);
    assert_eq!(manifest::read(&wasm), None);
    let mut wasm = HEADER.to_vec();
    wasm.push(0);
    wasm.extend(leb((good.len() - 1) as u32));
    wasm.extend_from_slice(&good[..good.len() - 2]);
    assert_eq!(manifest::read(&wasm), None);
    // A name longer than its section.
    let mut body = leb(200);
    body.extend_from_slice(b"schatter-app");
    let mut wasm = module(&[section(0, &body)]);
    wasm.extend_from_slice(&[b' '; 300]);
    assert_eq!(manifest::read(&wasm), None);
    // A name whose length is a LEB128 too long.
    let wasm = module(&[section(0, &[0x80, 0x80, 0x80, 0x80, 0x80, 0x00])]);
    assert_eq!(manifest::read(&wasm), None);
    // A section whose JSON is cut short by the file's end: the section's
    // length says more than there is.
    let mut wasm = module(std::slice::from_ref(&good));
    wasm.truncate(wasm.len() - 1);
    assert_eq!(manifest::read(&wasm), None);
}

#[test]
fn a_custom_section_named_with_invalid_utf8_ends_the_walk() {
    for name in [b"\xff\xfe".as_slice(), b"schatter-\xc3", b"\xed\xa0\x80"] {
        let wasm = module(&[custom(name, b"x"), app(GOOD)]);
        assert_eq!(manifest::read(&wasm), None);
    }
}

#[test]
fn the_json_is_at_most_1_kb() {
    let fill = |n: usize| {
        let json = format!("{GOOD}{}", " ".repeat(n - GOOD.len()));
        assert_eq!(json.len(), n);
        json
    };
    assert_eq!(with(&fill(MAX_SECTION)), Some(whiteboard()));
    assert_eq!(with(&fill(MAX_SECTION + 1)), None);
    // A section far larger than its JSON may be, and still in the file.
    let mut big = vec![b' '; 1 << 20];
    big[..GOOD.len()].copy_from_slice(GOOD.as_bytes());
    assert_eq!(
        manifest::read(&module(&[custom(b"schatter-app", &big)])),
        None
    );
}

#[test]
fn json_that_does_not_read_is_none() {
    for json in [
        "",
        " ",
        "null",
        "[]",
        "1",
        r#""Whiteboard""#,
        "{",
        r#"{"v":1,"name":"Whiteboard","seats":[1,8]"#,
        r#"{"v":1,"name":"Whiteboard","seats":[1,8]} x"#,
        r#"{"v":1,"name":"Whiteboard","seats":[1,8]}{}"#,
        r#"{"v":1,"name":"Whiteboard","seats":[1,8],}"#,
        r#"{'v':1,'name':'Whiteboard','seats':[1,8]}"#,
        r#"{"v":1,"name":"Whiteboard","seats":[1,8],"about":"\ud800"}"#,
        r#"{"v":1,"name":"Whiteboard","seats":[1,8],"about":"\x"}"#,
    ] {
        assert_eq!(with(json), None, "{json}");
    }
    // Bytes that are not UTF-8 inside a string.
    let mut payload = br#"{"v":1,"name":"White"#.to_vec();
    payload.extend([0xff, 0xfe]);
    payload.extend(br#"","seats":[1,8]}"#);
    assert_eq!(
        manifest::read(&module(&[custom(b"schatter-app", &payload)])),
        None
    );
}

#[test]
fn every_field_is_held_to_its_form() {
    let bad = [
        // v
        r#"{"name":"W","seats":[1,8]}"#,
        r#"{"v":0,"name":"W","seats":[1,8]}"#,
        r#"{"v":2,"name":"W","seats":[1,8]}"#,
        r#"{"v":1.0,"name":"W","seats":[1,8]}"#,
        r#"{"v":"1","name":"W","seats":[1,8]}"#,
        r#"{"v":-1,"name":"W","seats":[1,8]}"#,
        r#"{"v":4294967297,"name":"W","seats":[1,8]}"#,
        r#"{"v":null,"name":"W","seats":[1,8]}"#,
        // name
        r#"{"v":1,"seats":[1,8]}"#,
        r#"{"v":1,"name":"","seats":[1,8]}"#,
        r#"{"v":1,"name":"   ","seats":[1,8]}"#,
        r#"{"v":1,"name":null,"seats":[1,8]}"#,
        r#"{"v":1,"name":7,"seats":[1,8]}"#,
        r#"{"v":1,"name":["W"],"seats":[1,8]}"#,
        r#"{"v":1,"name":"Wh\u0007ite","seats":[1,8]}"#,
        r#"{"v":1,"name":"Wh\nite","seats":[1,8]}"#,
        r#"{"v":1,"name":"Wh\u0000ite","seats":[1,8]}"#,
        r#"{"v":1,"name":"Wh\u007fite","seats":[1,8]}"#,
        r#"{"v":1,"name":"Wh\u0085ite","seats":[1,8]}"#,
        r#"{"v":1,"name":"\u202eetihW","seats":[1,8]}"#,
        r#"{"v":1,"name":"Wh\u2066ite","seats":[1,8]}"#,
        r#"{"v":1,"name":"Wh\u200fite","seats":[1,8]}"#,
        r#"{"v":1,"name":"Wh\u061cite","seats":[1,8]}"#,
        r#"{"v":1,"name":"Wh\u2028ite","seats":[1,8]}"#,
        // seats
        r#"{"v":1,"name":"W"}"#,
        r#"{"v":1,"name":"W","seats":[0,8]}"#,
        r#"{"v":1,"name":"W","seats":[0,0]}"#,
        r#"{"v":1,"name":"W","seats":[3,2]}"#,
        r#"{"v":1,"name":"W","seats":[1,17]}"#,
        r#"{"v":1,"name":"W","seats":[17,17]}"#,
        r#"{"v":1,"name":"W","seats":[-1,8]}"#,
        r#"{"v":1,"name":"W","seats":[1,4294967296]}"#,
        r#"{"v":1,"name":"W","seats":[1,1e400]}"#,
        r#"{"v":1,"name":"W","seats":[1.0,8]}"#,
        r#"{"v":1,"name":"W","seats":[1]}"#,
        r#"{"v":1,"name":"W","seats":[1,8,9]}"#,
        r#"{"v":1,"name":"W","seats":[]}"#,
        r#"{"v":1,"name":"W","seats":{"0":1,"1":8}}"#,
        r#"{"v":1,"name":"W","seats":8}"#,
        r#"{"v":1,"name":"W","seats":null}"#,
        // about
        r#"{"v":1,"name":"W","seats":[1,8],"about":7}"#,
        r#"{"v":1,"name":"W","seats":[1,8],"about":"a\tb"}"#,
        r#"{"v":1,"name":"W","seats":[1,8],"about":"a\u202eb"}"#,
        r#"{"v":1,"name":"W","seats":[1,8],"about":"a\u2069b"}"#,
        r#"{"v":1,"name":"W","seats":[1,8],"about":"a\u200eb"}"#,
        r#"{"v":1,"name":"W","seats":[1,8],"about":"a\u2029b"}"#,
        // the whole
        r#"{"v":1,"name":"W","seats":[1,8],"name":"X"}"#,
        r#"{"v":1,"v":1,"name":"W","seats":[1,8]}"#,
        r#"{"v":1,"name":"W","seats":[1,8],"seats":[1,8]}"#,
        r#"{"v":1,"name":"W","seats":[1,8],"about":"a","about":"a"}"#,
    ];
    for json in bad {
        assert_eq!(with(json), None, "{json}");
    }
    let long = |key: &str, n: usize| {
        let text = "x".repeat(n);
        match key {
            "name" => format!(r#"{{"v":1,"name":"{text}","seats":[1,8]}}"#),
            _ => format!(r#"{{"v":1,"name":"W","seats":[1,8],"about":"{text}"}}"#),
        }
    };
    assert!(with(&long("name", 32)).is_some());
    assert_eq!(with(&long("name", 33)), None);
    assert!(with(&long("about", 128)).is_some());
    assert_eq!(with(&long("about", 129)), None);
    // The edges that are inside.
    assert!(with(r#"{"v":1,"name":"W","seats":[1,1]}"#).is_some());
    assert!(with(r#"{"v":1,"name":"W","seats":[1,16]}"#).is_some());
    assert!(with(r#"{"v":1,"name":"W","seats":[1,8],"about":""}"#).is_some());
    assert!(with(r#"{"v":1,"name":" W ","seats":[1,8]}"#).is_some());
}

#[test]
fn json_nested_deep_does_not_overflow() {
    // In a key it does not know, as deep as 1 kB allows: serde_json skips
    // a value it is not asked for without recursion, and 1 kB is the end
    // of it, so this reads.
    let depth = (MAX_SECTION - GOOD.len() - 10) / 2;
    let json = format!(
        r#"{{"x":{}{},{}"#,
        "[".repeat(depth),
        "]".repeat(depth),
        &GOOD[1..]
    );
    assert!(json.len() <= MAX_SECTION);
    assert_eq!(with(&json), Some(whiteboard()));
    // Not as deep, as well.
    let json = format!(
        r#"{{"x":{}{},{}"#,
        "[".repeat(50),
        "]".repeat(50),
        &GOOD[1..]
    );
    assert_eq!(with(&json), Some(whiteboard()));
    // Deep, closed and unclosed, in place of a field: past serde_json's
    // limit of 128, or not the form asked for.
    let json = format!(
        r#"{{"v":1,"name":"W","seats":{}{}}}"#,
        "[".repeat(400),
        "]".repeat(400)
    );
    assert_eq!(with(&json), None);
    let json = format!(r#"{{"v":1,"name":"W","seats":{}"#, "[".repeat(900));
    assert_eq!(with(&json), None);
    let json = "{\"a\":".repeat(200);
    assert_eq!(with(&json), None);
}

#[test]
fn a_file_too_large_is_not_read() {
    // The section is good and first, but the file is past what a module
    // may be: it is not looked at, as it would not be compiled.
    let mut wasm = module(&[app(GOOD)]);
    let mut filler = vec![0u8; ends::MODULE];
    filler[0] = 1;
    wasm.extend(section(1, &[]));
    wasm.extend_from_slice(&filler);
    assert!(wasm.len() > ends::MODULE);
    assert_eq!(manifest::read(&wasm), None);
}

#[test]
fn many_small_sections_end_the_walk_quickly() {
    let room = ends::MODULE - HEADER.len() - app(GOOD).len();
    // Empty sections (an id and a length of 0), and empty custom sections
    // (a name of length 0), before the one sought, filling the file: the
    // walk ends before it.
    for empty in [&[1u8, 0][..], &[0, 1, 0]] {
        let mut wasm = HEADER.to_vec();
        for _ in 0..room / empty.len() {
            wasm.extend_from_slice(empty);
        }
        wasm.extend(app(GOOD));
        assert!(wasm.len() <= ends::MODULE);
        let start = Instant::now();
        assert_eq!(manifest::read(&wasm), None);
        assert!(start.elapsed() < Duration::from_secs(1));
    }
    // A few hundred are no trouble.
    let mut wasm = HEADER.to_vec();
    for _ in 0..100 {
        wasm.extend_from_slice(&[1, 0, 0, 1, 0]);
    }
    wasm.extend(app(GOOD));
    assert_eq!(manifest::read(&wasm), Some(whiteboard()));
}

#[test]
fn damaged_modules_do_not_panic() {
    // Truncated at every length, and every bit of the first 200 bytes
    // flipped, and every one of those bytes set to each of a few values:
    // what comes back is not asked, only that something does.
    let mut wasm = real();
    wasm.extend(custom(b"name", b"\0\x01x"));
    wasm.extend(app(GOOD));
    assert_eq!(manifest::read(&wasm), Some(whiteboard()));
    for len in 0..wasm.len() {
        let _ = manifest::read(&wasm[..len]);
    }
    for i in 0..wasm.len().min(200) {
        let mut damaged = wasm.clone();
        for bit in 0..8 {
            damaged[i] = wasm[i] ^ (1 << bit);
            let _ = manifest::read(&damaged);
        }
        for value in [0x00, 0x7f, 0x80, 0xff] {
            damaged[i] = value;
            let _ = manifest::read(&damaged);
        }
    }
}
