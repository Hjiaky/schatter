//! The small markdown subset messages are shown with, as the web client
//! reads it (`client/src/lib/markup.ts`): bold, italic, spoilers, code,
//! code blocks, quotes, links and mentions. The text on the wire is what
//! the author typed; this decides only how it is shown, as a tree of parts.
//!
//! A message is a server's to send and may be anything: the parse is
//! linear in the text apart from a bounded depth of nested marks, and
//! never indexes outside it. Linear means that nothing is looked for
//! twice over the same text: where a mark's next closer is, and that a
//! code block has none, is remembered ([`Closers`], `parse`), or a message
//! of nothing but opening marks would cost its length squared, and the
//! log is parsed whenever it is laid out.

// Counts the places looked at where the parse could look twice, so that
// a test can hold it to the length of the text.
#[cfg(test)]
thread_local!(static LOOKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });

#[inline]
fn looked() {
    #[cfg(test)]
    LOOKS.with(|n| n.set(n.get() + 1));
}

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

/// Whitespace as both clients count it (`client/src/lib/markup.ts`):
/// Unicode's White_Space. One class for marks, addresses and fences.
fn space(c: char) -> bool {
    c.is_whitespace()
}

fn is_space(c: Option<char>) -> bool {
    c.is_none_or(space)
}

/// What changes the direction text is drawn in: overrides, embeddings,
/// isolates and marks. None is ever inside a link, where it would draw one
/// address as another (the web client's `BIDI`).
fn bidi(c: char) -> bool {
    matches!(c,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// What ends an address: whitespace, what usually stands around one, and a
/// change of direction (so `…/report\u{202E}fdp.exe` is no link past the
/// override). The same in both clients.
fn ends_address(c: char) -> bool {
    space(c) || matches!(c, '<' | '>' | '"' | '\'' | '`') || bidi(c)
}

/// The length of the scheme at the start of `text`, `http://` or
/// `https://` in any case.
fn scheme_at(text: &str) -> Option<usize> {
    if text
        .get(..8)
        .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
    {
        Some(8)
    } else if text
        .get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case("http://"))
    {
        Some(7)
    } else {
        None
    }
}

/// Whether a browser's URL parser takes the address `url` (the web client
/// asks `new URL`): the same parse, the WHATWG one, by the `url` crate. Its
/// scheme is `http` or `https`, as `scheme_at` found.
fn parses(url: &str) -> Option<url::Url> {
    url::Url::parse(url)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https"))
}

/// The length of a bare http(s) address at the start of `text`, before
/// trailing punctuation, which is almost never part of it.
fn url_at(text: &str) -> Option<usize> {
    scheme_at(text)?;
    let len = address_at(text)?.1;
    parses(&text[..len]).map(|_| len)
}

/// The address at the start of `text`: all of it up to what ends one, and
/// its length without trailing punctuation. None when nothing but
/// punctuation follows the scheme.
fn address_at(text: &str) -> Option<(usize, usize)> {
    let scheme = scheme_at(text)?;
    let end = text[scheme..]
        .find(ends_address)
        .map_or(text.len(), |at| scheme + at);
    let trimmed =
        text[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}', '*', '|']);
    (trimmed.len() > scheme).then_some((end, trimmed.len()))
}

/// The full address at the start of `text`, whatever it ends with: taken
/// whole before marks are looked for, so `*` in an address opens nothing.
/// As on the web, where it is an address at all (not `http://*****`).
fn url_span(text: &str) -> Option<usize> {
    address_at(text).map(|(span, _)| span)
}

/// Whether `i` starts a word of `text`: an address is one only there.
fn at_word(text: &str, i: usize) -> bool {
    text[..i]
        .chars()
        .next_back()
        .is_none_or(|c| !c.is_alphanumeric() && c != '_')
}

/// Plain text with bare addresses made links, while `budget` lasts. An
/// address is taken whole either way: an `h` inside it starts nothing.
fn linked(text: &str, out: &mut Vec<Inline>, budget: &mut usize) {
    let mut plain = 0;
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        if rest.starts_with(['h', 'H'])
            && at_word(text, i)
            && let Some((_, len)) = address_at(rest)
        {
            if *budget > 0 && url_at(rest).is_some() {
                if i > plain {
                    out.push(Inline::Text(text[plain..i].to_owned()));
                }
                out.push(Inline::Link(shown(&rest[..len])));
                *budget -= 1;
                plain = i + len;
            }
            i += len;
            continue;
        }
        i += rest.chars().next().map_or(1, char::len_utf8);
    }
    if plain < text.len() {
        out.push(Inline::Text(text[plain..].to_owned()));
    }
}

