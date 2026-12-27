//! The web client's icons (`client/src/components/Icon.svelte`), handed to
//! Rune as SVG and drawn in the colour they are given.

use rune::{Color, El, Icon};

mod table {
    include!(concat!(env!("OUT_DIR"), "/icons.rs"));
}

/// The icon the web client calls `name`, if it has one.
pub fn find(name: &str) -> Option<&'static Icon> {
    table::ICONS.iter().find(|i| i.name == name)
}

/// An icon by its name in the web client, `size` points square, in
/// `colour`. A name there is no icon for leaves the room empty.
pub fn icon(name: &str, size: f32, colour: Color) -> El {
    match find(name) {
        Some(i) => rune::icon(i, size).color(colour),
        None => rune::el().size(size, size),
    }
}

/// `icon`, in `hover` while the nearest hover group around it (an element
/// with `.hover_group()`) is pointed at: the colour an icon takes from its
/// button on the web.
pub fn icon_hover(name: &str, size: f32, colour: Color, hover: Color) -> El {
    icon(name, size, colour).group_color(hover)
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
            "folder",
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
            "camera",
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
            let icon = find(name).unwrap_or_else(|| panic!("{name}"));
            assert!(icon.view_box().is_some(), "{name}");
        }
        assert!(find("../x").is_none());
    }
}
