//! A message's text with its formatting (`Rich.svelte`) and its files
//! (`Attachments.svelte`). Everything is laid out as text runs and boxes;
//! nothing a message holds is read as anything but text.

use std::ops::Range;

use rune::{
    Color, Cursor, Cx, El, FileDialogOptions, Link, Span, SpanBox, SurfaceFit, Tx, col, el, rich,
    row, text,
};

use super::chat::{MessageMenu, MsgRow, Played, size};
use super::i18n::{t, tp};
use super::icons::icon;
use super::markup::{Block, Inline};
use super::parts::{self, Named, Reach};
use super::theme::*;
use super::time;
use super::viewer::{Save, ViewPic, Viewer, given};
use super::{Client, Dialog};
use crate::fetch::Wanted;

/// The line of running text: what the old window gave a text that named
/// none (the golden ratio of the size, in whole pixels).
pub(super) const LINE_M: f32 = 24.0;

/// What a stretch of text is.
#[derive(Clone, Default)]
struct Look {
    bold: bool,
    italic: bool,
    code: bool,
    mention: Option<bool>,
    /// Whom a mention names: a press on it opens their card.
    user: Option<String>,
    link: Option<String>,
    /// The key of a spoiler, and whether it was revealed.
    spoiler: Option<(String, bool)>,
}

struct Runs {
    text: String,
    pieces: Vec<(Range<usize>, Look)>,
    /// What was put in to lay the text out, not written: left out of what
    /// is copied.
    unwritten: Vec<Range<usize>>,
}

fn flatten(
    nodes: &[Inline],
    look: &Look,
    m: &MsgRow,
    key: &mut usize,
    prefix: &str,
    out: &mut Runs,
) {
    let push = |text: &str, look: Look, out: &mut Runs| {
        if text.is_empty() {
            return;
        }
        let start = out.text.len();
        out.text.push_str(text);
        out.pieces.push((start..out.text.len(), look));
    };
    for node in nodes {
        match node {
            Inline::Text(t) => push(t, look.clone(), out),
            Inline::Code(t) => push(
                t,
                Look {
                    code: true,
                    ..look.clone()
                },
                out,
            ),
            Inline::Link(url) => {
                // Isolated, left to right: a direction override in the
                // text before it cannot draw it as another address.
                let start = out.text.len();
                out.text.push('\u{2066}');
                out.unwritten.push(start..out.text.len());
                push(
                    url,
                    Look {
                        link: Some(url.clone()),
                        ..look.clone()
                    },
                    out,
                );
                let start = out.text.len();
                out.text.push('\u{2069}');
                out.unwritten.push(start..out.text.len());
            }
            Inline::Mention(id) => {
                let name = m
                    .names
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| id.chars().take(8).collect());
                // Isolated as an address is: a name a server made up may
                // hold a direction override that is never ended, and it
                // would turn the words after it around.
                let start = out.text.len();
                out.text.push('\u{2068}');
                out.unwritten.push(start..out.text.len());
                push(
                    &format!("@{name}"),
                    Look {
                        mention: Some(*id == m.me),
                        user: Some(id.clone()),
                        ..look.clone()
                    },
                    out,
                );
                let start = out.text.len();
                out.text.push('\u{2069}');
                out.unwritten.push(start..out.text.len());
            }
            Inline::Bold(c) => flatten(
                c,
                &Look {
                    bold: true,
                    ..look.clone()
                },
                m,
                key,
                prefix,
                out,
            ),
            Inline::Italic(c) => flatten(
                c,
                &Look {
                    italic: true,
                    ..look.clone()
                },
                m,
                key,
                prefix,
                out,
            ),
            Inline::Spoiler(c) => {
                *key += 1;
                let id = format!("{}:{prefix}:{key}", m.id);
                let revealed = m.revealed.contains(&id);
                flatten(
                    c,
                    &Look {
                        spoiler: Some((id, revealed)),
                        ..look.clone()
                    },
                    m,
                    key,
                    prefix,
                    out,
                );
            }
        }
    }
}

