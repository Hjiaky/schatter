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
                background = Some(th.fill);
            } else {
                // Covered: the same colour for the writing and behind it.
                color = th.text_3;
                background = Some(th.text_3);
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
    let styled = StyledText::new(SharedString::from(runs.text)).with_runs(text_runs);
    if clicks.is_empty() {
        return div().w_full().child(styled).into_any_element();
    }
    let ranges: Vec<Range<usize>> = clicks.iter().map(|(r, _)| r.clone()).collect();
    let actions: Vec<Click> = clicks.into_iter().map(|(_, c)| c).collect();
    div()
        .w_full()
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
