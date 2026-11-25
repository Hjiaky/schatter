//! The shared parts of the web client (`client/src/controls.css`), so that
//! every screen is built of the same few things: buttons, icon buttons,
//! fields, menus, floats, counts, dots, chips, segmented controls,
//! swatches, avatars. They read the theme and nothing else; layout is the
//! caller's.

use gpui::{
    AnyElement, App, BoxShadow, Div, ElementId, FontWeight, Hsla, ImageSource, IntoElement,
    SharedString, Stateful, Styled, div, img, point, prelude::*, px,
};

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

/// `.btn`: a button with words.
pub fn btn(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    kind: Kind,
    cx: &App,
) -> Stateful<Div> {
    let th = theme(cx);
    let (bg, fg, hover_bg, hover_fg) = match kind {
        Kind::Plain => (th.fill, th.text, th.fill_hover, th.text),
        Kind::Primary => (th.accent, th.on_accent, th.accent_strong, th.on_accent),
        Kind::Danger => (th.danger_soft, th.danger, th.danger, th.on_danger),
        Kind::Quiet => (transparent(), th.text_2, th.fill, th.text),
    };
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(S2)
        .h(H_CONTROL)
        .px(S4)
        .rounded(RADIUS_S)
        .bg(bg)
        .text_color(fg)
        .cursor_pointer()
        .whitespace_nowrap()
        .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
        .child(label.into())
}

/// A smaller `.btn`, for rows of controls.
pub fn small_btn(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    kind: Kind,
    cx: &App,
) -> Stateful<Div> {
    btn(id, label, kind, cx).h(H_SMALL).px(S3).text_size(FS_S)
}

/// `.icon-btn`: an icon that is a button; `on` marks it red (muted).
pub fn icon_btn(id: impl Into<ElementId>, name: &'static str, on: bool, cx: &App) -> Stateful<Div> {
    let th = theme(cx);
    icon_btn_c(id, name, if on { th.danger } else { th.text_3 }, cx)
}

/// `.icon-btn` in a colour of its own.
pub fn icon_btn_c(
    id: impl Into<ElementId>,
    name: &'static str,
    colour: Hsla,
    cx: &App,
) -> Stateful<Div> {
    let th = theme(cx);
    let (fill, text) = (th.fill, th.text);
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(H_ICON)
        .rounded(RADIUS_S)
        .cursor_pointer()
        .group("icon-btn")
        .hover(move |s| s.bg(fill).text_color(text))
        .child(icon_hover(name, px(18.), colour, "icon-btn", text))
}

/// `.field` with `.label`: words above what they name.
pub fn field(label: impl Into<SharedString>, control: impl IntoElement, cx: &App) -> Div {
    field_with(label.into(), control, cx)
}

/// `field`, its label an element: a term, say.
pub fn field_with(label: impl IntoElement, control: impl IntoElement, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(S2)
        .child(
            div()
                .text_size(FS_S)
                .text_color(theme(cx).text_3)
                .child(label),
        )
        .child(control)
}

/// `.hint`.
pub fn hint(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_size(FS_S)
        .text_color(theme(cx).text_3)
        .child(text.into())
}

/// `.error-text`.
pub fn error_text(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_size(FS_S)
        .text_color(theme(cx).danger)
        .child(text.into())
}

/// The box around a text field (`.input`); the field itself is the
/// caller's entity.
pub fn input_box(focused: bool, cx: &App) -> Div {
    let th = theme(cx);
    div()
        .w_full()
        .min_h(H_CONTROL)
        .px(S3)
        .flex()
        .items_center()
        .rounded(RADIUS_S)
        .bg(th.fill)
        .border_2()
        .border_color(if focused { th.accent } else { transparent() })
        .overflow_hidden()
}

