//! The small markdown subset messages are shown with, as the web client
//! reads it (`client/src/lib/markup.ts`): bold, italic, spoilers, code,
//! code blocks, quotes, links and mentions. The text on the wire is what
//! the author typed; this decides only how it is shown, as a tree of parts.
//!
//! A message is a server's to send and may be anything: the parse is
//! linear in the text apart from a bounded depth of nested marks, and
//! never indexes outside it.

/// A piece of a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inline {
    Text(String),
    Link(String),
    Code(String),
    /// A member pinged by key; shown with their current name.
    Mention(String),
    Bold(Vec<Inline>),
    Italic(Vec<Inline>),
    Spoiler(Vec<Inline>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Paragraph(Vec<Inline>),
    Quote(Vec<Inline>),
    Pre(String),
}

/// How deep marks nest before the rest is plain text.
const MAX_DEPTH: usize = 8;

const MARKS: [(&str, u8); 3] = [("**", b'b'), ("||", b's'), ("*", b'i')];

fn is_space(c: Option<char>) -> bool {
    c.is_none_or(char::is_whitespace)
}

/// The length of a bare http(s) address at the start of `text`, before
/// trailing punctuation, which is almost never part of it.
fn url_at(text: &str) -> Option<usize> {
    let lower = text.get(..8).map(str::to_ascii_lowercase);
    let scheme = match lower.as_deref() {
        Some(s) if s.starts_with("https://") => 8,
        _ => match text.get(..7).map(str::to_ascii_lowercase).as_deref() {
            Some("http://") => 7,
            _ => return None,
        },
    };
    let end = text[scheme..]
        .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '`'))
        .map_or(text.len(), |at| scheme + at);
    if end == scheme {
        return None;
    }
    let trimmed =
        text[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}', '*', '|']);
    // Nothing but a scheme and punctuation is no address.
    (trimmed.len() > scheme).then_some(trimmed.len())
}

/// The full address at the start of `text`, whatever it ends with: taken
/// whole before marks are looked for, so `*` in an address opens nothing.
fn url_span(text: &str) -> Option<usize> {
    url_at(text)?;
    let lower = text.get(..8).map(str::to_ascii_lowercase);
    let scheme = if lower.as_deref().is_some_and(|s| s.starts_with("https://")) {
        8
    } else {
        7
    };
    Some(
        text[scheme..]
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '`'))
            .map_or(text.len(), |at| scheme + at),
    )
}

/// Plain text with bare addresses made links.
fn linked(text: &str, out: &mut Vec<Inline>) {
    let mut plain = 0;
    let mut i = 0;
    let at_word = |i: usize| {
        text[..i]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric() && c != '_')
    };
    while i < text.len() {
        let rest = &text[i..];
        if rest.starts_with(['h', 'H'])
            && at_word(i)
            && let Some(len) = url_at(rest)
        {
            if i > plain {
                out.push(Inline::Text(text[plain..i].to_owned()));
            }
            out.push(Inline::Link(rest[..len].to_owned()));
            i += len;
            plain = i;
            continue;
        }
        i += rest.chars().next().map_or(1, char::len_utf8);
    }
    if plain < text.len() {
        out.push(Inline::Text(text[plain..].to_owned()));
    }
}

/// `<@` and 64 lowercase hex digits and `>`.
fn mention_at(text: &str) -> Option<&str> {
    let id = text.strip_prefix("<@")?.get(..64)?;
    let ok = id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    (ok && text.get(66..67) == Some(">")).then_some(id)
}

/// Where the span opened by `mark` at `from` closes.
fn closing(text: &str, mark: &str, from: usize) -> Option<usize> {
    let inner = from + mark.len();
    // An opening mark hugs the text it opens: `2 * 3` opens nothing.
    if is_space(text[inner..].chars().next()) {
        return None;
    }
    let first = inner + text[inner..].chars().next().map_or(1, char::len_utf8);
    let mut search = first;
    while let Some(found) = text.get(search..).and_then(|s| s.find(mark)) {
        let at = search + found;
        if !is_space(text[..at].chars().next_back()) {
            return Some(at);
        }
        search = at + 1;
        while !text.is_char_boundary(search) {
            search += 1;
        }
    }
    None
}

