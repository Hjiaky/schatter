//! What a module says about itself: a custom section named
//! `schatter-app`, at most 1 kB of JSON, read without running anything
//! (`docs/design/apps-proposal.md` §4.3).
//!
//! ```text
//! {"v": 1, "name": "Whiteboard", "seats": [1, 8], "about": "Draw together."}
//! ```
//!
//! The file is anyone's bytes: the sections are walked by hand (an id and
//! a LEB128 length each), nothing past the file's end is read, and every
//! field is held to a form. What does not read is `None`, never an error:
//! an app without words about itself is still an app.

/// The custom section's name.
pub const SECTION: &str = "schatter-app";
/// The section's JSON, at most.
pub const MAX_SECTION: usize = 1024;
pub const MAX_NAME_CHARS: usize = 32;
pub const MAX_ABOUT_CHARS: usize = 128;
pub const MAX_SEATS: u32 = 16;

/// What a module's section says, every field already held to its form:
/// `name` 1 to 32 characters and none a control character, 1 ≤ `min` ≤
/// `max` ≤ 16, `about` at most 128 characters and none a control
/// character.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct About {
    pub name: String,
    pub min: u32,
    pub max: u32,
    pub about: String,
}

/// Sections looked at, at most, before the walk gives up. A module the
/// compiler made has a dozen or so; a file of a million empty sections
/// is not read to its end.
const MAX_SECTIONS: usize = 1024;

/// The first `schatter-app` section of `wasm`, if it has one that reads.
///
/// Only the first section of that name counts: when it does not read, the
/// answer is `None`, and a later one is not looked at (a module cannot
/// offer a second try at its words). A file longer than `ends::MODULE`, one
/// whose header is not WebAssembly 1, a section that runs past the file's
/// end, a custom section whose name runs past its section or is not UTF-8,
/// and more than `MAX_SECTIONS` sections before the one sought are all
/// `None` too. Time is linear in the file's length, and nothing is
/// allocated by what the file claims: the section's JSON is read only
/// once it is known to be in the file and at most `MAX_SECTION` bytes.
pub fn read(wasm: &[u8]) -> Option<About> {
    if wasm.len() > crate::ends::MODULE {
        return None;
    }
    let mut rest = wasm.strip_prefix(b"\0asm\x01\0\0\0")?;
    for _ in 0..MAX_SECTIONS {
        let (&id, after) = rest.split_first()?;
        let (len, after) = leb_u32(after)?;
        let len = usize::try_from(len).ok()?;
        if len > after.len() {
            return None;
        }
        let (body, after) = after.split_at(len);
        rest = after;
        if id != 0 {
            continue;
        }
        let (name_len, body) = leb_u32(body)?;
        let name_len = usize::try_from(name_len).ok()?;
        if name_len > body.len() {
            return None;
        }
        let (name, payload) = body.split_at(name_len);
        // The module is broken: what follows is not read either.
        std::str::from_utf8(name).ok()?;
        if name == SECTION.as_bytes() {
            return about(payload);
        }
    }
    None
}

/// An unsigned LEB128 of at most 32 bits: at most 5 bytes, and the last of
/// 5 holds no more than the 4 bits that are left.
fn leb_u32(bytes: &[u8]) -> Option<(u32, &[u8])> {
    let mut value: u32 = 0;
    for (i, &byte) in bytes.iter().enumerate().take(5) {
        let low = u32::from(byte & 0x7f);
        if i == 4 && byte & 0xf0 != 0 {
            return None;
        }
        // i < 5, so the shift is at most 28.
        value |= low << (7 * i);
        if byte & 0x80 == 0 {
            return Some((value, bytes.get(i + 1..)?));
        }
    }
    None
}

/// The JSON as it is written. Unknown keys are left aside (`serde`'s
/// default; they are still held to serde_json's nesting limit of 128);
/// a key given twice is refused.
#[derive(serde::Deserialize)]
struct Section {
    v: u32,
    name: String,
    seats: (u32, u32),
    #[serde(default)]
    about: Option<String>,
}

fn about(payload: &[u8]) -> Option<About> {
    if payload.len() > MAX_SECTION {
        return None;
    }
    let section: Section = serde_json::from_slice(payload).ok()?;
    if section.v != 1 {
        return None;
    }
    let (min, max) = section.seats;
    if !(1 <= min && min <= max && max <= MAX_SEATS) {
        return None;
    }
    let name = section.name;
    let count = name.chars().count();
    if count == 0 || count > MAX_NAME_CHARS || !plain(&name) {
        return None;
    }
    // A name of nothing but spaces names nothing.
    if name.chars().all(char::is_whitespace) {
        return None;
    }
    let about = section.about.unwrap_or_default();
    if about.chars().count() > MAX_ABOUT_CHARS || !plain(&about) {
        return None;
    }
    Some(About {
        name,
        min,
        max,
        about,
    })
}

/// Text that is shown as it is: no control character, nothing that turns
/// text around (the bidirectional controls), and no line or paragraph
/// separator.
fn plain(text: &str) -> bool {
    text.chars().all(|c| {
        !c.is_control()
            && !matches!(
                c,
                '\u{061c}'
                    | '\u{200e}'
                    | '\u{200f}'
                    | '\u{202a}'..='\u{202e}'
                    | '\u{2066}'..='\u{2069}'
                    | '\u{2028}'
                    | '\u{2029}'
            )
    })
}