/// `.float`: one corner, a ring and a shadow. `ground`: stands on the main
/// surface (a dialog, the emoji picker); else on the tone of a control.
pub fn float(ground: bool, cx: &App) -> Div {
    let th = theme(cx);
    div()
        .rounded(RADIUS)
        .bg(if ground { th.surface } else { th.fill })
        .shadow(vec![
            BoxShadow {
                color: th.ring,
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(1.),
            },
            BoxShadow {
                color: th.shadow,
                offset: point(px(0.), px(8.)),
                blur_radius: px(32.),
                spread_radius: px(0.),
            },
        ])
}

/// `.toolbar`: icon buttons that belong together, on one piece of ground
/// held by a hairline.
pub fn toolbar(cx: &App) -> Div {
    let th = theme(cx);
    div()
        .flex()
        .rounded(RADIUS_S)
        .bg(th.fill)
        .shadow(vec![BoxShadow {
            color: th.ring,
            offset: point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(1.),
        }])
}

/// `.popover`: a menu.
pub fn popover(cx: &App) -> Div {
    float(false, cx).min_w(px(208.)).p(S2).flex().flex_col()
}

/// `.menu-item`.
pub fn menu_item(
    id: impl Into<ElementId>,
    icon_name: Option<&'static str>,
    label: impl Into<SharedString>,
    danger: bool,
    cx: &App,
) -> Stateful<Div> {
    let th = theme(cx);
    let (hover, text) = (th.fill_hover, if danger { th.danger } else { th.text });
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(S3)
        .w_full()
        .min_h(H_ROW)
        .px(S3)
        .rounded(RADIUS_S)
        .cursor_pointer()
        .text_color(if danger { th.danger } else { th.text_2 })
        .hover(move |s| s.bg(hover).text_color(text))
        .children(icon_name.map(|n| icon(n, px(18.), if danger { th.danger } else { th.text_2 })))
        .child(label.into())
}

/// `.count`: unread mentions.
pub fn count(n: u32, cx: &App) -> Div {
    let th = theme(cx);
    div()
        .flex_none()
        .min_w(H_COUNT)
        .h(H_COUNT)
        .px(px(5.))
        .rounded_full()
        .text_size(FS_S)
        .line_height(H_COUNT)
        .flex()
        .justify_center()
        .text_color(th.on_accent)
        .bg(th.accent)
        .child(SharedString::from(if n > 99 {
            "99+".to_owned()
        } else {
            n.to_string()
        }))
}

/// `.dot`: something new, without a number.
pub fn dot(cx: &App) -> Div {
    div()
        .flex_none()
        .size(px(6.))
        .rounded_full()
        .bg(theme(cx).accent)
}

/// `.swatch`: a colour somebody chose.
pub fn swatch(colour: Option<Hsla>, small: bool, cx: &App) -> Div {
    let size = if small { px(8.) } else { px(14.) };
    div()
        .flex_none()
        .size(size)
        .rounded_full()
        .bg(colour.unwrap_or(theme(cx).text_3))
}

/// `.chip`: a reaction; `pressed` when it is one's own.
pub fn chip(id: impl Into<ElementId>, pressed: bool, cx: &App) -> Stateful<Div> {
    let th = theme(cx);
    let hover = if pressed { th.chip_on } else { th.fill_hover };
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(S1)
        .h(H_CHIP)
        .px(S2)
        .rounded_full()
        .cursor_pointer()
        .bg(if pressed { th.chip_on } else { th.fill })
        .border_1()
        .border_color(if pressed { th.accent } else { transparent() })
        .hover(move |s| s.bg(hover))
}

/// `.seg`: one of a few, all in view. Each option is (id, label, chosen).
pub fn seg(cx: &App) -> Div {
    div().flex().p(S1).rounded(RADIUS_S).bg(theme(cx).fill)
}

pub fn seg_option(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    chosen: bool,
    cx: &App,
) -> Stateful<Div> {
    let th = theme(cx);
    let hover = th.fill_hover;
    div()
        .id(id)
        .flex_1()
        .h(H_ICON)
        .px(S3)
        .flex()
        .items_center()
        .justify_center()
        .rounded(RADIUS_XS)
        .cursor_pointer()
        .whitespace_nowrap()
        .text_color(if chosen { th.text } else { th.text_2 })
        .when(chosen, |d| d.bg(th.surface))
        .when(!chosen, move |d| d.hover(move |s| s.bg(hover)))
        .child(label.into())
}

