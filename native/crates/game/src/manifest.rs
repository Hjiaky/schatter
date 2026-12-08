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

/// The first `schatter-app` section of `wasm`, if it has one that reads.
pub fn read(wasm: &[u8]) -> Option<About> {
    // Not built yet.
    let _ = wasm;
    None
}
