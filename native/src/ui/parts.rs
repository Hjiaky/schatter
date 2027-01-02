//! The shared parts of the web client (`client/src/controls.css`), so that
//! every screen is built of the same few things: buttons, icon buttons,
//! fields, menus, floats, counts, dots, chips, segmented controls,
//! swatches, avatars. They read the theme and nothing else; layout is the
//! caller's.
//!
//! In Rune a text says its own size and colour (nothing is inherited from
//! the element around it), so each part that holds words takes them and
//! styles them here. What is pressed is told by the caller: every part is
//! an [`El`] to put `.on_press(..)` on.

use rune::{
    Align, Color, Cursor, Cycle, El, Pixels, ScrollSpec, Shadow, Side, SurfaceFit, TextStyle, col,
    el, row, text,
};

use super::icons::{icon, icon_hover};
use super::material;
use super::theme::*;

/// How a button looks.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Plain,
    Primary,
    Danger,
    Quiet,
}

/// Words in the middle size, in `colour`.
pub fn words(label: impl Into<String>, colour: Color) -> El {
    text(label).font(TEXT_M).color(colour)
}

/// The title of a section (a page's `h3`): words a little heavier than
/// what they stand over, so that a section reads as one.
pub fn heading(label: impl Into<String>, th: &Theme) -> El {
    text(label)
        .font(weight(TEXT_M, MEDIUM))
        .color(th.text)
        .role("heading")
}