/// A paragraph or a quote as one piece of text with spans, where links
/// open and spoilers show when clicked. What is pressed is named by a
/// letter and what it is about: `o` and an address, `r` and a spoiler.
///
/// `colour` is the colour of its words (a quote's are in the second tone),
/// and `tail` what stands after its last word, smaller and fainter, and not
/// copied with it: "(edited)" on a row without a name (`edited_at`).
#[allow(clippy::too_many_arguments)]
fn paragraph(
    id: String,
    nodes: &[Inline],
    m: &MsgRow,
    prefix: &str,
    lead: Option<String>,
    colour: Color,
    tail: Option<String>,
    th: &Theme,
) -> El {
    let mut runs = Runs {
        text: String::new(),
        pieces: Vec::new(),
        unwritten: Vec::new(),
    };
    let mut key = 0;
    flatten(nodes, &Look::default(), m, &mut key, prefix, &mut runs);
    if runs.text.is_empty() {
        return el().h(4.0);
    }
    let mut spans = Vec::new();
    // Mentions and inline code: their ground, with a little room inside.
    let mut padded: Vec<(Range<usize>, Color)> = Vec::new();
    let mut links: Vec<(Range<usize>, String, Option<String>)> = Vec::new();
    // Spoilers are drawn as the web draws them: a box with round corners.
    // One box for a spoiler, however many pieces it is made of.
    let mut boxes: Vec<(Range<usize>, Color, String)> = Vec::new();
    let mut covered: Vec<Range<usize>> = Vec::new();
    for (range, look) in &runs.pieces {
        let mut span = Span::new(range.start, range.end);
        if look.bold {
            span = span.weight(BOLD);
        }
        if look.italic {
            span = span.italic();
        }
        if look.code {
            span = span.mono();
        }
        let mut background = look.code.then_some(th.fill);
        if let Some(mine) = look.mention {
            span = span.weight(MEDIUM);
            background = Some(if mine { th.accent_soft } else { th.fill });
        }
        let hidden = matches!(&look.spoiler, Some((_, false)));
        if let Some((key, revealed)) = &look.spoiler {
            let colour = if *revealed { th.fill } else { th.text_3 };
            match boxes.last_mut() {
                Some((r, _, k)) if r.end == range.start && k == key => r.end = range.end,
                _ => boxes.push((range.clone(), colour, key.clone())),
            }
        }
        if hidden {
            // Covered: the writing not drawn, the box over where it is;
            // a click shows it, and opens nothing.
            span = span.color(transparent());
            let id = format!("r{}", look.spoiler.as_ref().map_or("", |(k, _)| k.as_str()));
            match links.last_mut() {
                Some((r, last, _)) if r.end == range.start && *last == id => r.end = range.end,
                _ => links.push((range.clone(), id, None)),
            }
            covered.push(range.clone());
        } else {
            if let Some(background) = background {
                padded.push((range.clone(), background));
            }
            if let Some(user) = &look.user {
                links.push((range.clone(), format!("u{user}"), None));
            }
            if let Some(url) = &look.link {
                span = span.color(th.accent).underline(th.accent);
                // Opened as a browser would take it, so that the window
                // does not refuse a link it drew (`markup::target`).
                // Where it leads is said when the pointer rests on it.
                let opens = super::markup::target(url);
                links.push((range.clone(), format!("o{opens}"), Some(opens)));
            }
        }
        spans.push(span);
    }
    if let Some(tail) = tail {
        let start = runs.text.len();
        runs.text.push(' ');
        runs.text.push_str(&tail);
        let range = start..runs.text.len();
        spans.push(
            Span::new(start + 1, range.end)
                .size(FS_S)
                .color(quiet(m, th)),
        );
        runs.unwritten.push(range);
    }
    let pressable = !links.is_empty();
    let mut out = parts::keeps_selection(
        rich(runs.text, spans)
            .key(id)
            .font(TEXT_M.lh(LINE_M))
            .color(colour)
            .w_full(),
        th,
    )
    .span_boxes(
        boxes
            .into_iter()
            .map(|(range, colour, _)| (range, SpanBox::new().bg(colour).radius(RADIUS_XS)))
            .chain(padded.into_iter().map(|(range, colour)| {
                (range, SpanBox::new().bg(colour).pad(3.0).radius(RADIUS_XS))
            })),
    );
    for range in covered.into_iter().chain(runs.unwritten) {
        // What is covered is not handed out by copying either.
        out = out.uncopied(range);
    }
    if let Some(lead) = lead {
        // "Name (time): " where a selection takes the message with others
        // or all of it (`formatCopy`).
        out = out.copy_prefix(lead);
    }
    for (range, id, href) in links {
        let covered = id.starts_with('r');
        let link = Link::new(range, id);
        out = out.link(match href {
            Some(url) => link.help(url.clone()).href(url),
            // A spoiler is named for what a press does (`chat.spoiler.press`).
            None if covered => link.role("button").label(t("chat.spoiler.press")),
            None => link.role("button"),
        });
    }
    if pressable {
        out = out.on_link(|s: &mut Client, id: &str, tx| match pressed(id) {
            Some(Pressed::Open(url)) => {
                let _ = tx.open_url(url);
            }
            Some(Pressed::Reveal(key)) => {
                if s.revealed.insert(key.to_owned()) {
                    s.rebuild();
                }
            }
            Some(Pressed::Card(user)) => s.card_from_chat(user, tx),
            None => {}
        });
        let message = m.id.clone();
        out = out.on_link_secondary(move |s: &mut Client, id: &str, p, tx| match pressed(id) {
            Some(Pressed::Card(user)) => s.menu_from_chat(user, (p.x, p.y)),
            // A link's menu is its message's, with the link's entries.
            Some(Pressed::Open(url)) => s.open_message_menu(
                MessageMenu {
                    id: message.clone(),
                    link: Some(url.to_owned()),
                    ..MessageMenu::default()
                },
                (p.x, p.y),
                tx,
            ),
            _ => {}
        });
    }
    out
}

