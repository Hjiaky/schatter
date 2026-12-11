//! The window's words, in English and German: the web client's tables
//! (read at build time, see `build.rs`) and this program's own
//! (`locales/*.ts`). A text is looked up where it is shown, so a change of
//! language shows at once.

use std::sync::atomic::{AtomicU8, Ordering};

mod words {
    include!(concat!(env!("OUT_DIR"), "/words.rs"));
}

/// The languages one can pick, each under its own name.
pub const LOCALES: [(&str, &str); 2] = [("en", "English"), ("de", "Deutsch")];

static LANGUAGE: AtomicU8 = AtomicU8::new(0);

/// Takes the setting: a language, or `system` (or anything else) for the
/// first of the system's languages there are words for.
pub fn use_language(choice: &str) {
    let id = if LOCALES.iter().any(|(id, _)| *id == choice) {
        choice.to_owned()
    } else {
        system()
    };
    LANGUAGE.store(u8::from(id == "de"), Ordering::Relaxed);
}

/// The language in use.
pub fn language() -> &'static str {
    if LANGUAGE.load(Ordering::Relaxed) == 1 {
        "de"
    } else {
        "en"
    }
}

/// What a language writes between the whole and the fractional part of a
/// number (what `Intl.NumberFormat` does for the web client): a comma in
/// German, a point in English.
pub fn decimal_mark(language: &str) -> char {
    match language {
        "de" => ',',
        _ => '.',
    }
}

/// A number written with Rust's point (`format!("{:.2}", …)`), as the
/// language in use writes it.
pub fn localized(written: &str) -> String {
    marked(written, decimal_mark(language()))
}

fn marked(written: &str, mark: char) -> String {
    match mark {
        '.' => written.to_owned(),
        mark => written.replace('.', &mark.to_string()),
    }
}

/// A number with `places` after the mark, in the language in use.
pub fn decimal(n: f64, places: usize) -> String {
    localized(&format!("{n:.places$}"))
}

fn system() -> String {
    for var in ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = std::env::var(var) {
            for tag in value.split(':') {
                let base = tag
                    .split(['_', '-', '.', '@'])
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if LOCALES.iter().any(|(id, _)| *id == base) {
                    return base;
                }
            }
        }
    }
    "en".into()
}

fn table(language: &str) -> &'static [(&'static str, &'static str)] {
    if language == "de" {
        words::DE
    } else {
        words::EN
    }
}

fn find(table: &[(&'static str, &'static str)], key: &str) -> Option<&'static str> {
    table
        .binary_search_by(|(k, _)| (*k).cmp(key))
        .ok()
        .map(|at| table[at].1)
}

/// Whether there are words under `key` in English.
#[cfg(test)]
pub fn exists(key: &str) -> bool {
    find(words::EN, key).is_some()
}

