//! The web client's icons (`client/src/components/Icon.svelte`), served to
//! GPUI as `icons/<name>.svg` and drawn in the colour of the text around
//! them.

use std::borrow::Cow;

use gpui::{AssetSource, IntoElement, Pixels, SharedString, Styled, svg};

mod table {
    include!(concat!(env!("OUT_DIR"), "/icons.rs"));
}

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        let name = path
            .strip_prefix("icons/")
            .and_then(|p| p.strip_suffix(".svg"));
        Ok(name.and_then(|name| {
            table::ICONS
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, svg)| Cow::Borrowed(svg.as_bytes()))
        }))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(if path.trim_end_matches('/') == "icons" {
            table::ICONS
                .iter()
                .map(|(n, _)| SharedString::from(format!("icons/{n}.svg")))
                .collect()
        } else {
            Vec::new()
        })
    }
}

/// An icon by its name in the web client, `size` pixels square, in
/// `colour` (GPUI draws an SVG in its own colour, not its parent's).
pub fn icon(name: &'static str, size: Pixels, colour: gpui::Hsla) -> impl IntoElement {
    svg()
        .path(SharedString::from(format!("icons/{name}.svg")))
        .size(size)
        .flex_none()
        .text_color(colour)
}

/// `icon`, in `hover` while the element of `group` is pointed at: the
/// colour an icon takes from its button on the web.
pub fn icon_hover(
    name: &'static str,
    size: Pixels,
    colour: gpui::Hsla,
    group: &'static str,
    hover: gpui::Hsla,
) -> impl IntoElement {
    use gpui::InteractiveElement;
    svg()
        .path(SharedString::from(format!("icons/{name}.svg")))
        .size(size)
        .flex_none()
        .text_color(colour)
        .group_hover(group, move |s| s.text_color(hover))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_there() {
        for name in [
            "hash",
            "speaker",
            "mic",
            "mic-off",
            "headphones",
            "headphones-off",
            "hangup",
            "plus",
            "chevron",
            "users",
            "x",
            "copy",
            "warning",
            "check",
            "trash",
            "download",
            "upload",
            "send",
            "crown",
            "shield",
            "screen",
            "eye",
            "lock",
            "reply",
            "smile",
            "pencil",
            "clip",
            "file",
            "logout",
            "sliders",
            "music",
            "expand",
            "retry",
            "gamepad",
        ] {
            assert!(
                Assets.load(&format!("icons/{name}.svg")).unwrap().is_some(),
                "{name}"
            );
        }
        assert!(Assets.load("icons/../x.svg").unwrap().is_none());
    }
}
