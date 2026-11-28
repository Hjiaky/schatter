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

use rune::{Color, Cursor, El, Pixels, Shadow, SurfaceFit, TextStyle, col, el, row, text};

use super::icons::{icon, icon_hover};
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

/// Words in the small size, in `colour`.
pub fn small(label: impl Into<String>, colour: Color) -> El {
    text(label).font(TEXT_S).color(colour)
}

/// `.btn`: a button with words.
pub fn btn(key: impl Into<String>, label: impl Into<String>, kind: Kind, th: &Theme) -> El {
    btn_sized(key, label, kind, TEXT_M, th).h(H_CONTROL).px(S4)
}

fn btn_sized(
    key: impl Into<String>,
    label: impl Into<String>,
    kind: Kind,
    style: TextStyle,
    th: &Theme,
) -> El {
    let (bg, fg, hover_bg, hover_fg) = match kind {
        Kind::Plain => (th.fill, th.text, th.fill_hover, th.text),
        Kind::Primary => (th.accent, th.on_accent, th.accent_strong, th.on_accent),
        Kind::Danger => (th.danger_soft, th.danger, th.danger, th.on_danger),
        Kind::Quiet => (transparent(), th.text_2, th.fill, th.text),
    };
    row()
        .key(key)
        .role("button")
        .focusable(true)
        .center()
        .gap(S2)
        .radius(RADIUS_S)
        .fill(bg)
        .hover_fill(hover_bg)
        .hover_group()
        .cursor(Cursor::Pointer)
        .child(
            text(label)
                .font(style)
                .color(fg)
                .group_color(hover_fg)
                .nowrap(),
        )
}

/// A smaller `.btn`, for rows of controls.
pub fn small_btn(key: impl Into<String>, label: impl Into<String>, kind: Kind, th: &Theme) -> El {
    btn_sized(key, label, kind, TEXT_S, th).h(H_SMALL).px(S3)
}

/// `.icon-btn`: an icon that is a button; `on` marks it red (muted).
pub fn icon_btn(key: impl Into<String>, name: &str, on: bool, th: &Theme) -> El {
    icon_btn_c(key, name, if on { th.danger } else { th.text_3 }, th)
}

/// `.icon-btn` in a colour of its own.
pub fn icon_btn_c(key: impl Into<String>, name: &str, colour: Color, th: &Theme) -> El {
    el().key(key)
        .role("button")
        .focusable(true)
        .center()
        .size(H_ICON, H_ICON)
        .radius(RADIUS_S)
        .hover_fill(th.fill)
        .hover_group()
        .cursor(Cursor::Pointer)
        .child(icon_hover(name, 18.0, colour, th.text))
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
    small(label, th.danger).wrap()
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
        .py(10.0)
        .radius(RADIUS_S)
        .fill(th.fill)
        // `.input:focus`: the ring shows however the field got the keys.
        .no_focus_ring()
        .focus_within_ring(2.0, -2.0, th.accent)
}

/// The two shadows of `.float`: a ring one pixel wide, and a soft one
/// below.
fn lifted(e: El, th: &Theme) -> El {
    e.box_shadow(Shadow {
        spread: 1.0,
        color: th.ring,
        ..Shadow::default()
    })
    .box_shadow(Shadow {
        y: 8.0,
        blur: 32.0,
        color: th.shadow,
        ..Shadow::default()
    })
}

/// `.float`: one corner, a ring and a shadow. `ground`: stands on the main
/// surface (a dialog, the emoji picker); else on the tone of a control.
pub fn float(ground: bool, th: &Theme) -> El {
    lifted(
        col()
            .radius(RADIUS)
            .fill(if ground { th.surface } else { th.fill }),
        th,
    )
}

/// `.toolbar`: icon buttons that belong together, on one piece of ground
/// held by a hairline.
pub fn toolbar(th: &Theme) -> El {
    row().radius(RADIUS_S).fill(th.fill).box_shadow(Shadow {
        spread: 1.0,
        color: th.ring,
        ..Shadow::default()
    })
}

/// `.popover`: a menu.
pub fn popover(th: &Theme) -> El {
    float(false, th).role("menu").min_w(208.0).padding(S2)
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
        .center_y()
        .gap(S3)
        .w_full()
        .min_h(H_ROW)
        .px(S3)
        .radius(RADIUS_S)
        .hover_fill(th.fill_hover)
        .hover_group()
        .cursor(Cursor::Pointer);
    if let Some(name) = icon_name {
        item = item.child(icon_hover(name, 18.0, rest, lit));
    }
    item.child(text(label).font(TEXT_M).color(rest).group_color(lit))
}