/// Where the host of the address `url` is: after the scheme and any
/// `user@`, up to a port, a path, a query or a fragment.
fn host_range(url: &str) -> Option<std::ops::Range<usize>> {
    let scheme = scheme_at(url)?;
    let after = &url[scheme..];
    let authority = &after[..after.find(['/', '?', '#', '\\']).unwrap_or(after.len())];
    let start = scheme + authority.rfind('@').map_or(0, |at| at + 1);
    let host_port = &url[start..scheme + authority.len()];
    let len = if host_port.starts_with('[') {
        host_port.find(']').map_or(host_port.len(), |at| at + 1)
    } else {
        host_port.find(':').unwrap_or(host_port.len())
    };
    Some(start..start + len)
}

/// The address as it is shown (`linkLabel` of the web client): as typed,
/// except a host that is not plain ASCII, which is shown as the browser
/// goes to it (`xn--…`), so that `аpple.com` with a Cyrillic `а` does not
/// pass for `apple.com`.
pub fn shown(url: &str) -> String {
    let Some(start) = scheme_at(url) else {
        return url.to_owned();
    };
    let after = &url[start..];
    let end = start + after.find(['/', '?', '#', '\\']).unwrap_or(after.len());
    // Printable ASCII only: nothing to mistake.
    if url[start..end].bytes().all(|b| (0x21..=0x7e).contains(&b)) {
        return url.to_owned();
    }
    let Some(parsed) = parses(url) else {
        return url.to_owned();
    };
    let who = if parsed.username().is_empty() && parsed.password().is_none() {
        String::new()
    } else {
        match parsed.password() {
            Some(pass) => format!("{}:{pass}@", parsed.username()),
            None => format!("{}@", parsed.username()),
        }
    };
    let host = match (parsed.host_str(), parsed.port()) {
        (Some(h), Some(port)) => format!("{h}:{port}"),
        (Some(h), None) => h.to_owned(),
        (None, _) => return url.to_owned(),
    };
    format!("{}{who}{host}{}", &url[..start], &url[end..])
}

