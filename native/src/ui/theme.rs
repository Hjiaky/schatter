//! How the window looks: the web client's design language
//! (`docs/design/identity.md`) in GPUI. Areas differ by tone, not by lines;
//! one accent marks what is the person's own or new; three sizes of type.
//!
//! A theme sets colours and nothing else, so no theme can break a layout.
//! The values are those of `client/src/theme/themes.css`, one block per
//! theme; the fixed sizes are those of `tokens.css`.

use gpui::{App, Global, Hsla, Pixels, Rgba, WindowAppearance, px, rgb, rgba};

// ------------------------------------------------------------- fixed

/// Space: a 4/8 scale (`--s1` … `--s7`).
pub const S1: Pixels = px(4.);
pub const S2: Pixels = px(8.);
pub const S3: Pixels = px(12.);
pub const S4: Pixels = px(16.);
pub const S5: Pixels = px(24.);
pub const S6: Pixels = px(32.);

/// Type: three sizes (`--fs-s`, `--fs-m`, `--fs-l`).
pub const FS_S: Pixels = px(13.);
pub const FS_M: Pixels = px(15.);
pub const FS_L: Pixels = px(20.);
/// An emoji shown as a picture to choose.
pub const EMOJI: Pixels = px(22.);

/// Shape.
pub const RADIUS_XS: Pixels = px(4.);
pub const RADIUS_S: Pixels = px(8.);
pub const RADIUS: Pixels = px(10.);
pub const RADIUS_L: Pixels = px(14.);

/// Heights of controls.
pub const H_CONTROL: Pixels = px(40.);
pub const H_ROW: Pixels = px(36.);
pub const H_ICON: Pixels = px(32.);
pub const H_SMALL: Pixels = px(28.);
pub const H_CHIP: Pixels = px(26.);
pub const H_COUNT: Pixels = px(18.);

/// Widths of the columns, as the web client lays them out.
pub const RAIL: Pixels = px(64.);
pub const SIDEBAR: Pixels = px(256.);
pub const MEMBERS: Pixels = px(224.);
/// The stage above the messages: watched screens, or a game.
pub const STAGE: Pixels = px(480.);

/// The strongest accent a person may choose for themselves.
pub const MAX_CHROMA: f32 = 0.15;

// ------------------------------------------------------------ colour

/// The themes there are, in the order they are offered.
pub const THEMES: [(&str, &str); 8] = [
    ("moss-dark", "Moss"),
    ("moss-light", "Moss, light"),
    ("contrast-dark", "High contrast"),
    ("slate", "Slate"),
    ("paper", "Paper"),
    ("plum", "Plum"),
    ("tide", "Tide"),
    ("dawn", "Dawn"),
];

/// What a theme sets: `themes.css`, by role.
#[derive(Debug, Clone, Copy)]
struct Palette {
    dark: bool,
    surface_rail: u32,
    surface_side: u32,
    surface: u32,
    fill: u32,
    fill_hover: u32,
    /// `rgba` with alpha.
    ring: u32,
    shadow: u32,
    text: u32,
    text_2: u32,
    text_3: u32,
    accent: (f32, f32, f32),
    accent_lift: f32,
    on_accent: u32,
    danger: u32,
    on_danger: u32,
    veil: u32,
}