/// What a press on a stretch of a text does, by the id the stretch was
/// given: an address is opened, a spoiler shown, and a mention opens the
/// card of whom it names.
#[derive(Debug, PartialEq)]
enum Pressed<'a> {
    Open(&'a str),
    Reveal(&'a str),
    Card(&'a str),
}

fn pressed(id: &str) -> Option<Pressed<'_>> {
    match id.split_at_checked(1)? {
        ("o", url) => Some(Pressed::Open(url)),
        ("r", key) => Some(Pressed::Reveal(key)),
        ("u", user) => Some(Pressed::Card(user)),
        _ => None,
    }
}

/// The term whose explanation is open (`Term.svelte`). It opens when the
/// pointer is on the words or on the box (either keeps it open, as on the
/// web), when the words have the keys by Tab, and when they are pressed
/// (by the pointer or with Return or Space): then it stays until a press
/// elsewhere, Escape, or the keys moving on.
#[derive(Clone, Debug, PartialEq)]
pub struct TermHover {
    pub id: String,
    pub explanation: String,
    /// Where the words are, as the window's points `[left, top, width,
    /// height]`: the line the pointer or the press was on. Where the
    /// keyboard opened it, the words' own box, found as it is drawn.
    pub rect: Option<[f32; 4]>,
    pub on_term: bool,
    pub on_box: bool,
    /// The words have the keys, and by Tab or the arrow keys.
    pub focus: bool,
    /// Pressed open.
    pub pinned: bool,
}

impl TermHover {
    /// Whether the explanation is shown.
    pub fn shown(&self) -> bool {
        self.on_term || self.on_box || self.focus || self.pinned
    }
}

/// The margin the box keeps from the window's edges (`edge` in `Term.svelte`).
const TIP_EDGE: f32 = 8.0;
/// The widest the box is (`.tip`).
const TIP_WIDE: f32 = 288.0;

/// Where the box goes, as `Term.svelte`'s `place` does it: its left edge at
/// the words', but never past the window's sides; below the words, or above
/// them where there is no room below. `term` is the words' `[left, top,
/// width, height]`, `tip` the box's size and `window` the window's, in
/// points. The box's top left.
pub fn tip_place(term: [f32; 4], tip: [f32; 2], window: [f32; 2]) -> (f32, f32) {
    let [left, top, _, height] = term;
    let [width, tall] = tip;
    let at_left = left.min(window[0] - width - TIP_EDGE).max(TIP_EDGE);
    let below = top + height;
    let at_top = if below + tall + TIP_EDGE > window[1] {
        (top - tall).max(TIP_EDGE)
    } else {
        below
    };
    (at_left, at_top)
}

/// What the box measures before it has been drawn once: wrapped at
/// [`TIP_WIDE`], a line to every 40 characters or so.
fn tip_guess(explanation: &str) -> [f32; 2] {
    let chars = explanation.chars().count() as f32;
    let lines = (chars / 40.0).ceil().max(1.0);
    [TIP_WIDE.min(chars * 7.0 + 24.0), lines * 19.0 + 16.0]
}

impl Client {
    /// The open term's explanation (`.float.tip`): on the fill, held by its
    /// ring and shadow, below the words (above where there is no room) and
    /// over everything, a dialog too (so drawn from the window, not from
    /// inside the dialog).
    pub(super) fn term_view(&self, cx: &mut Cx<Client>) -> Option<El> {
        let h = self.term_hover.as_ref().filter(|h| h.shown())?;
        let th = &self.th;
        let id = h.id.clone();
        // Where the words are drawn now: what the keyboard opened has no
        // pointer to say, and follows the page when it scrolls.
        let rect = h
            .rect
            .or_else(|| cx.window_layout(&format!("{}-term", h.id)))?;
        let window = cx
            .window_layout("schatter")
            .map_or([f32::MAX, f32::MAX], |r| [r[2], r[3]]);
        let tip_key = format!("{}-tip", h.id);
        // The box as it was last drawn, or a guess for its first frame.
        let size = cx
            .layout_size(&tip_key)
            .filter(|s| s[0] > 0.0 && s[1] > 0.0)
            .unwrap_or_else(|| tip_guess(&h.explanation));
        let tip = parts::float(false, th)
            .key(tip_key)
            .on_hover_change(move |s: &mut Client, over, _| {
                if let Some(h) = s.term_hover.as_mut().filter(|h| h.id == id) {
                    h.on_box = over;
                }
            })
            .max_w(TIP_WIDE)
            .px(S3)
            .py(S2)
            .child(
                text(h.explanation.clone())
                    .font(TEXT_S.lh(19.0))
                    .color(th.text)
                    .wrap(),
            );
        // Kept inside the window, a margin from its edges: what stands
        // before the box gives way where the box would not fit.
        let (x, y) = tip_place(rect, size, window);
        Some(
            col()
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .padding(S2)
                .child(el().h((y - S2).max(0.0)).shrink())
                .child(row().child(el().w((x - S2).max(0.0)).shrink()).child(tip)),
        )
    }

    /// A term (`rich::term`) that knows whether it is open. It is the text
    /// itself, in the colour of running text: one that stands in quieter
    /// words is given their colour by `.color(..)`.
    pub(super) fn term(
        &self,
        id: &'static str,
        text: &str,
        explanation: String,
        font_size: f32,
        _cx: &mut Cx<Client>,
    ) -> El {
        term(id, text, explanation, font_size, &self.th)
    }

    /// A press that landed outside every term and explanation closes the
    /// one that is open, as the web's `pointerdown` on the window does.
    pub(super) fn term_press_outside(&mut self) {
        if self
            .term_hover
            .as_ref()
            .is_some_and(|h| !h.on_term && !h.on_box)
        {
            self.term_hover = None;
        }
    }
}

/// The explanation of `id` as it stands now, to be changed and put back;
/// one that is not that term's is a new one, with nothing yet open.
fn state_of<'a>(s: &'a mut Client, id: &'static str, explanation: &str) -> &'a mut TermHover {
    if s.term_hover.as_ref().is_none_or(|h| h.id != id) {
        s.term_hover = Some(TermHover {
            id: id.to_owned(),
            explanation: explanation.to_owned(),
            rect: None,
            on_term: false,
            on_box: false,
            focus: false,
            pinned: false,
        });
    }
    s.term_hover.as_mut().expect("set just above")
}

/// Words that need explaining (`Term.svelte`): a dashed line under them,
/// and while they are pointed at, pressed or have the keys their
/// explanation in a box below them (above, where there is no room), which
/// the pointer may move onto. `text` marks them as the web's words do,
/// between `<name>` and `</name>`; without a mark, all of it is the term.
fn term(id: &'static str, text: &str, explanation: String, font_size: f32, th: &Theme) -> El {
    let (plain, range) = marked(text);
    // `.term`'s `text-decoration: underline dotted`.
    let line = vec![Span::new(range.start, range.end).underline(th.text_3)];
    let (hover, focus, press) = (explanation.clone(), explanation.clone(), explanation);
    rich(plain, line)
        .dotted_underlines()
        .key(format!("{id}-term"))
        .font(text_of(font_size).lh((font_size * 1.618).round()))
        .color(th.text)
        .link(Link::new(range, id).role("note"))
        .link_cursor(Cursor::Default)
        .on_link_hover(move |s: &mut Client, over, rect, _| {
            let Some(rect) = rect.filter(|_| over.is_some()) else {
                // Left: closed unless the pointer went onto the box, or it
                // was pressed or has the keys; the box is heard of before
                // or after this.
                if let Some(h) = s.term_hover.as_mut().filter(|h| h.id == id) {
                    h.on_term = false;
                }
                return;
            };
            // Where the words start, one line down: the box's top left.
            let h = state_of(s, id, &hover);
            h.on_term = true;
            h.rect = Some(rect);
        })
        // Pressed by the pointer, or with Return or Space on the words.
        .on_link(move |s: &mut Client, _, tx| {
            let rect = tx.link_rect();
            let h = state_of(s, id, &press);
            h.pinned = true;
            h.rect = rect.or(h.rect);
            s.trace(|| format!("term {id} pressed"));
        })
        // Tab to the words opens it; the keys moving on closes it, as the
        // web's `onblur` does.
        .on_focus_change(move |s: &mut Client, focused, tx| {
            if focused && tx.focus_visible() {
                let h = state_of(s, id, &focus);
                h.focus = true;
                s.trace(|| format!("term {id} focused"));
            } else if !focused && let Some(h) = s.term_hover.as_mut().filter(|h| h.id == id) {
                h.focus = false;
                h.pinned = false;
                if !h.shown() {
                    s.term_hover = None;
                }
                s.trace(|| format!("term {id} let go"));
            }
        })
}

/// `text` without its mark, and where the marked words are in it.
fn marked(text: &str) -> (String, Range<usize>) {
    let found = text.find('<').and_then(|open| {
        let close = open + text[open..].find('>')?;
        let name = &text[open + 1..close];
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric()) {
            return None;
        }
        let end_tag = format!("</{name}>");
        let end = close + 1 + text[close + 1..].find(&end_tag)?;
        let plain = format!(
            "{}{}{}",
            &text[..open],
            &text[close + 1..end],
            &text[end + end_tag.len()..]
        );
        Some((plain, open..open + (end - close - 1)))
    });
    found.unwrap_or_else(|| (text.to_owned(), 0..text.len()))
}