/// A switch with words: a box that is ticked or not.
pub fn check(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    cx: &App,
) -> Stateful<Div> {
    check_with(id, label.into(), on, cx)
}

/// `check`, its sentence an element: one with a term in it, say.
pub fn check_with(
    id: impl Into<ElementId>,
    label: impl IntoElement,
    on: bool,
    cx: &App,
) -> Stateful<Div> {
    let th = theme(cx);
    // `.check`: the box and its sentence, which wraps beside it.
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(S3)
        .min_h(H_ICON)
        .text_color(th.text_2)
        .cursor_pointer()
        .child(
            div()
                .size(px(16.))
                .flex_none()
                .rounded(px(3.))
                .flex()
                .items_center()
                .justify_center()
                .bg(if on { th.accent } else { th.fill })
                .when(!on, |d| d.border_1().border_color(th.text_3))
                .text_color(th.on_accent)
                .when(on, |d| d.child(icon("check", px(12.), th.on_accent))),
        )
        .child(div().flex_1().min_w_0().child(label))
}

/// The quiet line above a group of things in a list.
pub fn section(label: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .px(S2)
        .pt(S4)
        .pb(S1)
        .text_size(FS_S)
        .text_color(theme(cx).text_3)
        .child(label.into())
}

/// A person's picture, or their initials on a colour of their own.
pub struct Face<'a> {
    pub user: &'a str,
    pub name: &'a str,
    pub picture: Option<ImageSource>,
    pub size: gpui::Pixels,
    pub online: bool,
    pub speaking: bool,
}

pub fn avatar(face: Face<'_>, cx: &App) -> AnyElement {
    let th = theme(cx);
    let size = face.size;
    let base = div()
        .size(size)
        .flex_none()
        .rounded_full()
        .overflow_hidden()
        .when(!face.online, |d| d.opacity(0.45));
    let base = match face.picture {
        Some(picture) => base.child(img(picture).size_full().rounded_full()),
        None => base
            .bg(person(face.user))
            .flex()
            .items_center()
            .justify_center()
            .text_color(th.on_media)
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .child(SharedString::from(if th.faces {
                face_of(face.user, face.speaking)
            } else {
                initials(face.name)
            }))
            // `.face`: three signs need a little less room than two letters.
            .text_size((size * 0.38).max(px(10.)).round() * if th.faces { 0.9 } else { 1.0 }),
    };
    // Speaking: a ring in the accent, two pixels outside the picture.
    div()
        .relative()
        .size(size)
        .flex_none()
        .child(base)
        .when(face.speaking, |d| {
            d.child(
                div()
                    .absolute()
                    .top(px(-4.))
                    .left(px(-4.))
                    .size(size + px(8.))
                    .rounded_full()
                    .border_2()
                    .border_color(th.accent),
            )
        })
        .into_any_element()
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

pub fn transparent() -> Hsla {
    gpui::hsla(0., 0., 0., 0.)
}

/// A tooltip: a small float with words.
pub struct Tip(pub SharedString);

impl gpui::Render for Tip {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        // As `.tip`: on the fill, where it stands out from a dialog.
        float(false, cx)
            .px(S3)
            .py(S2)
            .max_w(px(288.))
            .text_size(FS_S)
            .line_height(px(19.))
            .text_color(theme(cx).text)
            .child(self.0.clone())
    }
}

/// A tooltip for `.tooltip(…)`.
pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut gpui::Window, &mut App) -> gpui::AnyView {
    let text = text.into();
    move |_, cx| cx.new(|_| Tip(text.clone())).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_of_any_name() {
        assert_eq!(initials("Mo Salah"), "MS");
        assert_eq!(initials("élise"), "É");
        assert_eq!(initials("   "), "?");
        assert_eq!(initials("!!! ???"), "?");
    }
}