fn palette(id: &str) -> Palette {
    match id {
        "moss-light" => Palette {
            dark: false,
            surface_rail: 0xe6e1d4,
            surface_side: 0xece8dd,
            surface: 0xf6f3eb,
            fill: 0xe9e4d8,
            fill_hover: 0xddd7c8,
            ring: 0x322d1e1a,
            shadow: 0x3c372a29,
            text: 0x2b2a26,
            text_2: 0x56534b,
            text_3: 0x676359,
            accent: (0.461, 0.08, 132.2),
            accent_lift: -0.05,
            on_accent: 0xf6f3eb,
            danger: 0x9a4e3d,
            on_danger: 0xf6f3eb,
            veil: 0x3c372a52,
        },
        "contrast-dark" => Palette {
            dark: true,
            surface_rail: 0x080706,
            surface_side: 0x0e0d0b,
            surface: 0x141412,
            fill: 0x22221f,
            fill_hover: 0x343331,
            ring: 0xfffffa38,
            shadow: 0x00000080,
            text: 0xfcfaf6,
            text_2: 0xe6e4e0,
            text_3: 0xc5c4c0,
            accent: (0.86, 0.11, 130.0),
            accent_lift: 0.05,
            on_accent: 0x11190a,
            danger: 0xffaa93,
            on_danger: 0x141412,
            veil: 0x000000b3,
        },
        "slate" => Palette {
            dark: true,
            surface_rail: 0x141a22,
            surface_side: 0x1a2028,
            surface: 0x21272f,
            fill: 0x2c323b,
            fill_hover: 0x373e47,
            ring: 0xd7e1f517,
            shadow: 0x0000004d,
            text: 0xe1e7ee,
            text_2: 0xacb2b9,
            text_3: 0x959ba2,
            accent: (0.77, 0.085, 262.0),
            accent_lift: 0.045,
            on_accent: 0x0e1624,
            danger: 0xdb968d,
            on_danger: 0x21272f,
            veil: 0x0e10169e,
        },
        "paper" => Palette {
            dark: false,
            surface_rail: 0xe2d4bc,
            surface_side: 0xeadcc4,
            surface: 0xf6e8cf,
            fill: 0xe5d7bf,
            fill_hover: 0xdaccb4,
            ring: 0x4632141f,
            shadow: 0x503c1e2e,
            text: 0x2e2515,
            text_2: 0x554c3b,
            text_3: 0x655b49,
            accent: (0.434, 0.085, 255.0),
            accent_lift: -0.05,
            on_accent: 0xf6e8cf,
            danger: 0x9d3d31,
            on_danger: 0xf6e8cf,
            veil: 0x46372357,
        },
        "plum" => Palette {
            dark: true,
            surface_rail: 0x241225,
            surface_side: 0x2b192c,
            surface: 0x342135,
            fill: 0x412d42,
            fill_hover: 0x4f3a50,
            ring: 0xfadcf517,
            shadow: 0x0a000c57,
            text: 0xefe4ef,
            text_2: 0xbeb3bf,
            text_3: 0xa499a4,
            accent: (0.8, 0.11, 85.0),
            accent_lift: 0.045,
            on_accent: 0x1c1505,
            danger: 0xf08f87,
            on_danger: 0x342135,
            veil: 0x140a169e,
        },
        "tide" => Palette {
            dark: true,
            surface_rail: 0x001d29,
            surface_side: 0x012530,
            surface: 0x0a2d3a,
            fill: 0x183a47,
            fill_hover: 0x264854,
            ring: 0xc8ebfa17,
            shadow: 0x00080e57,
            text: 0xdbebf2,
            text_2: 0xabbac1,
            text_3: 0x93a2a9,
            accent: (0.8, 0.1, 185.0),
            accent_lift: 0.045,
            on_accent: 0x041a18,
            danger: 0xf09080,
            on_danger: 0x0a2d3a,
            veil: 0x0610189e,
        },
        "dawn" => Palette {
            dark: false,
            surface_rail: 0xe9d5c8,
            surface_side: 0xf1ddd0,
            surface: 0xfde8dc,
            fill: 0xecd8cb,
            fill_hover: 0xe0cdc0,
            ring: 0x5a281e1f,
            shadow: 0x6432282e,
            text: 0x33261d,
            text_2: 0x5b4c43,
            text_3: 0x6a5b51,
            accent: (0.442, 0.1, 315.0),
            accent_lift: -0.05,
            on_accent: 0xfde8dc,
            danger: 0xa8353a,
            on_danger: 0xfde8dc,
            veil: 0x502d2857,
        },
        // Moss, dark: also what shows for an id that is not known.
        _ => Palette {
            dark: true,
            surface_rail: 0x1b1a17,
            surface_side: 0x201f1c,
            surface: 0x262421,
            fill: 0x2f2d29,
            fill_hover: 0x3a3732,
            ring: 0xf0e8d714,
            shadow: 0x00000047,
            text: 0xe7e2d7,
            text_2: 0xb4ae9f,
            text_3: 0x9a9588,
            accent: (0.756, 0.061, 129.9),
            accent_lift: 0.046,
            on_accent: 0x1c2116,
            danger: 0xd09a8a,
            on_danger: 0x262421,
            veil: 0x12110f99,
        },
    }
}