/// The text of a message.
///
/// The texts of every message of the list are one selection (the list is
/// the group), so a selection spans messages; copied so, each message
/// reads "Name (time): text" on a line of its own, as the web client's
/// `formatCopy` has it. A part of one message is copied as it is.
pub fn blocks(m: &MsgRow, th: &Theme) -> El {
    let mut out = col().w_full();
    let mut lead = Some(format!("{} ({}): ", m.name, m.time));
    // "(edited)" at the end of the last words, where it goes there.
    let beside = m.beside();
    let inline = beside
        .is_some()
        .then(|| edited_at(m.head, m.blocked, &m.blocks))
        == Some(Edited::Inline);
    let last = m.blocks.len().saturating_sub(1);
    for (i, block) in m.blocks.iter().enumerate() {
        let id = format!("p-{}-{i}", m.id);
        let tail = (inline && i == last).then(|| beside.clone()).flatten();
        match block {
            Block::Paragraph(nodes) => {
                out = out.child(paragraph(
                    id,
                    nodes,
                    m,
                    &i.to_string(),
                    lead.take(),
                    th.text,
                    tail,
                    th,
                ));
            }
            Block::Quote(nodes) => {
                // The line at its left took room of its own: three pixels.
                // It is drawn in a tone that stays apart from the row's
                // own when the row is pointed at.
                out = out.child(
                    col()
                        .my(2.0)
                        .pl(S3 + 3.0)
                        .border_sides([0.0, 0.0, 0.0, 3.0], th.fill_hover)
                        .child(paragraph(
                            id,
                            nodes,
                            m,
                            &i.to_string(),
                            lead.take(),
                            th.text_2,
                            tail,
                            th,
                        )),
                );
            }
            Block::Pre(code) => {
                let copy = code.clone();
                let copied = format!("{}:copied:{i}", m.id);
                let mine = format!("{}:", m.id);
                let lead = lead.take();
                out = out.child(
                    col()
                        .hover_group()
                        .my(S1)
                        .padding(S3)
                        .radius(RADIUS_S)
                        .fill(th.fill)
                        // A hairline keeps its edge on a row pointed at.
                        .border(1.0, th.line())
                        .child(
                            // `0.92em` of the text, with its line height.
                            {
                                // Lines are not broken: a long one scrolls
                                // sideways (`overflow-x: auto`).
                                let code = text(code.clone())
                                    .font(text_of(14.0).mono().lh(23.0))
                                    .color(th.text)
                                    .nowrap();
                                let code = parts::keeps_selection(code, th);
                                col().w_full().scroll_x().child(match lead {
                                    Some(lead) => code.copy_prefix(lead),
                                    None => code,
                                })
                            },
                        )
                        .child(
                            el().key(format!("copy-{}-{i}", m.id))
                                .reachable()
                                .pin(None, None, Some(S1), Some(S1))
                                .px(S2)
                                .py(2.0)
                                .radius(RADIUS_XS)
                                .fill(th.surface)
                                .cursor(Cursor::Pointer)
                                .group_opacity(0.0, 1.0)
                                .child(
                                    text(if m.revealed.contains(&copied) {
                                        t("common.copied")
                                    } else {
                                        t("common.copy")
                                    })
                                    .font(TEXT_S)
                                    .color(th.text_2)
                                    .nowrap(),
                                )
                                .on_press_tx(move |s: &mut Client, tx| {
                                    // The button says so, as the web's
                                    // does, until another of the message's
                                    // blocks is copied.
                                    tx.copy(copy.clone());
                                    s.revealed.retain(|r| {
                                        !(r.starts_with(&mine) && r.contains(":copied:"))
                                    });
                                    s.revealed.insert(copied.clone());
                                    s.rebuild();
                                }),
                        ),
                );
            }
        }
    }
    out
}

