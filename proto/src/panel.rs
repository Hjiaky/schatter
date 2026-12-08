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
//! {"k": "progress", "at": n, "of": n, "since"?: ts}      feature `progress`, §14.1
//! ```
//!
//! A panel may also be kept at the top of a channel (feature `kept`, §14.2):
//! at most [`MAX_KEPT`] there, one per bot.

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

/// The longest a `progress` block may run, in seconds (`of`): a day. Its
/// `at` is from 0 to `of`, its `of` from 1 to this.
pub const MAX_PROGRESS: u64 = 86_400;
/// Blocks of `progress` in one panel.
pub const MAX_PROGRESS_BLOCKS: usize = 1;
/// Panels kept at the top of one channel, one per bot (feature `kept`).
pub const MAX_KEPT: usize = 3;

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

/// Whether `at` of `of` is a progress as §14.1 has it: `of` from 1 to
/// [`MAX_PROGRESS`], `at` from 0 to `of`, and `since`, if given, a time as
/// the server writes one (unix ms, 0 to [`crate::MAX_TIME_MS`]).
pub fn valid_progress(at: u64, of: u64, since: Option<i64>) -> bool {
    (1..=MAX_PROGRESS).contains(&of)
        && at <= of
        && since.is_none_or(|since| (0..=crate::MAX_TIME_MS).contains(&since))
}

/// Where a progress stands at `now` (unix ms), in whole seconds: `at`
/// without `since`; with it, `at` and the whole seconds since `since`,
/// never less than `at` (a `since` still to come holds it there) and never
/// more than `of`. Saturating: no input overflows or runs it backwards.
pub fn progress_at(at: u64, of: u64, since: Option<i64>, now: i64) -> u64 {
    let at = at.min(of);
    let Some(since) = since else {
        return at;
    };
    let gone = u64::try_from(now.saturating_sub(since) / 1000).unwrap_or(0);
    at.saturating_add(gone).min(of)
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

    #[test]
    fn progress_is_bounded_and_counts_on_without_running_back() {
        assert!(valid_progress(0, 1, None));
        assert!(valid_progress(MAX_PROGRESS, MAX_PROGRESS, Some(0)));
        assert!(valid_progress(5, 10, Some(crate::MAX_TIME_MS)));
        assert!(!valid_progress(0, 0, None));
        assert!(!valid_progress(11, 10, None));
        assert!(!valid_progress(0, MAX_PROGRESS + 1, None));
        assert!(!valid_progress(0, 10, Some(-1)));
        assert!(!valid_progress(0, 10, Some(crate::MAX_TIME_MS + 1)));

        assert_eq!(progress_at(7, 10, None, 1_000_000), 7);
        assert_eq!(progress_at(7, 10, Some(1_000_000), 1_000_000), 7);
        assert_eq!(progress_at(7, 10, Some(1_000_000), 1_002_999), 9);
        assert_eq!(progress_at(7, 10, Some(1_000_000), 9_000_000), 10);
        // A `since` still to come holds the bar where it is.
        assert_eq!(progress_at(7, 10, Some(9_000_000), 1_000_000), 7);
        // Nothing overflows, whatever the numbers.
        assert_eq!(progress_at(u64::MAX, 10, Some(i64::MIN), i64::MAX), 10);
        assert_eq!(progress_at(0, u64::MAX, Some(i64::MAX), i64::MIN), 0);
        assert_eq!(
            progress_at(0, u64::MAX, Some(i64::MIN), i64::MAX),
            (i64::MAX / 1000).unsigned_abs()
        );
    }
}
