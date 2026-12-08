//! Text a bot shows that came from somewhere else (a file's tags, its
//! name): made plain enough for a panel, or left out.

/// `raw` as one line of at most `max` characters that a panel takes
/// (`proto::panel::valid_text`): control characters and whatever turns a
/// line around or breaks it become spaces, runs of white space one space,
/// and what is longer is cut with "…". `None` if nothing is left.
pub fn plain(raw: &str, max: usize) -> Option<String> {
    let mut out = String::new();
    let mut space = false;
    for c in raw.chars() {
        let bad = c.is_control()
            || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{2028}' | '\u{2029}');
        if bad || c.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(c);
    }
    let count = out.chars().count();
    if count > max {
        out = out.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
    }
    (!out.is_empty() && schatter_proto::panel::valid_text(&out, max)).then_some(out)
}

/// A file's name without its extension, plain.
pub fn title_of_name(name: &str, max: usize) -> String {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    plain(stem, max)
        .or_else(|| plain(name, max))
        .unwrap_or_else(|| "A file".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_file_says_becomes_one_plain_line() {
        assert_eq!(plain("  Song\n\tTitle ", 40).as_deref(), Some("Song Title"));
        assert_eq!(plain("a\u{202E}b\u{2028}c", 40).as_deref(), Some("a b c"));
        assert_eq!(plain("\u{0}\u{1b}", 40), None);
        assert_eq!(plain(&"x".repeat(200), 120).unwrap().chars().count(), 120);
        assert_eq!(title_of_name("Holiday mix.flac", 40), "Holiday mix");
        assert_eq!(title_of_name("\n.ogg", 40), ".ogg");
    }
}