/// The colours the window is drawn in, by role. Global: every part of the
/// window reads it with [`theme`].
#[derive(Debug, Clone)]
pub struct Theme {
    /// Whether it is a dark theme.
    #[allow(dead_code)]
    pub dark: bool,
    pub surface_rail: Hsla,
    pub surface_side: Hsla,
    pub surface: Hsla,
    pub fill: Hsla,
    pub fill_hover: Hsla,
    pub ring: Hsla,
    pub shadow: Hsla,
    pub text: Hsla,
    pub text_2: Hsla,
    pub text_3: Hsla,
    pub accent: Hsla,
    pub accent_strong: Hsla,
    /// 16 % of the accent, over whatever lies below.
    pub accent_soft: Hsla,
    pub on_accent: Hsla,
    pub danger: Hsla,
    pub danger_soft: Hsla,
    pub on_danger: Hsla,
    /// Speaking, in voice, sharing.
    pub live: Hsla,
    pub veil: Hsla,
    /// A pressed chip: the accent mixed into the fill, solid (D8).
    pub chip_on: Hsla,
    /// Behind video, and writing on it: a film is not themed.
    pub media: Hsla,
    pub on_media: Hsla,
    pub media_scrim: Hsla,
    /// Faces for people without a picture, else their initials (a
    /// setting, kept here because every picture of a person reads it).
    pub faces: bool,
    /// The interface's font and the one for code (`--font`, `--mono`).
    pub font: gpui::SharedString,
    pub mono: gpui::SharedString,
}

impl Global for Theme {}

/// The desktop's own fonts, as `system-ui` and `ui-monospace` are in a
/// browser: what fontconfig names for `sans-serif` and `monospace`, if
/// GPUI has them, else the first of a few common families there is.
pub fn system_fonts(cx: &App) -> (gpui::SharedString, gpui::SharedString) {
    let have = cx.text_system().all_font_names();
    let asked = |generic: &str| -> Option<String> {
        let out = std::process::Command::new("fc-match")
            .args(["-f", "%{family[0]}", generic])
            .output()
            .ok()?;
        String::from_utf8(out.stdout)
            .ok()
            .filter(|s| !s.is_empty() && s.len() < 100)
    };
    let pick = |generic: &str, common: &[&str], fallback: &str| -> gpui::SharedString {
        asked(generic)
            .into_iter()
            .chain(common.iter().map(|s| s.to_string()))
            .find(|f| have.iter().any(|h| h == f))
            .unwrap_or_else(|| fallback.to_owned())
            .into()
    };
    (
        pick(
            "sans-serif",
            &[
                "Inter",
                "Cantarell",
                "Noto Sans",
                "Ubuntu",
                "DejaVu Sans",
                "Liberation Sans",
                "Segoe UI",
            ],
            ".SystemUIFont",
        ),
        pick(
            "monospace",
            &[
                "DejaVu Sans Mono",
                "Noto Sans Mono",
                "Ubuntu Mono",
                "Liberation Mono",
                "Cascadia Mono",
                "Consolas",
            ],
            ".ZedMono",
        ),
    )
}

/// The theme as the person chose it: an id or `system`, and perhaps an
/// accent of their own (hue in degrees, chroma).
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub theme: String,
    pub accent: Option<(f32, f32)>,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            theme: "system".into(),
            accent: None,
        }
    }
}

