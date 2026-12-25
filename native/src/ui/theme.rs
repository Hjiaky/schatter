//! How the window looks: the web client's design language
//! (`docs/design/identity.md`) in Rune. Areas differ by tone, not by lines;
//! one accent marks what is the person's own or new; three sizes of type.
//!
//! A theme sets colours and what surfaces are made of ([`Material`]), and
//! nothing else, so no theme can break a layout. The values are those of
//! `client/src/theme/themes.css`, one block per theme; the fixed sizes are
//! those of `tokens.css`. Glass and Liquid metal are this program's own:
//! what they are made of (`material.rs`) a style sheet does not have.

use rune::{Color, TextStyle, WindowBackdrop};

// ------------------------------------------------------------- fixed

/// Space: a 4/8 scale (`--s1` … `--s7`).
pub const S1: f32 = 4.0;
pub const S2: f32 = 8.0;
pub const S3: f32 = 12.0;
pub const S4: f32 = 16.0;
pub const S5: f32 = 24.0;
pub const S6: f32 = 32.0;

/// Type: three sizes (`--fs-s`, `--fs-m`, `--fs-l`).
pub const FS_S: f32 = 13.0;
pub const FS_M: f32 = 15.0;
pub const FS_L: f32 = 20.0;
/// An emoji shown as a picture to choose.
pub const EMOJI: f32 = 22.0;

/// Shape.
pub const RADIUS_XS: f32 = 4.0;
pub const RADIUS_S: f32 = 8.0;
pub const RADIUS: f32 = 10.0;
pub const RADIUS_L: f32 = 14.0;

/// Heights of controls.
pub const H_CONTROL: f32 = 40.0;
pub const H_ROW: f32 = 36.0;
pub const H_ICON: f32 = 32.0;
pub const H_SMALL: f32 = 28.0;
pub const H_CHIP: f32 = 26.0;
pub const H_COUNT: f32 = 18.0;

/// Widths of the columns, as the web client lays them out.
pub const RAIL: f32 = 64.0;
pub const SIDEBAR: f32 = 256.0;
pub const MEMBERS: f32 = 224.0;
/// The stage above the messages: watched screens, or a game.
pub const STAGE: f32 = 480.0;

/// The strongest accent a person may choose for themselves.
pub const MAX_CHROMA: f32 = 0.3;

/// Type as Rune takes it: the three sizes, at the weight of running text.
/// A text says its own style; nothing is inherited from what is around it.
/// Whether what is set apart gets a hairline ([`Theme::line`]).
pub const LINES: bool = match option_env!("SCHATTER_LINES") {
    Some(v) => !matches!(v.as_bytes(), b"none"),
    None => true,
};

/// Lines are as high as the web client's ([`line_of`]).
pub const TEXT_S: TextStyle = TextStyle::new(FS_S, 400.0).lh(line_of(FS_S));
pub const TEXT_M: TextStyle = TextStyle::new(FS_M, 400.0).lh(line_of(FS_M));
pub const TEXT_L: TextStyle = TextStyle::new(FS_L, 400.0).lh(line_of(FS_L));
/// The weights the web client uses beside the regular one.
pub const MEDIUM: f32 = 500.0;
pub const BOLD: f32 = 700.0;
/// How far the edges of a page that scrolls fade while something is
/// under them: the sign that there is more.
pub const EDGE_FADE: f32 = 24.0;

/// The height of a line of text of `size`: 1.55 of it, as the web
/// client's (`base.css`), in whole pixels (20 for the small size, 23 for
/// the middle one). Messages set their own 24 (`rich.rs`), as the web does.
pub const fn line_of(size: f32) -> f32 {
    (size * 1.55 + 0.5) as i32 as f32
}

/// A style of `size` at the regular weight.
pub const fn text_of(size: f32) -> TextStyle {
    TextStyle::new(size, 400.0).lh(line_of(size))
}

/// `style` at another weight.
pub const fn weight(style: TextStyle, weight: f32) -> TextStyle {
    TextStyle { weight, ..style }
}

// ------------------------------------------------------------ colour

/// The themes there are, in the order they are offered.
pub const THEMES: [(&str, &str); 12] = [
    ("moss-dark", "Moss"),
    ("moss-light", "Moss, light"),
    ("contrast-dark", "High contrast"),
    ("slate", "Slate"),
    ("paper", "Paper"),
    ("plum", "Plum"),
    ("tide", "Tide"),
    ("dawn", "Dawn"),
    ("oxblood", "Oxblood"),
    ("glass", "Glass"),
    ("glass-clear", "Clear glass"),
    ("metal", "Liquid metal"),
];

/// What a theme's surfaces are made of (`material.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Material {
    /// Colour and nothing else: every theme of the web client.
    #[default]
    Plain,
    /// Smoked panes over a picture of light; what floats blurs what is
    /// under it.
    Glass,
    /// Glass that is not smoked: the panes let nearly all of the light
    /// through, and what floats is a lens that bends what is under it,
    /// with light on its rim.
    Clear,
    /// Dark steel, with liquid metal where the window is held: the rail,
    /// the rim of what floats, of the button that goes on and of the
    /// server in view.
    Metal,
}

