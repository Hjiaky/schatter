//! Text as it goes out: lines fit for a panel, the model's words fit for a
//! message, and the line that says what was read.

/// One line of at most `max` characters for a panel or a log: control
/// characters, line breaks and what turns text around become spaces,
/// runs of white space one, and what is too long ends in "…".
pub fn plain(text: &str, max: usize) -> String {
    let mut out = String::new();
    let mut space = false;
    for c in text.chars() {
        let c = if c.is_control() || bidi(c) || matches!(c, '\u{2028}' | '\u{2029}') {
            ' '
        } else {
            c
        };
        if c.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(c);
    }
    if out.chars().count() > max {
        let keep = max.saturating_sub(1);
        out = out
            .chars()
            .take(keep)
            .collect::<String>()
            .trim_end()
            .to_owned();
        out.push('…');
    }
    out
}

/// Characters that turn the direction of text around.
fn bidi(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// The model's words as a message may hold them: no control character but
/// line breaks and tabs (a NUL the server refuses outright), the Unicode
/// line separators as line breaks.
pub fn message(text: &str) -> String {
    text.chars()
        .filter_map(|c| match c {
            '\n' | '\t' => Some(c),
            '\u{2028}' | '\u{2029}' => Some('\n'),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect()
}

/// `text` cut to at most `max` characters, at a space near the end if
/// there is one; and whether it was cut.
pub fn cut(text: &str, max: usize) -> (String, bool) {
    if text.chars().count() <= max {
        return (text.to_owned(), false);
    }
    let head: String = text.chars().take(max).collect();
    let near = head
        .char_indices()
        .rev()
        .take(200)
        .find(|(_, c)| c.is_whitespace())
        .map(|(at, _)| at);
    let head = match near {
        Some(at) if at > 0 => head.get(..at).unwrap_or(&head).to_owned(),
        _ => head,
    };
    (head.trim_end().to_owned(), true)
}

/// Days since 1970-01-01 to (year, month, day), in the proleptic
/// Gregorian calendar (Howard Hinnant's `civil_from_days`).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (
        y,
        u32::try_from(m).unwrap_or(1),
        u32::try_from(d).unwrap_or(1),
    )
}

const WEEKDAYS: [&str; 7] = [
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// The zone as it is written after a time: "UTC", "UTC+1", "UTC−5:30".
pub fn zone(offset_minutes: i32) -> String {
    if offset_minutes == 0 {
        return "UTC".to_owned();
    }
    let sign = if offset_minutes < 0 { '−' } else { '+' };
    let m = offset_minutes.unsigned_abs();
    if m.is_multiple_of(60) {
        format!("UTC{sign}{}", m / 60)
    } else {
        format!("UTC{sign}{}:{:02}", m / 60, m % 60)
    }
}

/// When `at_ms` was, said from `now_ms`: "14:02 today", "yesterday 18:30",
/// "Monday 09:15" within a week, "1 December 14:02" before that; then
/// the zone.
pub fn when(at_ms: i64, now_ms: i64, offset_minutes: i32) -> String {
    let shift = i64::from(offset_minutes) * 60_000;
    let at = at_ms.saturating_add(shift);
    let now = now_ms.saturating_add(shift);
    let day = at.div_euclid(86_400_000);
    let today = now.div_euclid(86_400_000);
    let minute = at.rem_euclid(86_400_000) / 60_000;
    let clock = format!("{:02}:{:02}", minute / 60, minute % 60);
    let ago = today.saturating_sub(day);
    let said = match ago {
        0 => format!("{clock} today"),
        1 => format!("yesterday {clock}"),
        2..=6 => {
            let weekday = WEEKDAYS
                .get(usize::try_from(day.rem_euclid(7)).unwrap_or(0))
                .copied()
                .unwrap_or("");
            format!("{weekday} {clock}")
        }
        _ => {
            let (_, month, d) = civil(day);
            let month = MONTHS
                .get(usize::try_from(month.saturating_sub(1)).unwrap_or(0))
                .copied()
                .unwrap_or("");
            format!("{d} {month} {clock}")
        }
    };
    format!("{said} {}", zone(offset_minutes))
}

/// What was read, as two lines of a panel that each fit its well: "38
/// messages of #plans", and since when ("Monday 14:02 UTC"), `None` when
/// the question was all. `count` is every message given to the model, the
/// question among them; `oldest` the time of the first.
pub fn read_lines(
    count: usize,
    place: &str,
    oldest: i64,
    now: i64,
    offset: i32,
) -> (String, Option<String>) {
    if count <= 1 {
        return (plain(&format!("the question alone, in {place}"), 120), None);
    }
    (
        plain(&format!("{count} messages of {place}"), 120),
        Some(plain(&when(oldest, now, offset), 120)),
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn a_plain_line_holds_nothing_that_breaks_a_panel() {
        assert_eq!(plain("  a\n\tb\u{202E}c\u{2028}d  ", 50), "a b c d");
        assert_eq!(plain("abcdef", 4), "abc…");
        assert_eq!(plain("abcdef", 4).chars().count(), 4);
        assert_eq!(plain("", 4), "");
    }

    #[test]
    fn the_models_words_keep_their_lines_and_lose_controls() {
        assert_eq!(
            message("a\0b\r\nc\u{1b}[31md\u{2028}e\tf"),
            "ab\nc[31md\ne\tf"
        );
    }

    #[test]
    fn a_long_answer_is_cut_at_a_space() {
        assert_eq!(cut("short", 10), ("short".to_owned(), false));
        let (head, was) = cut("one two three four", 12);
        assert!(was);
        assert_eq!(head, "one two");
        let (head, _) = cut(&"x".repeat(50), 10);
        assert_eq!(head.chars().count(), 10);
        // Characters, not bytes.
        let (head, _) = cut(&"ä".repeat(30), 10);
        assert_eq!(head.chars().count(), 10);
    }

    #[test]
    fn times_are_said_from_now() {
        // 2026-12-08 is a Tuesday; 14:02 UTC.
        let now: i64 = 1_796_738_520_000;
        let (y, m, d) = civil(now.div_euclid(86_400_000));
        assert_eq!((y, m, d), (2026, 12, 8));
        assert_eq!(when(now, now, 0), "14:02 today UTC");
        assert_eq!(when(now - 86_400_000, now, 0), "yesterday 14:02 UTC");
        assert_eq!(when(now - 86_400_000 - 1, now, 0), "yesterday 14:01 UTC");
        assert_eq!(when(now - 86_400_000, now, 60), "yesterday 15:02 UTC+1");
        assert_eq!(
            when(now - 86_400_000, now, -330),
            "yesterday 08:32 UTC−5:30"
        );
        assert_eq!(when(now - 86_400_000 * 6, now, 0), "Wednesday 14:02 UTC");
        assert_eq!(when(now - 86_400_000 * 7, now, 0), "1 December 14:02 UTC");
        assert_eq!(when(0, now, 0), "1 January 00:00 UTC");
    }

    #[test]
    fn what_was_read_is_counted_and_fits_a_panel() {
        let now = 1_796_738_520_000;
        assert_eq!(
            read_lines(38, "#plans", now - 86_400_000, now, 0),
            (
                "38 messages of #plans".to_owned(),
                Some("yesterday 14:02 UTC".to_owned())
            )
        );
        assert_eq!(
            read_lines(1, "#plans", now, now, 0),
            ("the question alone, in #plans".to_owned(), None)
        );
        let long = format!("#{}", "x".repeat(200));
        assert!(read_lines(5, &long, now, now, 0).0.chars().count() <= 120);
    }
}
