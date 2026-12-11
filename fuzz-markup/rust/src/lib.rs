//! The native client's markup parser, compiled from where it lives, and
//! what the targets check about what it gives.

#[allow(dead_code)]
#[path = "../../../native/src/ui/markup.rs"]
pub mod markup;

use markup::{Block, Inline};
use serde_json::{Value, json};

/// The tree as the web client's `parseMarkup` writes it, so the two can be
/// compared as JSON (`link` carries `text` and `href`, both the address).
pub fn to_json(blocks: &[Block]) -> Value {
    fn inl(nodes: &[Inline]) -> Value {
        Value::Array(
            nodes
                .iter()
                .map(|n| match n {
                    Inline::Text(t) => json!({"t": "text", "text": t}),
                    Inline::Link(t) => json!({"t": "link", "text": t, "href": t}),
                    Inline::Code(t) => json!({"t": "code", "text": t}),
                    Inline::Mention(id) => json!({"t": "mention", "id": id}),
                    Inline::Bold(c) => json!({"t": "b", "c": inl(c)}),
                    Inline::Italic(c) => json!({"t": "i", "c": inl(c)}),
                    Inline::Spoiler(c) => json!({"t": "spoiler", "c": inl(c)}),
                })
                .collect(),
        )
    }
    Value::Array(
        blocks
            .iter()
            .map(|b| match b {
                Block::Paragraph(c) => json!({"t": "p", "c": inl(c)}),
                Block::Quote(c) => json!({"t": "quote", "c": inl(c)}),
                Block::Pre(t) => json!({"t": "pre", "text": t}),
            })
            .collect(),
    )
}

/// The bytes of text a tree shows (a mention counts as its key).
pub fn shown_len(blocks: &[Block]) -> usize {
    fn inl(nodes: &[Inline]) -> usize {
        nodes
            .iter()
            .map(|n| match n {
                Inline::Text(t) | Inline::Link(t) | Inline::Code(t) | Inline::Mention(t) => t.len(),
                Inline::Bold(c) | Inline::Italic(c) | Inline::Spoiler(c) => inl(c),
            })
            .sum()
    }
    blocks
        .iter()
        .map(|b| match b {
            Block::Paragraph(c) | Block::Quote(c) => inl(c),
            Block::Pre(t) => t.len(),
        })
        .sum()
}

/// Every link in a tree.
pub fn links(blocks: &[Block]) -> Vec<String> {
    fn inl(nodes: &[Inline], out: &mut Vec<String>) {
        for n in nodes {
            match n {
                Inline::Link(t) => out.push(t.clone()),
                Inline::Bold(c) | Inline::Italic(c) | Inline::Spoiler(c) => inl(c, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for b in blocks {
        if let Block::Paragraph(c) | Block::Quote(c) = b {
            inl(c, &mut out);
        }
    }
    out
}

/// The depth of marks in a tree.
pub fn depth(blocks: &[Block]) -> usize {
    fn inl(nodes: &[Inline]) -> usize {
        nodes
            .iter()
            .map(|n| match n {
                Inline::Bold(c) | Inline::Italic(c) | Inline::Spoiler(c) => 1 + inl(c),
                _ => 0,
            })
            .max()
            .unwrap_or(0)
    }
    blocks
        .iter()
        .map(|b| match b {
            Block::Paragraph(c) | Block::Quote(c) => inl(c),
            Block::Pre(_) => 0,
        })
        .max()
        .unwrap_or(0)
}

/// How much longer than the input what is shown may be: a link's host in
/// punycode (see `check`), with room to spare.
pub const GROWTH: usize = 8;

/// Everything the target holds the parser to, for one input. Panics (and
/// so tells the fuzzer) where it does not hold.
pub fn check(s: &str) {
    let blocks = markup::parse(s);
    let shown = shown_len(&blocks);
    // Nothing is shown that was not written, but for a host that is not
    // ASCII, which is shown as the browser goes to it (`xn--…`, `shown()`),
    // and that is longer than what was written: by 3.3 at most (`㍿`, four
    // characters of its own, in three bytes), so up to `GROWTH`.
    assert!(shown <= GROWTH * s.len(), "shown {shown} > {GROWTH} x input {}", s.len());
    assert!(depth(&blocks) <= 8, "marks nested deeper than MAX_DEPTH");
    for l in links(&blocks) {
        let lower = l.to_ascii_lowercase();
        assert!(
            lower.starts_with("http://") || lower.starts_with("https://"),
            "a link that is not http(s): {l:?}"
        );
        assert!(
            !l.chars().any(|c| c.is_whitespace() || "<>\"'`".contains(c)),
            "a link with a character that ends one: {l:?}"
        );
        // Written; or, in a text with letters that are not printable ASCII,
        // as `shown()` makes of them: a host in punycode, a control
        // character in the address as `%xx`.
        let plain = s
            .bytes()
            .all(|b| (0x20..0x7f).contains(&b) || matches!(b, b'\n' | b'\t' | b'\r'));
        assert!(
            s.contains(&l) || !plain,
            "a link that was not written: {l:?}"
        );
    }
    let p = markup::plain(s, &|id| id[..8].to_owned());
    assert!(p.len() <= GROWTH * s.len() + 16, "plain() grew: {} from {}", p.len(), s.len());
    for id in markup::mentions(s) {
        assert_eq!(id.len(), 64);
    }
    // The same text gives the same tree.
    assert_eq!(blocks, markup::parse(s));
}
