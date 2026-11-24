//! The parts of the field that need no window: where a cursor may stand, what
//! of a pasted text is taken, and the offsets an input method counts in.
//!
//! Offsets are bytes into the text unless a name says UTF-16. Every function
//! takes any offset and any range, also ones outside the text or inside a
//! character, and none of them panics.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

/// The nearest place at or before `offset` where a character starts.
pub(crate) fn floor_char(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

/// `range` brought into the text: ordered, within it, on character starts.
pub(crate) fn clamp_range(text: &str, range: &Range<usize>) -> Range<usize> {
    let start = floor_char(text, range.start.min(range.end));
    let end = floor_char(text, range.start.max(range.end));
    start..end
}

/// The nearest place at or before `offset` where a cursor may stand: between
/// two grapheme clusters, never inside one.
pub(crate) fn snap(text: &str, offset: usize) -> usize {
    if offset >= text.len() {
        return text.len();
    }
    text.grapheme_indices(true)
        .map(|(index, _)| index)
        .take_while(|index| *index <= offset)
        .last()
        .unwrap_or(0)
}

/// Where the cursor stands after one step left from `offset`.
pub(crate) fn previous_boundary(text: &str, offset: usize) -> usize {
    text.grapheme_indices(true)
        .map(|(index, _)| index)
        .take_while(|index| *index < offset)
        .last()
        .unwrap_or(0)
}

/// Where the cursor stands after one step right from `offset`.
pub(crate) fn next_boundary(text: &str, offset: usize) -> usize {
    text.grapheme_indices(true)
        .map(|(index, _)| index)
        .find(|index| *index > offset)
        .unwrap_or(text.len())
}

/// What of `text` goes into a single line with room for `room` more
/// characters: line breaks and other control characters become spaces (a
/// CR LF pair one space), and the text is cut where the room ends, between
/// grapheme clusters. Reads no further into `text` than it takes.
pub(crate) fn single_line(text: &str, room: usize) -> String {
    clean(text, room, false)
}

/// [`single_line`], or with `keep_breaks` the same but every kind of line
/// break made a `\n` (and kept), for a field of several lines.
pub(crate) fn clean(text: &str, room: usize, keep_breaks: bool) -> String {
    let mut line = String::new();
    let mut left = room;
    let newline = if keep_breaks { '\n' } else { ' ' };
    for cluster in text.graphemes(true) {
        if cluster == "\r\n" {
            if left == 0 {
                break;
            }
            left -= 1;
            line.push(newline);
            continue;
        }
        let chars = cluster.chars().count();
        if chars > left {
            break;
        }
        left -= chars;
        line.extend(cluster.chars().map(|c| {
            if keep_breaks && matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}') {
                '\n'
            } else if is_break(c) {
                ' '
            } else {
                c
            }
        }));
    }
    line
}

/// Control characters, and the two separators that also end a line.
fn is_break(c: char) -> bool {
    c.is_control() || c == '\u{2028}' || c == '\u{2029}'
}

/// Replaces `range` of `content` by what fits of `new_text` (see
/// [`single_line`]) so that `content` stays at most `max_len` characters
/// long. Returns where the new text now stands, or `None` if nothing changed.
pub(crate) fn replace(
    content: &mut String,
    range: &Range<usize>,
    new_text: &str,
    max_len: usize,
    keep_breaks: bool,
) -> Option<Range<usize>> {
    let range = clamp_range(content, range);
    let kept = content.chars().count() - content[range.clone()].chars().count();
    let inserted = clean(new_text, max_len.saturating_sub(kept), keep_breaks);
    if range.is_empty() && inserted.is_empty() {
        return None;
    }
    let placed = range.start..range.start + inserted.len();
    content.replace_range(range, &inserted);
    Some(placed)
}

/// The byte offset of the UTF-16 offset `offset_utf16`; the end of the text
/// if it lies beyond.
pub(crate) fn offset_from_utf16(text: &str, offset_utf16: usize) -> usize {
    let mut utf8 = 0;
    let mut utf16 = 0;
    for c in text.chars() {
        if utf16 >= offset_utf16 {
            break;
        }
        utf16 += c.len_utf16();
        utf8 += c.len_utf8();
    }
    utf8
}