/// Whether a text names something to be filled in, `{name}`: such a text
/// is asked for with [`tp`] or [`tn`], or the braces are shown.
#[cfg(test)]
fn has_blank(text: &str) -> bool {
    text.split('{').skip(1).any(|after| {
        after.find('}').is_some_and(|close| {
            close > 0
                && after[..close]
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
    })
}

/// Whether the words under `key` have something to fill in, in either
/// language.
#[cfg(test)]
fn wants_filling(key: &str) -> bool {
    [words::EN, words::DE]
        .iter()
        .any(|table| find(table, key).is_some_and(has_blank))
}

/// The text under `key` in the language in use; English where it has none,
/// the key where neither has.
pub fn t(key: &str) -> String {
    find(table(language()), key)
        .or_else(|| find(words::EN, key))
        .unwrap_or(key)
        .to_owned()
}

/// [`t`] with `{name}` filled in from `params`.
pub fn tp(key: &str, params: &[(&str, &str)]) -> String {
    fill(&t(key), params)
}

/// The text for `count` things: `key_one` or `key_other`, as English and
/// German count, with `{count}` filled in.
pub fn tn(key: &str, count: i64, params: &[(&str, &str)]) -> String {
    let form = if count == 1 { "_one" } else { "_other" };
    let n = count.to_string();
    let mut all = vec![("count", n.as_str())];
    all.extend_from_slice(params);
    fill(&t(&format!("{key}{form}")), &all)
}

fn fill(text: &str, params: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close)
                if after[..close]
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_') =>
            {
                let name = &after[..close];
                match params.iter().find(|(k, _)| *k == name) {
                    Some((_, value)) => out.push_str(value),
                    None => {
                        out.push('{');
                        out.push_str(name);
                        out.push('}');
                    }
                }
                rest = &after[close + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// A text cut where it names markup, `Read <link>the rules</link>.`: the
/// parts, each with the tag it stands in (`None`: plain words).
pub fn parts(text: &str) -> Vec<(Option<String>, String)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        let after = &rest[open + 1..];
        let Some(end) = after.find('>') else { break };
        let tag = &after[..end];
        if tag.is_empty() || !tag.chars().all(|c| c.is_ascii_alphanumeric()) {
            out.push((None, rest[..open + 1].to_owned()));
            rest = after;
            continue;
        }
        let closing = format!("</{tag}>");
        let inner_start = &after[end + 1..];
        let Some(close) = inner_start.find(&closing) else {
            break;
        };
        if open > 0 {
            out.push((None, rest[..open].to_owned()));
        }
        out.push((Some(tag.to_owned()), inner_start[..close].to_owned()));
        rest = &inner_start[close + closing.len()..];
    }
    if !rest.is_empty() {
        out.push((None, rest.to_owned()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A number is written with the mark of the language, not by a
    /// replace at the place that shows it.
    #[test]
    fn numbers_take_the_mark_of_the_language() {
        assert_eq!(decimal_mark("en"), '.');
        assert_eq!(decimal_mark("de"), ',');
        assert_eq!(marked("0.123", decimal_mark("de")), "0,123");
        assert_eq!(marked("0.123", decimal_mark("en")), "0.123");
        assert_eq!(marked("12", decimal_mark("de")), "12");
        // In the language in use, whichever a parallel test has set.
        assert_eq!(decimal(0.3, 2), marked("0.30", decimal_mark(language())));
    }

    #[test]
    fn both_languages_have_the_words() {
        assert!(!words::EN.is_empty());
        assert!(words::EN.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(words::DE.windows(2).all(|w| w[0].0 < w[1].0));
        // Every word this program uses is there, in English and in German.
        let mut missing = Vec::new();
        for (key, _) in words::EN {
            if find(words::DE, key).is_none() {
                missing.push(*key);
            }
        }
        assert!(missing.is_empty(), "no German for {missing:?}");
    }

    #[test]
    fn every_key_the_window_asks_for_is_there() {
        // Keys are written as string literals in calls of t, tp and tn.
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut missing = Vec::new();
        // Words with something to fill in, asked for without it.
        let mut unfilled = Vec::new();
        let mut stack = vec![dir];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.extension().is_none_or(|x| x != "rs") {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                for name in ["t", "tp", "tn"] {
                    let call = &format!("{name}(");
                    for (at, _) in text.match_indices(call) {
                        // Not part of a longer name (`hint("`).
                        let before = text[..at].chars().next_back();
                        if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                            continue;
                        }
                        // The key may stand on the line after the call.
                        let Some(rest) = text[at + call.len()..].trim_start().strip_prefix('"')
                        else {
                            continue;
                        };
                        let Some(end) = rest.find('"') else { continue };
                        let key = &rest[..end];
                        let known = if name == "tn" {
                            exists(&format!("{key}_one")) && exists(&format!("{key}_other"))
                        } else {
                            exists(key)
                        };
                        if !known && !key.contains('{') {
                            missing.push(format!("{}: {key}", path.display()));
                        }
                        if name == "t" && wants_filling(key) {
                            unfilled.push(format!("{}: {key}", path.display()));
                        }
                    }
                }
            }
        }
        assert!(missing.is_empty(), "no words for {missing:#?}");
        assert!(
            unfilled.is_empty(),
            "asked for with t, not tp, so their braces would show: {unfilled:#?}"
        );
    }

    #[test]
    fn placeholders_and_plurals() {
        assert_eq!(fill("Hi {name}, {x}", &[("name", "Mo")]), "Hi Mo, {x}");
        assert_eq!(fill("{ open", &[]), "{ open");
        assert_eq!(fill("a {b c} d", &[]), "a {b c} d");
        assert!(has_blank("a message by {name}."));
        assert!(has_blank("{count} of {max_n}"));
        assert!(!has_blank("no braces"));
        assert!(!has_blank("{} and { open and {b c}"));
        // The words of a deletion name whose message it was.
        assert!(wants_filling("chat.delete.other"));
        assert!(!wants_filling("chat.delete.own"));
        let parts = parts("Read <link>the rules</link> first.");
        assert_eq!(
            parts,
            vec![
                (None, "Read ".into()),
                (Some("link".into()), "the rules".into()),
                (None, " first.".into())
            ]
        );
        assert_eq!(parts_of("a < b"), vec![(None, "a < b".to_owned())]);
    }

    fn parts_of(s: &str) -> Vec<(Option<String>, String)> {
        parts(s)
    }
}
