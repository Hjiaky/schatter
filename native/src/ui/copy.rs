//! What copying a selection of the list of messages puts on the clipboard,
//! as the web client copies it (`client/src/lib/copy.ts`, `onCopy` in
//! `Chat.svelte`): what is selected in one message, all of it or a part, as
//! it is, without a name or a time; over more than one, one line a message,
//! "Name (time): text", where a message that is taken whole reads as it was
//! written (quotes with their `> `, code as typed, mentions as `@Name`), a
//! message of files alone as "📎 name", and a message with nothing selected
//! in it is left out. Rune hands the
//! selected pieces of text (`selection_copy`); what these make of them is
//! decided here, and testable.

use super::chat::{MsgRow, Row};
use super::i18n::tn;
use super::markup::{Block, Inline};

/// One selected text of the list: the key it was given (`p-<message>-<block>`),
/// whether all of it is selected, and what of it is.
pub struct Piece<'a> {
    pub key: &'a str,
    pub whole: bool,
    pub text: &'a str,
}

/// What copying takes of `sel`, a selection in the list of messages:
/// [`copied`] of its selected texts; Rune's own text where none of them
/// is a message's.
pub fn of_selection(rows: &[Row], sel: &rune::TextSelection) -> Option<String> {
    let pieces: Vec<Piece<'_>> = sel
        .texts()
        .iter()
        .filter(|t| t.is_selected())
        .filter_map(|t| {
            Some(Piece {
                key: t.key()?,
                whole: t.is_whole(),
                text: t.text(),
            })
        })
        .collect();
    copied(rows, &pieces)
}

/// The message and the block a text of the list belongs to, by its key.
fn of_key(key: &str) -> Option<(&str, usize)> {
    let (id, block) = key.strip_prefix("p-")?.rsplit_once('-')?;
    Some((id, block.parse().ok()?))
}

/// The text a message reads as when it is taken whole (`blocksText`):
/// blocks on lines of their own, marks dropped, a quote's lines with `> `.
pub fn blocks_text(blocks: &[Block], name_of: &dyn Fn(&str) -> String) -> String {
    fn flat(nodes: &[Inline], name_of: &dyn Fn(&str) -> String, out: &mut String) {
        for n in nodes {
            match n {
                Inline::Text(t) | Inline::Link(t) | Inline::Code(t) => out.push_str(t),
                Inline::Mention(id) => {
                    out.push('@');
                    out.push_str(&name_of(id));
                }
                Inline::Bold(c) | Inline::Italic(c) | Inline::Spoiler(c) => flat(c, name_of, out),
            }
        }
    }
    let mut lines = Vec::new();
    for block in blocks {
        match block {
            Block::Pre(code) => lines.push(code.clone()),
            Block::Paragraph(nodes) => {
                let mut text = String::new();
                flat(nodes, name_of, &mut text);
                lines.push(text);
            }
            Block::Quote(nodes) => {
                let mut text = String::new();
                flat(nodes, name_of, &mut text);
                let quoted: Vec<String> = text
                    .split('\n')
                    .map(|line| {
                        if line.is_empty() {
                            ">".to_owned()
                        } else {
                            format!("> {line}")
                        }
                    })
                    .collect();
                lines.push(quoted.join("\n"));
            }
        }
    }
    lines.join("\n")
}

/// Line ends made one kind, spaces at line ends dropped, runs of empty
/// lines made one, the ends trimmed (`tidy`).
fn tidy(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = String::with_capacity(text.len());
    let mut empty = 0usize;
    for line in text.split('\n') {
        let line = line.trim_end_matches([' ', '\t']);
        if line.is_empty() {
            empty += 1;
            // Two empty lines in a row are one.
            if empty > 1 {
                continue;
            }
        } else {
            empty = 0;
        }
        out.push_str(line);
        out.push('\n');
    }
    out.trim().to_owned()
}

/// A message as copying needs it.
struct Said<'a> {
    row: &'a MsgRow,
    files: Vec<&'a str>,
}

fn said(row: &Row) -> Option<Said<'_>> {
    match row {
        Row::Msg(m) => Some(Said {
            row: m,
            files: m.files.iter().map(|f| f.name.as_str()).collect(),
        }),
        Row::Eph(e) => Some(Said {
            row: &e.m,
            files: e.files.iter().map(|f| f.name.as_str()).collect(),
        }),
        _ => None,
    }
}

/// "📎 name", or "📎 3 files" (`filesLabel`).
fn files_label(files: &[&str]) -> String {
    match files {
        [] => String::new(),
        [one] => format!("📎 {one}"),
        many => format!(
            "📎 {}",
            tn(
                "files.count",
                i64::try_from(many.len()).unwrap_or(i64::MAX),
                &[]
            )
        ),
    }
}

