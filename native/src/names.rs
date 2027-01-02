//! What a name may be, the web client's rule (`nameProblem`, `cleanName` and
//! `nameError` in `client/src/lib`), which is the server's `clean_name`
//! (`ws.rs`): a name is told what is wrong with it while it can still be
//! changed, in the person's language, and is not sent.

use crate::ui::i18n::{t, tp};

/// What the server trims from the ends of a name: Unicode's white space.
fn is_space(c: char) -> bool {
    matches!(c,
        '\u{09}'..='\u{0d}' | ' ' | '\u{85}' | '\u{a0}' | '\u{1680}'
        | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}'
        | '\u{205f}' | '\u{3000}')
}

/// What the server refuses in a name: control characters, and what changes
/// how a name reads without being seen (the joiner inside many emoji is no
/// part of it).
fn is_unseen(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{00AD}' | '\u{061C}' | '\u{180E}' | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}'
            | '\u{2028}' | '\u{2029}'
            | '\u{115F}' | '\u{1160}' | '\u{2800}' | '\u{3164}' | '\u{FFA0}'
            | '\u{E0000}'..='\u{E0FFF}' | '\u{FFF9}'..='\u{FFFB}')
}

/// The longest a name's field takes: an end to what is typed, whatever a
/// server says it allows.
pub const HARD: usize = 256;

/// How long a name may be on a server that said `told` (0 where it said
/// nothing): that, or what servers allowed before they said (`limitOf`).
pub fn limit(told: usize, fallback: usize) -> usize {
    if told == 0 { fallback } else { told.min(HARD) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    Empty,
    Long,
    Invisible,
}

/// A name as it is sent: line breaks and other control characters become
/// spaces, a run of spaces one, none at the ends.
pub fn clean(raw: &str) -> String {
    let spaced: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A name as a contact keeps it and is compared by: as a server would take
/// it, or none; of a longer one its beginning (`contactName`).
pub fn of_contact(name: &str) -> String {
    const MAX: usize = 32;
    let cut: String = name.chars().take(MAX).collect();
    match problem(&cut, MAX) {
        None => cut.trim_matches(is_space).to_owned(),
        Some(_) => String::new(),
    }
}

/// The name to save `user` with as a contact: none where the server has
/// none and the start of their key stands in for it.
pub fn to_save(user: &str, name: &str) -> String {
    if user.get(..8) == Some(name.trim_end_matches('…')) {
        return String::new();
    }
    of_contact(name)
}

/// Why a server that allows `max` characters refuses this name, or `None`
/// where it takes it.
pub fn problem(name: &str, max: usize) -> Option<Problem> {
    let name = name.trim_matches(is_space);
    if name.is_empty() {
        return Some(Problem::Empty);
    }
    if name.chars().count() > max {
        return Some(Problem::Long);
    }
    name.chars().any(is_unseen).then_some(Problem::Invisible)
}

/// What to tell someone whose name a server that allows `max` characters
/// would refuse (`name` is as typed), or `None` where it takes it.
pub fn error(typed: &str, max: usize) -> Option<String> {
    Some(match problem(&clean(typed), max)? {
        Problem::Empty => t("core.name.empty"),
        Problem::Long => tp("core.name.long", &[("max", &max.to_string())]),
        Problem::Invisible => t("core.name.invisible"),
    })
}

/// The name to send for what was typed: cleaned, and `None` for one that
/// is nothing or that a server allowing `max` characters would refuse.
pub fn sendable(typed: &str, max: usize) -> Option<String> {
    let name = clean(typed);
    problem(&name, max).is_none().then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_stands_in_for_a_name_is_not_saved_as_one() {
        let eve = "cd".repeat(32);
        assert_eq!(to_save(&eve, "cdcdcdcd"), "");
        assert_eq!(to_save(&eve, "cdcdcdcd…"), "");
        assert_eq!(to_save(&eve, "Eve"), "Eve");
    }

    #[test]
    fn a_name_is_cleaned_as_the_web_client_does() {
        assert_eq!(clean("  Ada \n  Lovelace\t"), "Ada Lovelace");
        assert_eq!(clean("a\u{7}b"), "a b");
        assert_eq!(clean("   "), "");
    }

    #[test]
    fn a_name_that_is_nothing_is_empty() {
        assert_eq!(problem("", 32), Some(Problem::Empty));
        assert_eq!(problem(" \u{3000}\u{a0}", 32), Some(Problem::Empty));
        assert_eq!(problem("Ada", 32), None);
    }

    #[test]
    fn characters_are_counted_as_the_server_counts_them() {
        // An emoji outside the basic plane is one character, not two.
        let name = "😀".repeat(32);
        assert_eq!(problem(&name, 32), None);
        assert_eq!(problem(&format!("{name}x"), 32), Some(Problem::Long));
        assert_eq!(problem("abcd", 3), Some(Problem::Long));
        assert_eq!(problem("abc", 3), None);
    }

    #[test]
    fn what_cannot_be_seen_is_refused_and_so_is_the_joiner_of_emoji() {
        for bad in [
            "a\u{200b}b",
            "a\u{202e}b",
            "\u{2800}",
            "a\u{feff}",
            "a\u{ad}",
        ] {
            assert_eq!(problem(bad, 32), Some(Problem::Invisible), "{bad:?}");
        }
        // A family is several emoji joined by U+200D, which a name may not
        // have (the server refuses it, and the words say so).
        assert_eq!(
            problem("👨\u{200d}👩\u{200d}👧", 32),
            Some(Problem::Invisible)
        );
        assert_eq!(problem("👨 👩 👧", 32), None);
    }

    #[test]
    fn a_limit_is_the_servers_word_or_what_servers_allowed_before() {
        assert_eq!(limit(0, 32), 32);
        assert_eq!(limit(20, 32), 20);
        assert_eq!(limit(48, 32), 48);
        // What a server says is followed, but not to the end of memory.
        assert_eq!(limit(usize::MAX, 32), HARD);
    }

    #[test]
    fn the_words_are_the_web_clients() {
        assert_eq!(error("Ada", 32), None);
        assert_eq!(error("  ", 32), Some(t("core.name.empty")));
        assert_eq!(
            error("abcd", 3),
            Some(tp("core.name.long", &[("max", "3")]))
        );
        assert_eq!(error("a\u{200b}", 32), Some(t("core.name.invisible")));
        assert_eq!(sendable(" Ada \n", 32).as_deref(), Some("Ada"));
        assert_eq!(sendable("abcd", 3), None);
    }
}