/// Where a message says it was edited.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edited {
    /// Beside the time, on a row with the name.
    Head,
    /// At the end of its last words.
    Inline,
    /// On a line of its own: after a block of code, or under a message of
    /// files alone (or one hidden).
    Line,
}

/// Where "(edited)" goes on a message: [`Edited`].
pub fn edited_at(head: bool, blocked: bool, blocks: &[Block]) -> Edited {
    if head {
        return Edited::Head;
    }
    match blocks.last() {
        _ if blocked => Edited::Line,
        Some(Block::Paragraph(nodes) | Block::Quote(nodes)) if !nodes.is_empty() => Edited::Inline,
        _ => Edited::Line,
    }
}

/// Small words beside a message (its time, "(edited)", what it replies
/// to): in the third tone, and in the second where the row is lit, which
/// the third is too faint on.
pub fn quiet(m: &MsgRow, th: &Theme) -> Color {
    if m.ping || m.marked || m.editing {
        th.text_2
    } else {
        th.text_3
    }
}

/// What the viewer needs of a picture of a message, but its server.
#[derive(Clone)]
struct Shown {
    hash: String,
    thumb: Option<String>,
    name: String,
    size: u64,
    given: Option<(u32, u32)>,
}

impl Shown {
    fn of(&self, server: &crate::net::Key) -> ViewPic {
        ViewPic {
            whole: Wanted::Original {
                server: server.clone(),
                hash: self.hash.clone(),
                name: self.name.clone(),
            },
            preview: self.thumb.clone().map(|hash| Wanted::Thumb {
                server: server.clone(),
                hash,
            }),
            name: self.name.clone(),
            size: self.size,
            given: self.given,
            save: Save::File {
                server: server.clone(),
                hash: self.hash.clone(),
                size: self.size,
            },
        }
    }
}

/// The pictures of message `m` the viewer steps through: a covered
/// spoiler only once it was uncovered, as on the web.
fn pictures_of(m: &MsgRow) -> Vec<Shown> {
    m.files
        .iter()
        .filter(|f| {
            f.thumb.is_some()
                && f.mime.starts_with("image/")
                && !f.removed
                && !(f.spoiler && !m.revealed.contains(&format!("{}:{}", m.id, f.hash)))
        })
        .map(|f| Shown {
            hash: f.hash.clone(),
            thumb: f.thumb.clone(),
            name: f.name.clone(),
            size: f.size,
            given: given(f.width, f.height),
        })
        .collect()
}

/// The button on a tile that plays its file (`play`), or stops it where
/// it plays; none while it is on its way.
pub fn play_button(
    place: &str,
    id: &str,
    name: &str,
    played: Option<&Played>,
    th: &Theme,
    play: impl Fn(&mut Client) + 'static,
) -> Option<El> {
    match played {
        Some(Played::Checking) => None,
        Some(Played::Now(_)) => {
            let id = id.to_owned();
            Some(
                parts::icon_btn(format!("stop-{place}"), "x", false, th)
                    .named(tp("native.file.stop", &[("name", name)]))
                    .on_press(move |s: &mut Client| s.send(crate::net::Cmd::StopFile(id.clone()))),
            )
        }
        _ => Some(
            parts::icon_btn(format!("play-{place}"), "play", false, th)
                .named(tp("chat.file.play", &[("name", name)]))
                .on_press_tx(move |s: &mut Client, _| play(s)),
        ),
    }
}