/// Whether a message draws any text of its own.
fn has_text(m: &MsgRow) -> bool {
    m.blocks.iter().any(|b| match b {
        Block::Pre(t) => !t.is_empty(),
        Block::Paragraph(n) | Block::Quote(n) => !n.is_empty(),
    })
}

/// What the selected `pieces` of the list `rows` copy as, or `None` where
/// nothing of any message is taken (the drawn text is copied then).
pub fn copied(rows: &[Row], pieces: &[Piece<'_>]) -> Option<String> {
    // The messages the selection touches, in the order of the list, each
    // with its selected texts; and where they are in `rows`.
    let mut order: Vec<&str> = Vec::new();
    let mut found: std::collections::HashMap<&str, Vec<(usize, &Piece<'_>)>> = Default::default();
    for p in pieces.iter().filter(|p| !p.text.is_empty()) {
        let (id, block) = of_key(p.key)?;
        let list = found.entry(id).or_default();
        if list.is_empty() {
            order.push(id);
        }
        list.push((block, p));
    }
    let first = order.first()?;
    let last = order.last()?;
    let place = |id: &str| {
        rows.iter()
            .position(|r| said(r).is_some_and(|s| s.row.id == id))
    };
    let (from, to) = (place(first)?, place(last)?);
    // Name, time and text of each, and what is selected as it is.
    let mut parts: Vec<(String, String, String, String)> = Vec::new();
    for row in rows.get(from..=to.max(from))? {
        let Some(s) = said(row) else { continue };
        let m = s.row;
        let name_of = |id: &str| {
            m.names
                .get(id)
                .cloned()
                .unwrap_or_else(|| id.chars().take(8).collect())
        };
        let (text, selected) = match found.get(m.id.as_str()) {
            Some(list) => {
                // All of it is taken when every block that has text is.
                let blocks = m.blocks.len();
                let whole = list.iter().all(|(_, p)| p.whole)
                    && list.len() >= blocks.min(
                        m.blocks
                            .iter()
                            .filter(|b| !matches!(b, Block::Paragraph(n) | Block::Quote(n) if n.is_empty()))
                            .count(),
                    );
                let texts: Vec<&str> = list.iter().map(|(_, p)| p.text).collect();
                let selected = texts.join("\n");
                if whole {
                    let mut body = blocks_text(&m.blocks, &name_of);
                    if tidy(&body).is_empty() {
                        body = files_label(&s.files);
                    }
                    (body, selected)
                } else {
                    (selected.clone(), selected)
                }
            }
            // A message the selection runs over without a text of its own
            // to take: the files it carries, as they are named.
            None if from < to && !has_text(m) && !s.files.is_empty() => {
                let label = files_label(&s.files);
                (label.clone(), label)
            }
            None => continue,
        };
        parts.push((m.name.clone(), m.time.clone(), tidy(&text), selected));
    }
    parts.retain(|p| !p.2.is_empty());
    let out = match parts.as_slice() {
        [(_, _, _, selected)] => selected.clone(),
        many => many
            .iter()
            .map(|(name, time, text, _)| format!("{name} ({time}): {text}"))
            .collect::<Vec<_>>()
            .join("\n"),
    };
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::super::chat::FileView;
    use super::super::markup;
    use super::*;
    use std::rc::Rc;

    fn msg(id: &str, name: &str, time: &str, text: &str) -> MsgRow {
        MsgRow {
            id: id.into(),
            name: name.into(),
            time: time.into(),
            blocks: Rc::new(markup::parse(text)),
            ..MsgRow::default()
        }
    }

    fn file(name: &str) -> FileView {
        FileView {
            hash: "a".repeat(64),
            name: name.into(),
            size: 1,
            mime: "text/plain".into(),
            thumb: None,
            width: None,
            height: None,
            spoiler: false,
            removed: false,
            picture: None,
            failed: false,
            filed: None,
            ends: None,
            played: None,
        }
    }

    /// Every text of a message as a piece: all of it selected.
    fn all(m: &MsgRow) -> Vec<(String, String)> {
        m.blocks
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let text = match b {
                    Block::Pre(t) => t.clone(),
                    Block::Paragraph(n) | Block::Quote(n) => {
                        blocks_text(&[Block::Paragraph(n.clone())], &|_| String::new())
                    }
                };
                (format!("p-{}-{i}", m.id), text)
            })
            .collect()
    }

    fn pieces<'a>(list: &'a [(String, String, bool)]) -> Vec<Piece<'a>> {
        list.iter()
            .map(|(k, t, whole)| Piece {
                key: k,
                text: t,
                whole: *whole,
            })
            .collect()
    }

    fn whole_of(m: &MsgRow) -> Vec<(String, String, bool)> {
        all(m).into_iter().map(|(k, t)| (k, t, true)).collect()
    }

    #[test]
    fn a_selection_over_messages_is_a_line_a_message() {
        let a = msg("a", "Mo", "10:00", "hello **there**");
        let b = msg(
            "b",
            "Ines",
            "10:01",
            "> a quote\n> of two lines\nanswer\n```\ncode\n```",
        );
        let rows = vec![Row::Msg(Rc::new(a)), Row::Msg(Rc::new(b))];
        let (Row::Msg(a), Row::Msg(b)) = (&rows[0], &rows[1]) else {
            unreachable!()
        };
        let mut list = whole_of(a);
        list.extend(whole_of(b));
        assert_eq!(
            copied(&rows, &pieces(&list)).unwrap(),
            "Mo (10:00): hello there\nInes (10:01): > a quote\n> of two lines\nanswer\ncode"
        );
    }

    #[test]
    fn what_is_selected_in_one_message_is_copied_as_it_is() {
        let a = msg("a", "Mo", "10:00", "hello there");
        let rows = vec![Row::Msg(Rc::new(a))];
        let list = [("p-a-0".to_owned(), "ello th".to_owned(), false)];
        assert_eq!(copied(&rows, &pieces(&list)).unwrap(), "ello th");
        // All of it too: no name and no time.
        let list = [("p-a-0".to_owned(), "hello there".to_owned(), true)];
        assert_eq!(copied(&rows, &pieces(&list)).unwrap(), "hello there");
        // Of several blocks, what is seen of them; code with its spaces.
        let b = msg("b", "Mo", "10:00", "> quoted\n```\n  a\n\n\n  b\n```");
        let rows = vec![Row::Msg(Rc::new(b))];
        let Row::Msg(b) = &rows[0] else {
            unreachable!()
        };
        assert_eq!(
            copied(&rows, &pieces(&whole_of(b))).unwrap(),
            "quoted\n  a\n\n\n  b"
        );
    }

    #[test]
    fn a_message_taken_in_part_among_others_has_its_name_too() {
        let a = msg("a", "Mo", "10:00", "first message");
        let b = msg("b", "Ines", "10:01", "second");
        let rows = vec![Row::Msg(Rc::new(a)), Row::Msg(Rc::new(b))];
        let list = [
            ("p-a-0".to_owned(), "message".to_owned(), false),
            ("p-b-0".to_owned(), "sec".to_owned(), false),
        ];
        assert_eq!(
            copied(&rows, &pieces(&list)).unwrap(),
            "Mo (10:00): message\nInes (10:01): sec"
        );
    }

    #[test]
    fn files_alone_are_named_and_a_quote_of_a_part_has_no_mark() {
        let a = msg("a", "Mo", "10:00", "before");
        let mut f = msg("f", "Ines", "10:01", "");
        let mut g = msg("g", "Ines", "10:02", "");
        f.files = vec![file("cat.png")];
        g.files = vec![file("a.txt"), file("b.txt")];
        let c = msg("c", "Mo", "10:03", "> quoted\nafter");
        let rows = vec![
            Row::Msg(Rc::new(a)),
            Row::Msg(Rc::new(f)),
            Row::Msg(Rc::new(g)),
            Row::Msg(Rc::new(c)),
        ];
        let list = [
            ("p-a-0".to_owned(), "before".to_owned(), true),
            // Of the last, only the quote's text, a part.
            ("p-c-0".to_owned(), "quoted".to_owned(), false),
        ];
        assert_eq!(
            copied(&rows, &pieces(&list)).unwrap(),
            "Mo (10:00): before\nInes (10:01): 📎 cat.png\nInes (10:02): 📎 2 files\nMo (10:03): quoted"
        );
    }

    #[test]
    fn mentions_read_as_names_and_nothing_is_nothing() {
        let id = "ab".repeat(32);
        let mut a = msg("a", "Mo", "10:00", &format!("hi <@{id}>!\n\n\n\nbye  "));
        a.names.insert(id, "Ines".into());
        let b = msg("b", "Mo", "10:01", "yes");
        let rows = vec![Row::Msg(Rc::new(a)), Row::Msg(Rc::new(b))];
        let (Row::Msg(a), Row::Msg(b)) = (&rows[0], &rows[1]) else {
            unreachable!()
        };
        let mut list = whole_of(a);
        list.extend(whole_of(b));
        assert_eq!(
            copied(&rows, &pieces(&list)).unwrap(),
            "Mo (10:00): hi @Ines!\n\nbye\nMo (10:01): yes"
        );
        assert_eq!(copied(&rows, &[]), None);
        // A key that is no message's is not copied from.
        let list = [("x-a".to_owned(), "t".to_owned(), true)];
        assert_eq!(copied(&rows, &pieces(&list)), None);
    }

    #[test]
    fn what_is_tidied_is_tidied_as_the_web_tidies() {
        assert_eq!(tidy("a  \r\nb\t\n\n\n\nc\n"), "a\nb\n\nc");
        assert_eq!(tidy("  \n x "), "x");
        assert_eq!(tidy(""), "");
    }
}