impl Material {
    /// Whether it is one of the two of glass, which share the lights under
    /// the window and the hairlines between its panes.
    pub fn glass(self) -> bool {
        matches!(self, Material::Glass | Material::Clear)
    }
}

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
        "oxblood" => Palette {
            dark: true,
            surface_rail: 0x200404,
            surface_side: 0x2b0606,
            surface: 0x370808,
            fill: 0x550101,
            fill_hover: 0x660e0e,
            ring: 0xffd7cd1a,
            shadow: 0x0c000066,
            text: 0xf5e6e2,
            text_2: 0xd7c0bb,
            text_3: 0xc9aea8,
            accent: (0.82, 0.12, 80.0),
            accent_lift: 0.045,
            on_accent: 0x1f1404,
            danger: 0xffa792,
            on_danger: 0x370808,
            veil: 0x120202a3,
        },
        // The colours Glass has where nothing may show through (the
        // system asks for less transparency), and what its panes are mixed
        // from: night blue, the accent the colour of ice.
        "glass" | "glass-clear" => Palette {
            dark: true,
            surface_rail: 0x0a0e1c,
            surface_side: 0x0f1528,
            surface: 0x141b31,
            fill: 0x222a45,
            fill_hover: 0x2e3857,
            ring: 0xffffff26,
            shadow: 0x02040c80,
            text: 0xf3f6fc,
            text_2: 0xc5cce0,
            text_3: 0xa0aac6,
            accent: (0.85, 0.09, 205.0),
            accent_lift: 0.045,
            on_accent: 0x04202a,
            danger: 0xffa39e,
            on_danger: 0x141b31,
            veil: 0x0407108c,
        },
        // Dark steel; the accent is polished silver.
        "metal" => Palette {
            dark: true,
            surface_rail: 0x0c0d0f,
            surface_side: 0x121316,
            surface: 0x18191d,
            fill: 0x23252a,
            fill_hover: 0x2f3238,
            ring: 0xe6ebf524,
            shadow: 0x00000073,
            text: 0xeef0f3,
            text_2: 0xb6bac2,
            text_3: 0x9197a0,
            accent: (0.87, 0.012, 250.0),
            accent_lift: 0.05,
            on_accent: 0x15171b,
            danger: 0xe89a8e,
            on_danger: 0x18191d,
            veil: 0x050506a6,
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

/// Writing on the accent and the accent as writing need 4.5:1; a little
/// more is asked, as `theme.js` does.
const LEAST: f64 = 4.56;

/// OKLCH in linear light, not cut to what a screen shows.
fn oklch_linear(l: f64, c: f64, h: f64) -> [f64; 3] {
    let (a, b) = (c * h.to_radians().cos(), c * h.to_radians().sin());
    let l3 = (l + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
    let m3 = (l - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
    let s3 = (l - 0.089_484_177_5 * a - 1.291_485_548 * b).powi(3);
    [
        4.076_741_662_1 * l3 - 3.307_711_591_3 * m3 + 0.230_969_929_2 * s3,
        -1.268_438_004_6 * l3 + 2.609_757_401_1 * m3 - 0.341_319_396_5 * s3,
        -0.004_196_086_3 * l3 - 0.703_418_614_7 * m3 + 1.707_614_701 * s3,
    ]
}

fn luminance(lin: [f64; 3]) -> f64 {
    0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2]
}

fn hex_luminance(n: u32) -> f64 {
    let part = |shift: u32| {
        let v = f64::from((n >> shift) & 0xff) / 255.0;
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    luminance([part(16), part(8), part(0)])
}

fn contrast(a: f64, b: f64) -> f64 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The strongest chroma a hue can be shown with at a lightness.
fn reach(l: f64, h: f64) -> f64 {
    if l <= 0.0 || l >= 1.0 {
        return 0.0;
    }
    let (mut lo, mut hi) = (0.0, 0.4);
    for _ in 0..12 {
        let mid = (lo + hi) / 2.0;
        if oklch_linear(l, mid, h)
            .iter()
            .all(|x| (0.0..=1.0).contains(x))
        {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo * 10000.0).floor() / 10000.0
}

/// How an accent of one's own is worn in a theme (`accent` in the web
/// client's `theme.js`, step for step): lightness, chroma, hue. The
/// lightness is the theme's unless the strength asked for cannot be shown
/// at it; then it moves towards where that hue is strongest, as far as
/// writing on the accent, and the accent as writing on every ground, stay
/// readable. What the screen cannot show is taken off the strength.
fn own_accent(p: &Palette, hue: f32, chroma: f32) -> (f32, f32, f32) {
    let h = if hue.is_finite() {
        (f64::from(hue).rem_euclid(360.0) * 10.0).round() / 10.0 % 360.0
    } else {
        0.0
    };
    let want = if chroma.is_finite() {
        // To four places, as the web client keeps it (`cleanAccent`):
        // an `f32` is not quite the number that was chosen.
        (f64::from(chroma).clamp(0.0, 0.3) * 10000.0).round() / 10000.0
    } else {
        0.0
    };
    let (tl, lift) = (f64::from(p.accent.0), f64::from(p.accent_lift));
    let on = hex_luminance(p.on_accent);
    let grounds = [p.surface_rail, p.surface_side, p.surface, p.fill].map(hex_luminance);
    let fit = |l: f64| want.min(reach(l, h)).min(reach(l + lift, h));
    let readable = |l: f64, c: f64| {
        let y = luminance(oklch_linear(l, c, h));
        contrast(on, y) >= LEAST
            && contrast(on, luminance(oklch_linear(l + lift, c, h))) >= LEAST
            && grounds.iter().all(|g| contrast(*g, y) >= LEAST)
    };
    let start = fit(tl);
    let mut best = (tl, if readable(tl, start) { start } else { 0.0 });
    for dir in [-1.0, 1.0] {
        let mut last = start;
        for k in 1..=120 {
            if last >= want - 0.0005 {
                break;
            }
            let l = ((tl + dir * f64::from(k) * 0.005) * 1000.0).round() / 1000.0;
            if !(0.2..=0.97).contains(&l) {
                break;
            }
            let c = fit(l);
            if c < last || !readable(l, c) {
                break;
            }
            last = c;
            let nearer = (l - tl).abs() < (best.0 - tl).abs();
            if c > best.1 + 0.0005 || (nearer && c >= best.1 - 0.0005) {
                best = (l, c);
            }
        }
    }
    (best.0 as f32, best.1 as f32, h as f32)
}

/// The colour an accent of one's own would be in a theme (an id or
/// `system`): what the settings paint their picks and sliders with.
pub fn accent_colour(theme: &str, system_dark: bool, hue: f32, chroma: f32) -> Color {
    let (l, c, h) = own_accent(&palette(resolve(theme, system_dark)), hue, chroma);
    oklch(l, c, h).colour()
}

/// The hue and strength of a theme's own accent: where a choice of one's
/// own starts.
pub fn theme_accent(theme: &str, system_dark: bool) -> (f32, f32) {
    let (_, c, h) = palette(resolve(theme, system_dark)).accent;
    (h.round(), c)
}

/// The colours the window is drawn in, by role. The window keeps the one
/// in use ([`super::Client::th`]); every part is handed it.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    /// Whether it is a dark theme.
    pub dark: bool,
    /// What its surfaces are made of.
    pub material: Material,
    /// What lies under everything: the window's own colour. The same as
    /// `surface` in a plain theme; under glass, what the panes stand on.
    pub ground: Color,
    /// What floats (a menu, a dialog) is filled with where it is not
    /// plain: under glass it lets through what it blurs.
    pub pane: Color,
    pub surface_rail: Color,
    pub surface_side: Color,
    pub surface: Color,
    pub fill: Color,
    pub fill_hover: Color,
    pub ring: Color,
    pub shadow: Color,
    pub text: Color,
    pub text_2: Color,
    pub text_3: Color,
    pub accent: Color,
    pub accent_strong: Color,
    /// 16 % of the accent, over whatever lies below.
    pub accent_soft: Color,
    pub on_accent: Color,
    pub danger: Color,
    pub danger_soft: Color,
    pub on_danger: Color,
    /// Speaking, in voice, sharing.
    pub live: Color,
    pub veil: Color,
    /// A pressed chip: the accent mixed into the fill, solid (D8).
    pub chip_on: Color,
    /// Behind video, and writing on it: a film is not themed.
    pub media: Color,
    pub on_media: Color,
    pub media_scrim: Color,
    /// Faces for people without a picture, else their initials (a
    /// setting, kept here because every picture of a person reads it).
    pub faces: bool,
    /// Nothing moves that need not (a setting, kept here as `faces` is):
    /// a face does not talk.
    pub still: bool,
    /// Whether what is behind the window shows through it: Clear glass,
    /// where the desktop hands the window what is behind it
    /// ([`backdrop_for`]). The lights under the window are then left out.
    pub through: bool,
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
    /// The hairline that rims what floats, a block of code, a file and a
    /// menu's groups: `ring`, or nothing in a build made with
    /// `SCHATTER_LINES=none`, where areas are told apart by their ground
    /// alone.
    pub fn line(&self) -> Color {
        if LINES { self.ring } else { transparent() }
    }

    /// The theme `look` stands for, where the system is dark or light as
    /// `system_dark` says.
    pub fn new(look: &Look, system_dark: bool) -> Self {
        Self::with(look, system_dark, true)
    }

    /// [`Theme::new`]; `clear`: whether one surface may show another
    /// through it. Where it may not (the system asks for less
    /// transparency), Glass is its colours and nothing else.
    pub fn with(look: &Look, system_dark: bool, clear: bool) -> Self {
        let id = resolve(&look.theme, system_dark);
        let p = palette(id);
        let (l, c, h) = match look.accent {
            // Hue and strength are the person's; how light it is, the
            // theme decides (`own_accent`).
            Some((hue, chroma)) => own_accent(&p, hue, chroma),
            None => p.accent,
        };
        let accent = oklch(l, c, h);
        let accent_strong = oklch(l + p.accent_lift, c, h);
        let fill = Srgb::rgb(p.fill);
        let danger = Srgb::rgb(p.danger);
        let material = match id {
            "glass" if clear => Material::Glass,
            "glass-clear" if clear => Material::Clear,
            "metal" => Material::Metal,
            _ => Material::Plain,
        };
        let plain = Self {
            dark: p.dark,
            material,
            ground: rgb(p.surface),
            pane: fill.colour(),
            surface_rail: rgb(p.surface_rail),
            surface_side: rgb(p.surface_side),
            surface: rgb(p.surface),
            fill: fill.colour(),
            fill_hover: rgb(p.fill_hover),
            ring: rgba(p.ring),
            shadow: rgba(p.shadow),
            text: rgb(p.text),
            text_2: rgb(p.text_2),
            text_3: rgb(p.text_3),
            accent: accent.colour(),
            accent_strong: accent_strong.colour(),
            accent_soft: Srgb { a: 0.16, ..accent }.colour(),
            on_accent: rgb(p.on_accent),
            danger: danger.colour(),
            danger_soft: Srgb { a: 0.14, ..danger }.colour(),
            on_danger: rgb(p.on_danger),
            live: accent.colour(),
            veil: rgba(p.veil),
            chip_on: mix(accent, fill, 0.28).colour(),
            media: rgb(0x000000),
            on_media: rgb(0xffffff),
            media_scrim: rgba(0x000000b3),
            faces: true,
            still: false,
            through: false,
        };
        match material {
            // Smoke over the light: the rail darkest, the middle dark
            // enough to read on, the columns beside it let most through.
            // Controls are a breath of white, so they read on every pane.
            Material::Glass => Self {
                ground: rgb(0x080b1a),
                surface_rail: rgba(0x05071266),
                surface_side: rgba(0x0a0e1e3d),
                surface: rgba(0x0a0f2080),
                fill: rgba(0xffffff17),
                fill_hover: rgba(0xffffff29),
                pane: rgba(0x1c244685),
                ..plain
            },
            // Clear: a breath of smoke, no more. The middle keeps enough
            // to read on; what floats is a lens (`material::pane`) over a
            // little of `pane`, which is all it has where no lens is drawn.
            Material::Clear => Self {
                ground: rgb(0x0a1024),
                surface_rail: rgba(0x05071238),
                surface_side: rgba(0x0a0e1e1f),
                surface: rgba(0x080c1a57),
                fill: rgba(0xffffff1c),
                fill_hover: rgba(0xffffff30),
                ring: rgba(0xffffff33),
                veil: rgba(0x04071052),
                pane: rgba(0x141b3880),
                ..plain
            },
            Material::Metal => Self {
                pane: rgb(p.surface),
                ..plain
            },
            Material::Plain => plain,
        }
    }
}

impl Theme {
    /// This theme where what is behind the window shows through it:
    /// Clear glass stands on smoke instead of its lights. `blurred`:
    /// whether the desktop blurs what is behind; where it does not, there
    /// is more smoke, since writing has to read over other windows as
    /// they are. Any other theme is as it was.
    pub fn seen_through(self, blurred: bool) -> Self {
        if self.material != Material::Clear {
            return self;
        }
        Self {
            ground: rgba(match (blurred, cfg!(windows)) {
                // Windows tints what it hands over; a Wayland desktop
                // does not.
                (true, true) => 0x0a102433,
                (true, false) => 0x0a102473,
                (false, _) => 0x080c1c8c,
            }),
            through: true,
            ..self
        }
    }
}

/// What the desktop is asked to do with what is behind the window for a
/// theme: for Clear glass to blur it (Windows 11's acrylic; the blur of a
/// Wayland desktop that has one), else nothing. It is asked only of a
/// desktop that says it can (`Client::backdrop_wanted`): asked of one
/// that cannot, Rune makes the window solid, where without the asking
/// what is behind shows through as it is. The window has to have been
/// made to be seen through (`main.rs`).
pub fn backdrop_for(theme: &str, clear: bool) -> WindowBackdrop {
    if theme != "glass-clear" || !clear {
        WindowBackdrop::None
    } else if cfg!(windows) {
        WindowBackdrop::Acrylic
    } else {
        WindowBackdrop::Blur
    }
}

/// The id a setting stands for: `system` is Moss, dark or light as the
/// system is.
pub fn resolve(theme: &str, system_dark: bool) -> &'static str {
    if let Some((id, _)) = THEMES.iter().find(|(id, _)| *id == theme) {
        return id;
    }
    if system_dark {
        "moss-dark"
    } else {
        "moss-light"
    }
}

/// A colour as a style sheet writes it: red, green and blue as the screen
/// is given them (sRGB), and how much of it there is. Rune's [`Color`] is
/// the same in linear light; [`Srgb::colour`] turns one into the other.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Srgb {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Srgb {
    /// `0xrrggbb`.
    pub fn rgb(n: u32) -> Self {
        let part = |shift: u32| ((n >> shift) & 0xff) as f32 / 255.0;
        Self {
            r: part(16),
            g: part(8),
            b: part(0),
            a: 1.0,
        }
    }

    /// `0xrrggbbaa`.
    pub fn rgba(n: u32) -> Self {
        Self {
            a: (n & 0xff) as f32 / 255.0,
            ..Self::rgb(n >> 8)
        }
    }

    pub fn colour(self) -> Color {
        let linear = |x: f32| {
            let x = if x.is_finite() {
                x.clamp(0.0, 1.0)
            } else {
                0.0
            };
            if x <= 0.040_45 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        };
        Color {
            r: linear(self.r),
            g: linear(self.g),
            b: linear(self.b),
            a: if self.a.is_finite() {
                self.a.clamp(0.0, 1.0)
            } else {
                1.0
            },
        }
    }
}

/// `0xrrggbb` as a colour.
pub fn rgb(n: u32) -> Color {
    Srgb::rgb(n).colour()
}

/// `0xrrggbbaa` as a colour.
pub fn rgba(n: u32) -> Color {
    Srgb::rgba(n).colour()
}

/// No colour at all.
pub const fn transparent() -> Color {
    Color::TRANSPARENT
}

/// `a` over `b`, `t` of `a`, as a style sheet mixes them (in sRGB).
pub fn mix(a: Srgb, b: Srgb, t: f32) -> Srgb {
    let t = t.clamp(0.0, 1.0);
    Srgb {
        r: a.r * t + b.r * (1.0 - t),
        g: a.g * t + b.g * (1.0 - t),
        b: a.b * t + b.b * (1.0 - t),
        a: 1.0,
    }
}

/// A colour in OKLCH (lightness 0..1, chroma, hue in degrees) as sRGB. A
/// colour the screen cannot show is cut channel by channel, as browsers do.
pub fn oklch(l: f32, c: f32, h: f32) -> Srgb {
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
    Srgb {
        r: gamma(r),
        g: gamma(g),
        b: gamma(bl),
        a: 1.0,
    }
}

/// A colour for a person, the same wherever they appear and in every
/// theme: the hue varies, saturation and lightness do not (as
/// `Avatar.svelte` does it). Writing on it is [`Theme::on_media`].
pub fn person(user: &str) -> Color {
    // Earth, moss and water tones (hue 20 to 200), so that pictures sit in
    // the palette.
    let hue = 20 + hue_of(user) / 2;
    hsl(hue as f32, 0.16, 0.42).colour()
}

/// A colour by hue (degrees), saturation and lightness, as a style sheet's
/// `hsl()`.
pub fn hsl(h: f32, s: f32, l: f32) -> Srgb {
    let h = if h.is_finite() {
        h.rem_euclid(360.0)
    } else {
        0.0
    };
    let (s, l) = (s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
    let a = s * l.min(1.0 - l);
    let part = |n: f32| {
        let k = (n + h / 30.0) % 12.0;
        l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    Srgb {
        r: part(0.0),
        g: part(8.0),
        b: part(4.0),
        a: 1.0,
    }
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
    format!("{left}{}{right}", mouth_of(speaking))
}

/// The mouth of a face now.
fn mouth_of(speaking: bool) -> &'static str {
    if speaking {
        let tick = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() / 130);
        TALKING[(tick % TALKING.len() as u128) as usize]
    } else {
        "_"
    }
}

/// An eye of a bot's face, on a face 36 wide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BotEye {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub hollow: bool,
}
const fn eye(x: f32, y: f32, w: f32, h: f32, hollow: bool) -> BotEye {
    BotEye { x, y, w, h, hollow }
}
/// The web client's `BOT_EYES`.
const BOT_EYES: [[BotEye; 2]; 5] = [
    [
        eye(9.0, 11.5, 6.0, 6.0, false),
        eye(21.0, 11.5, 6.0, 6.0, false),
    ],
    [
        eye(9.0, 11.5, 6.0, 6.0, true),
        eye(21.0, 11.5, 6.0, 6.0, true),
    ],
    [
        eye(8.0, 13.0, 8.0, 4.0, false),
        eye(20.0, 13.0, 8.0, 4.0, false),
    ],
    [
        eye(9.5, 10.5, 4.0, 8.0, false),
        eye(22.5, 10.5, 4.0, 8.0, false),
    ],
    [
        eye(9.0, 11.5, 6.0, 6.0, true),
        eye(21.0, 13.0, 6.0, 3.0, false),
    ],
];

