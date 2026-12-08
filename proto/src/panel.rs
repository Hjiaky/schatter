//! What a panel may hold: the part of a bot's message that the client
//! draws in its own design (`meta.ui`, feature `panel`;
//! `docs/design/bots-proposal.md` §12). The server refuses a message whose
//! panel breaks any of these, and a client draws no panel that does, so
//! both take the numbers and the rules for a text and an id from here.
//!
//! ```text
//! "ui": {"v": 1, "blocks": [ block, … ]}
//! {"k": "fields",  "rows": [[label, value], …]}
//! {"k": "status",  "state": "idle"|"busy"|"done"|"failed", "text": text}
//! {"k": "buttons", "items": [{"id": id, "label": label, "tone"?: "danger"}, …]}
//! {"k": "choice",  "id": id, "label": label, "options": [{"id": id, "label": label}, …]}
//! ```

/// The key of `meta` a panel stands under.
pub const KEY: &str = "ui";
/// The only `v` there is.
pub const VERSION: u64 = 1;

/// Blocks of a panel: at least one.
pub const MAX_BLOCKS: usize = 6;
/// Rows of a `fields` block: at least one.
pub const MAX_ROWS: usize = 8;
/// Items of a `buttons` block: at least one.
pub const MAX_BUTTONS: usize = 5;
/// Options of a `choice` block.
pub const MIN_OPTIONS: usize = 2;
pub const MAX_OPTIONS: usize = 12;
/// Blocks of `buttons`, and of `choice`, in one panel.
pub const MAX_BUTTON_BLOCKS: usize = 2;
pub const MAX_CHOICE_BLOCKS: usize = 2;

/// Characters (Unicode scalar values) of a label: of a field, a button, a
/// choice and an option.
pub const MAX_LABEL: usize = 40;
/// Characters of a field's value and of a status's text.
pub const MAX_VALUE: usize = 120;
/// Bytes of an id.
pub const MAX_ID: usize = 32;

/// What a `status` block may say it is.
pub const STATES: [&str; 4] = ["idle", "busy", "done", "failed"];
/// The one tone a button may have; without it, a button has none.
pub const TONE_DANGER: &str = "danger";

/// An id of a button, a choice or an option: 1 to [`MAX_ID`] of `a-z`,
/// `0-9`, `_`, `-`.
pub fn valid_id(id: &str) -> bool {
    (1..=MAX_ID).contains(&id.len())
        && id
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
}

/// A label (`max` [`MAX_LABEL`]) or a value or text (`max` [`MAX_VALUE`]):
/// 1 to `max` characters, no control character, not white space alone, and
/// nothing that turns the text around or breaks its line (direction
/// overrides and isolates, line and paragraph separators). It is shown on
/// one line, under a bot's name, to people who have to trust what it says.
pub fn valid_text(text: &str, max: usize) -> bool {
    let mut count = 0usize;
    let mut seen = false;
    for c in text.chars() {
        count += 1;
        if count > max || c.is_control() || deceptive(c) {
            return false;
        }
        seen |= !c.is_whitespace();
    }
    seen
}

/// Characters that make a line read as something else; the server keeps
/// the same out of topics and file names.
fn deceptive(c: char) -> bool {
    matches!(c,
        '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{2028}' | '\u{2029}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_texts_are_held_to_their_form() {
        assert!(valid_id("ok"));
        assert!(valid_id("a_b-9"));
        assert!(valid_id(&"a".repeat(MAX_ID)));
        for id in ["", "A", "a b", "ä", "a.b", "a/b"] {
            assert!(!valid_id(id), "{id}");
        }
        assert!(!valid_id(&"a".repeat(MAX_ID + 1)));

        assert!(valid_text("Build", MAX_LABEL));
        assert!(valid_text(" a ", MAX_LABEL));
        assert!(valid_text(&"ü".repeat(MAX_LABEL), MAX_LABEL));
        assert!(!valid_text(&"ü".repeat(MAX_LABEL + 1), MAX_LABEL));
        for text in [
            "",
            " ",
            "\u{3000}",
            "a\nb",
            "a\tb",
            "\u{0}",
            "a\u{202E}b",
            "a\u{2028}b",
            "\u{7f}",
        ] {
            assert!(!valid_text(text, MAX_LABEL), "{text:?}");
        }
        // Joiners belong to writing and to emoji.
        assert!(valid_text("👩\u{200D}💻", MAX_LABEL));
    }
}