/// `.count`: unread mentions.
pub fn count(n: u32, th: &Theme) -> El {
    let label = if n > 99 {
        "99+".to_owned()
    } else {
        n.to_string()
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

/// `.dot`: something new, without a number.
pub fn dot(th: &Theme) -> El {
    el().size(6.0, 6.0).radius(3.0).fill(th.accent)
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
        .role("button")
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
    let option = row()
        .key(key)
        .role("radio")
        .checked(chosen)
        .focusable(true)
        .grow(1.0)
        .h(H_ICON)
        .px(S3)
        .center()
        .radius(RADIUS_XS)
        .cursor(Cursor::Pointer)
        .child(
            text(label)
                .font(TEXT_M)
                .color(if chosen { th.text } else { th.text_2 })
                .nowrap(),
        );
    if chosen {
        option.fill(th.surface)
    } else {
        option.hover_fill(th.fill_hover)
    }
}

/// A switch with words: a box that is ticked or not.
pub fn check(key: impl Into<String>, label: impl Into<String>, on: bool, th: &Theme) -> El {
    check_with(key, words(label, th.text_2).wrap(), on, th)
}

/// `check`, its sentence an element: one with a term in it, say.
pub fn check_with(key: impl Into<String>, label: El, on: bool, th: &Theme) -> El {
    // `.check`: the box and its sentence, which wraps beside it.
    let mut tick =
        el().size(16.0, 16.0)
            .radius(3.0)
            .center()
            .fill(if on { th.accent } else { th.fill });
    tick = if on {
        tick.child(icon("check", 12.0, th.on_accent))
    } else {
        tick.border(1.0, th.text_3)
    };
    row()
        .key(key)
        .role("checkbox")
        .checked(on)
        .focusable(true)
        .center_y()
        .gap(S3)
        .min_h(H_ICON)
        .cursor(Cursor::Pointer)
        .child(tick)
        .child(row().grow(1.0).min_w(0.0).child(label.grow(1.0).shrink()))
}

/// The quiet line above a group of things in a list.
pub fn section(label: impl Into<String>, th: &Theme) -> El {
    row().px(S2).pt(S4).pb(S1).child(small(label, th.text_3))
}

/// A person's picture, or their initials on a colour of their own.
pub struct Face<'a> {
    pub user: &'a str,
    pub name: &'a str,
    pub picture: Option<Pixels>,
    pub size: f32,
    pub online: bool,
    pub speaking: bool,
}

pub fn avatar(face: Face<'_>, th: &Theme) -> El {
    let size = face.size;
    let mut base = el().size(size, size).radius(size / 2.0);
    if !face.online {
        base = base.opacity(0.45);
    }
    let base = match &face.picture {
        Some(picture) => base.pixels_fit(picture, SurfaceFit::Fill),
        None => {
            // `.face`: three signs need a little less room than two letters.
            let scale = if th.faces { 0.9 } else { 1.0 };
            let type_size = (size * 0.38).max(10.0).round() * scale;
            base.fill(person(face.user)).center().child(
                text(if th.faces {
                    face_of(face.user, face.speaking)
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

/// Cuts what a field holds to `max` characters, as the fields did that
/// took a length: call it where a field says it changed
/// (`.on_input_change(..)`). Says whether it cut.
pub fn cap(edit: &mut rune::TextEdit, max: usize) -> bool {
    match edit.text.char_indices().nth(max) {
        Some((at, _)) => {
            let kept = edit.text[..at].to_owned();
            edit.replace_text(kept);
            true
        }
        None => false,
    }
}

/// The first letters of the first two words of a name.
pub fn initials(name: &str) -> String {
    let mut out: String = name
        .split_whitespace()
        .take(2)
        .filter_map(|w| w.chars().find(|c| c.is_alphanumeric()))
        .flat_map(char::to_uppercase)
        .collect();
    if out.is_empty() {
        out = "?".into();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_is_cut_to_its_length_between_characters() {
        let mut edit = rune::TextEdit::new("aé🎉b");
        assert!(!cap(&mut edit, 4));
        assert!(cap(&mut edit, 3));
        assert_eq!(edit.text, "aé🎉");
        assert!(cap(&mut edit, 0));
        assert_eq!(edit.text, "");
    }

    #[test]
    fn initials_of_any_name() {
        assert_eq!(initials("Mo Salah"), "MS");
        assert_eq!(initials("élise"), "É");
        assert_eq!(initials("   "), "?");
        assert_eq!(initials("!!! ???"), "?");
    }
}