impl Theme {
    /// The theme `look` stands for, where the system is light or dark as
    /// `appearance` says.
    pub fn new(
        look: &Look,
        appearance: WindowAppearance,
        fonts: &(gpui::SharedString, gpui::SharedString),
    ) -> Self {
        let id = resolve(&look.theme, appearance);
        let p = palette(id);
        let (l, mut c, mut h) = p.accent;
        if let Some((hue, chroma)) = look.accent {
            // The theme keeps the lightness, and with it the contrast.
            h = if hue.is_finite() {
                hue.rem_euclid(360.0)
            } else {
                h
            };
            c = if chroma.is_finite() {
                chroma.clamp(0.0, MAX_CHROMA)
            } else {
                c
            };
        }
        let accent = oklch(l, c, h);
        let accent_strong = oklch(l + p.accent_lift, c, h);
        let fill = rgb(p.fill);
        let danger = rgb(p.danger);
        Self {
            dark: p.dark,
            surface_rail: rgb(p.surface_rail).into(),
            surface_side: rgb(p.surface_side).into(),
            surface: rgb(p.surface).into(),
            fill: fill.into(),
            fill_hover: rgb(p.fill_hover).into(),
            ring: rgba(p.ring).into(),
            shadow: rgba(p.shadow).into(),
            text: rgb(p.text).into(),
            text_2: rgb(p.text_2).into(),
            text_3: rgb(p.text_3).into(),
            accent: accent.into(),
            accent_strong: accent_strong.into(),
            accent_soft: Rgba { a: 0.16, ..accent }.into(),
            on_accent: rgb(p.on_accent).into(),
            danger: danger.into(),
            danger_soft: Rgba { a: 0.14, ..danger }.into(),
            on_danger: rgb(p.on_danger).into(),
            live: accent.into(),
            veil: rgba(p.veil).into(),
            chip_on: mix(accent, fill, 0.28).into(),
            media: rgb(0x000000).into(),
            on_media: rgb(0xffffff).into(),
            media_scrim: rgba(0x000000b3).into(),
            faces: true,
            font: fonts.0.clone(),
            mono: fonts.1.clone(),
        }
    }
}

/// The id a setting stands for: `system` is Moss, dark or light as the
/// system is.
pub fn resolve(theme: &str, appearance: WindowAppearance) -> &'static str {
    if let Some((id, _)) = THEMES.iter().find(|(id, _)| *id == theme) {
        return id;
    }
    match appearance {
        WindowAppearance::Light | WindowAppearance::VibrantLight => "moss-light",
        _ => "moss-dark",
    }
}

/// The theme in use.
pub fn theme(cx: &App) -> &Theme {
    cx.global::<Theme>()
}

/// `a` over `b`, `t` of `a`.
pub fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    Rgba {
        r: a.r * t + b.r * (1.0 - t),
        g: a.g * t + b.g * (1.0 - t),
        b: a.b * t + b.b * (1.0 - t),
        a: 1.0,
    }
}

/// A colour in OKLCH (lightness 0..1, chroma, hue in degrees) as sRGB. A
/// colour the screen cannot show is cut channel by channel, as browsers do.
pub fn oklch(l: f32, c: f32, h: f32) -> Rgba {
    let (a, b) = {
        let h = h.to_radians();
        (c * h.cos(), c * h.sin())
    };
    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l3, m3, s3) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    let r = 4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_94 * s3;
    let g = -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_38 * s3;
    let bl = -0.004_196_086_3 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3;
    let gamma = |x: f32| {
        let x = if x.is_finite() {
            x.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if x <= 0.003_130_8 {
            12.92 * x
        } else {
            1.055 * x.powf(1.0 / 2.4) - 0.055
        }
    };
    Rgba {
        r: gamma(r),
        g: gamma(g),
        b: gamma(bl),
        a: 1.0,
    }
}

/// A colour for a person, the same wherever they appear and in every
/// theme: the hue varies, saturation and lightness do not (as
/// `Avatar.svelte` does it). Writing on it is [`Theme::on_media`].
pub fn person(user: &str) -> Hsla {
    // Earth, moss and water tones (hue 20 to 200), so that pictures sit in
    // the palette.
    let hue = 20 + hue_of(user) / 2;
    gpui::hsla(hue as f32 / 360.0, 0.16, 0.42, 1.0)
}

/// A hue for a person's key: FNV-1a over it, as `hueOf` in the web
/// client, so that a person has the same colour and face in both.
pub fn hue_of(user: &str) -> u32 {
    let mut n: u32 = 0x811c_9dc5;
    for unit in user.encode_utf16() {
        n ^= u32::from(unit);
        n = n.wrapping_mul(16_777_619);
    }
    n % 360
}