/// The player of a file: a film (`view`) with its picture, a sound's
/// controls as wide as the tile, so that its seek bar is not shorter than
/// its volume.
pub fn player_box(
    place: &str,
    now: &super::film::Now,
    view: Option<super::film::FilmView>,
    th: &Theme,
) -> El {
    match view {
        Some(view) => super::film::film_box(place, now, view, th),
        None => row()
            .w(360.0)
            .px(S2)
            .py(S1)
            .radius(RADIUS_S)
            .fill(th.surface)
            .child(super::film::controls(place, now, false, None, th.text, th)),
    }
}

/// A file's tile under its player, as the web's, and why it did not play
/// below them.
pub fn with_player(
    player: Option<El>,
    film: bool,
    tile: El,
    played: Option<&Played>,
    th: &Theme,
) -> El {
    let failed = match played {
        Some(Played::Failed(why)) => Some(why.clone()),
        _ => None,
    };
    col()
        .max_w(if film && player.is_some() {
            super::film::FILM_W
        } else {
            360.0
        })
        .gap(S1)
        .children(player)
        .child(tile)
        .children(failed.map(|why| parts::small(why, th.danger).wrap()))
}

/// The files of a message: pictures as pictures, the rest as tiles.
pub fn files(m: &MsgRow, th: &Theme) -> El {
    let mut out = row().flex_wrap().gap(S2).pt(S1);
    // The pictures the viewer steps through: a covered spoiler only once
    // it was uncovered, as on the web.
    let pictures: std::rc::Rc<Vec<Shown>> = std::rc::Rc::new(pictures_of(m));
    for (i, f) in m.files.iter().enumerate() {
        if f.removed {
            out = out.child(parts::hint(
                format!(
                    "{} · {}",
                    f.name,
                    // Gone after its time, or taken away before.
                    t(if f.ends.is_some_and(|at| at <= time::now_ms()) {
                        "chat.file.expired"
                    } else {
                        "chat.file.removed"
                    })
                ),
                th,
            ));
            continue;
        }
        let key = format!("{}:{}", m.id, f.hash);
        let covered = f.spoiler && !m.revealed.contains(&key);
        if f.thumb.is_some() && f.mime.starts_with("image/") {
            // A box of at most 400 × 300 in the picture's shape.
            let (w, h) = match (f.width, f.height) {
                (Some(w), Some(h)) if w > 0 && h > 0 => {
                    let scale = (400.0 / w as f32).min(300.0 / h as f32).min(1.0);
                    ((w as f32 * scale).max(48.0), (h as f32 * scale).max(48.0))
                }
                _ => (300.0, 200.0),
            };
            let hash = f.hash.clone();
            let pictures = pictures.clone();
            let tile_key = format!("pic-{}-{i}", m.id);
            let opener = tile_key.clone();
            let mut tile = el()
                .key(tile_key)
                .role("button")
                .focusable(true)
                .press_on_return()
                .size(w, h)
                // The corners of a file's tile: one look for all files.
                .radius(RADIUS_S)
                .clip_rounded(RADIUS_S)
                .fill(th.fill)
                .cursor(Cursor::Pointer)
                .help(tp("chat.file.open", &[("name", &f.name)]))
                .label(if covered {
                    t("chat.spoiler.reveal")
                } else {
                    tp("chat.file.open", &[("name", &f.name)])
                });
            match &f.picture {
                Some(p) if !covered => {
                    tile = tile.child(el().size(w, h).pixels_fit(p, SurfaceFit::Fill));
                }
                // While it comes, and when it did not, the box says so.
                None if !covered => {
                    tile = tile.center().child(if f.failed {
                        parts::small(t("core.picture.notRead"), th.danger)
                            .wrap()
                            .padding(S2)
                    } else {
                        parts::hint(t("chat.loading"), th)
                    });
                }
                _ => {}
            }
            if covered {
                tile = tile.child(
                    el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                        .center()
                        .fill(th.media_scrim)
                        .child(parts::small(t("chat.spoiler.reveal"), th.on_media)),
                );
            }
            if !covered {
                // Its menu is its message's, with the picture's entries.
                let id = m.id.clone();
                tile = tile.on_secondary_press(move |s: &mut Client, p, tx| {
                    s.open_message_menu(
                        MessageMenu {
                            id: id.clone(),
                            picture: Some(i),
                            ..MessageMenu::default()
                        },
                        (p.x, p.y),
                        tx,
                    )
                });
            }
            out = out.child(tile.on_press_tx(move |s: &mut Client, tx| {
                if covered {
                    s.revealed.insert(key.clone());
                    s.rebuild();
                    return;
                }
                s.show_pictures(&pictures, &hash, opener.clone(), tx);
            }));
        } else {
            let (hash, name, fsize) = (f.hash.clone(), f.name.clone(), f.size);
            // A sound is played here, up to what is played (`sounds.rs`),
            // and a film up to what the web client checks and plays
            // (`film.rs`); what does not play says why once it was tried.
            let film = f.mime.starts_with("video/");
            let playable = !covered
                && if film {
                    f.size <= crate::film::FILM_BYTES as u64
                } else {
                    f.mime.starts_with("audio/") && f.size <= crate::sounds::CHAT_BYTES as u64
                };
            let now = match &f.played {
                Some(Played::Now(n)) if playable => Some(n.as_ref()),
                _ => None,
            };
            let mut about = col().shrink().min_w(0.0).child(
                text(if covered {
                    t("chat.spoiler")
                } else {
                    f.name.clone()
                })
                .font(TEXT_M.lh(LINE_M))
                .color(th.text)
                .min_w(0.0)
                .truncate(),
            );
            if let Some(filed) = f.filed.as_ref().filter(|_| !covered) {
                about = about.child(
                    parts::small(tp("chat.file.filedAs", &[("name", filed)]), th.text_3)
                        .truncate()
                        .key(format!("file-filed-{}-{i}", m.id)),
                );
            }
            // A covered file says its name once it is pressed, as a
            // covered picture shows itself.
            let base = if covered {
                let reveal = key.clone();
                row()
                    .key(format!("file-{}-{i}", m.id))
                    .cursor(Cursor::Pointer)
                    .help(t("chat.spoiler.reveal"))
                    .on_press(move |s: &mut Client| {
                        if s.revealed.insert(reveal.clone()) {
                            s.rebuild();
                        }
                    })
            } else {
                row()
            };
            // The web's `.tile`: on the surface, the size beside the name;
            // a hairline around it, or it would not be seen on the page
            // until the row is pointed at. (The icons have no film: a
            // film's tile shows a file.)
            let mut tile = base
                .center_y()
                .gap(S2)
                .px(S3)
                .py(S2)
                .max_w(360.0)
                .radius(RADIUS_S)
                .fill(if super::theme::LINES {
                    th.surface
                } else {
                    th.fill
                })
                .border(1.0, th.line())
                .child(icon(
                    if f.mime.starts_with("audio/") {
                        "music"
                    } else {
                        "file"
                    },
                    24.0,
                    th.text_3,
                ))
                .child(about)
                .child(parts::small(size(f.size), th.text_3));
            // Fetched, to be played or to be saved: said on the tile.
            if f.played == Some(Played::Checking) {
                tile = tile.child(
                    parts::small(t("chat.file.checking"), th.text_3)
                        .nowrap()
                        .key(format!("file-checking-{}-{i}", m.id)),
                );
            }
            let place = format!("{}-{i}", m.id);
            if playable {
                let file = crate::net::PlayFile {
                    id: key.clone(),
                    film,
                    server: String::new(),
                    hash: f.hash.clone(),
                    name: f.name.clone(),
                    size: f.size,
                };
                tile = tile.children(play_button(
                    &place,
                    &key,
                    &f.name,
                    f.played.as_ref(),
                    th,
                    move |s| {
                        if let Some((server, _)) = s.rows_for.clone() {
                            s.send(crate::net::Cmd::PlayFile(Some(crate::net::PlayFile {
                                server,
                                ..file.clone()
                            })));
                        }
                    },
                ));
            }
            let at = key.clone();
            tile = tile.child(
                parts::icon_btn(format!("dl-{}-{i}", m.id), "download", false, th)
                    .named(tp("chat.file.download", &[("name", &f.name)]))
                    .on_press_tx(move |s: &mut Client, tx| {
                        if let Some((server, _)) = s.rows_for.clone() {
                            s.save_file_of(
                                server,
                                hash.clone(),
                                name.clone(),
                                fsize,
                                at.clone(),
                                tx,
                            );
                        }
                    }),
            );
            let player = now.map(|n| {
                let view = film.then(|| super::film::FilmView {
                    id: key.clone(),
                    name: f.name.clone(),
                    size: f.size,
                    save: Save::File {
                        server: String::new(),
                        hash: f.hash.clone(),
                        size: f.size,
                    },
                });
                player_box(&place, n, view, th)
            });
            out = out.child(with_player(player, film, tile, f.played.as_ref(), th));
        }
    }
    // They go together: said once, under them.
    let ends = m.files.iter().find(|f| !f.removed).and_then(|f| f.ends);
    match ends {
        Some(at) => col().child(out).child(
            row()
                .center_y()
                .gap(S1)
                .pt(S1)
                .child(icon("timer", 14.0, th.text_3))
                .child(parts::hint(
                    tp("chat.file.until", &[("date", &time::full(at))]),
                    th,
                )),
        ),
        None => out,
    }
}

