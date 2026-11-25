//! A message's text with its formatting (`Rich.svelte`) and its files
//! (`Attachments.svelte`). Everything is laid out as text runs and boxes;
//! nothing a message holds is read as anything but text.

use std::ops::Range;

use gpui::{
    AnyElement, App, FontStyle, FontWeight, InteractiveText, IntoElement, SharedString, StyledText,
    TextRun, UnderlineStyle, WeakEntity, Window, div, img, prelude::*, px,
};

use super::chat::{MsgRow, size};
use super::i18n::{t, tp};
use super::icons::icon;
use super::markup::{Block, Inline};
use super::parts::{self, tip};
use super::theme::*;
use super::{Client, Dialog};
use crate::fetch::Wanted;

/// What a stretch of text is.
#[derive(Clone, Default)]
struct Look {
    bold: bool,
    italic: bool,
    code: bool,
    mention: Option<bool>,
    link: Option<String>,
    /// The key of a spoiler, and whether it was revealed.
    spoiler: Option<(String, bool)>,
}

struct Runs {
    text: String,
    pieces: Vec<(Range<usize>, Look)>,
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
            Inline::Link(url) => push(
                url,
                Look {
                    link: Some(url.clone()),
                    ..look.clone()
                },
                out,
            ),
            Inline::Mention(id) => {
                let name = m
                    .names
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| id.chars().take(8).collect());
                push(
                    &format!("@{name}"),
                    Look {
                        mention: Some(*id == m.me),
                        ..look.clone()
                    },
                    out,
                );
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

/// A paragraph or a quote as one piece of text with runs, where links
/// open and spoilers show when clicked.
fn paragraph(
    id: SharedString,
    nodes: &[Inline],
    m: &MsgRow,
    prefix: &str,
    this: WeakEntity<Client>,
    window: &mut Window,
    cx: &App,
) -> AnyElement {
    let th = theme(cx).clone();
    let mut runs = Runs {
        text: String::new(),
        pieces: Vec::new(),
    };
    let mut key = 0;
    flatten(nodes, &Look::default(), m, &mut key, prefix, &mut runs);
    if runs.text.is_empty() {
        return div().h(px(4.)).into_any_element();
    }
    let base = window.text_style().font();
    let mut text_runs = Vec::new();
    let mut clicks: Vec<(Range<usize>, Click)> = Vec::new();
    // Spoilers are drawn as the web draws them: a box with round corners,
    // as tall as the letters (a run's own background fills the line and
    // has square corners).
    let mut boxes: Vec<(Range<usize>, gpui::Hsla)> = Vec::new();
    for (range, look) in &runs.pieces {
        let mut font = base.clone();
        if look.bold {
            font.weight = FontWeight::BOLD;
        }
        if look.italic {
            font.style = FontStyle::Italic;
        }
        if look.code {
            font.family = th.mono.clone();
        }
        let mut color = th.text;
        let mut background = None;
        let mut underline = None;
        if look.code {
            background = Some(th.fill);
        }
        if let Some(mine) = look.mention {
            font.weight = FontWeight::MEDIUM;
            background = Some(if mine { th.accent_soft } else { th.fill });
        }
        if let Some(url) = &look.link {
            color = th.accent;
            underline = Some(UnderlineStyle {
                thickness: px(1.),
                color: Some(th.accent),
                wavy: false,
            });
            clicks.push((range.clone(), Click::Open(url.clone())));
        }
        if let Some((key, revealed)) = &look.spoiler {
            if *revealed {
                boxes.push((range.clone(), th.fill));
            } else {
                // Covered: the writing not drawn, the box over where it is.
                color = parts_transparent();
                background = None;
                boxes.push((range.clone(), th.text_3));
                underline = None;
                clicks.retain(|(r, _)| r != range);
                clicks.push((range.clone(), Click::Reveal(key.clone())));
            }
        }
        text_runs.push(TextRun {
            len: range.len(),
            font,
            color,
            background_color: background,
            underline,
            strikethrough: None,
        });
    }
    let text = runs.text.clone();
    let styled = StyledText::new(SharedString::from(runs.text)).with_runs(text_runs);
    let under = (!boxes.is_empty()).then(|| {
        let layout = styled.layout().clone();
        let font_size = window.text_style().font_size.to_pixels(window.rem_size());
        spoiler_boxes(layout, text, boxes, font_size)
    });
    if clicks.is_empty() {
        return div()
            .relative()
            .w_full()
            .children(under)
            .child(styled)
            .into_any_element();
    }
    let ranges: Vec<Range<usize>> = clicks.iter().map(|(r, _)| r.clone()).collect();
    let actions: Vec<Click> = clicks.into_iter().map(|(_, c)| c).collect();
    div()
        .relative()
        .w_full()
        .children(under)
        .child(
            InteractiveText::new(id, styled).on_click(ranges, move |ix, _, cx| {
                match actions.get(ix) {
                    Some(Click::Open(url)) => cx.open_url(url),
                    Some(Click::Reveal(key)) => {
                        let key = key.clone();
                        let _ = this.update(cx, |this, cx| {
                            this.revealed.insert(key);
                            this.rebuild();
                            cx.notify();
                        });
                    }
                    None => {}
                }
            }),
        )
        .into_any_element()
}

fn parts_transparent() -> gpui::Hsla {
    super::parts::transparent()
}

/// Where `range` of `text` lies in `layout`, a piece for each line: its
/// top left and its right end. Asked while painting, once laid out.
fn segments(
    layout: &gpui::TextLayout,
    text: &str,
    range: &Range<usize>,
    font_size: gpui::Pixels,
) -> Vec<(gpui::Point<gpui::Pixels>, gpui::Pixels)> {
    // Where a line ends, the last sign's own width is not known from
    // positions: about half of the size.
    let last = font_size * 0.55;
    let ends = text
        .get(range.clone())
        .map(|s| s.char_indices().map(|(i, _)| range.start + i))
        .into_iter()
        .flatten()
        .chain(std::iter::once(range.end));
    let mut points = ends.filter_map(|i| layout.position_for_index(i));
    let Some(mut from) = points.next() else {
        return Vec::new();
    };
    let mut to = from;
    let mut out = Vec::new();
    for p in points {
        if p.y != from.y {
            out.push((from, to.x + last));
            from = p;
        }
        to = p;
    }
    out.push((from, to.x));
    out
}

/// Boxes with round corners behind `boxes`' ranges of `text`, laid out in
/// `layout`: one for each line a range lies on, as tall as the letters and
/// in the middle of the line. Painted before the text, so behind it.
fn spoiler_boxes(
    layout: gpui::TextLayout,
    text: String,
    boxes: Vec<(Range<usize>, gpui::Hsla)>,
    font_size: gpui::Pixels,
) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            let line = layout.line_height();
            let height = (font_size * 1.34).min(line);
            for (range, colour) in &boxes {
                for (from, right) in segments(&layout, &text, range, font_size) {
                    let top = from.y + (line - height) / 2.;
                    let bounds = gpui::Bounds::new(
                        gpui::point(from.x, top),
                        gpui::size((right - from.x).max(px(2.)), height),
                    );
                    window.paint_quad(gpui::fill(bounds, *colour).corner_radii(RADIUS_XS));
                }
            }
        },
    )
    .absolute()
    .inset_0()
}