/// The square eyes of a bot, by its key: the same in both clients.
pub fn bot_eyes(user: &str) -> [BotEye; 2] {
    BOT_EYES[hue_of(user) as usize % BOT_EYES.len()]
}

/// How far a bot's mouth is open; while it speaks it moves as a person's.
pub fn bot_mouth(speaking: bool) -> f32 {
    match mouth_of(speaking) {
        "_" | "." => 2.0,
        "u" => 3.0,
        "O" => 6.0,
        _ => 4.0,
    }
}

/// A colour somebody chose (`#rrggbb`), if it is one.
pub fn chosen(text: &str) -> Option<Color> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().map(rgb)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(c: Srgb) -> String {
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
        let _ = oklch(f32::NAN, f32::INFINITY, -1.0).colour();
    }

    #[test]
    fn lines_are_as_high_as_the_web_clients() {
        assert_eq!(line_of(FS_S), 20.0);
        assert_eq!(line_of(FS_M), 23.0);
        assert_eq!(line_of(FS_L), 31.0);
        assert_eq!(line_of(f32::NAN), 0.0);
        assert_eq!(TEXT_M.line_height, 23.0);
    }

    #[test]
    fn a_colour_is_handed_to_rune_in_linear_light() {
        assert_eq!(rgb(0xffffff), Color::WHITE);
        assert_eq!(rgb(0x000000), Color::BLACK);
        // Middle grey on a screen is about a fifth of the light.
        let grey = rgb(0x808080);
        assert!((grey.r - 0.2158).abs() < 0.001, "{}", grey.r);
        assert!((rgba(0x00000080).a - 0.502).abs() < 0.001);
        assert_eq!(hex(hsl(0.0, 1.0, 0.5)), "#ff0000");
        assert_eq!(hex(hsl(120.0, 1.0, 0.25)), "#008000");
        let _ = hsl(f32::NAN, 9.0, -1.0).colour();
    }

    #[test]
    fn every_theme_is_there_and_system_follows_the_system() {
        let look = Look::default();
        assert!(Theme::new(&look, true).dark);
        assert!(!Theme::new(&look, false).dark);
        for (id, _) in THEMES {
            assert_eq!(resolve(id, false), id);
            let p = palette(id);
            let made = Theme::new(
                &Look {
                    theme: id.into(),
                    accent: None,
                },
                false,
            );
            assert_eq!(
                made.material,
                match id {
                    "glass" => Material::Glass,
                    "glass-clear" => Material::Clear,
                    "metal" => Material::Metal,
                    _ => Material::Plain,
                },
                "{id}"
            );
            // Writing is always solid, whatever it stands on.
            assert_eq!(made.text.a, 1.0, "{id}");
            assert_eq!(
                p.dark,
                !matches!(id, "moss-light" | "paper" | "dawn"),
                "{id}"
            );
        }
        assert_eq!(resolve("nonsense", true), "moss-dark");
    }

    #[test]
    fn only_clear_glass_is_seen_through() {
        for (id, _) in THEMES {
            let look = Look {
                theme: id.into(),
                accent: None,
            };
            let made = Theme::new(&look, true).seen_through(true);
            assert_eq!(made.through, id == "glass-clear", "{id}");
            // Not blurred, there is more smoke to read on.
            let plain = Theme::new(&look, true).seen_through(false);
            assert!(plain.ground.a >= made.ground.a, "{id}");
            assert_eq!(
                backdrop_for(id, true).is_active(),
                id == "glass-clear",
                "{id}"
            );
            assert!(!backdrop_for(id, false).is_active(), "{id}");
        }
        assert!(!backdrop_for("nonsense", true).is_active());
    }

    #[test]
    fn glass_is_solid_where_nothing_may_show_through() {
        for id in ["glass", "glass-clear"] {
            let look = Look {
                theme: id.into(),
                accent: None,
            };
            let glass = Theme::with(&look, true, true);
            assert!(glass.material.glass(), "{id}");
            assert!(glass.surface.a < 1.0 && glass.pane.a < 1.0, "{id}");
            let solid = Theme::with(&look, true, false);
            assert_eq!(solid.material, Material::Plain, "{id}");
            for c in [
                solid.surface_rail,
                solid.surface_side,
                solid.surface,
                solid.fill,
                solid.pane,
                solid.ground,
            ] {
                assert_eq!(c.a, 1.0, "{id}");
            }
        }
    }

    #[test]
    fn an_own_accent_is_worn_as_the_web_client_wears_it() {
        // `window.schatterTheme.accent(theme, hue, chroma)` of
        // `client/public/theme.js`: theme, hue, chroma, and the lightness
        // and chroma it answers.
        let web: &[(&str, f32, f32, f32, f32)] = &[
            ("moss-dark", 27.0, 0.2, 0.691, 0.1606),
            ("moss-dark", 95.0, 0.17, 0.826, 0.1695),
            ("moss-dark", 255.0, 0.16, 0.671, 0.1497),
            ("moss-dark", 350.0, 0.3, 0.696, 0.188),
            ("moss-dark", 140.0, 0.05, 0.756, 0.05),
            ("moss-dark", 0.0, 0.0, 0.756, 0.0),
            ("moss-light", 27.0, 0.2, 0.521, 0.1918),
            ("moss-light", 95.0, 0.17, 0.501, 0.0925),
            ("moss-light", 255.0, 0.16, 0.501, 0.1484),
            ("moss-light", 350.0, 0.3, 0.526, 0.1985),
            ("moss-light", 140.0, 0.05, 0.461, 0.05),
            ("moss-light", 0.0, 0.0, 0.461, 0.0),
            ("contrast-dark", 27.0, 0.2, 0.655, 0.1867),
            ("contrast-dark", 95.0, 0.17, 0.84, 0.17),
            ("contrast-dark", 255.0, 0.16, 0.65, 0.1597),
            ("contrast-dark", 350.0, 0.3, 0.66, 0.2196),
            ("contrast-dark", 140.0, 0.05, 0.86, 0.05),
            ("contrast-dark", 0.0, 0.0, 0.86, 0.0),
            ("slate", 27.0, 0.2, 0.705, 0.1505),
            ("slate", 95.0, 0.17, 0.83, 0.17),
            ("slate", 255.0, 0.16, 0.69, 0.1391),
            ("slate", 350.0, 0.3, 0.71, 0.1758),
            ("slate", 140.0, 0.05, 0.77, 0.05),
            ("slate", 0.0, 0.0, 0.77, 0.0),
            ("paper", 27.0, 0.2, 0.494, 0.1808),
            ("paper", 95.0, 0.17, 0.474, 0.087),
            ("paper", 255.0, 0.16, 0.474, 0.1395),
            ("paper", 350.0, 0.3, 0.499, 0.1873),
            ("paper", 140.0, 0.05, 0.434, 0.05),
            ("paper", 0.0, 0.0, 0.434, 0.0),
            ("plum", 27.0, 0.2, 0.71, 0.1468),
            ("plum", 95.0, 0.17, 0.83, 0.17),
            ("plum", 255.0, 0.16, 0.695, 0.1363),
            ("plum", 350.0, 0.3, 0.72, 0.1667),
            ("plum", 140.0, 0.05, 0.8, 0.05),
            ("plum", 0.0, 0.0, 0.8, 0.0),
            ("tide", 27.0, 0.2, 0.72, 0.1393),
            ("tide", 95.0, 0.17, 0.83, 0.17),
            ("tide", 255.0, 0.16, 0.705, 0.1305),
            ("tide", 350.0, 0.3, 0.725, 0.1623),
            ("tide", 140.0, 0.05, 0.8, 0.05),
            ("tide", 0.0, 0.0, 0.8, 0.0),
            ("dawn", 27.0, 0.2, 0.502, 0.1841),
            ("dawn", 95.0, 0.17, 0.482, 0.0886),
            ("dawn", 255.0, 0.16, 0.482, 0.1421),
            ("dawn", 350.0, 0.3, 0.507, 0.1906),
            ("dawn", 140.0, 0.05, 0.442, 0.05),
            ("dawn", 0.0, 0.0, 0.442, 0.0),
            ("oxblood", 27.0, 0.2, 0.67, 0.1783),
            ("oxblood", 95.0, 0.17, 0.83, 0.17),
            ("oxblood", 255.0, 0.16, 0.655, 0.1597),
            ("oxblood", 350.0, 0.3, 0.675, 0.2095),
            ("oxblood", 140.0, 0.05, 0.82, 0.05),
            ("oxblood", 0.0, 0.0, 0.82, 0.0),
        ];
        for &(id, hue, chroma, l, c) in web {
            let (ml, mc, mh) = own_accent(&palette(id), hue, chroma);
            assert!(
                (ml - l).abs() < 0.0006,
                "{id} {hue} {chroma}: l {ml}, web {l}"
            );
            assert!(
                (mc - c).abs() < 0.0006,
                "{id} {hue} {chroma}: c {mc}, web {c}"
            );
            assert_eq!(mh, hue);
        }
        // This program's own themes take any hue at some strength too.
        for id in ["glass", "glass-clear", "metal"] {
            for hue in [27.0, 140.0, 255.0] {
                assert!(own_accent(&palette(id), hue, 0.2).1 > 0.05, "{id} {hue}");
            }
        }
        // Nonsense is grey at the theme's lightness, never a panic.
        for (hue, chroma) in [(f32::NAN, f32::NAN), (1e30, -4.0), (f32::INFINITY, 9.0)] {
            let (l, c, h) = own_accent(&palette("moss-dark"), hue, chroma);
            assert!(l.is_finite() && h.is_finite() && (0.0..=MAX_CHROMA).contains(&c));
            let look = Look {
                accent: Some((hue, chroma)),
                ..Look::default()
            };
            let _ = Theme::new(&look, true);
        }
        assert_eq!(theme_accent("moss-dark", true), (130.0, 0.061));
        assert_eq!(theme_accent("system", false), (132.0, 0.08));
    }

    /// One block of `themes.css`: the names it sets and what it sets them to.
    fn block<'a>(css: &'a str, id: &str) -> std::collections::BTreeMap<&'a str, &'a str> {
        let start = css
            .find(&format!("[data-theme='{id}'] {{"))
            .unwrap_or_else(|| panic!("{id} is not in themes.css"));
        let body = &css[start..];
        let body = &body[..body.find('}').expect("a block ends")];
        body.lines()
            .filter_map(|line| line.trim().trim_end_matches(';').split_once(": "))
            .collect()
    }

    /// `#rrggbb` as `0xrrggbb`; `rgb(r g b / a)` as `0xrrggbbaa`; a shadow
    /// by its colour.
    fn css_colour(value: &str) -> u32 {
        if let Some(hex) = value.strip_prefix('#') {
            return u32::from_str_radix(hex, 16).expect("hex");
        }
        let inside = &value[value.find("rgb(").expect("rgb") + 4..value.rfind(')').expect(")")];
        let (rgb, alpha) = inside.split_once(" / ").expect("alpha");
        let mut n = 0u32;
        for part in rgb.split(' ') {
            n = (n << 8) | part.parse::<u32>().expect("channel");
        }
        (n << 8) | (alpha.parse::<f32>().expect("alpha") * 255.0).round() as u32
    }

    #[test]
    fn every_theme_of_the_web_client_is_here_in_its_colours() {
        let css = include_str!("../../../client/src/theme/themes.css");
        let listed = include_str!("../../../client/src/lib/themes.ts");
        let mut ids = Vec::new();
        for line in listed.lines() {
            if let Some(rest) = line.trim().strip_prefix("{ id: '") {
                ids.push(rest.split('\'').next().expect("an id"));
            }
        }
        assert!(ids.len() >= 9, "{ids:?}");
        // In the web client's order, before this program's own.
        for (i, id) in ids.iter().enumerate() {
            assert_eq!(THEMES[i].0, *id);
            let b = block(css, id);
            let p = palette(id);
            let hex = |name: &str| css_colour(b[name]);
            assert_eq!(p.dark, b["color-scheme"] == "dark", "{id}");
            assert_eq!(p.surface_rail, hex("--surface-rail"), "{id}");
            assert_eq!(p.surface_side, hex("--surface-side"), "{id}");
            assert_eq!(p.surface, hex("--surface"), "{id}");
            assert_eq!(p.fill, hex("--fill"), "{id}");
            assert_eq!(p.fill_hover, hex("--fill-hover"), "{id}");
            assert_eq!(p.ring, hex("--ring"), "{id} ring");
            assert_eq!(p.shadow, hex("--shadow"), "{id} shadow");
            assert_eq!(p.text, hex("--text"), "{id}");
            assert_eq!(p.text_2, hex("--text-2"), "{id}");
            assert_eq!(p.text_3, hex("--text-3"), "{id}");
            let n = |name: &str| b[name].parse::<f32>().expect("a number");
            assert_eq!(
                p.accent,
                (n("--accent-l"), n("--accent-c"), n("--accent-h")),
                "{id}"
            );
            assert_eq!(p.accent_lift, n("--accent-lift"), "{id}");
            assert_eq!(p.on_accent, hex("--on-accent"), "{id}");
            assert_eq!(p.danger, hex("--danger"), "{id}");
            assert_eq!(p.on_danger, hex("--on-danger"), "{id}");
            assert_eq!(p.veil, hex("--veil"), "{id} veil");
            assert_eq!(b["--live"], "var(--accent)", "{id}");
        }
    }

    /// The eyes are the web client's, in its order (`client/src/lib/util.ts`).
    #[test]
    fn a_bots_eyes_are_the_web_clients() {
        let web = include_str!("../../../client/src/lib/util.ts");
        let list = &web[web.find("const BOT_EYES").unwrap()..];
        let list = &list[..list.find("];").unwrap()];
        let theirs: Vec<&str> = list
            .split('{')
            .skip(1)
            .map(|eye| eye.split('}').next().unwrap().trim())
            .collect();
        let ours: Vec<String> = BOT_EYES
            .iter()
            .flatten()
            .map(|e| {
                let hollow = if e.hollow { ", hollow: true" } else { "" };
                format!("x: {}, y: {}, w: {}, h: {}{hollow}", e.x, e.y, e.w, e.h)
            })
            .collect();
        assert_eq!(theirs, ours);
        assert_eq!(bot_eyes("abc"), BOT_EYES[hue_of("abc") as usize % 5]);
        assert_eq!(bot_mouth(false), 2.0);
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