pub fn parse_inline(text: &str) -> Vec<Inline> {
    inline(text, 0)
}

fn inline(text: &str, depth: usize) -> Vec<Inline> {
    let mut out = Vec::new();
    let mut plain = 0;
    let mut i = 0;
    let flush = |to: usize, plain: usize, out: &mut Vec<Inline>| {
        if to > plain {
            linked(&text[plain..to], out);
        }
    };
    while i < text.len() {
        let rest = &text[i..];
        if rest.starts_with(['h', 'H'])
            && let Some(len) = url_span(rest)
        {
            i += len;
            continue;
        }
        if let Some(id) = mention_at(rest) {
            flush(i, plain, &mut out);
            out.push(Inline::Mention(id.to_owned()));
            i += 67;
            plain = i;
            continue;
        }
        if let Some(after) = rest.strip_prefix('`')
            && let Some(end) = after.find('`')
            && end > 0
        {
            flush(i, plain, &mut out);
            out.push(Inline::Code(after[..end].to_owned()));
            i += end + 2;
            plain = i;
            continue;
        }
        let mark = if depth < MAX_DEPTH {
            MARKS.iter().find(|(m, _)| rest.starts_with(m))
        } else {
            None
        };
        if let Some((m, kind)) = mark
            && let Some(end) = closing(text, m, i)
        {
            flush(i, plain, &mut out);
            let inner = inline(&text[i + m.len()..end], depth + 1);
            out.push(match kind {
                b'b' => Inline::Bold(inner),
                b's' => Inline::Spoiler(inner),
                _ => Inline::Italic(inner),
            });
            i = end + m.len();
            plain = i;
            continue;
        }
        i += match mark {
            Some((m, _)) => m.len(),
            None => rest.chars().next().map_or(1, char::len_utf8),
        };
    }
    flush(text.len(), plain, &mut out);
    out
}

/// The most of a message that is read. A server holds messages to 4000
/// characters; one that sends more has the rest shown as it is cut.
pub const MAX_TEXT: usize = 10_000;

pub fn parse(content: &str) -> Vec<Block> {
    let content = match content.char_indices().nth(MAX_TEXT) {
        Some((at, _)) => &content[..at],
        None => content,
    };
    let mut blocks = Vec::new();
    let lines: Vec<&str> = content.split('\n').collect();
    let mut run: Vec<&str> = Vec::new();
    let mut quoting = false;
    let flush = |run: &mut Vec<&str>, quoting: bool, blocks: &mut Vec<Block>| {
        if !run.is_empty() {
            let c = parse_inline(&run.join("\n"));
            blocks.push(if quoting {
                Block::Quote(c)
            } else {
                Block::Paragraph(c)
            });
            run.clear();
        }
    };
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if line.starts_with("```")
            && let Some(end) = (i + 1..lines.len()).find(|&j| lines[j].trim_end() == "```")
        {
            flush(&mut run, quoting, &mut blocks);
            // The rest of the opening line names a language; it is not shown.
            blocks.push(Block::Pre(lines[i + 1..end].join("\n")));
            i = end + 1;
            continue;
        }
        let quote = line.starts_with("> ") || line == ">";
        if quote != quoting {
            flush(&mut run, quoting, &mut blocks);
        }
        quoting = quote;
        run.push(if quote {
            line.get(2..).unwrap_or("")
        } else {
            line
        });
        i += 1;
    }
    flush(&mut run, quoting, &mut blocks);
    blocks
}

