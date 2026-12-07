//! The patch notes (`CHANGELOG.md` at the top of the repository), read
//! into versions for Settings → About as the web client reads them
//! (`client/src/lib/changelog.ts`). The file is built in; this only splits
//! it up, and it is shown as text.
//!
//! ```text
//! ## 0.1.3 (2026-11-24)        a version, newest first; "## Unreleased"
//! **Voice**                    a group within it (or "### Voice")
//! - An item, which may go on   an item; indented lines continue it
//!   on the next line.
//! Any other line               a paragraph; a blank line ends it
//! ```
//!
//! What stands before the first version is left out.

use std::sync::OnceLock;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Group {
    /// The group's heading; `None` for what stands under the version.
    pub title: Option<String>,
    pub notes: Vec<String>,
    pub items: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub date: Option<String>,
    pub unreleased: bool,
    pub groups: Vec<Group>,
}

/// More than any real file has; what is past it is not shown.
const MAX_RELEASES: usize = 200;
const MAX_LINES: usize = 20_000;

/// The notes this program was built with.
pub fn releases() -> &'static [Release] {
    static NOTES: OnceLock<Vec<Release>> = OnceLock::new();
    NOTES.get_or_init(|| parse(include_str!("../../../CHANGELOG.md")))
}

/// What a line continues: an item or a paragraph of the last group.
#[derive(Clone, Copy, PartialEq)]
enum Open {
    Item,
    Note,
}

/// Splits the patch notes into versions, in the order of the file.
pub fn parse(text: &str) -> Vec<Release> {
    let mut releases: Vec<Release> = Vec::new();
    // Whether the release has a group to put things in yet.
    let mut grouped = false;
    let mut open: Option<Open> = None;
    for raw in text.lines().take(MAX_LINES) {
        let line = raw.trim_end();
        if let Some(head) = line.strip_prefix("##").filter(|h| !h.starts_with('#'))
            && head.starts_with(char::is_whitespace)
            && !head.trim().is_empty()
        {
            if releases.len() >= MAX_RELEASES {
                break;
            }
            let head = head.trim();
            let (version, date) = match head.strip_suffix(')').and_then(|h| h.split_once(" (")) {
                Some((version, date)) => (version.trim_end(), Some(date.to_owned())),
                None => (head, None),
            };
            let version = match version.strip_prefix(['v', 'V']) {
                Some(rest) if rest.starts_with(|c: char| c.is_ascii_digit()) => rest,
                _ => version,
            };
            releases.push(Release {
                version: version.to_owned(),
                date,
                unreleased: version.eq_ignore_ascii_case("unreleased"),
                groups: Vec::new(),
            });
            grouped = false;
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
        let title = line
            .strip_prefix("**")
            .and_then(|l| l.trim_end().strip_suffix("**"))
            .filter(|l| !l.is_empty())
            .or_else(|| {
                line.strip_prefix("###")
                    .filter(|l| l.starts_with(char::is_whitespace) && !l.trim().is_empty())
            });
        if let Some(title) = title {
            release.groups.push(Group {
                title: Some(title.trim().to_owned()),
                ..Group::default()
            });
            grouped = true;
            open = None;
            continue;
        }
        if !grouped {
            release.groups.push(Group::default());
            grouped = true;
        }
        let Some(group) = release.groups.last_mut() else {
            continue;
        };
        let item = line
            .strip_prefix(['-', '*'])
            .filter(|l| l.starts_with(char::is_whitespace));
        if let Some(item) = item {
            group.items.push(item.trim().to_owned());
            open = Some(Open::Item);
            continue;
        }
        // An indented line goes on with the item above; a plain one with
        // the paragraph.
        let indented = line.starts_with(char::is_whitespace);
        let last = match open {
            Some(Open::Item) if indented => group.items.last_mut(),
            Some(Open::Note) => group.notes.last_mut(),
            _ => None,
        };
        if let Some(last) = last {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notes_are_split_as_the_web_client_splits_them() {
        let read = parse(
            "# Patch notes\n\nA preface.\n\n## Unreleased\n- Soon.\n\n## v0.1.3 (2026-11-24)\n\n\
             Under the version.\ngoes on.\n\n**Voice**\n- An item\n  on two lines.\n- Another.\n\
             A paragraph.\n\n### Text\n* Starred.\n\n**Empty**\n\n## 0.1.2\nPlain.\n#### not a version\n",
        );
        assert_eq!(read.len(), 3);
        assert!(read[0].unreleased && read[0].date.is_none());
        assert_eq!(read[0].groups[0].items, ["Soon."]);
        assert_eq!(read[1].version, "0.1.3");
        assert_eq!(read[1].date.as_deref(), Some("2026-11-24"));
        assert_eq!(read[1].groups.len(), 3);
        assert_eq!(read[1].groups[0].title, None);
        assert_eq!(read[1].groups[0].notes, ["Under the version. goes on."]);
        assert_eq!(read[1].groups[1].title.as_deref(), Some("Voice"));
        assert_eq!(
            read[1].groups[1].items,
            ["An item on two lines.", "Another."]
        );
        assert_eq!(read[1].groups[1].notes, ["A paragraph."]);
        assert_eq!(read[1].groups[2].items, ["Starred."]);
        assert_eq!(read[2].version, "0.1.2");
        // A plain line goes on with the paragraph above it.
        assert_eq!(read[2].groups[0].notes, ["Plain. #### not a version"]);
    }

    #[test]
    fn the_notes_have_an_end_and_the_real_ones_are_read() {
        let many = "## 1.0\n- x\n".repeat(500);
        assert_eq!(parse(&many).len(), MAX_RELEASES);
        assert!(parse("").is_empty());
        assert!(parse("## \n##\n###\n** **\n-\n").is_empty());
        let real = releases();
        assert!(!real.is_empty());
        assert!(real.iter().all(|r| !r.groups.is_empty()));
    }
}