/// The UTF-16 offset of the byte offset `offset`.
pub(crate) fn offset_to_utf16(text: &str, offset: usize) -> usize {
    let mut utf8 = 0;
    let mut utf16 = 0;
    for c in text.chars() {
        if utf8 >= offset {
            break;
        }
        utf8 += c.len_utf8();
        utf16 += c.len_utf16();
    }
    utf16
}

pub(crate) fn range_from_utf16(text: &str, range_utf16: &Range<usize>) -> Range<usize> {
    let start = offset_from_utf16(text, range_utf16.start.min(range_utf16.end));
    let end = offset_from_utf16(text, range_utf16.start.max(range_utf16.end));
    start..end
}

pub(crate) fn range_to_utf16(text: &str, range: &Range<usize>) -> Range<usize> {
    offset_to_utf16(text, range.start)..offset_to_utf16(text, range.end)
}

#[cfg(test)]
// Ranges that run backwards are what some of these tests are about.
#[allow(clippy::reversed_empty_ranges)]
mod tests {
    use super::*;

    /// A family of four joined by zero width joiners: one cluster, 25 bytes.
    const FAMILY: &str = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}";
    /// A waving hand with a skin tone: one cluster, 8 bytes.
    const WAVE: &str = "\u{1F44B}\u{1F3FD}";

    #[test]
    fn steps_over_whole_clusters() {
        let text = format!("a{WAVE}e\u{301}{FAMILY}ö");
        let mut stops = vec![0];
        while *stops.last().unwrap() < text.len() {
            stops.push(next_boundary(&text, *stops.last().unwrap()));
        }
        assert_eq!(stops, [0, 1, 9, 12, 37, 39]);

        let mut back = vec![text.len()];
        while *back.last().unwrap() > 0 {
            back.push(previous_boundary(&text, *back.last().unwrap()));
        }
        back.reverse();
        assert_eq!(back, stops);
    }

    #[test]
    fn steps_from_anywhere() {
        let text = format!("a{WAVE}b");
        // From inside a cluster, and inside a character of it.
        assert_eq!(next_boundary(&text, 3), 9);
        assert_eq!(previous_boundary(&text, 3), 1);
        assert_eq!(snap(&text, 3), 1);
        assert_eq!(snap(&text, 9), 9);
        // From beyond the end.
        assert_eq!(next_boundary(&text, 99), text.len());
        assert_eq!(previous_boundary(&text, 99), 9);
        assert_eq!(snap(&text, 99), text.len());
        // In nothing.
        assert_eq!(next_boundary("", 0), 0);
        assert_eq!(previous_boundary("", 0), 0);
        assert_eq!(previous_boundary("", 7), 0);
        assert_eq!(snap("", 7), 0);
    }

    #[test]
    fn ranges_are_brought_into_the_text() {
        let text = "aöb";
        assert_eq!(clamp_range(text, &(0..2)), 0..1);
        assert_eq!(clamp_range(text, &(2..99)), 1..4);
        assert_eq!(clamp_range(text, &(99..1)), 1..4);
        assert_eq!(clamp_range("", &(3..5)), 0..0);
        assert_eq!(floor_char(text, 2), 1);
    }

    #[test]
    fn line_breaks_become_spaces() {
        assert_eq!(single_line("a\nb", 99), "a b");
        assert_eq!(single_line("a\r\nb\rc\n", 99), "a b c ");
        assert_eq!(single_line("a\n\nb", 99), "a  b");
        assert_eq!(single_line("a\tb\u{0}c\u{2028}d\u{85}e", 99), "a b c d e");
        assert_eq!(single_line("", 99), "");
        // A field of several lines keeps them, every kind as one `\n`.
        assert_eq!(clean("a\r\nb\rc\u{2028}d\ne", 99, true), "a\nb\nc\nd\ne");
        assert_eq!(clean("a\tb\u{0}c", 99, true), "a b c");
        assert_eq!(clean("a\nb", 2, true), "a\n");
        assert!(!single_line("\r\n\n\r\u{2029}\u{b}\u{c}", 99).contains(|c| c != ' '));
    }

    #[test]
    fn text_is_cut_to_the_room() {
        assert_eq!(single_line("hello", 3), "hel");
        assert_eq!(single_line("hello", 0), "");
        assert_eq!(single_line("hello", 5), "hello");
        assert_eq!(single_line("äöü", 2), "äö");
        // A CR LF pair needs room for the one space it becomes.
        assert_eq!(single_line("ab\r\nc", 3), "ab ");
        assert_eq!(single_line("ab\r\nc", 2), "ab");
    }

    #[test]
    fn clusters_are_not_cut_apart() {
        // The family is seven characters: it goes in whole or not at all.
        let text = format!("ab{FAMILY}c");
        assert_eq!(single_line(&text, 8), "ab");
        assert_eq!(single_line(&text, 9), format!("ab{FAMILY}"));
        assert_eq!(single_line("e\u{301}e\u{301}", 3), "e\u{301}");
        assert_eq!(single_line(WAVE, 1), "");
        // One cluster longer than any room: nothing of it is taken.
        let stacked = format!("a{}", "\u{301}".repeat(10_000));
        assert_eq!(single_line(&stacked, 4000), "");
    }

    #[test]
    fn megabytes_are_cut_without_reading_them_all() {
        let huge = "wörld\n".repeat(1 << 20);
        let line = single_line(&huge, 4000);
        assert_eq!(line.chars().count(), 4000);
        assert!(!line.contains('\n'));
    }

    #[test]
    fn replacing_keeps_to_the_longest_text() {
        let mut content = String::from("hello");
        assert_eq!(
            replace(&mut content, &(5..5), " wörld", 8, false),
            Some(5..9)
        );
        assert_eq!(content, "hello wö");
        // Full: typing more changes nothing.
        assert_eq!(replace(&mut content, &(8..8), "x", 8, false), None);
        assert_eq!(content, "hello wö");
        // What a selection frees can be filled again.
        assert_eq!(
            replace(&mut content, &(0..5), "a\nbcdefgh", 8, false),
            Some(0..5)
        );
        assert_eq!(content, "a bcd wö");
        // Deleting.
        assert_eq!(replace(&mut content, &(1..6), "", 8, false), Some(1..1));
        assert_eq!(content, "awö");
        assert_eq!(replace(&mut content, &(0..0), "", 8, false), None);
    }

    #[test]
    fn replacing_takes_any_range() {
        let mut content = String::from("aöb");
        // Reversed, beyond the end and inside the ö.
        assert_eq!(replace(&mut content, &(99..2), "x", 10, false), Some(1..2));
        assert_eq!(content, "ax");
        let mut empty = String::new();
        assert_eq!(replace(&mut empty, &(4..9), "", 10, false), None);
        assert_eq!(replace(&mut empty, &(4..9), "é", 10, false), Some(0..2));
        // A text already longer than allowed is not made longer still.
        let mut long = String::from("abcdef");
        assert_eq!(replace(&mut long, &(6..6), "x", 3, false), None);
        assert_eq!(replace(&mut long, &(0..1), "xyz", 3, false), Some(0..0));
        assert_eq!(long, "bcdef");
    }

    #[test]
    fn offsets_convert_to_utf16_and_back() {
        let text = format!("a{WAVE}ö");
        assert_eq!(offset_to_utf16(&text, 0), 0);
        assert_eq!(offset_to_utf16(&text, 1), 1);
        assert_eq!(offset_to_utf16(&text, 9), 5);
        assert_eq!(offset_to_utf16(&text, text.len()), 6);
        assert_eq!(offset_to_utf16(&text, 999), 6);
        assert_eq!(offset_from_utf16(&text, 5), 9);
        assert_eq!(offset_from_utf16(&text, 6), text.len());
        assert_eq!(offset_from_utf16(&text, 999), text.len());
        // Between the two halves of a surrogate pair: the character after.
        assert_eq!(offset_from_utf16(&text, 2), 5);
        assert_eq!(range_from_utf16(&text, &(5..1)), 1..9);
        assert_eq!(range_to_utf16(&text, &(1..9)), 1..5);
        for offset in 0..=text.len() + 2 {
            assert!(text.is_char_boundary(offset_from_utf16(&text, offset)));
        }
    }
}
