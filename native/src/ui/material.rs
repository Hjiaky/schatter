//! What a theme's surfaces are made of, where it is more than a colour
//! ([`Material`]): glass, and liquid metal. A plain theme gets from here
//! what it had before; no material changes a size or a place.
//!
//! **Glass** is a picture of light under the whole window ([`ground`]),
//! panes of smoke over it (the theme's surfaces, which let it through), a
//! hairline of light where two panes meet ([`edge`]), and whatever floats
//! blurring what is under it ([`pane`], [`veil`]). All of it is Rune's
//! own drawing and stands still: a window at rest draws nothing.
//!
//! **Liquid metal** is drawn by `crate::metal`, in the places [`metal`]
//! marks.

use rune::{El, Shadow, effect, el};

use super::theme::*;

/// How far what floats blurs what is under it, in points.
const BLUR: f32 = 28.0;
/// The same for the little that floats over writing (a message's
/// toolbar), which should not smear half a line.
const BLUR_SMALL: f32 = 14.0;
/// And for the veil under a dialog: the window goes out of focus.
const BLUR_VEIL: f32 = 9.0;

/// One light of the picture under glass: where it is (in parts of the
/// window), how far it reaches (points), its colour and how strong it is.
struct Light {
    at: [f32; 2],
    reach: f32,
    colour: u32,
    strength: f32,
}

/// The lights: sea green from the top left, violet from the right, rose
/// from below, blue in the far corner, and a little amber where the
/// violet ends. They are placed where the columns are; the middle, where
/// one reads, stays the calmest.
const LIGHTS: [Light; 5] = [
    Light {
        at: [0.06, 0.04],
        reach: 760.0,
        colour: 0x16c7b0,
        strength: 0.88,
    },
    Light {
        at: [0.98, 0.22],
        reach: 720.0,
        colour: 0x7350ff,
        strength: 0.9,
    },
    Light {
        at: [0.20, 1.06],
        reach: 640.0,
        colour: 0xe2478f,
        strength: 0.72,
    },
    Light {
        at: [0.86, 1.04],
        reach: 700.0,
        colour: 0x2f6dff,
        strength: 0.74,
    },
    Light {
        at: [1.02, -0.04],
        reach: 380.0,
        colour: 0xffa24d,
        strength: 0.5,
    },
];

/// What lies under the whole window, pinned to its edges: under glass the
/// picture of light, else nothing (the root's own colour is enough).
/// `scale`: 1 for the window; a small picture of the theme (the settings)
/// gives how much smaller it is, so the lights reach as far in it.
pub fn ground(th: &Theme, scale: f32) -> Option<El> {
    if th.material != Material::Glass {
        return None;
    }
    let scale = if scale.is_finite() {
        scale.clamp(0.01, 1.0)
    } else {
        1.0
    };
    let mut under = el()
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(th.ground);
    for light in &LIGHTS {
        let c = Srgb::rgb(light.colour);
        let at = |part: f32| {
            Srgb {
                a: light.strength * part,
                ..c
            }
            .colour()
        };
        // Falling off as light does, not as a cone: most of it near.
        under = under.child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radial_gradient(
                    light.at,
                    light.reach * scale,
                    [
                        (0.0, at(1.0)),
                        (0.2, at(0.78)),
                        (0.45, at(0.42)),
                        (0.7, at(0.16)),
                        (0.88, at(0.04)),
                        (1.0, at(0.0)),
                    ],
                ),
        );
    }
    Some(under)
}

/// The colour the window's root has: what everything stands on.
pub fn root(e: El, th: &Theme) -> El {
    match th.material {
        Material::Glass => e.fill(th.ground),
        _ => e.fill(th.surface),
    }
}

/// Which edge of a column meets its neighbour.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
}

/// Where two panes meet: under glass a hairline of light, as on the edge
/// of a sheet. It takes no room. Else the element as it was (areas differ
/// by tone, not by lines).
pub fn edge(e: El, edge: Edge, th: &Theme) -> El {
    if th.material != Material::Glass {
        return e;
    }
    let line = rgba(0xffffff14);
    e.border_sides(
        match edge {
            Edge::Left => [0.0, 0.0, 0.0, 1.0],
            Edge::Right => [0.0, 1.0, 0.0, 0.0],
        },
        line,
    )
}

/// What floats, filled: `ground` as [`super::parts::float`] has it. Under
/// glass it is one pane whatever it stands on, and blurs what is under it.
pub fn pane(e: El, ground: bool, small: bool, th: &Theme) -> El {
    match th.material {
        // Lighter where the light falls on it, from above.
        Material::Glass => e
            .fill(th.pane)
            .gradient(rgba(0xffffff12), rgba(0xffffff00))
            .backdrop_blur(if small { BLUR_SMALL } else { BLUR }),
        _ => e.fill(if ground { th.surface } else { th.fill }),
    }
}

/// The light on the upper edge of a pane of glass, inside its ring: a
/// shadow of light turned inward. Nothing else has one.
pub fn sheen(e: El, th: &Theme) -> El {
    if th.material != Material::Glass {
        return e;
    }
    e.box_shadow(Shadow {
        y: 1.0,
        inset: true,
        color: rgba(0xffffff2e),
        ..Shadow::default()
    })
}

/// The veil under a dialog: under glass the window behind goes out of
/// focus as well as dark.
pub fn veil(e: El, th: &Theme) -> El {
    let e = e.fill(th.veil);
    match th.material {
        Material::Glass => e.backdrop_blur(BLUR_VEIL),
        _ => e,
    }
}

/// Where liquid metal is drawn, and as what (`crate::metal` reads it).
#[derive(Clone, Copy, PartialEq)]
pub enum Metal {
    /// A slab: the whole of the element, dark, slow.
    Slab,
    /// A rim this wide inside the element's edge, bright.
    Rim(f32),
}

/// The mark of the places liquid metal is drawn in (`El::effect`).
pub const METAL_MARK: u32 = 0x5c4a;

/// A place for liquid metal as large as what it is put in, under what
/// comes after it, with corners of `radius`. Nothing where the theme is
/// not of metal.
pub fn metal(what: Metal, radius: f32, th: &Theme) -> Option<El> {
    if th.material != Material::Metal {
        return None;
    }
    let (kind, width) = match what {
        Metal::Slab => (0.0, 0.0),
        Metal::Rim(w) => (1.0, w.clamp(0.5, 8.0)),
    };
    Some(
        effect(METAL_MARK)
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .radius(radius)
            .effect_data([kind, width, 0.0, 0.0]),
    )
}