impl Client {
    /// Asks where to keep a file of `server`, and keeps it there.
    pub(super) fn save_file(
        &mut self,
        server: crate::net::Key,
        hash: String,
        name: String,
        size: u64,
        tx: &mut Tx,
    ) {
        self.save_file_of(server, hash, name, size, String::new(), tx);
    }

    /// Opens the viewer on picture `hash` of `pictures`, the keys going
    /// back to `opener` when it closes.
    fn show_pictures(&mut self, pictures: &[Shown], hash: &str, opener: String, tx: &mut Tx) {
        let Some((server, _)) = self.rows_for.clone() else {
            return;
        };
        let at = pictures.iter().position(|p| p.hash == hash).unwrap_or(0);
        let shown = pictures.iter().map(|p| p.of(&server)).collect();
        if let Some(viewer) = Viewer::new(shown, at) {
            self.trace(|| format!("viewer {at} of {}", pictures.len()));
            self.open(Dialog::Picture(viewer.from(opener)), tx);
        }
    }

    /// The viewer on picture `hash` of message `m`, from its menu.
    pub(super) fn view_picture(&mut self, m: &MsgRow, hash: &str, opener: String, tx: &mut Tx) {
        self.show_pictures(&pictures_of(m), hash, opener, tx);
    }

    /// [`Client::save_file`] for the file of a message in the list (`at`:
    /// `message:hash`), whose tile says it is being fetched, and if it
    /// could not be saved.
    pub(super) fn save_file_of(
        &mut self,
        server: crate::net::Key,
        hash: String,
        name: String,
        size: u64,
        at: String,
        tx: &mut Tx,
    ) {
        let dir = crate::fetch::downloads();
        let options = FileDialogOptions {
            directory: Some(dir),
            file_name: Some(crate::fetch::safe_name(&name)),
            ..Default::default()
        };
        tx.save_file(options, move |s: &mut Client, picked, _| {
            if let Some(to) = s.file_picked(picked) {
                if !at.is_empty() {
                    s.saving(name.clone(), at);
                }
                s.send(crate::net::Cmd::Download {
                    server,
                    hash,
                    name,
                    size,
                    to,
                });
            }
        });
    }
}