/// Eyes for the faces of people without a picture.
const EYES: [(&str, &str); 10] = [
    ("*", "*"),
    ("^", "^"),
    ("•", "•"),
    ("o", "o"),
    ("°", "°"),
    ("-", "-"),
    (">", "<"),
    ("=", "="),
    ("'", "'"),
    ("¬", "¬"),
];
/// Mouths in the order a talking face goes through them.
const TALKING: [&str; 8] = ["o", "O", "u", "o", ".", "O", "u", "_"];

/// A face like `*_*` for a person; while they speak its mouth moves, a
/// mouth every 130 ms.
pub fn face_of(user: &str, speaking: bool) -> String {
    let (left, right) = EYES[hue_of(user) as usize % EYES.len()];
    let mouth = if speaking {
        let tick = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() / 130);
        TALKING[(tick % TALKING.len() as u128) as usize]
    } else {
        "_"
    };
    format!("{left}{mouth}{right}")
}

/// A colour somebody chose (`#rrggbb`), if it is one.
pub fn chosen(text: &str) -> Option<Hsla> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().map(|n| rgb(n).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fonts() -> (gpui::SharedString, gpui::SharedString) {
        ("Sans".into(), "Mono".into())
    }

    fn hex(c: Rgba) -> String {
        let to = |x: f32| (x * 255.0).round() as u8;
        format!("#{:02x}{:02x}{:02x}", to(c.r), to(c.g), to(c.b))
    }

    #[test]
    fn the_accent_is_what_a_browser_draws() {
        // oklch(0.756 0.061 129.9), Moss dark's accent, as Chromium shows it.
        let moss = hex(oklch(0.756, 0.061, 129.9));
        assert!(
            ["#a3b88f", "#a3b890", "#a4b88f"].contains(&moss.as_str()),
            "{moss}"
        );
        assert_eq!(hex(oklch(1.0, 0.0, 0.0)), "#ffffff");
        assert_eq!(hex(oklch(0.0, 0.0, 0.0)), "#000000");
        // Out of the screen's range, and nonsense: cut, not wrong.
        let _ = oklch(0.9, 0.5, 30.0);
        let _ = oklch(f32::NAN, f32::INFINITY, -1.0);
    }

    #[test]
    fn every_theme_is_there_and_system_follows_the_system() {
        let look = Look::default();
        assert!(Theme::new(&look, WindowAppearance::Dark, &fonts()).dark);
        assert!(!Theme::new(&look, WindowAppearance::Light, &fonts()).dark);
        for (id, _) in THEMES {
            assert_eq!(resolve(id, WindowAppearance::Light), id);
            let p = palette(id);
            assert_eq!(
                p.dark,
                !matches!(id, "moss-light" | "paper" | "dawn"),
                "{id}"
            );
        }
        assert_eq!(resolve("nonsense", WindowAppearance::Dark), "moss-dark");
    }

    #[test]
    fn an_own_accent_keeps_the_lightness() {
        let look = Look {
            accent: Some((20.0, 9.0)),
            ..Look::default()
        };
        let own = Theme::new(&look, WindowAppearance::Dark, &fonts());
        let theirs = Theme::new(&Look::default(), WindowAppearance::Dark, &fonts());
        assert!((own.accent.l - theirs.accent.l).abs() < 0.12);
        let look = Look {
            accent: Some((f32::NAN, f32::NAN)),
            ..Look::default()
        };
        let _ = Theme::new(&look, WindowAppearance::Dark, &fonts());
    }

    #[test]
    fn faces_and_colours_are_the_web_clients() {
        // hueOf("abc") in the web client.
        let mut n: u32 = 0x811c_9dc5;
        for c in "abc".bytes() {
            n ^= u32::from(c);
            n = n.wrapping_mul(16_777_619);
        }
        assert_eq!(hue_of("abc"), n % 360);
        let face = face_of(&"ab".repeat(32), false);
        assert!(face.ends_with(EYES[hue_of(&"ab".repeat(32)) as usize % 10].1));
        assert_eq!(face.chars().nth(1), Some('_'));
    }

    #[test]
    fn colours_people_chose_are_read_with_care() {
        assert!(chosen("#a3b88f").is_some());
        for bad in ["a3b88f", "#a3b88", "#a3b88fz", "#ÿÿÿÿÿÿ", ""] {
            assert!(chosen(bad).is_none(), "{bad}");
        }
    }
}