/// A key as a person compares it by eye: its first sixteen hex signs in
/// four groups ("22d3 cf58 0a1b 9e7f"). Eight could be ground out by
/// anyone with a few hours to spare; sixteen cannot. Only hex signs are
/// taken, so that a server's odd key cannot make it say more.
pub fn fingerprint(key: &str) -> String {
    let hex: Vec<char> = key
        .chars()
        .filter(char::is_ascii_hexdigit)
        .take(16)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    hex.chunks(4)
        .map(|g| g.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Text to select and copy (the web's `.selectable`): `.selectable(true)`
/// with its highlight, and a note of a press on it, so that the line to
/// write in does not take the keys back from the selection that press
/// starts (`Client::poll`). A press anywhere is heard (`on_any_press`);
/// only one inside this text counts.
pub fn keeps_selection(e: El, th: &Theme) -> El {
    e.selectable(true)
        .selection_color(th.accent_soft)
        .on_any_press(|s: &mut super::Client, _, p, _| {
            if (0.0..=p.w).contains(&p.x) && (0.0..=p.h).contains(&p.y) {
                s.text_press = Some((p.window_x, p.window_y));
            }
        })
}

/// [`keeps_selection`] with a menu on a right click (Copy, Select all)
/// while something is selected, where the desktop has none of its own to
/// draw (macOS draws its own); `key` names the text.
pub fn selection_with_menu(e: El, key: &str, th: &Theme) -> El {
    let e = keeps_selection(e.key(key), th);
    if cfg!(target_os = "macos") {
        return e;
    }
    let all = key.to_owned();
    e.on_secondary_press(move |s: &mut super::Client, p, tx| {
        let Some(text) = tx
            .text_selection()
            .map(|sel| sel.text().to_owned())
            .filter(|t| !t.is_empty())
        else {
            return;
        };
        s.trace(|| "selection menu".into());
        s.menu = Some(super::Menu {
            at: Some((p.x, p.y)),
            kind: super::MenuKind::Selection {
                text,
                all: all.clone(),
            },
        });
    })
}

/// Words in the small size, in `colour`.
pub fn small(label: impl Into<String>, colour: Color) -> El {
    text(label).font(TEXT_S).color(colour)
}

/// `.btn`: a button with words.
pub fn btn(key: impl Into<String>, label: impl Into<String>, kind: Kind, th: &Theme) -> El {
    btn_sized(key, None, label, kind, TEXT_M, th)
        .h(H_CONTROL)
        .px(S4)
}

/// A `.btn` with an icon of 16 pixels before its words.
pub fn btn_icon(
    key: impl Into<String>,
    name: &str,
    label: impl Into<String>,
    kind: Kind,
    th: &Theme,
) -> El {
    btn_sized(key, Some(name), label, kind, TEXT_M, th)
        .h(H_CONTROL)
        .px(S4)
}

fn btn_sized(
    key: impl Into<String>,
    icon_name: Option<&str>,
    label: impl Into<String>,
    kind: Kind,
    style: TextStyle,
    th: &Theme,
) -> El {
    btn_words(key, icon_name, label, kind, style, false, th)
}

/// A `.btn` that shares a row with others in equal parts: where its part is
/// narrower than its words, they go onto a second line inside it rather
/// than out of it, and the row grows to hold them.
pub fn btn_shared(key: impl Into<String>, label: impl Into<String>, kind: Kind, th: &Theme) -> El {
    btn_words(key, None, label, kind, TEXT_M, true, th)
        .min_h(H_CONTROL)
        .py(S1)
        .px(S2)
}

fn btn_words(
    key: impl Into<String>,
    icon_name: Option<&str>,
    label: impl Into<String>,
    kind: Kind,
    style: TextStyle,
    wrap: bool,
    th: &Theme,
) -> El {
    let (bg, fg, hover_bg, hover_fg) = match kind {
        Kind::Plain => (th.fill, th.text, th.fill_hover, th.text),
        // Of metal, the button that goes on is told by its rim.
        Kind::Primary if th.material == Material::Metal => {
            (th.fill, th.text, th.fill_hover, th.text)
        }
        Kind::Primary => (th.accent, th.on_accent, th.accent_strong, th.on_accent),
        Kind::Danger => (th.danger_soft, th.danger, th.danger, th.on_danger),
        Kind::Quiet => (transparent(), th.text_2, th.fill, th.text),
    };
    row()
        .key(key)
        .role("button")
        .focusable(true)
        // Return presses the button that has the keys, as on the web.
        .press_on_return()
        .center()
        .gap(S2)
        .radius(RADIUS_S)
        .fill(bg)
        .hover_fill(hover_bg)
        .hover_group()
        .cursor(Cursor::Pointer)
        .children(
            (kind == Kind::Primary)
                .then(|| material::metal(material::Metal::Rim(1.5), RADIUS_S, th))
                .flatten(),
        )
        .children(icon_name.map(|name| icon_hover(name, 16.0, fg, hover_fg)))
        .child({
            let words = text(label).font(style).color(fg).group_color(hover_fg);
            if wrap {
                words.wrap().shrink().align(Align::Center)
            } else {
                words.nowrap()
            }
        })
}

/// A smaller `.btn`, for rows of controls.
pub fn small_btn(key: impl Into<String>, label: impl Into<String>, kind: Kind, th: &Theme) -> El {
    btn_sized(key, None, label, kind, TEXT_S, th)
        .h(H_SMALL)
        .px(S3)
}

/// `.icon-btn`: an icon that is a button; `on` marks it red (muted).
pub fn icon_btn(key: impl Into<String>, name: &str, on: bool, th: &Theme) -> El {
    icon_btn_c(key, name, if on { th.danger } else { th.text_3 }, th)
}

/// `.icon-btn` in a colour of its own.
pub fn icon_btn_c(key: impl Into<String>, name: &str, colour: Color, th: &Theme) -> El {
    icon_btn_sized(key, name, 18.0, colour, th)
}

/// [`icon_btn_c`] with its icon `size` large, where the web gives one
/// (`<Icon size>`).
pub fn icon_btn_sized(
    key: impl Into<String>,
    name: &str,
    size: f32,
    colour: Color,
    th: &Theme,
) -> El {
    el().key(key)
        .role("button")
        .focusable(true)
        .press_on_return()
        .center()
        .size(H_ICON, H_ICON)
        .radius(RADIUS_S)
        .hover_fill(th.fill)
        .hover_group()
        .cursor(Cursor::Pointer)
        .child(icon_hover(name, size, colour, th.text))
}

/// What is pressed with the pointer and is no button of [`btn`]'s kind (a
/// row of a list, a tile, a chip) can be reached with Tab and pressed
/// with Return or Space, as the web client's, which are all `<button>`s.
/// A click on it leaves the keys where they were.
pub trait Reach {
    fn reachable(self) -> Self;
}

impl Reach for El {
    fn reachable(self) -> Self {
        self.role("button")
            .focusable(true)
            .keyboard_focus_only()
            .press_on_return()
    }
}

/// An element's name for a screen reader and its tooltip, in one: an icon
/// that is a button has no words of its own, and `.help` alone is only a
/// description (Rune names an element from `.label` or its text).
pub trait Named {
    fn named(self, words: impl Into<String>) -> Self;
}

impl Named for El {
    fn named(self, words: impl Into<String>) -> Self {
        let words = words.into();
        self.label(words.clone()).help(words)
    }
}

/// `.field` with `.label`: words above what they name.
pub fn field(label: impl Into<String>, control: El, th: &Theme) -> El {
    field_with(small(label, th.text_3), control)
}

/// `field`, its label an element: a term, say.
pub fn field_with(label: El, control: El) -> El {
    col().gap(S2).child(label).child(control)
}

/// `.hint`.
pub fn hint(label: impl Into<String>, th: &Theme) -> El {
    small(label, th.text_3).wrap()
}

/// `.error-text`.
pub fn error_text(label: impl Into<String>, th: &Theme) -> El {
    // Said as it shows (`role="alert"`, as the web's are).
    small(label, th.danger).wrap().role("alert")
}

/// A notice where it is seen inside a dialog, as the web client's file
/// browser shows `conn.notice` (`<p class="error-text" role="status">`):
/// in the words of an error, read out politely when it comes.
pub fn status_text(key: &str, label: impl Into<String>, th: &Theme) -> El {
    el().key(key.to_owned())
        .role("status")
        .w_full()
        .child(small(label, th.danger).wrap())
}

/// What is said in a status, not as an error: a poke sent, a file saved.
pub fn info_text(key: &str, label: impl Into<String>, th: &Theme) -> El {
    el().key(key.to_owned())
        .role("status")
        .w_full()
        .child(small(label, th.text_2).wrap())
}

/// A notice as it is drawn under the chat: an error as `.error-text`
/// (read out at once), anything else as a status in the second tone.
pub fn notice_text(n: &crate::ui::Notice, th: &Theme) -> El {
    if n.error {
        error_text(n.text.clone(), th)
    } else {
        info_text("notice-info", n.text.clone(), th)
    }
}

/// A text field as `.input` is: on the tone of a control, with a ring in
/// the accent while it has the keys. `field` is a `text_input(..)`; its
/// `.on_edit(..)` and the rest are the caller's.
pub fn input(field: El, th: &Theme) -> El {
    field
        .color(th.text)
        .selection_color(th.accent_soft)
        .w_full()
        .min_h(H_CONTROL)
        .px(S3)
        .py(8.0)
        .radius(RADIUS_S)
        .fill(th.fill)
        // `.input:focus`: the ring shows however the field got the keys.
        .no_focus_ring()
        .focus_within_ring(2.0, -2.0, th.accent)
}

/// The two shadows of `.float`: a ring one pixel wide, and a soft one
/// below.
fn lifted(e: El, th: &Theme) -> El {
    let e = e.box_shadow(Shadow {
        spread: 1.0,
        color: th.line(),
        ..Shadow::default()
    });
    if th.material == Material::Clear {
        // A lens would bend its own shadow, and be dark with it.
        return e;
    }
    e.box_shadow(Shadow {
        y: 8.0,
        blur: 32.0,
        color: th.shadow,
        ..Shadow::default()
    })
}

/// `.float`: one corner, a ring and a shadow. `ground`: stands on the main
/// surface (a dialog, the emoji picker); else on the tone of a control.
pub fn float(ground: bool, th: &Theme) -> El {
    float_r(ground, RADIUS, th)
}

/// [`float`] with a corner of its own, which what it is made of has to
/// know (a rim of metal runs along it).
pub fn float_r(ground: bool, radius: f32, th: &Theme) -> El {
    material::sheen(
        lifted(
            material::pane(col().radius(radius), ground, false, radius, th),
            th,
        ),
        th,
    )
    .children(material::metal(material::Metal::Rim(1.5), radius, th))
}

/// `.toolbar`: icon buttons that belong together, on one piece of ground
/// held by a hairline.
pub fn toolbar(th: &Theme) -> El {
    material::pane(row().radius(RADIUS_S), false, true, RADIUS_S, th).box_shadow(Shadow {
        spread: 1.0,
        color: th.line(),
        ..Shadow::default()
    })
}

/// `.popover`: a menu.
/// Up and Down move among what it holds, Home and End go to its ends, and
/// Tab goes past it.
pub fn popover(th: &Theme) -> El {
    float(false, th)
        .role("menu")
        .focus_group()
        .min_w(208.0)
        .padding(S2)
}

/// A line between two groups of a menu's entries.
pub fn menu_line(th: &Theme) -> El {
    el().h(1.0).mx(S2).my(S1).fill(th.line())
}

/// `.menu-item`.
pub fn menu_item(
    key: impl Into<String>,
    icon_name: Option<&str>,
    label: impl Into<String>,
    danger: bool,
    th: &Theme,
) -> El {
    let rest = if danger { th.danger } else { th.text_2 };
    let lit = if danger { th.danger } else { th.text };
    let mut item = row()
        .key(key)
        .role("menuitem")
        .focusable(true)
        .press_on_return()
        // The entry that has the keys has a ring in the accent inside its
        // edge as well as the ground, so that it is told from the one the
        // pointer lights: Return presses the ringed one. (Rune's
        // `focus_highlight`, one highlight for both, left Return without
        // effect in a text field's menu: `tests/e2e.rs`.)
        .focus_fill(th.fill_hover)
        .focus_ring(2.0, -2.0, th.accent)
        .hover_fill(th.fill_hover)
        .center_y()
        .gap(S3)
        .w_full()
        .min_h(H_ROW)
        .px(S3)
        .radius(RADIUS_S)
        .hover_group()
        .cursor(Cursor::Pointer);
    if let Some(name) = icon_name {
        item = item.child(icon_hover(name, 18.0, rest, lit));
    }
    item.child(text(label).font(TEXT_M).color(rest).group_color(lit))
}

/// A menu's entry that cannot be chosen (`.menu-item:disabled`): in place,
/// in the faint colour, skipped by the keys and lit by no pointer.
pub fn menu_item_off(
    key: impl Into<String>,
    icon_name: Option<&str>,
    label: impl Into<String>,
    th: &Theme,
) -> El {
    let mut item = row()
        .key(key)
        .role("menuitem")
        .disabled(true)
        .center_y()
        .gap(S3)
        .w_full()
        .min_h(H_ROW)
        .px(S3)
        .radius(RADIUS_S);
    if let Some(name) = icon_name {
        item = item.child(icon(name, 18.0, th.text_3));
    }
    item.child(text(label).font(TEXT_M).color(th.text_3))
}

/// `.count`: unread mentions.
pub fn count(n: u32, th: &Theme) -> El {
    count_of(n, false, th)
}

/// [`count`]; `more`: at least so many.
fn count_of(n: u32, more: bool, th: &Theme) -> El {
    let label = match (n, more) {
        (100.., _) => "99+".to_owned(),
        (n, true) => format!("{n}+"),
        (n, false) => n.to_string(),
    };
    row()
        .min_w(H_COUNT)
        .h(H_COUNT)
        .px(5.0)
        .radius(H_COUNT / 2.0)
        .center()
        .fill(th.accent)
        .child(
            text(label)
                .font(TEXT_S.lh(H_COUNT))
                .color(th.on_accent)
                .nowrap(),
        )
}

/// `.count` of mentions, named for a screen reader as the web's
/// (`aria-label` of "N mentions").
pub fn mentions(n: u32, th: &Theme) -> El {
    mentions_of(n, false, th)
}

/// [`mentions`]; `more`: at least so many.
pub fn mentions_of(n: u32, more: bool, th: &Theme) -> El {
    count_of(n, more, th).label(super::i18n::tn("sidebar.mentions", i64::from(n), &[]))
}

/// `.dot`: something new, without a number ("Unread", as the web says
/// it).
pub fn dot(th: &Theme) -> El {
    el().size(6.0, 6.0)
        .radius(3.0)
        .fill(th.accent)
        .label(super::i18n::t("sidebar.unread"))
}

/// `.swatch`: a colour somebody chose.
pub fn swatch(colour: Option<Color>, small: bool, th: &Theme) -> El {
    let size = if small { 8.0 } else { 14.0 };
    el().size(size, size)
        .radius(size / 2.0)
        .fill(colour.unwrap_or(th.text_3))
}

/// `.chip`: a reaction; `pressed` when it is one's own. What it shows is
/// the caller's.
pub fn chip(key: impl Into<String>, pressed: bool, th: &Theme) -> El {
    row()
        .key(key)
        .reachable()
        .center_y()
        .gap(S1)
        .h(H_CHIP)
        .px(S2)
        .radius(H_CHIP / 2.0)
        .cursor(Cursor::Pointer)
        .fill(if pressed { th.chip_on } else { th.fill })
        .hover_fill(if pressed { th.chip_on } else { th.fill_hover })
        .border(1.0, if pressed { th.accent } else { transparent() })
}

/// `.seg`: one of a few, all in view. Its children are [`seg_option`]s.
pub fn seg(th: &Theme) -> El {
    row().padding(S1).radius(RADIUS_S).fill(th.fill)
}

pub fn seg_option(
    key: impl Into<String>,
    label: impl Into<String>,
    chosen: bool,
    th: &Theme,
) -> El {
    seg_option_in(key, label, chosen, false, th)
}

/// A segment's option, in the small, unpadded form the web's settings give
/// their pages in a narrow window (`.nav button` under 640px).
pub fn seg_option_in(
    key: impl Into<String>,
    label: impl Into<String>,
    chosen: bool,
    small: bool,
    th: &Theme,
) -> El {
    let option = row()
        .key(key)
        .role("radio")
        .checked(chosen)
        .focusable(true)
        .press_on_return()
        .grow(1.0)
        // Words that do not fit their share go onto a second line, and
        // the option grows with them (the web's `1fr` columns wrap their
        // words too): they do not run out of it.
        .min_h(H_ICON)
        .py(2.0)
        .px(if small { S1 } else { S3 })
        .min_w(0.0)
        .center()
        .radius(RADIUS_XS)
        .cursor(Cursor::Pointer)
        .child({
            let size = if small { TEXT_S } else { TEXT_M };
            let words = text(label).wrap().shrink().align(Align::Center);
            if chosen {
                // The chosen one is marked by its weight too, not by its
                // ground alone.
                words.font(weight(size, MEDIUM)).color(th.text)
            } else {
                // A hovered one only has its words brought up: a ground
                // of its own would read as more chosen than the chosen
                // one.
                words.font(size).color(th.text_2).group_color(th.text)
            }
        });
    if chosen {
        option.fill(th.surface)
    } else {
        option.hover_group()
    }
}

/// A switch with words: a box that is ticked or not.
pub fn check(key: impl Into<String>, label: impl Into<String>, on: bool, th: &Theme) -> El {
    check_with(key, words(label, th.text_2).wrap(), on, th)
}

/// `check`, its sentence an element: one with a term in it, say.
pub fn check_with(key: impl Into<String>, label: El, on: bool, th: &Theme) -> El {
    check_drawn(key, label, on, 1.0, th).cursor(Cursor::Pointer)
}

/// A `check` that can not be switched now (`.check input:disabled`): its
/// box is faded and its sentence with it, and there is nothing to press.
pub fn check_disabled(
    key: impl Into<String>,
    label: impl Into<String>,
    on: bool,
    th: &Theme,
) -> El {
    check_drawn(key, words(label, th.text_3).wrap(), on, 0.4, th).disabled(true)
}

/// One of a few choices, of which exactly one holds (`input type=radio`):
/// a round mark and its sentence. The caller groups them, under a label
/// that says what is chosen.
pub fn radio(key: impl Into<String>, label: impl Into<String>, on: bool, th: &Theme) -> El {
    // The browser's own: the accent with a dot in it, or its grey ring.
    let mut mark = el().size(16.0, 16.0).radius(8.0).center();
    mark = if on {
        mark.fill(th.accent)
            .child(el().size(6.0, 6.0).radius(3.0).fill(tick_colour(th.accent)))
    } else if th.dark {
        mark.fill(rgb(0x3b3b3b)).border(1.0, rgb(0x858585))
    } else {
        mark.fill(rgb(0xffffff)).border(1.0, rgb(0x767676))
    };
    row()
        .key(key)
        .role("radio")
        .checked(on)
        .focusable(true)
        .center_y()
        .gap(S3)
        .min_h(H_ICON)
        .cursor(Cursor::Pointer)
        .child(mark)
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .child(words(label, th.text_2).wrap().grow(1.0).shrink()),
        )
}

/// What writing on a ground of `ground` is drawn in to be read: white, or
/// a near black where white would not stand out from it (a pale ground).
pub fn ink_on(ground: Color) -> Color {
    // `Color` is linear: its luminance is read off directly.
    let lum = 0.2126 * ground.r + 0.7152 * ground.g + 0.0722 * ground.b;
    let dark = rgb(0x1a1a1a);
    let dark_lum = 0.2126 * dark.r + 0.7152 * dark.g + 0.0722 * dark.b;
    if (lum + 0.05) / (dark_lum + 0.05) > 1.05 / (lum + 0.05) {
        dark
    } else {
        rgb(0xffffff)
    }
}

/// The tick of a checked box, as Chromium draws one 16 pixels square.
static TICK: rune::Icon = rune::Icon::svg(
    "tick",
    "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2.4\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M3.8 8.2 6.6 11 12.2 4.2\"/></svg>",
);

/// What a browser ticks a box with on `accent` (`accent-color`): white,
/// or a dark grey where that reads better on it.
fn tick_colour(accent: Color) -> Color {
    let lum = 0.2126 * accent.r + 0.7152 * accent.g + 0.0722 * accent.b;
    let grey = rgb(0x3b3b3b);
    let dark = 0.2126 * grey.r + 0.7152 * grey.g + 0.0722 * grey.b;
    if (lum + 0.05) / (dark + 0.05) > 1.05 / (lum + 0.05) {
        grey
    } else {
        rgb(0xffffff)
    }
}

fn check_drawn(key: impl Into<String>, label: El, on: bool, box_opacity: f32, th: &Theme) -> El {
    // `.check`: the box and its sentence, which wraps beside it. The box
    // is the browser's own (`accent-color`): the accent with a tick, or
    // the browser's grey with a border of its own.
    let mut tick = el().size(16.0, 16.0).radius(2.0).center();
    tick = if on {
        tick.fill(th.accent)
            .child(rune::icon(&TICK, 16.0).color(tick_colour(th.accent)))
    } else if th.dark {
        tick.fill(rgb(0x3b3b3b)).border(1.0, rgb(0x858585))
    } else {
        tick.fill(rgb(0xffffff)).border(1.0, rgb(0x767676))
    };
    row()
        .key(key)
        .role("checkbox")
        .checked(on)
        .focusable(true)
        .center_y()
        .gap(S3)
        .min_h(H_ICON)
        // The focus ring around the row, with the corners of a control.
        .radius(RADIUS_S)
        .child(tick.opacity(box_opacity))
        .child(row().grow(1.0).min_w(0.0).child(label.grow(1.0).shrink()))
}

/// `.select`, closed: what is chosen on the ground of an `.input`, a small
/// chevron at its right. A press opens its list ([`select_list`]); which
/// select is open is the caller's to keep.
pub fn select(key: impl Into<String>, chosen: impl Into<String>, th: &Theme) -> El {
    row()
        .key(key)
        .role("combobox")
        .press_on_return()
        .focusable(true)
        .center_y()
        .gap(S2)
        .w_full()
        .min_h(H_CONTROL)
        // As a browser draws one: the words a little in, the chevron close
        // to the edge.
        .pl(S4)
        .pr(S1)
        .radius(RADIUS_S)
        .fill(th.fill)
        .cursor(Cursor::Pointer)
        .child(
            text(chosen)
                .font(TEXT_M)
                .color(th.text)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(rune::icon(&SELECT_CHEVRON, 14.0).color(th.text))
}

/// The web's `chevron` a little bolder (2.8 against 1.6), for a select:
/// at 14 points the thin one reads faint beside the chosen words.
static SELECT_CHEVRON: rune::Icon = rune::Icon::svg(
    "select-chevron",
    "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M6 9.5l6 6 6-6\"/></svg>",
);

/// The options of the open [`select`] keyed `anchor`: a `.popover` under
/// it, at most as long as the window has room, its options
/// [`select_option`]s. The caller closes it: `.modal(true, ..)` for Escape
/// and a press elsewhere, and in each option's press. Up and Down move
/// among the options, from the chosen one.
pub fn select_list(anchor: &str, options: Vec<El>, th: &Theme) -> El {
    popover(th)
        .role("listbox")
        .focus_group()
        .key(format!("{anchor}-list"))
        .shrink()
        .min_h(0.0)
        .anchored_fit(anchor, Side::Bottom, Align::Start, S1)
        .child(
            col()
                .key(format!("{anchor}-options"))
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .children(options),
        )
}

/// One option of a [`select_list`]; the chosen one is marked.
pub fn select_option(
    key: impl Into<String>,
    label: impl Into<String>,
    chosen: bool,
    th: &Theme,
) -> El {
    let option = menu_item(key, None, label, false, th)
        .role("option")
        .checked(chosen)
        .focus_selected(chosen);
    if chosen {
        option.fill(th.fill_hover)
    } else {
        option
    }
}

/// The thumb of a [`slider`] is this wide.
const THUMB: f32 = 16.0;

/// A range input as the web client's looks: a track, filled in the accent
/// up to a round thumb at `part` (0 to 1) of its way. The caller moves it:
/// `.on_drag(..)` with [`slider_part`], `.on_step(..)` for the arrow keys.
pub fn slider(key: impl Into<String>, part: f32, th: &Theme) -> El {
    let part = if part.is_finite() {
        part.clamp(0.0, 1.0)
    } else {
        0.0
    };
    // As a browser draws one with `accent-color`: an 8 pixel track with a
    // grey edge, the accent up to the thumb and the browser's grey after.
    let (edge, rest) = if th.dark {
        (rgb(0x858585), rgb(0x3b3b3b))
    } else {
        (rgb(0xb2b2b2), rgb(0xefefef))
    };
    // Three layers: the whole track in the browser's grey, the accent up
    // to the thumb's middle, the thumb. Each the free room shared as
    // `part` to `1 - part` beside `THUMB` that is not, so they agree.
    let layer = || {
        row()
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .center_y()
    };
    let mut done = row()
        .grow(part)
        .h(8.0)
        .pr(THUMB / 2.0)
        .radius(4.0)
        .fill(th.accent);
    if th.dark {
        done = done.border(1.0, edge);
    }
    row()
        .key(key)
        .role("slider")
        .focusable(true)
        .center_y()
        .w_full()
        .h(THUMB)
        .cursor(Cursor::Pointer)
        .child(
            el().w_full()
                .h(8.0)
                .radius(4.0)
                .fill(rest)
                .border(1.0, edge),
        )
        .child(
            layer()
                .child(done)
                .child(el().grow(1.0 - part).pl(THUMB / 2.0)),
        )
        .child(
            layer()
                .child(el().grow(part))
                .child(el().size(THUMB, THUMB).radius(THUMB / 2.0).fill(th.accent))
                .child(el().grow(1.0 - part)),
        )
}

/// Where on a [`slider`] `width` wide a drag at `x` points, 0 to 1: the
/// thumb's middle follows the pointer.
pub fn slider_part(x: f32, width: f32) -> f32 {
    let part = (x - THUMB / 2.0) / (width - THUMB);
    if width > THUMB && part.is_finite() {
        part.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// A person's picture, or their initials on a colour of their own.
pub struct Face<'a> {
    pub user: &'a str,
    pub name: &'a str,
    pub picture: Option<Pixels>,
    pub size: f32,
    pub online: bool,
    pub speaking: bool,
    /// A program: always a robot, whatever picture there is and whether or
    /// not faces are shown.
    pub bot: bool,
}

/// A bot's face, on a disc `size` wide: as round as everyone's, with
/// square eyes and an antenna that stands out over the edge
/// (`Avatar.svelte`, drawn there on 36 by 36).
fn robot(disc: El, user: &str, size: f32, speaking: bool, th: &Theme) -> El {
    let k = size / 36.0;
    let ground = person(user);
    let part = |x: f32, y: f32, w: f32, h: f32| el().absolute(x * k, y * k).size(w * k, h * k);
    let mouth = bot_mouth(speaking);
    let mut disc = disc
        .child(part(16.75, -4.0, 2.5, 6.0).fill(ground))
        .child(part(15.0, -7.5, 6.0, 6.0).radius(3.0 * k).fill(ground))
        .fill(ground);
    for eye in bot_eyes(user) {
        // An outline is drawn half in and half out of its line on the web.
        disc = disc.child(if eye.hollow {
            part(eye.x - 1.0, eye.y - 1.0, eye.w + 2.0, eye.h + 2.0).border(2.0 * k, th.on_media)
        } else {
            part(eye.x, eye.y, eye.w, eye.h).fill(th.on_media)
        });
    }
    disc.child(part(13.5, 24.0 - mouth / 2.0, 9.0, mouth).fill(th.on_media))
}

pub fn avatar(face: Face<'_>, th: &Theme) -> El {
    let size = face.size;
    let mut base = el().size(size, size).radius(size / 2.0);
    if !face.online {
        base = base.opacity(0.45);
    }
    let base = match &face.picture {
        _ if face.bot => robot(base, face.user, size, face.speaking && !th.still, th),
        Some(picture) => base.pixels_fit(picture, SurfaceFit::Fill),
        None => {
            // `.face`: three signs need a little less room than two letters.
            let scale = if th.faces { 0.9 } else { 1.0 };
            let type_size = (size * 0.38).max(10.0).round() * scale;
            base.fill(person(face.user)).center().child(
                text(if th.faces {
                    face_of(face.user, face.speaking && !th.still)
                } else {
                    initials(face.name)
                })
                .font(TextStyle::new(type_size, MEDIUM))
                .color(th.on_media)
                .nowrap(),
            )
        }
    };
    let mut holder = el().size(size, size).child(base);
    if face.speaking {
        // Speaking: a ring in the accent, two pixels outside the picture.
        holder = holder.child(
            el().absolute(-4.0, -4.0)
                .size(size + 8.0, size + 8.0)
                .radius(size / 2.0 + 4.0)
                .border(2.0, th.accent),
        );
    }
    holder
}

/// Keeps what a field of a number holds to its digits, at most `max` of
/// them (a number's field takes no sign, point or letter). Says whether
/// anything was taken out.
pub fn digits(edit: &mut rune::TextEdit, max: usize) -> bool {
    if edit.text.chars().count() <= max && edit.text.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let caret = edit.focus;
    let before = edit
        .text
        .get(..caret)
        .unwrap_or("")
        .chars()
        .filter(char::is_ascii_digit)
        .count();
    let kept: String = edit
        .text
        .chars()
        .filter(char::is_ascii_digit)
        .take(max)
        .collect();
    let at = before.min(kept.len());
    edit.replace_text(kept);
    edit.set_caret(at);
    true
}

/// What the text of a field of digits stands for in `0..=max`, as the web's
/// `Math.min(max, Math.max(0, Math.round(Number(v)) || 0))`: nothing is 0,
/// too much is the most.
pub fn number_in(field: &str, max: u32) -> u32 {
    match field.trim() {
        "" => 0,
        t if t.bytes().all(|b| b.is_ascii_digit()) => t.parse::<u32>().unwrap_or(u32::MAX).min(max),
        _ => 0,
    }
}

/// Cuts what a field holds to `max` characters, as the fields did that
/// took a length: call it where a field says it changed
/// (`.on_input_change(..)`). Says whether it cut. Rune's fields have no
/// length of their own, so the cut is made after the fact: the end is what
/// goes, even when the typing was in the middle, and what could be undone
/// is forgotten. The caret stays where it was.
pub fn cap(edit: &mut rune::TextEdit, max: usize) -> bool {
    match edit.text.char_indices().nth(max) {
        Some((at, _)) => {
            let caret = edit.focus.min(at);
            let kept = edit.text[..at].to_owned();
            edit.replace_text(kept);
            // Between characters, wherever the field said the caret was.
            edit.set_caret(caret);
            true
        }
        None => false,
    }
}

/// The first letter of the first and of the last word of a name, as the
/// web client's `initials` takes them: "Anna Maria Schmidt" is AS.
pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let first = words.first().and_then(|w| w.chars().next());
    let second = if words.len() > 1 {
        words.last().and_then(|w| w.chars().next())
    } else {
        None
    };
    let out: String = first
        .into_iter()
        .chain(second)
        .flat_map(char::to_uppercase)
        .collect();
    if out.is_empty() { "?".into() } else { out }
}

/// `.breath`: a dot that fades to a quarter and back in 1.8 seconds, the
/// one thing that loops, slowly, while something is waited for. The stops
/// are `ease-in-out` over each half of `@keyframes breathe`. Where less
/// motion is wanted (`calm`: the setting, or the system's) it stands still.
pub fn breath(calm: bool, th: &Theme) -> El {
    const BREATHE: Cycle = Cycle {
        period: 1.8,
        phase: 0.0,
        stops: &[
            (0.0, 1.0),
            (0.125, 0.903),
            (0.25, 0.625),
            (0.375, 0.347),
            (0.5, 0.25),
            (0.625, 0.347),
            (0.75, 0.625),
            (0.875, 0.903),
            (1.0, 1.0),
        ],
        still: 1.0,
        fps: Cycle::DISPLAY_RATE,
    };
    let dot = el()
        .key("breath")
        .size(8.0, 8.0)
        .radius(4.0)
        .fill(th.text_3);
    if calm { dot } else { dot.cycle(BREATHE) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_shown_by_sixteen_signs_in_four_groups() {
        let key = "22D3cf58a0b19e7f".to_owned() + &"0".repeat(48);
        assert_eq!(fingerprint(&key), "22d3 cf58 a0b1 9e7f");
        // A short or odd one says no more than the hex it has.
        assert_eq!(fingerprint("22d3cf"), "22d3 cf");
        assert_eq!(fingerprint("zz\u{202e}12-34"), "1234");
        assert_eq!(fingerprint(""), "");
    }

    /// A notice in a dialog is a status, read out when it comes, as the
    /// web's file browser has it; and the file browser shows it.
    #[test]
    fn a_notice_in_a_dialog_is_a_status() {
        fn view(_: &(), _: &mut rune::Cx<()>) -> El {
            let th = Theme::new(&Look::default(), false);
            col().child(status_text("dlg-files-notice", "The upload failed.", &th))
        }
        let spec = rune::AppSpec::new("notice", (400.0, 200.0), || (), view);
        let mut rt = rune::App::new(spec).headless_runtime((400.0, 200.0), rune::Env::default());
        rt.frame(0.0);
        let tree = rt.accessibility_json().to_string();
        assert!(tree.contains(r#""key":"dlg-files-notice""#), "{tree}");
        assert!(tree.contains(r#""role":"status""#), "{tree}");
        assert!(tree.contains("The upload failed."), "{tree}");
        let files = include_str!("dialogs.rs");
        assert!(files.contains(r#"status_text("dlg-files-notice", notice.text.clone(), th)"#));
    }

    // fix-09: R15-4, every icon that is a button is named.
    /// Each `icon_btn` call in the window's code, with what is chained to
    /// it: a name (`.named` or `.label`) must be among it.
    #[test]
    fn every_icon_button_has_a_name() {
        let files = [
            ("chat.rs", include_str!("chat.rs")),
            ("dialogs.rs", include_str!("dialogs.rs")),
            ("game.rs", include_str!("game.rs")),
            ("members.rs", include_str!("members.rs")),
            ("rail.rs", include_str!("rail.rs")),
            ("rich.rs", include_str!("rich.rs")),
            ("screens.rs", include_str!("screens.rs")),
            ("settings.rs", include_str!("settings.rs")),
            ("sidebar.rs", include_str!("sidebar.rs")),
            ("soundboard.rs", include_str!("soundboard.rs")),
            ("../ui.rs", include_str!("../ui.rs")),
        ];
        let mut unnamed = Vec::new();
        let mut seen = 0;
        for (file, text) in files {
            for (at, _) in text.match_indices("icon_btn") {
                let rest = &text[at..];
                let Some(open) = rest.find('(') else { continue };
                if rest[..open].contains(' ') || text[..at].ends_with("fn ") {
                    continue;
                }
                // The call, then each line of the chain that starts with `.`.
                let mut depth = 0;
                let mut end = open;
                for (i, c) in rest[open..].char_indices() {
                    depth += i32::from(c == '(') - i32::from(c == ')');
                    if depth == 0 {
                        end = open + i + 1;
                        break;
                    }
                }
                let mut lines = rest[end..].split_inclusive('\n');
                let first = lines.next().unwrap_or("");
                let mut len = first.len();
                for line in lines {
                    if !line.trim_start().starts_with('.') {
                        break;
                    }
                    len += line.len();
                }
                let chain = &rest[end..end + len];
                seen += 1;
                if !chain.contains(".named(") && !chain.contains(".label(") {
                    let line = text[..at].lines().count();
                    unnamed.push(format!("{file}:{line}"));
                }
            }
        }
        assert!(seen > 30, "{seen}");
        assert!(
            unnamed.is_empty(),
            "icon buttons without a name: {unnamed:?}"
        );
    }

    #[test]
    fn a_field_is_cut_to_its_length_between_characters() {
        let mut edit = rune::TextEdit::new("aé🎉b");
        assert!(!cap(&mut edit, 4));
        assert!(cap(&mut edit, 3));
        assert_eq!(edit.text, "aé🎉");
        // Typed in the middle of a full field: the caret stays there.
        let mut edit = rune::TextEdit::new("aéxb🎉");
        edit.set_caret("aéx".len());
        assert!(cap(&mut edit, 4));
        assert_eq!(edit.text, "aéxb");
        assert_eq!((edit.anchor, edit.focus), (4, 4));
        // Behind the cut: at the new end.
        let mut edit = rune::TextEdit::new("aé🎉b");
        assert!(cap(&mut edit, 2));
        assert_eq!((edit.anchor, edit.focus), (3, 3));
        assert!(cap(&mut edit, 0));
        assert_eq!(edit.text, "");
    }

    #[test]
    fn a_slider_is_dragged_between_its_ends_whatever_arrives() {
        let at = slider_part;
        assert_eq!(at(8.0, 116.0), 0.0);
        assert_eq!(at(58.0, 116.0), 0.5);
        assert_eq!(at(500.0, 116.0), 1.0);
        assert_eq!(at(-500.0, 116.0), 0.0);
        // No room to move in: no division by nothing.
        assert_eq!(at(5.0, 16.0), 0.0);
        assert_eq!(at(f32::NAN, 116.0), 0.0);
    }

    #[test]
    fn initials_of_any_name() {
        assert_eq!(initials("Mo Salah"), "MS");
        assert_eq!(initials("élise"), "É");
        assert_eq!(initials("   "), "?");
        // The first and the last word, whatever they start with.
        assert_eq!(initials("Anna Maria Schmidt"), "AS");
        assert_eq!(initials("!!! ???"), "!?");
    }

    #[test]
    fn writing_on_a_colour_is_dark_on_pale_and_white_on_deep() {
        let white = rgb(0xffffff);
        let dark = rgb(0x1a1a1a);
        // Pale grounds: white would hardly be read on them.
        for pale in [0xffffff, 0xf0e68c, 0xa3d6a3, 0x9fbfdf, 0xd9a6bf] {
            assert_eq!(ink_on(rgb(pale)), dark, "{pale:06x}");
        }
        // Deep ones, as the soundboard's first colours: white.
        for deep in [0x000000, 0xb4553d, 0x44689c, 0x7a5a9c, 0x6b6257, 0x3f7d74] {
            assert_eq!(ink_on(rgb(deep)), white, "{deep:06x}");
        }
        // Whichever is taken stands out from its ground at least 4.5 to 1
        // wherever the other would not.
        let lum = |c: Color| 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
        let ratio = |a: Color, b: Color| {
            let (a, b) = (lum(a), lum(b));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        };
        for n in (0..=0xff_ffffu32).step_by(0x01_0305) {
            let ground = rgb(n);
            let ink = ink_on(ground);
            let other = if ink == white { dark } else { white };
            assert!(
                ratio(ink, ground) >= ratio(other, ground),
                "{n:06x}: the weaker ink was taken"
            );
        }
    }

    #[test]
    fn a_radio_is_said_as_one_and_says_whether_it_is_chosen() {
        fn view(_: &(), _: &mut rune::Cx<()>) -> El {
            let th = Theme::new(&Look::default(), false);
            col()
                .child(radio("pick-a", "The whole screen", true, &th))
                .child(radio("pick-b", "A window", false, &th))
        }
        let spec = rune::AppSpec::new("radio", (400.0, 200.0), || (), view);
        let mut rt = rune::App::new(spec).headless_runtime((400.0, 200.0), rune::Env::default());
        rt.frame(0.0);
        let tree = rt.accessibility_json().to_string();
        assert_eq!(
            tree.matches(r#""role":"radio-button""#).count(),
            2,
            "{tree}"
        );
        assert!(!tree.contains(r#""role":"check-box""#), "{tree}");
        // The chosen one says so, the other that it is not.
        assert_eq!(tree.matches(r#""states":["checked"]"#).count(), 1, "{tree}");
        assert_eq!(
            tree.matches(r#""states":["unchecked"]"#).count(),
            1,
            "{tree}"
        );
        assert!(tree.contains("The whole screen"), "{tree}");
    }
}