#[cfg(test)]
mod term_tests {
    use super::{Pressed, TermHover, marked, pressed, tip_guess, tip_place};

    #[test]
    fn the_box_goes_below_the_words_and_above_them_where_there_is_no_room() {
        // [left, top, width, height] of the words; the box; the window.
        let words = [100.0, 200.0, 80.0, 20.0];
        let tip = [288.0, 60.0];
        assert_eq!(tip_place(words, tip, [800.0, 600.0]), (100.0, 220.0));
        // No room below: above, its foot at the words' top.
        assert_eq!(tip_place(words, tip, [800.0, 270.0]), (100.0, 140.0));
        // Room neither way: the top margin holds it.
        assert_eq!(
            tip_place([100.0, 20.0, 80.0, 20.0], [288.0, 100.0], [800.0, 100.0]).1,
            8.0
        );
        // Never past the window's sides.
        assert_eq!(
            tip_place([700.0, 200.0, 80.0, 20.0], tip, [800.0, 600.0]).0,
            504.0
        );
        assert_eq!(
            tip_place([-30.0, 200.0, 80.0, 20.0], tip, [800.0, 600.0]).0,
            8.0
        );
        // A window narrower than the box: its left margin.
        assert_eq!(tip_place(words, tip, [200.0, 600.0]).0, 8.0);
        // What is not a number does not panic.
        let _ = tip_place([f32::NAN; 4], [f32::NAN; 2], [f32::MAX; 2]);
        assert!(tip_guess("a").iter().all(|n| *n > 0.0));
        assert!(tip_guess(&"long ".repeat(200))[1] > tip_guess("short")[1]);
    }

    #[test]
    fn an_explanation_is_shown_while_pointed_at_pressed_or_focused() {
        let mut h = TermHover {
            id: "t".into(),
            explanation: "e".into(),
            rect: None,
            on_term: false,
            on_box: false,
            focus: false,
            pinned: false,
        };
        assert!(!h.shown());
        for open in 0..4 {
            let mut h = h.clone();
            match open {
                0 => h.on_term = true,
                1 => h.on_box = true,
                2 => h.focus = true,
                _ => h.pinned = true,
            }
            assert!(h.shown(), "{open}");
        }
        h.on_term = true;
        h.pinned = true;
        h.on_term = false;
        assert!(h.shown(), "pressed open stays when the pointer leaves");
    }

    #[test]
    fn a_press_on_a_mention_opens_the_card_of_whom_it_names() {
        let user = "ab".repeat(32);
        assert_eq!(pressed(&format!("u{user}")), Some(Pressed::Card(&user)));
        // An address that starts like one is still an address, a spoiler
        // a spoiler, and anything else nothing.
        assert_eq!(
            pressed("ohttps://u.example/"),
            Some(Pressed::Open("https://u.example/"))
        );
        assert_eq!(pressed("rm1:0:1"), Some(Pressed::Reveal("m1:0:1")));
        assert_eq!(pressed(""), None);
        assert_eq!(pressed("x"), None);
        assert_eq!(pressed("é"), None);
    }

    #[test]
    fn a_term_is_found_by_its_mark() {
        let (plain, range) = marked("You are a <key>key</key> kept here.");
        assert_eq!(plain, "You are a key kept here.");
        assert_eq!(&plain[range], "key");
        let (plain, range) = marked("Public key");
        assert_eq!(&plain[range], "Public key");
        // Not a mark: kept as it is, all of it the term.
        let (plain, range) = marked("a < b and c > d");
        assert_eq!((plain.as_str(), range), ("a < b and c > d", 0..15));
    }
}