/// The text of a message without its marks, on one line, for previews and
/// notifications. Spoilers stay hidden.
pub fn plain(content: &str, name_of: &dyn Fn(&str) -> String) -> String {
    fn flat(nodes: &[Inline], name_of: &dyn Fn(&str) -> String, out: &mut String) {
        for n in nodes {
            match n {
                Inline::Text(t) | Inline::Link(t) | Inline::Code(t) => out.push_str(t),
                Inline::Mention(id) => {
                    out.push('@');
                    out.push_str(&name_of(id));
                }
                Inline::Bold(c) | Inline::Italic(c) => flat(c, name_of, out),
                Inline::Spoiler(_) => out.push_str("▒▒▒"),
            }
        }
    }
    let mut out = String::new();
    for b in parse(content) {
        if !out.is_empty() {
            out.push(' ');
        }
        match b {
            Block::Pre(t) => out.push_str(&t),
            Block::Paragraph(c) | Block::Quote(c) => flat(&c, name_of, &mut out),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Who a text mentions, each once, in order.
pub fn mentions(content: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = content;
    while let Some(at) = rest.find("<@") {
        rest = &rest[at..];
        if let Some(id) = mention_at(rest) {
            if !out.iter().any(|o| o == id) {
                out.push(id.to_owned());
            }
            rest = &rest[67..];
        } else {
            rest = &rest[2..];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::Block::*;
    use super::Inline::*;
    use super::*;

    fn text(s: &str) -> Inline {
        Text(s.into())
    }

    #[test]
    fn marks() {
        assert_eq!(
            parse_inline("a **b** *c* ||d|| `e`"),
            vec![
                text("a "),
                Bold(vec![text("b")]),
                text(" "),
                Italic(vec![text("c")]),
                text(" "),
                Spoiler(vec![text("d")]),
                text(" "),
                Code("e".into())
            ]
        );
        assert_eq!(parse_inline("2 * 3 * 4"), vec![text("2 * 3 * 4")]);
        assert_eq!(parse_inline("**open"), vec![text("**open")]);
        assert_eq!(parse_inline("``"), vec![text("``")]);
        assert_eq!(
            parse_inline("**bold *it***"),
            vec![Bold(vec![text("bold *it")]), text("*")]
        );
    }

    #[test]
    fn links_and_mentions() {
        let id = "a".repeat(64);
        assert_eq!(
            parse_inline(&format!("see https://x.org/a*b*, <@{id}>!")),
            vec![
                text("see "),
                Link("https://x.org/a*b".into()),
                text("*, "),
                Mention(id.clone()),
                text("!")
            ]
        );
        assert_eq!(parse_inline("http://"), vec![text("http://")]);
        assert_eq!(parse_inline("<@ABC>"), vec![text("<@ABC>")]);
        assert_eq!(mentions(&format!("<@{id}> <@{id}> <@x>")), vec![id]);
    }

    #[test]
    fn blocks() {
        assert_eq!(
            parse("a\n> q1\n> q2\n```rust\nlet x;\n```\nb"),
            vec![
                Paragraph(vec![text("a")]),
                Quote(vec![text("q1\nq2")]),
                Pre("let x;".into()),
                Paragraph(vec![text("b")])
            ]
        );
        assert_eq!(
            parse("```\nnever closed"),
            vec![Paragraph(vec![text("```\nnever closed")])]
        );
        assert_eq!(
            plain("**a**  ||b||\n`c`", &|id| id.into()),
            "a ▒▒▒ c".to_owned()
        );
    }

    #[test]
    fn anything_a_server_sends_is_read() {
        // Every char boundary, odd marks and deep nesting: no panic, and
        // nothing that takes long.
        let nasty = "*".repeat(5000) + &"|".repeat(5000) + &"**a".repeat(200) + "ü😀`<@";
        let _ = parse(&nasty);
        let deep = "*".repeat(100) + "x" + &"*".repeat(100);
        let _ = parse(&deep);
        for s in [
            "h",
            "ht",
            "https://ü",
            "> ",
            ">",
            "**ü**",
            "<@",
            "`ü`",
            "||😀||",
        ] {
            let _ = parse(s);
        }
        let started = std::time::Instant::now();
        let _ = parse(&"*a ".repeat(20_000));
        let _ = parse(&"**a ||b `".repeat(5_000));
        assert!(started.elapsed().as_secs() < 5);
    }
}
