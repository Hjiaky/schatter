//! The patch notes (`CHANGELOG.md` at the top of the repository), read
//! into versions as the web client reads them (`client/src/lib/changelog.ts`,
//! `Changelog.svelte`): the same file, taken in when this program is
//! built, and the same texts. Nothing in it is more than text with the
//! inline marks of messages.
//!
//! The form it reads:
//!
//! ```text
//! ## 0.1.3 (2026-11-24)        a version, newest first; "## Unreleased" for what is not out yet
//! **Voice**                    a group within it (or "### Voice")
//! - An item, which may go on   an item; indented lines continue it
//!   on the next line.
//! Any other line               a paragraph; a blank line ends it
//! ```
//!
//! What stands before the first version (the title, a preface) is left out.

/// The notes this program was built with.
pub const NOTES: &str = include_str!("../../CHANGELOG.md");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// The group's heading, or none for what stands under the version itself.
    pub title: Option<String>,
    /// Paragraphs, in order, before the items.
    pub notes: Vec<String>,
    pub items: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// "0.1.3", or "Unreleased" as written.
    pub version: String,
    pub date: Option<String>,
    pub unreleased: bool,
    pub groups: Vec<Group>,
}

/// More than any real file has; what is past it is not shown.
const MAX_RELEASES: usize = 200;
const MAX_LINES: usize = 20_000;

/// What the next indented or plain line continues.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Open {
    Item,
    Note,
}

/// Splits the patch notes into versions, in the order of the file.
pub fn parse(text: &str) -> Vec<Release> {
    let mut releases: Vec<Release> = Vec::new();
    // Whether a group is open in the last release (the last of its groups).
    let mut group_open = false;
    let mut open: Option<Open> = None;
    for raw in text.split('\n').take(MAX_LINES) {
        let line = raw.strip_suffix('\r').unwrap_or(raw).trim_end();
        if let Some(head) = release_head(line) {
            if releases.len() >= MAX_RELEASES {
                break;
            }
            let (version, date) = match dated(head) {
                Some((v, d)) => (v, Some(d.to_owned())),
                None => (head, None),
            };
            let version = strip_v(version).to_owned();
            releases.push(Release {
                unreleased: version.eq_ignore_ascii_case("unreleased"),
                version,
                date,
                groups: Vec::new(),
            });
            group_open = false;
            open = None;
            continue;
        }
        let Some(release) = releases.last_mut() else {
            continue;
        };
        if line.trim().is_empty() {
            open = None;
            continue;
        }
        if let Some(title) = group_head(line) {
            release.groups.push(Group {
                title: Some(title.trim().to_owned()),
                notes: Vec::new(),
                items: Vec::new(),
            });
            group_open = true;
            open = None;
            continue;
        }
        let group = if group_open {
            release.groups.last_mut()
        } else {
            None
        };
        let group = match group {
            Some(g) => g,
            None => {
                release.groups.push(Group {
                    title: None,
                    notes: Vec::new(),
                    items: Vec::new(),
                });
                group_open = true;
                // Just pushed.
                let Some(g) = release.groups.last_mut() else {
                    continue;
                };
                g
            }
        };
        if let Some(item) = item(line) {
            group.items.push(item.trim().to_owned());
            open = Some(Open::Item);
            continue;
        }
        // An indented line goes on with the item above; a plain one with
        // the paragraph.
        let indented = line.starts_with(char::is_whitespace);
        let continues = match open {
            Some(Open::Item) => indented,
            Some(Open::Note) => true,
            None => false,
        };
        let list = match open {
            Some(Open::Item) => &mut group.items,
            _ => &mut group.notes,
        };
        if continues && let Some(last) = list.last_mut() {
            last.push(' ');
            last.push_str(line.trim());
            continue;
        }
        group.notes.push(line.trim().to_owned());
        open = Some(Open::Note);
    }
    for r in &mut releases {
        r.groups
            .retain(|g| !g.notes.is_empty() || !g.items.is_empty());
    }
    releases
}

/// `## <head>`, not `###`.
fn release_head(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("##")?;
    if rest.starts_with('#') || !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let head = rest.trim();
    (!head.is_empty()).then_some(head)
}

/// `<version> (<date>)`.
fn dated(head: &str) -> Option<(&str, &str)> {
    let inner = head.strip_suffix(')')?;
    let open = inner.rfind(" (")?;
    let (version, date) = (inner[..open].trim_end(), &inner[open + 2..]);
    (!version.is_empty() && !date.is_empty()).then_some((version, date))
}

/// A `v` before a number is not part of the version.
fn strip_v(version: &str) -> &str {
    match version.strip_prefix(['v', 'V']) {
        Some(rest) if rest.starts_with(|c: char| c.is_ascii_digit()) => rest,
        _ => version,
    }
}

/// `**Group**` or `### Group`.
fn group_head(line: &str) -> Option<&str> {
    if let Some(inner) = line.strip_prefix("**").and_then(|l| l.strip_suffix("**"))
        && !inner.is_empty()
    {
        return Some(inner);
    }
    let rest = line.strip_prefix("###")?;
    rest.starts_with(char::is_whitespace)
        .then(|| rest.trim())
        .filter(|t| !t.is_empty())
}

/// `- item` or `* item`.
fn item(line: &str) -> Option<&str> {
    let rest = line.strip_prefix(['-', '*'])?;
    rest.starts_with(char::is_whitespace)
        .then(|| rest.trim_start())
}

/// Which release is shown as this one: the newest released one in the
/// notes, as the web client marks the notes it was built with. The notes
/// count the desktop app's versions, which are not this program's; they
/// are the notes of the build this program is, as a page's are.
pub fn current(releases: &[Release]) -> Option<usize> {
    releases.iter().position(|r| !r.unreleased)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_read_as_the_web_client_reads_them() {
        let notes = "# Patch notes\n\nA preface.\n\n## Unreleased\n\n- soon\n\n## v0.1.3 (2026-11-24)\n\nIntro line\ngoes on.\n\n**Voice**\n- One item\n  continued.\n* Two\n\n### Text\nPlain.\n## 0.1.2\n**Empty**\n";
        let r = parse(notes);
        assert_eq!(r.len(), 3);
        assert!(r[0].unreleased && r[0].groups[0].items == ["soon"]);
        assert_eq!(r[1].version, "0.1.3");
        assert_eq!(r[1].date.as_deref(), Some("2026-11-24"));
        assert_eq!(r[1].groups[0].title, None);
        assert_eq!(r[1].groups[0].notes, ["Intro line goes on."]);
        assert_eq!(r[1].groups[1].title.as_deref(), Some("Voice"));
        assert_eq!(r[1].groups[1].items, ["One item continued.", "Two"]);
        assert_eq!(r[1].groups[2].title.as_deref(), Some("Text"));
        assert_eq!(r[1].groups[2].notes, ["Plain."]);
        // A group with nothing in it is left out.
        assert!(r[2].groups.is_empty());
        assert_eq!(current(&r), Some(1));
    }

    #[test]
    fn the_notes_built_in_read_and_have_an_end() {
        let r = parse(NOTES);
        assert!(!r.is_empty());
        assert!(r.iter().all(|r| !r.version.is_empty()));
        // A file of nothing but versions stops at its end.
        let many = "## 1\n- x\n".repeat(MAX_RELEASES + 50);
        assert_eq!(parse(&many).len(), MAX_RELEASES);
        assert!(parse("").is_empty());
        assert!(parse("##\n###\n**\n- \n").is_empty());
    }
}