/// The term whose explanation is open (`Term.svelte`): where its box goes,
/// and whether the pointer is on the words or on the box (either keeps it
/// open, as on the web).
#[derive(Clone, Debug, PartialEq)]
pub struct TermHover {
    pub id: SharedString,
    pub explanation: SharedString,
    pub at: gpui::Point<gpui::Pixels>,
    pub on_term: bool,
    pub on_box: bool,
}

impl Client {
    /// The open term's explanation (`.float.tip`): on the fill, held by its
    /// ring and shadow, below the words and over everything, a dialog too
    /// (so drawn from the window, not from inside the dialog).
    pub(super) fn term_view(&mut self, cx: &mut gpui::Context<Self>) -> Option<AnyElement> {
        let h = self.term_hover.clone()?;
        let th = theme(cx).clone();
        let this = cx.entity().downgrade();
        let id = h.id.clone();
        Some(
            gpui::deferred(
                gpui::anchored()
                    .position(h.at)
                    .snap_to_window_with_margin(S2)
                    .child(
                        super::parts::float(false, cx)
                            .id(SharedString::from(format!("{}-tip", h.id)))
                            .occlude()
                            .on_hover(move |hovered: &bool, _, cx| {
                                let on = *hovered;
                                let id = id.clone();
                                let _ = this.update(cx, |this, cx| {
                                    if let Some(h) = this.term_hover.as_mut().filter(|h| h.id == id)
                                    {
                                        h.on_box = on;
                                        if !h.on_box && !h.on_term {
                                            this.term_hover = None;
                                        }
                                        cx.notify();
                                    }
                                });
                            })
                            .max_w(px(288.))
                            .px(S3)
                            .py(S2)
                            .text_size(FS_S)
                            .line_height(px(19.))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(th.text)
                            .child(h.explanation),
                    ),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }

    /// A term (`rich::term`) that knows whether it is open.
    pub(super) fn term(
        &self,
        id: &'static str,
        text: &str,
        explanation: String,
        font_size: gpui::Pixels,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        term(
            id,
            text,
            explanation,
            font_size,
            cx.entity().downgrade(),
            cx,
        )
    }
}

/// Words that need explaining (`Term.svelte`): a dotted line under them,
/// and while they are pointed at their explanation in a box below them,
/// which the pointer may move onto. `text` marks them as the web's words
/// do, between `<name>` and `</name>`; without a mark, all of it is the
/// term.
fn term(
    id: &'static str,
    text: &str,
    explanation: String,
    font_size: gpui::Pixels,
    this: WeakEntity<Client>,
    cx: &App,
) -> AnyElement {
    let th = theme(cx).clone();
    let (plain, range) = marked(text);
    let styled = StyledText::new(SharedString::from(plain.clone()));
    let layout = styled.layout().clone();
    let id = SharedString::from(id);
    // Where the words start, one line down: the box's top left.
    let anchor = {
        let (layout, range) = (layout.clone(), range.clone());
        move || {
            let start = layout.position_for_index(range.start)?;
            Some(gpui::point(start.x, start.y + layout.line_height()))
        }
    };
    let explanation = SharedString::from(explanation);
    let set = {
        let (this, id, explanation) = (this.clone(), id.clone(), explanation.clone());
        move |f: &dyn Fn(&mut TermHover), at: Option<gpui::Point<gpui::Pixels>>, cx: &mut App| {
            let id = id.clone();
            let explanation = explanation.clone();
            let _ = this.update(cx, |this, cx| {
                let mut hover = match this.term_hover.take() {
                    Some(h) if h.id == id => h,
                    _ => TermHover {
                        id,
                        explanation,
                        at: gpui::Point::default(),
                        on_term: false,
                        on_box: false,
                    },
                };
                if let Some(at) = at {
                    hover.at = at;
                }
                f(&mut hover);
                let before = this.term_hover.clone();
                this.term_hover = (hover.on_term || hover.on_box).then_some(hover);
                if this.term_hover != before {
                    cx.notify();
                }
            });
        }
    };
    let on_words = {
        let (set, range) = (set.clone(), range.clone());
        move |ix: Option<usize>, _: gpui::MouseMoveEvent, _: &mut Window, cx: &mut App| {
            let on = ix.is_some_and(|ix| range.contains(&ix));
            set(&|h| h.on_term = on, if on { anchor() } else { None }, cx);
        }
    };
    let off_words = {
        let set = set.clone();
        move |hovered: &bool, _: &mut Window, cx: &mut App| {
            if !*hovered {
                set(&|h| h.on_term = false, None, cx);
            }
        }
    };
    let dots = th.text_3;
    div()
        .id(SharedString::from(format!("{id}-term")))
        .relative()
        .on_hover(off_words)
        .child(InteractiveText::new(id.clone(), styled).on_hover(on_words))
        .child(
            gpui::canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let line = layout.line_height();
                    // Three pixels under the letters: dots of one pixel,
                    // one apart, as a browser draws `dotted`.
                    let below = (line + font_size) / 2. + px(2.);
                    for (from, right) in segments(&layout, &plain, &range, font_size) {
                        let mut x = from.x;
                        while x < right {
                            let dot = gpui::Bounds::new(
                                gpui::point(x, from.y + below),
                                gpui::size(px(1.), px(1.)),
                            );
                            window.paint_quad(gpui::fill(dot, dots));
                            x += px(2.);
                        }
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
        .into_any_element()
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

#[derive(Clone)]
enum Click {
    Open(String),
    Reveal(String),
}

/// The text of a message.
pub fn blocks(m: &MsgRow, this: WeakEntity<Client>, window: &mut Window, cx: &App) -> AnyElement {
    let th = theme(cx).clone();
    let mut out = div().w_full().flex().flex_col();
    for (i, block) in m.blocks.iter().enumerate() {
        let id = SharedString::from(format!("p-{}-{i}", m.id));
        match block {
            Block::Paragraph(nodes) => {
                out = out.child(paragraph(
                    id,
                    nodes,
                    m,
                    &i.to_string(),
                    this.clone(),
                    window,
                    cx,
                ));
            }
            Block::Quote(nodes) => {
                out = out.child(
                    div()
                        .my(px(2.))
                        .pl(S3)
                        .border_l(px(3.))
                        .border_color(th.fill)
                        .text_color(th.text_2)
                        .child(paragraph(
                            id,
                            nodes,
                            m,
                            &i.to_string(),
                            this.clone(),
                            window,
                            cx,
                        )),
                );
            }
            Block::Pre(text) => {
                let copy = text.clone();
                let group = SharedString::from(format!("pre-{}-{i}", m.id));
                out = out.child(
                    div()
                        .group(group.clone())
                        .relative()
                        .my(S1)
                        .p(S3)
                        .rounded(RADIUS_S)
                        .bg(th.fill)
                        .font_family(theme(cx).mono.clone())
                        // `0.92em` of the text, with its line height.
                        .text_size(px(14.))
                        .line_height(px(23.))
                        .child(SharedString::from(text.clone()))
                        .child(
                            div()
                                .id(SharedString::from(format!("copy-{}-{i}", m.id)))
                                .absolute()
                                .bottom(S1)
                                .right(S1)
                                .px(S2)
                                .py(px(2.))
                                .rounded(RADIUS_XS)
                                .bg(th.surface)
                                .text_color(th.text_2)
                                .font_family(theme(cx).font.clone())
                                .cursor_pointer()
                                .invisible()
                                .group_hover(group, |s| s.visible())
                                .child(t("common.copy"))
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                        copy.clone(),
                                    ));
                                }),
                        ),
                );
            }
        }
    }
    out.into_any_element()
}

/// The files of a message: pictures as pictures, the rest as tiles.
pub fn files(m: &MsgRow, this: WeakEntity<Client>, cx: &App) -> AnyElement {
    let th = theme(cx).clone();
    let mut out = div().flex().flex_wrap().gap(S2).pt(S1);
    for (i, f) in m.files.iter().enumerate() {
        if f.removed {
            out = out.child(parts::hint(
                format!("{} · {}", f.name, t("chat.file.removed")),
                cx,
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
            let (this, hash, name, key2) =
                (this.clone(), f.hash.clone(), f.name.clone(), key.clone());
            let picture = f.picture.clone();
            let mut tile = div()
                .id(SharedString::from(format!("pic-{}-{i}", m.id)))
                .w(px(w))
                .h(px(h))
                .rounded(RADIUS)
                .overflow_hidden()
                .bg(th.fill)
                .cursor_pointer()
                .relative()
                .tooltip(tip(tp("chat.file.open", &[("name", &f.name)])));
            tile = match picture {
                Some(p) if !covered => {
                    tile.child(img(p).size_full().object_fit(gpui::ObjectFit::Cover))
                }
                _ => tile,
            };
            if covered {
                tile = tile.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(th.media_scrim)
                        .text_color(th.on_media)
                        .text_size(FS_S)
                        .child(t("chat.spoiler.reveal")),
                );
            }
            out = out.child(tile.on_click(move |_, _, cx| {
                let (hash, name, key) = (hash.clone(), name.clone(), key2.clone());
                let _ = this.update(cx, |this, cx| {
                    if covered {
                        this.revealed.insert(key);
                        this.rebuild();
                        cx.notify();
                        return;
                    }
                    let Some((server, _)) = this.rows_for.clone() else {
                        return;
                    };
                    this.open(Dialog::Picture(Wanted::Original { server, hash, name }), cx);
                });
            }));
        } else {
            let (this, hash, name) = (this.clone(), f.hash.clone(), f.name.clone());
            out = out.child(
                div()
                    .flex()
                    .items_center()
                    .gap(S3)
                    .p(S3)
                    .w(px(320.))
                    .rounded(RADIUS)
                    .bg(th.fill)
                    .child(icon(
                        if f.mime.starts_with("audio/") {
                            "music"
                        } else {
                            "file"
                        },
                        px(24.),
                        th.text_3,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(SharedString::from(if covered {
                                        t("chat.spoiler")
                                    } else {
                                        f.name.clone()
                                    })),
                            )
                            .child(parts::hint(size(f.size), cx)),
                    )
                    .child(
                        parts::icon_btn(
                            SharedString::from(format!("dl-{}-{i}", m.id)),
                            "download",
                            false,
                            cx,
                        )
                        .tooltip(tip(tp("chat.file.download", &[("name", &f.name)])))
                        .on_click(move |_, _, cx| {
                            let (hash, name) = (hash.clone(), name.clone());
                            let _ = this.update(cx, |this, cx| this.save_file(hash, name, cx));
                        }),
                    ),
            );
        }
    }
    out.into_any_element()
}

impl Client {
    /// Asks where to keep a file, and keeps it there.
    pub(super) fn save_file(&mut self, hash: String, name: String, cx: &mut gpui::Context<Self>) {
        let Some((server, _)) = self.rows_for.clone() else {
            return;
        };
        let dir = std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .map(|h| h.join("Downloads"))
            .filter(|d| d.is_dir())
            .unwrap_or_else(std::env::temp_dir);
        let suggested = crate::fetch::safe_name(&name);
        let picked = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(to))) = picked.await {
                let _ = this.update(cx, |this, _| {
                    this.send(crate::net::Cmd::Download {
                        server,
                        hash,
                        name,
                        to,
                    })
                });
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod term_tests {
    use super::marked;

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