/// What a link opens: the address shown, with what may not stand in an
/// address written as `%xx` (a browser does the same), so that the window
/// does not refuse to open a link it drew.
pub fn target(url: &str) -> String {
    let path_from = host_range(url).map_or(url.len(), |r| r.end);
    let bytes = url.as_bytes();
    let mut out = String::with_capacity(url.len());
    for (i, c) in url.char_indices() {
        let hex = |at: usize| bytes.get(at).is_some_and(u8::is_ascii_hexdigit);
        match c {
            '\\' | '^' | '{' | '|' | '}' => out.push_str(&format!("%{:02X}", c as u32)),
            c if c.is_control() => {
                let mut bytes = [0u8; 4];
                for b in c.encode_utf8(&mut bytes).bytes() {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
            '[' | ']' if i >= path_from => out.push_str(&format!("%{:02X}", c as u32)),
            '%' if !(hex(i + 1) && hex(i + 2)) || url.get(i + 1..i + 3) == Some("00") => {
                out.push_str("%25")
            }
            c => out.push(c),
        }
    }
    out
}

/// `<@` and 64 lowercase hex digits and `>`.
fn mention_at(text: &str) -> Option<&str> {
    let id = text.strip_prefix("<@")?.get(..64)?;
    let ok = id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    (ok && text.get(66..67) == Some(">")).then_some(id)
}

/// The first place at or after `first` where `mark` can close a span: it
/// hugs the text it closes. Where that is does not depend on which
/// opening mark asks.
fn closer_from(text: &str, mark: &str, first: usize) -> Option<usize> {
    let mut search = first;
    while let Some(found) = text.get(search..).and_then(|s| s.find(mark)) {
        looked();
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

/// The most formatted pieces (links, mentions, code, bold, italic,
/// spoilers) one message makes, counted in order, a mark before what it
/// holds; past this the rest is text. The same in the web client
/// (`MAX_PIECES`).
pub const MAX_PIECES: usize = 100;

/// For each of [`MARKS`] in one text: from where its next closer was
/// last looked for, and where it was found. Every opening mark between
/// the two has the same closer, and after a search that found none there
/// is none for any later one, so the text is gone over once for each
/// mark however many open (`*a *a *a …` opens one at every word and
/// closes none).
#[derive(Default)]
struct Closers([Option<(usize, Option<usize>)>; MARKS.len()]);

/// Where the span opened by the mark `which` of [`MARKS`] at `from`
/// closes. Asked with `from` going up, as `inline` does, it costs the
/// length of the text in all.
fn closing(text: &str, which: usize, from: usize, known: &mut Closers) -> Option<usize> {
    let (mark, _) = MARKS.get(which)?;
    let inner = from + mark.len();
    // An opening mark hugs the text it opens: `2 * 3` opens nothing.
    if is_space(text.get(inner..)?.chars().next()) {
        return None;
    }
    let first = inner + text[inner..].chars().next().map_or(1, char::len_utf8);
    let slot = known.0.get_mut(which)?;
    if let Some((asked, found)) = *slot
        && asked <= first
        && found.is_none_or(|at| at >= first)
    {
        return found;
    }
    let found = closer_from(text, mark, first);
    *slot = Some((first, found));
    found
}

pub fn parse_inline(text: &str) -> Vec<Inline> {
    let mut budget = MAX_PIECES;
    inline(text, 0, &mut budget)
}

fn inline(text: &str, depth: usize, budget: &mut usize) -> Vec<Inline> {
    let mut out = Vec::new();
    let mut plain = 0;
    let mut i = 0;
    let mut known = Closers::default();
    let flush = |to: usize, plain: usize, out: &mut Vec<Inline>, budget: &mut usize| {
        if to > plain {
            linked(&text[plain..to], out, budget);
        }
    };
    while i < text.len() {
        looked();
        let rest = &text[i..];
        if rest.starts_with(['h', 'H'])
            && at_word(text, i)
            && let Some(len) = url_span(rest)
        {
            i += len;
            continue;
        }
        if *budget > 0
            && let Some(id) = mention_at(rest)
        {
            flush(i, plain, &mut out, budget);
            *budget = budget.saturating_sub(1);
            out.push(Inline::Mention(id.to_owned()));
            i += 67;
            plain = i;
            continue;
        }
        if *budget > 0
            && let Some(after) = rest.strip_prefix('`')
            && let Some(end) = after.find('`')
            && end > 0
        {
            flush(i, plain, &mut out, budget);
            *budget = budget.saturating_sub(1);
            out.push(Inline::Code(after[..end].to_owned()));
            i += end + 2;
            plain = i;
            continue;
        }
        let which = if depth < MAX_DEPTH && *budget > 0 {
            MARKS.iter().position(|(m, _)| rest.starts_with(m))
        } else {
            None
        };
        let mark = which.and_then(|which| MARKS.get(which));
        if let Some(which) = which
            && let Some((m, kind)) = mark
            && let Some(end) = closing(text, which, i, &mut known)
        {
            flush(i, plain, &mut out, budget);
            *budget = budget.saturating_sub(1);
            let inner = inline(&text[i + m.len()..end], depth + 1, budget);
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
    flush(text.len(), plain, &mut out, budget);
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
    // One budget for the whole message, all its blocks.
    let mut budget = MAX_PIECES;
    let mut flush = |run: &mut Vec<&str>, quoting: bool, blocks: &mut Vec<Block>| {
        if !run.is_empty() {
            let c = inline(&run.join("\n"), 0, &mut budget);
            blocks.push(if quoting {
                Block::Quote(c)
            } else {
                Block::Paragraph(c)
            });
            run.clear();
        }
    };
    // Whether a line that ends a code block was looked for and not found:
    // then there is none after any later line either, and a message of a
    // thousand lines that each open one is not gone through a thousand
    // times.
    let mut no_fence = false;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let fence = if line.starts_with("```") && !no_fence {
            let end = (i + 1..lines.len()).find(|&j| {
                looked();
                lines[j].trim_end() == "```"
            });
            no_fence = end.is_none();
            end
        } else {
            None
        };
        if let Some(end) = fence {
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
    plain_of(&parse(content), name_of)
}

/// As [`plain`], of what was parsed already: the blocks joined by a space,
/// as the web's `plainText` (a notification's body, the inbox).
pub fn plain_of(blocks: &[Block], name_of: &dyn Fn(&str) -> String) -> String {
    joined(blocks, name_of, " ")
}

/// A message on one line, as a reply quotes it: its blocks (paragraphs,
/// quotes, code) apart by " · ", so that where one ends is seen ("as it
/// stands · The answer", not "as it stands The answer"). The web joins
/// them with a space; this program differs on purpose.
pub fn preview_of(blocks: &[Block], name_of: &dyn Fn(&str) -> String) -> String {
    joined(blocks, name_of, " · ")
}

fn joined(blocks: &[Block], name_of: &dyn Fn(&str) -> String, apart: &str) -> String {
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
    let mut parts = Vec::new();
    for b in blocks {
        let mut out = String::new();
        match b {
            Block::Pre(t) => out.push_str(t),
            Block::Paragraph(c) | Block::Quote(c) => flat(c, name_of, &mut out),
        }
        let one = out.split_whitespace().collect::<Vec<_>>().join(" ");
        if !one.is_empty() {
            parts.push(one);
        }
    }
    parts.join(apart)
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

    // A reply's preview says where one block ends and the next starts;
    // the plain text of a notification stays the web's.
    #[test]
    fn a_preview_keeps_blocks_apart() {
        let blocks = parse("as it stands\n\n> The answer\n```\ncode\n```");
        let name = |id: &str| id.to_owned();
        assert_eq!(
            preview_of(&blocks, &name),
            "as it stands · The answer · code"
        );
        assert_eq!(plain_of(&blocks, &name), "as it stands The answer code");
        // Lines of one paragraph stay one; a quote and what follows not.
        assert_eq!(preview_of(&parse("a\n\n\n\nb"), &name), "a b");
        assert_eq!(preview_of(&parse("> a\nb"), &name), "a · b");
        assert_eq!(preview_of(&[], &name), "");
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

    // fix-09: R15-3, R23-1, R23-4, the parse is linear.

    /// The shapes that were quadratic, at the most that is read
    /// (`MAX_TEXT`): each a few milliseconds, where they were a tenth of a
    /// second built for release (and seconds as tests are built).
    #[test]
    fn marks_and_fences_that_never_close_cost_what_their_length_does() {
        // Spans that close at the end, around the rest: it is read again
        // inside each.
        let nested = format!("**a ||b *c {}c* b|| a**", "*a ".repeat(3_300));
        let shapes = [
            "*a ".repeat(3_333),
            "**a ".repeat(2_500),
            "||a ".repeat(2_500),
            "*a\n".repeat(3_333),
            "```x\n".repeat(2_000),
            nested,
        ];
        for shape in &shapes {
            assert!(shape.chars().count() <= MAX_TEXT + 10);
            // The fastest of three, so that a busy machine does not decide.
            let took = (0..3)
                .map(|_| {
                    let started = std::time::Instant::now();
                    let _ = parse(shape);
                    started.elapsed()
                })
                .min()
                .unwrap();
            assert!(
                took < std::time::Duration::from_millis(60),
                "{:?}…: {took:?}",
                &shape[..12]
            );
        }
        // What was read before is read the same.
        assert_eq!(
            parse_inline("*a *b* c*"),
            vec![Italic(vec![text("a *b")]), text(" c*")]
        );
        assert_eq!(
            parse_inline("*a *b *c d*"),
            vec![Italic(vec![text("a *b *c d")])]
        );
        assert_eq!(parse("```x\n```y\nz\n```"), vec![Pre("```y\nz".into())]);
        assert_eq!(
            parse("```a\n```\n```b\nc"),
            vec![Pre(String::new()), Paragraph(vec![text("```b\nc")])]
        );
    }

    // fix-09: R15-8, R15-11, R23-3, R23-5..8, links.

    /// What Rune's `open_url` refuses (`rune/src/open_url.rs`,
    /// `check_link`), as far as the characters of an address go.
    fn rune_refuses(url: &str) -> bool {
        let tail_from = host_range(url).map_or(url.len(), |r| r.end);
        let bytes = url.as_bytes();
        url.chars().any(|c| {
            c.is_whitespace()
                || c.is_control()
                || matches!(c, '\\' | '"' | '<' | '>' | '`' | '^' | '{' | '|' | '}')
        }) || url[tail_from..].contains(['[', ']'])
            || bytes.iter().enumerate().any(|(i, &b)| {
                b == b'%'
                    && !(bytes.get(i + 1).is_some_and(u8::is_ascii_hexdigit)
                        && bytes.get(i + 2).is_some_and(u8::is_ascii_hexdigit)
                        && url.get(i + 1..i + 3) != Some("00"))
            })
    }

    fn links(text: &str) -> Vec<String> {
        fn walk(nodes: &[Inline], out: &mut Vec<String>) {
            for n in nodes {
                match n {
                    Link(l) => out.push(l.clone()),
                    Bold(c) | Italic(c) | Spoiler(c) => walk(c, out),
                    _ => {}
                }
            }
        }
        let mut out = Vec::new();
        walk(&parse_inline(text), &mut out);
        out
    }

    #[test]
    fn every_link_drawn_can_be_opened() {
        for address in [
            "https://example.org/{id}",
            "https://x.org/a|b",
            "https://x.org/a^b\\c",
            "https://x.org/[1]",
            "https://x.org/100%",
            "https://x.org/a%00b",
            "https://x.org/%41",
        ] {
            let found = links(address);
            assert_eq!(found.len(), 1, "{address}: {found:?}");
            let opened = target(&found[0]);
            assert!(!rune_refuses(&opened), "{address} opens as {opened}");
        }
        assert_eq!(target("https://x.org/a|b"), "https://x.org/a%7Cb");
        assert_eq!(target("https://x.org/%41"), "https://x.org/%41");
    }

    #[test]
    fn a_link_cannot_be_turned_around_nor_pass_for_another_host() {
        // An override inside an address ends it: what follows is text.
        assert_eq!(
            parse_inline("https://evil.example/report\u{202E}fdp.exe"),
            vec![
                Link("https://evil.example/report".into()),
                text("\u{202E}fdp.exe")
            ]
        );
        // One before it is text, and the link holds none.
        let found = links("\u{202E}https://evil.example/moc.knab.www//:sptth");
        assert_eq!(found, vec!["https://evil.example/moc.knab.www//:sptth"]);
        for c in ['\u{2067}', '\u{200F}', '\u{2066}', '\u{061C}', '\u{202A}'] {
            for l in links(&format!("a{c}https://x.org/a{c}b{c}")) {
                assert!(!l.contains(c), "{l:?}");
            }
        }
        // A host with an override, or none at all, is no link (as `new URL`).
        assert!(links("http://\u{202E}x").is_empty());
        assert!(links("http://[").is_empty());
        assert!(links("http://x:port").is_empty());
        // A host of other letters than ASCII is shown as the browser is told.
        assert_eq!(
            links("https://\u{0430}pple.com/x"),
            vec!["https://xn--pple-43d.com/x"]
        );
        assert_eq!(
            links("http://Bücher.example:8080/"),
            vec!["http://xn--bcher-kva.example:8080/"]
        );
        assert_eq!(
            links("https://u@münchen.de"),
            vec!["https://u@xn--mnchen-3ya.de"]
        );
        assert_eq!(
            links("https://example.org/ä"),
            vec!["https://example.org/ä"]
        );
    }

    /// At most `MAX_PIECES` formatted pieces a message, across its blocks,
    /// a mark counted before what it holds; then the rest is text.
    #[test]
    fn a_message_makes_at_most_a_hundred_pieces() {
        fn count(nodes: &[Inline]) -> usize {
            nodes
                .iter()
                .map(|n| match n {
                    Text(_) => 0,
                    Bold(c) | Italic(c) | Spoiler(c) => 1 + count(c),
                    _ => 1,
                })
                .sum()
        }
        let blocks = parse(&("*a* `b` https://c.d ".repeat(50) + "\n> **e**\n```\nx\n```"));
        let pieces: usize = blocks
            .iter()
            .map(|b| match b {
                Paragraph(c) | Quote(c) => count(c),
                Pre(_) => 0,
            })
            .sum();
        assert_eq!(pieces, MAX_PIECES);
        // The quote came after the budget: its marks are text; the code
        // block is still one.
        assert!(blocks.contains(&Quote(vec![text("**e**")])));
        assert!(blocks.contains(&Pre("x".into())));
        // An outer mark counts before what it holds.
        let inner = format!("**{}**", "*a* ".repeat(200).trim_end());
        let got = parse_inline(&inner);
        assert_eq!(count(&got), MAX_PIECES);
    }

    #[test]
    fn links_are_found_as_the_web_client_finds_them() {
        // R23-7: whitespace is Unicode's (U+0085 is, U+FEFF is not), as
        // the web client now counts it.
        assert_eq!(links("http://x\u{85}y"), vec!["http://x"]);
        assert_eq!(links("http://x/\u{FEFF}y"), vec!["http://x/\u{FEFF}y"]);
        assert_eq!(parse_inline("*a\u{85}*"), vec![text("*a\u{85}*")]);
        // R23-8: an address is skipped whole where it is one, at the start
        // of a word; `http://*****` is none, and its marks count.
        assert_eq!(
            parse_inline("http://*****"),
            vec![text("http://"), Bold(vec![text("*")])]
        );
        assert_eq!(
            parse_inline("nhttp://x*|*"),
            vec![text("nhttp://x"), Italic(vec![text("|")])]
        );
    }

    /// How many places the parse of `content` looked at.
    fn looks(content: &str) -> usize {
        LOOKS.with(|n| n.set(0));
        let _ = parse(content);
        LOOKS.with(std::cell::Cell::get)
    }

    #[test]
    fn marks_that_open_and_never_close_cost_the_length_of_the_text() {
        // Each of these opens a span at every word, and none of them ever
        // closes: every closer there is follows a space. Read mark by mark
        // to the end, 3 300 marks are five million looks.
        let whole = |piece: &str| piece.repeat(MAX_TEXT / piece.chars().count());
        for piece in [
            "*a ",
            "**a ",
            "||a ",
            "*a **b ||c ",
            // Inside a span that does close, as deep as marks go.
            "x",
            // A code block opened on every line and closed on none.
            "```a\n",
            "```\n",
            // What is looked for in other ways, for good measure.
            "`a ",
            "` ",
            "http://!* ",
            "h*a ",
            "<@*a ",
            "> *a\n",
            "ü*😀 ",
        ] {
            let mut content = whole(piece);
            if piece == "x" {
                content = format!("**||*{}*||**", whole("**||*y *a **b ||c "));
            }
            let chars = content.chars().count();
            assert!(chars <= MAX_TEXT + 16);
            let looked = looks(&content);
            // Once for every character at each depth, and once more for
            // each of the three marks: nine deep, that is 36 a character
            // at the very most.
            assert!(
                looked <= 36 * chars.max(1),
                "{looked} looks for {chars} characters of {piece:?}"
            );
        }
        // Twice the text is twice the work, not four times.
        let (once, twice) = (looks(&"*a ".repeat(1000)), looks(&"*a ".repeat(2000)));
        assert!(twice <= 2 * once + 16, "{once} and then {twice}");
    }

    /// `closing` as it was before it remembered anything: the mark's
    /// closer looked for anew from every opening mark.
    fn closing_anew(text: &str, mark: &str, from: usize) -> Option<usize> {
        let inner = from + mark.len();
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

    #[test]
    fn what_is_remembered_of_closers_changes_no_answer() {
        // Texts of marks, letters and spaces, by a generator that gives
        // the same ones every time; every opening mark in each, in order
        // and with gaps, as `inline` asks.
        const PIECES: [&str; 10] = ["*", "*", "|", "|", "a", " ", "\n", "ü", "`", "**"];
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for round in 0..4000 {
            let len = 1 + (next() % 40) as usize;
            let text: String = (0..len)
                .map(|_| PIECES[(next() % PIECES.len() as u64) as usize])
                .collect();
            let skip = 1 + round % 3;
            let mut known = Closers::default();
            for (n, (from, _)) in text.char_indices().enumerate() {
                if n % skip != 0 {
                    continue;
                }
                for (which, (mark, _)) in MARKS.iter().enumerate() {
                    if text[from..].starts_with(mark) {
                        assert_eq!(
                            closing(&text, which, from, &mut known),
                            closing_anew(&text, mark, from),
                            "{mark} at {from} in {text:?}"
                        );
                    }
                }
            }
        }
    }

    // R24: one set of texts for both clients.

    /// The tree as the web client's `parseMarkup` writes it (`type` names
    /// are its), so that both can be compared as they are.
    fn as_web(blocks: &[Block]) -> serde_json::Value {
        use serde_json::{Value, json};
        fn inl(nodes: &[Inline]) -> Value {
            Value::Array(
                nodes
                    .iter()
                    .map(|n| match n {
                        Text(t) => json!({"t": "text", "text": t}),
                        Link(_) => json!({"t": "link"}),
                        Code(t) => json!({"t": "code", "text": t}),
                        Mention(id) => json!({"t": "mention", "id": id}),
                        Bold(c) => json!({"t": "b", "c": inl(c)}),
                        Italic(c) => json!({"t": "i", "c": inl(c)}),
                        Spoiler(c) => json!({"t": "spoiler", "c": inl(c)}),
                    })
                    .collect(),
            )
        }
        Value::Array(
            blocks
                .iter()
                .map(|b| match b {
                    Paragraph(c) => json!({"t": "p", "c": inl(c)}),
                    Quote(c) => json!({"t": "quote", "c": inl(c)}),
                    Pre(t) => json!({"t": "pre", "text": t}),
                })
                .collect(),
        )
    }

    /// The web tree with what only it holds taken out: a link's address (as
    /// typed there; here it is shown as the browser goes to it, which the
    /// vector's `links` say), and the empty text pieces and
    /// split runs of text that both draw as one.
    fn merged(v: &serde_json::Value) -> serde_json::Value {
        use serde_json::{Value, json};
        let Some(items) = v.as_array() else {
            return v.clone();
        };
        let mut out: Vec<Value> = Vec::new();
        for item in items {
            let mut item = item.clone();
            if let Some(c) = item.get("c") {
                item["c"] = merged(c);
            }
            if item["t"] == "link" {
                // Its address is compared as shown (`links`).
                item.as_object_mut().map(|o| o.remove("href"));
                item.as_object_mut().map(|o| o.remove("text"));
            }
            if item["t"] == "text" {
                let t = item["text"].as_str().unwrap_or("").to_owned();
                if t.is_empty() {
                    continue;
                }
                if let Some(last) = out.last_mut().filter(|l| l["t"] == "text") {
                    let both = format!("{}{t}", last["text"].as_str().unwrap_or(""));
                    *last = json!({"t": "text", "text": both});
                    continue;
                }
            }
            out.push(item);
        }
        Value::Array(out)
    }

    fn links_of(nodes: &[Inline], out: &mut Vec<String>) {
        for n in nodes {
            match n {
                Link(l) => out.push(l.clone()),
                Bold(c) | Italic(c) | Spoiler(c) => links_of(c, out),
                _ => {}
            }
        }
    }

    /// The addresses of a web tree, as typed.
    fn web_links(v: &serde_json::Value, out: &mut Vec<String>) {
        for n in v.as_array().into_iter().flatten() {
            if n["t"] == "link" {
                out.push(n["text"].as_str().unwrap_or("").to_owned());
            }
            web_links(&n["c"], out);
        }
    }

    /// Every text of `client/scripts/markup.vectors.json`, which the web
    /// client's check holds to what its parser makes (`markup.check.mjs`),
    /// is read here to the same blocks, the same links as they are shown
    /// and the same one-line preview.
    #[test]
    fn the_web_clients_vectors_read_the_same() {
        let file = include_str!("../../../client/scripts/markup.vectors.json");
        let vectors: Vec<serde_json::Value> = serde_json::from_str(file).expect("the vectors");
        assert!(vectors.len() > 500);
        let mut wrong = Vec::new();
        for v in &vectors {
            let input = v["input"].as_str().expect("an input");
            let blocks = parse(input);
            let want = merged(&v["blocks"]);
            let got = merged(&as_web(&blocks));
            let mut links = Vec::new();
            for b in &blocks {
                if let Paragraph(c) | Quote(c) = b {
                    links_of(c, &mut links);
                }
            }
            let want_links: Vec<String> = v["links"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|l| l.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            // `plain_of` is the web's `plainText`; the reply preview's
            // `preview_of` joins blocks with " · " where the web has a
            // space, on purpose, and is held to it alone (below).
            let plain = plain_of(&blocks, &|id| id.chars().take(8).collect());
            let want_plain = v["plain"].as_str().unwrap_or("");
            // A preview here says an address as it is shown, the web
            // client's as typed: they are compared where those are one.
            let same_plain = !links.iter().eq(want_links.iter()) || {
                let mut raw = Vec::new();
                web_links(&v["blocks"], &mut raw);
                raw != want_links || plain == want_plain
            };
            if got != want || links != want_links || !same_plain {
                wrong.push(format!(
                    "{input:?}\n  web    {want}\n  native {got}\n  links {want_links:?} / {links:?}\n  plain {want_plain:?} / {plain:?}"
                ));
            }
        }
        assert!(
            wrong.is_empty(),
            "{} of {} differ:\n{}",
            wrong.len(),
            vectors.len(),
            wrong
                .iter()
                .take(12)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        );
    }

    /// What odd Unicode and direction controls do to the parse: nothing
    /// panics at any cut of a text, no control is ever inside a link, and
    /// a long host of other than ASCII costs what its length does.
    #[test]
    fn odd_unicode_and_direction_controls_are_read_as_text() {
        let id = "b".repeat(64);
        let nasty = "**a\u{202E}b** ||\u{2067}x|| `\u{200F}c` <@ID> https://x.org/\u{202E}fdp \
             e\u{301}\u{301}\u{301} 👨\u{200D}👩\u{200D}👧 🇩🇪 \u{FEFF}\u{0}\u{85}\u{2028}\n\
             > \u{202B}q\n```\u{202E}\nx\u{202C}\n```\n\u{10FFFF}h\u{FFFD}"
            .replace("ID", &id);
        // Every prefix and every suffix of it, each at a char boundary.
        for (at, _) in nasty.char_indices().chain([(nasty.len(), ' ')]) {
            let _ = parse(&nasty[..at]);
            let _ = parse(&nasty[at..]);
            let _ = plain(&nasty[..at], &|id| id.into());
        }
        // No link holds a control that changes direction, whatever stands
        // before or inside it.
        for c in [
            '\u{061C}', '\u{200E}', '\u{200F}', '\u{202A}', '\u{202B}', '\u{202C}', '\u{202D}',
            '\u{202E}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
        ] {
            for text in [
                format!("{c}https://a.example/x{c}y{c}"),
                format!("**{c}https://a.example/x{c}**"),
                format!("||https://a.example{c}.evil.example||"),
                format!("https://{c}a.example"),
            ] {
                for l in links(&text) {
                    assert!(!l.contains(c), "{text:?} gives {l:?}");
                }
            }
        }
        // A host of ten thousand letters that are not ASCII, and many that
        // are short: read once, each.
        let long = format!("https://{}.example/", "ü".repeat(MAX_TEXT - 40));
        let many = "https://ü.example/ ".repeat(MAX_TEXT / 19);
        let started = std::time::Instant::now();
        let _ = parse(&long);
        let _ = parse(&many);
        let _ = parse(&format!(
            "https://{}.example",
            "ü.".repeat(MAX_TEXT / 2 - 10)
        ));
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "{:?}",
            started.elapsed()
        );
        // A link past the budget is text, and the rest is read.
        assert_eq!(parse_inline("\u{202E}"), vec![text("\u{202E}")]);
    }

    /// What the web client does not read as marks is read as it is typed
    /// here too: no strike-through, headings, lists, links in brackets,
    /// emoji codes, channels or roles, and no escapes (a backslash is a
    /// letter, and does not keep a `*` from opening a span).
    #[test]
    fn what_the_web_client_leaves_as_typed_is_left() {
        assert_eq!(
            parse_inline("\\*kept\\*"),
            vec![text("\\"), Italic(vec![text("kept\\")])]
        );
        for typed in [
            "~~strike~~",
            "# heading",
            "- item\n- item",
            "1. one\n2. two",
            "[label](https://a.example)",
            ":smile: :custom_name:",
            "#general @everyone @role",
            "_under_ __under__",
        ] {
            let got = parse(typed);
            let flat: String = got
                .iter()
                .map(|b| match b {
                    Paragraph(c) | Quote(c) => c
                        .iter()
                        .map(|n| match n {
                            Text(t) | Link(t) => t.clone(),
                            other => format!("{other:?}"),
                        })
                        .collect::<String>(),
                    Pre(t) => t.clone(),
                })
                .collect();
            // The link in brackets is a link only where its address is bare.
            if typed.starts_with('[') {
                assert_eq!(
                    got,
                    vec![Paragraph(vec![
                        text("[label]("),
                        Link("https://a.example".into()),
                        text(")")
                    ])]
                );
            } else {
                assert_eq!(flat, typed, "{typed:?}");
            }
        }
    }
}
