//! What a notification says, apart from how a system shows it: the text
//! of a server or a member, cut to a length, and, for Windows' toasts,
//! put into the XML a toast is made from.
//!
//! The words in a notification come from other people (a message, a
//! poke, a member's name). They are never markup: every character that
//! XML reads as such is written as text, and no character the XML
//! standard does not allow gets in.

/// The longest title: Windows shows two lines of it at most, and the
/// desktops of Linux show about as much.
pub const TITLE_MAX: usize = 200;
/// The longest body.
pub const BODY_MAX: usize = 400;

/// `text` with no control characters (a line break stays) and at most
/// `max` characters.
pub fn bounded(text: &str, max: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .take(max)
        .collect()
}

/// The identity of this program for Windows: its `AppUserModelID`, under
/// which toasts show the program's name and icon, and the taskbar groups
/// its windows. The desktop app has `de.schatter.desktop`
/// (`desktop/package.json`); this is its own.
#[cfg_attr(not(windows), allow(dead_code))]
pub const APP_USER_MODEL_ID: &str = "de.schatter.native";

/// The name Windows shows above a toast and in Settings → System →
/// Notifications.
#[cfg_attr(not(windows), allow(dead_code))]
pub const APP_NAME: &str = "Schatter";

/// Whether XML 1.0 allows this character in a text.
fn xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r')
        || matches!(c, '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
}

/// `text` as the content of an XML element or attribute: `&`, `<`, `>`,
/// `"` and `'` as entities, and what XML does not allow left out.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().filter(|c| xml_char(*c)) {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

/// The XML of a toast with this title and body: the generic template,
/// two lines of text, the system's own sound (as the desktop app's
/// notifications have it). Both are cut to their length first.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn toast_xml(title: &str, body: &str) -> String {
    let title = bounded(title, TITLE_MAX);
    let body = bounded(body, BODY_MAX);
    let body = if body.is_empty() {
        String::new()
    } else {
        format!("<text>{}</text>", xml_escape(&body))
    };
    format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text>{body}</binding></visual></toast>",
        xml_escape(&title)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The XML read as far as these tests need: its tags in order and the
    /// text in each `<text>`, unescaped. Anything that is not a tag we
    /// wrote, or an entity we wrote, fails.
    fn read(xml: &str) -> (Vec<String>, Vec<String>) {
        let mut tags = Vec::new();
        let mut texts = Vec::new();
        let mut rest = xml;
        let mut in_text = false;
        while !rest.is_empty() {
            if let Some(after) = rest.strip_prefix('<') {
                let end = after.find('>').expect("a tag that ends");
                let tag = &after[..end];
                assert!(!tag.contains('<'), "a tag inside a tag: {xml}");
                if tag == "text" {
                    in_text = true;
                    texts.push(String::new());
                } else if tag == "/text" {
                    in_text = false;
                }
                tags.push(tag.to_owned());
                rest = &after[end + 1..];
            } else {
                let end = rest.find('<').unwrap_or(rest.len());
                let (chunk, tail) = rest.split_at(end);
                assert!(in_text, "text outside of <text>: {chunk:?} in {xml}");
                assert!(!chunk.contains('>'), "a bare > in text: {chunk:?}");
                let mut plain = String::new();
                let mut it = chunk;
                while let Some(i) = it.find('&') {
                    plain.push_str(&it[..i]);
                    let semi = it[i..].find(';').expect("an entity that ends");
                    plain.push_str(match &it[i..i + semi + 1] {
                        "&amp;" => "&",
                        "&lt;" => "<",
                        "&gt;" => ">",
                        "&quot;" => "\"",
                        "&apos;" => "'",
                        other => panic!("an entity not written by us: {other}"),
                    });
                    it = &it[i + semi + 1..];
                }
                plain.push_str(it);
                texts.last_mut().unwrap().push_str(&plain);
                rest = tail;
            }
        }
        (tags, texts)
    }

    #[test]
    fn a_text_is_cut_and_has_no_control_characters() {
        assert_eq!(bounded("a\u{0}b\u{7}c\u{1b}[31m", 100), "abc[31m");
        assert_eq!(bounded("one\ntwo", 100), "one\ntwo");
        assert_eq!(bounded(&"ä".repeat(1000), 5), "ä".repeat(5));
        assert_eq!(bounded("", 5), "");
    }

    #[test]
    fn markup_in_a_text_stays_text() {
        let hostile = [
            "</text><image src=\"file:///c:/x.png\"/><text>",
            "</binding></visual><actions><action content=\"x\" arguments=\"y\" activationType=\"protocol\"/></actions><toast>",
            "&lt;already&gt; & &amp; ' \" <![CDATA[ ]]> <!-- -->",
            "<?xml version=\"1.0\"?>",
        ];
        for text in hostile {
            let xml = toast_xml(text, text);
            let (tags, texts) = read(&xml);
            assert_eq!(
                tags,
                [
                    "toast",
                    "visual",
                    "binding template=\"ToastGeneric\"",
                    "text",
                    "/text",
                    "text",
                    "/text",
                    "/binding",
                    "/visual",
                    "/toast"
                ],
                "{xml}"
            );
            assert_eq!(texts, [text, text], "{xml}");
        }
    }

    #[test]
    fn what_xml_does_not_allow_is_left_out() {
        let text = "a\u{0}b\u{8}c\u{b}d\u{c}e\u{fffe}f\u{ffff}g\u{7f}h";
        let (_, texts) = read(&toast_xml(text, ""));
        // Control characters go first, the two that are no characters after.
        assert_eq!(texts, ["abcdefgh"]);
        for c in ['\u{0}', '\u{1}', '\u{b}', '\u{fffe}', '\u{ffff}'] {
            assert_eq!(xml_escape(&c.to_string()), "", "{c:?}");
        }
        assert_eq!(xml_escape("\t\n\r"), "\t\n\r");
        assert_eq!(xml_escape("😀 ä 日本"), "😀 ä 日本");
    }

    #[test]
    fn a_toast_is_as_long_as_it_may_be() {
        let long = "&".repeat(10_000);
        let (_, texts) = read(&toast_xml(&long, &long));
        assert_eq!(texts[0].chars().count(), TITLE_MAX);
        assert_eq!(texts[1].chars().count(), BODY_MAX);
        // Escaped, it is five times that, and no more.
        assert!(toast_xml(&long, &long).len() < 6 * (TITLE_MAX + BODY_MAX) + 200);
    }

    #[test]
    fn a_toast_without_a_body_has_one_line() {
        let (tags, texts) = read(&toast_xml("Schatter", ""));
        assert_eq!(texts, ["Schatter"]);
        assert_eq!(tags.iter().filter(|t| *t == "text").count(), 1);
    }

    #[test]
    fn the_identity_is_one_windows_takes() {
        // Reverse-DNS, no backslash (it would be a registry path), at most
        // 128 characters, as an AppUserModelID may be.
        assert!(APP_USER_MODEL_ID.len() <= 128);
        assert!(!APP_USER_MODEL_ID.contains(['\\', '/', ' ']));
        assert!(APP_USER_MODEL_ID.contains('.'));
        assert_ne!(APP_USER_MODEL_ID, "de.schatter.desktop");
    }
}
