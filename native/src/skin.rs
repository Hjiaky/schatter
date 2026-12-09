//! The picture behind a person's card, as the web client draws it
//! (`client/src/lib/skin.ts`, `look.ts` and `SkinBand.svelte`): a finish,
//! a pattern and its colours, all worked out from a seed. For whoever
//! wears nothing, the seed is their identity key. A picture out of a case
//! has a seed of its own, a tier and a heat.
//!
//! The same seed has to give the same picture here as there, or an item
//! looks different on the two clients: the dice, the choice of finish and
//! the colours are the web client's to the bit, and the picture is the
//! same SVG, drawn by resvg instead of a browser. Liquid metal is worked
//! out point by point there too, and is here.
//!
//! What a server says of an item is three numbers within their ranges
//! (the core sees to that): nothing here reads text from a server, every
//! picture is of one fixed size and made of a fixed number of shapes, and
//! nothing is fetched. A picture is made on a thread of its own
//! ([`Painter`]), a few at a time, and the window keeps
//! [`MAX_KEPT`] of them.

// The web client writes 3.1416 and 6.283 where it means π and τ, and the
// pictures have to come out as its do.
#![allow(clippy::approx_constant)]

use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::sync::mpsc;

use rune::Pixels;

/// How rare a picture is, the commonest first, each known by its colour.
pub const TIERS: [&str; 5] = ["grey", "green", "blue", "purple", "gold"];
/// Of a hundred pictures out of a case, how many are of each tier.
pub const ODDS: [u32; 5] = [60, 25, 10, 4, 1];
/// A tier's own colour: data, shown as a fill or a glow, never as writing.
pub const TIER_COLOUR: [u32; 5] = [0x8d887b, 0x6dbb74, 0x5b9be6, 0xa878e8, 0xf0c24a];
/// The rarest tier, and the highest heat in per mille.
pub const MAX_TIER: u32 = 4;
pub const MAX_HEAT: u32 = 1000;

/// The finishes of each tier, in the web client's order (which decides
/// nothing: see [`skin_of`]).
const FINISHES: [&[&str]; 5] = [
    &["ash", "blocks", "smoke"],
    &["camo", "marble", "scales"],
    &["flames", "ember", "haze", "tempered"],
    &["ribbons", "nebula", "crystal"],
    &["eclipse", "meteors", "sunrise", "liquid metal"],
];

/// What a picture is drawn from: a tier (0 to 4), a seed as the web
/// client writes it, and a heat in per mille.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Look {
    pub tier: u32,
    pub seed: String,
    pub heat: u32,
}

impl Look {
    /// An item as a server says it: `None` where it is not one. The seed
    /// is written as the web client writes it: hexadecimal, without
    /// leading zeros (`look.ts`).
    pub fn of_item(tier: u32, seed: u32, heat: u32) -> Option<Look> {
        (tier <= MAX_TIER && heat <= MAX_HEAT).then(|| Look {
            tier,
            seed: format!("{seed:x}"),
            heat,
        })
    }

    /// What stands behind the card of `id`: what they wear if that is an
    /// item, else the picture of their key (`cardLook`).
    pub fn card(id: &str, worn: Option<(u32, u32, u32)>) -> Look {
        worn.and_then(|(tier, seed, heat)| Look::of_item(tier, seed, heat))
            .unwrap_or_else(|| Look {
                tier: 0,
                // A key is a few dozen letters; more is no key, and would
                // only cost.
                seed: id.chars().take(128).collect(),
                heat: 500,
            })
    }

    fn heat(&self) -> f64 {
        f64::from(self.heat.min(MAX_HEAT)) / 1000.0
    }

    fn tier(&self) -> usize {
        self.tier.min(MAX_TIER) as usize
    }

    /// The name of its finish (the web client's id of it) and its pattern
    /// number: what is said of it beside it (`factsOf`).
    pub fn facts(&self) -> (&'static str, u32) {
        let skin = skin_of(&self.seed, self.tier(), self.heat());
        (skin.finish, skin.pattern)
    }

    /// Its heat as the web client writes it: three places after the
    /// point.
    pub fn heat_text(&self) -> String {
        format!("{:.3}", self.heat())
    }
}

/// A row of numbers from 0 to 1 that follows from a text alone (FNV-1a
/// over its UTF-16 units, then mulberry32), as `skin.ts` throws them.
pub struct Dice(u32);

impl Dice {
    pub fn new(id: &str) -> Dice {
        let mut h: u32 = 2_166_136_261;
        for unit in id.encode_utf16() {
            h ^= u32::from(unit);
            h = h.wrapping_mul(16_777_619);
        }
        Dice(h)
    }

    pub fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6d2b_79f5);
        let mut t = self.0;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        f64::from(t ^ (t >> 14)) / 4_294_967_296.0
    }
}

fn hsl(h: f64, s: f64, l: f64) -> [f64; 3] {
    let a = s * l.min(1.0 - l);
    let f = |n: f64| {
        let k = (n + h / 30.0) % 12.0;
        l - a * (-1.0f64).max((k - 3.0).min(9.0 - k).min(1.0))
    };
    [f(0.0), f(8.0), f(4.0)]
}

/// What a seed works out to.
#[derive(Debug, Clone, PartialEq)]
pub struct Skin {
    pub finish: &'static str,
    pub heat: f64,
    /// The pattern: which piece of the noise, or which throw of the dice.
    pub pattern: u32,
    pub angle: u32,
    /// Four colours, dark to bright, each from 0 to 1.
    pub colours: [[f64; 3]; 4],
}

/// `skinOf`: the finish, pattern and colours of `id` in `tier`.
pub fn skin_of(id: &str, tier: usize, heat: f64) -> Skin {
    let tier = tier.min(MAX_TIER as usize);
    let mut next = Dice::new(id);
    let grey = tier == 0;
    let s = if grey { 0.42 } else { 0.85 } + heat * 0.3;
    let l = if grey { 0.8 } else { 0.92 } + heat * 0.16;
    next.next();
    // Each finish of the tier draws a number from the seed and its own
    // name, and the highest has it: so a finish added later takes only the
    // items its own number wins.
    let mut finish = FINISHES[tier][0];
    let mut best = -1.0;
    for candidate in FINISHES[tier] {
        let drawn = Dice::new(&format!("{id}:finish:{candidate}")).next();
        if drawn > best {
            best = drawn;
            finish = candidate;
        }
    }
    let pattern = (next.next() * 1000.0).floor() as u32;
    let angle = (next.next() * 360.0).floor() as u32;
    let hue = next.next() * 360.0;
    let near = hue + 25.0 + next.next() * 35.0;
    let far = hue + 150.0 + next.next() * 60.0;
    Skin {
        finish,
        heat,
        pattern,
        angle,
        colours: [
            hsl(hue, 0.5 * s, 0.13),
            hsl(near % 360.0, 0.5 * s, 0.3 * l),
            hsl(hue, (0.55 * s).min(1.0), 0.46 * l),
            hsl(far % 360.0, (0.7 * s).min(1.0), (0.64 * l).min(0.8)),
        ],
    }
}

/// A star of the rarest tier: where it stands (in per cent of the band),
/// which letter it is, and how long after the others it twinkles, in
/// milliseconds (`stars`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Star {
    pub x: f64,
    pub y: f64,
    pub sign: char,
    pub delay: f64,
}

/// The stars of `seed`, at most 64.
pub fn stars(seed: &str, count: usize) -> Vec<Star> {
    let mut next = Dice::new(&format!("{seed}:stars"));
    (0..count.min(64))
        .map(|_| {
            let x = (next.next() * 96.0 + 2.0).round();
            let y = (next.next() * 80.0 + 6.0).round();
            let sign = ['*', '+', '.', '\''][((next.next() * 4.0).floor() as usize).min(3)];
            let delay = (next.next() * 2400.0).round();
            Star { x, y, sign, delay }
        })
        .collect()
}

// ------------------------------------------------------------ the SVG

const W: f64 = 300.0;
const H: f64 = 96.0;

/// A number as JavaScript writes it in a template.
fn n(x: f64) -> String {
    if x == 0.0 || !x.is_finite() {
        "0".into()
    } else {
        format!("{x}")
    }
}

/// `toFixed`.
fn f(x: f64, places: usize) -> String {
    format!("{:.*}", places, x + 0.0)
}

fn hex(c: [f64; 3]) -> String {
    let byte = |v: f64| (v * 255.0).round().clamp(0.0, 255.0) as u8;
    format!("#{:02x}{:02x}{:02x}", byte(c[0]), byte(c[1]), byte(c[2]))
}

fn css(h: f64, sat: f64, light: f64) -> String {
    hex(hsl(((h % 360.0) + 360.0) % 360.0, sat, light))
}

/// Noise, made grey and pulled apart, then given the colours.
fn noise(skin: &Skin, frequency: &str, steps: bool, order: &[usize]) -> String {
    let table = |channel: usize| {
        order
            .iter()
            .map(|&i| f(skin.colours[i][channel], 3))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let kind = if steps { "discrete" } else { "table" };
    format!(
        "<filter id=\"f\" x=\"0\" y=\"0\" width=\"100%\" height=\"100%\" color-interpolation-filters=\"sRGB\">\
<feTurbulence type=\"fractalNoise\" baseFrequency=\"{frequency}\" numOctaves=\"2\" seed=\"{}\"/>\
<feColorMatrix values=\"2.6 0 0 0 -0.8  2.6 0 0 0 -0.8  2.6 0 0 0 -0.8  0 0 0 0 1\"/>\
<feComponentTransfer><feFuncR type=\"{kind}\" tableValues=\"{}\"/><feFuncG type=\"{kind}\" tableValues=\"{}\"/>\
<feFuncB type=\"{kind}\" tableValues=\"{}\"/></feComponentTransfer></filter>\
<rect x=\"-150\" y=\"-150\" width=\"600\" height=\"400\" filter=\"url(#f)\" transform=\"rotate({} 150 48)\"/>",
        skin.pattern,
        table(0),
        table(1),
        table(2),
        skin.angle
    )
}

fn bend(seed: u32, frequency: &str, scale: f64) -> String {
    format!(
        "<filter id=\"b\" x=\"-10%\" y=\"-10%\" width=\"120%\" height=\"120%\"><feTurbulence type=\"fractalNoise\" baseFrequency=\"{frequency}\" numOctaves=\"2\" seed=\"{seed}\"/>\
<feDisplacementMap in=\"SourceGraphic\" scale=\"{}\" xChannelSelector=\"R\" yChannelSelector=\"G\"/></filter>",
        n(scale)
    )
}

/// Small lights on a dark ground.
fn lights(next: &mut Dice, count: usize) -> String {
    let mut out = String::new();
    for _ in 0..count {
        let big = next.next() > 0.9;
        let cx = f(next.next() * W, 1);
        let cy = f(next.next() * H, 1);
        let r = if big {
            "1.3".to_owned()
        } else {
            n(0.4 + next.next() * 0.5)
        };
        let opacity = f(0.35 + next.next() * 0.65, 2);
        let _ = write!(
            out,
            "<circle cx=\"{cx}\" cy=\"{cy}\" r=\"{r}\" fill=\"#fff\" opacity=\"{opacity}\"/>"
        );
    }
    out
}

/// The finish drawn, as the inside of an SVG 300 by 96 (`body`). Liquid
/// metal is no SVG: see [`metal`].
fn body(skin: &Skin, id: &str) -> String {
    let c: Vec<String> = skin.colours.iter().map(|&c| hex(c)).collect();
    let mut next = Dice::new(&format!("{id}:{}", skin.pattern));
    let sky = format!(
        "<linearGradient id=\"n\" x2=\"0\" y2=\"1\"><stop offset=\"0\" stop-color=\"#05060d\"/><stop offset=\"1\" stop-color=\"{}\"/></linearGradient><rect width=\"300\" height=\"96\" fill=\"url(#n)\"/>",
        c[0]
    );
    let heat = skin.heat;
    let seed = skin.pattern;
    match skin.finish {
        "smoke" => noise(skin, "0.007 0.022", false, &[0, 1, 0, 2, 1, 0, 1]),
        "scales" => {
            let size = 16 + (seed % 3) * 4;
            let half = n(f64::from(size) / 2.0);
            let turn = (skin.angle % 4) * 90;
            let stroke = format!("stroke=\"{}\" stroke-width=\"1.2\"", c[3]);
            format!(
                "<pattern id=\"p\" width=\"{size}\" height=\"{size}\" patternUnits=\"userSpaceOnUse\" patternTransform=\"rotate({turn})\"><rect width=\"{size}\" height=\"{size}\" fill=\"{c0}\"/>\
<circle cx=\"{half}\" cy=\"0\" r=\"{half}\" fill=\"{c1}\" {stroke}/><circle cx=\"0\" cy=\"{half}\" r=\"{half}\" fill=\"{c2}\" {stroke}/>\
<circle cx=\"{size}\" cy=\"{half}\" r=\"{half}\" fill=\"{c2}\" {stroke}/><circle cx=\"{half}\" cy=\"{size}\" r=\"{half}\" fill=\"{c1}\" {stroke}/></pattern>\
<linearGradient id=\"g\" x2=\"0\" y2=\"1\"><stop offset=\"0\" stop-color=\"#000\" stop-opacity=\"0\"/><stop offset=\"1\" stop-color=\"#000\" stop-opacity=\"0.45\"/></linearGradient>\
<rect width=\"300\" height=\"96\" fill=\"url(#p)\"/><rect width=\"300\" height=\"96\" fill=\"url(#g)\"/>",
                c0 = c[0],
                c1 = c[1],
                c2 = c[2],
            )
        }
        "flames" => {
            let fire: [&str; 4] = match seed % 8 {
                0 => ["#071a52", "#1d56c9", "#58b6ff", "#e2f7ff"],
                1 => ["#06371c", "#17994a", "#7fe38a", "#efffd9"],
                _ => ["#6f1206", "#d43d16", "#f79a1f", "#ffe682"],
            };
            let mut out = format!(
                "<linearGradient id=\"n\" x2=\"0\" y2=\"1\"><stop offset=\"0\" stop-color=\"#090404\"/><stop offset=\"1\" stop-color=\"{}\"/></linearGradient><rect width=\"300\" height=\"96\" fill=\"url(#n)\"/>",
                fire[0]
            );
            out += &bend(seed, "0.022 0.04", 13.0);
            out += "<filter id=\"s\"><feGaussianBlur stdDeviation=\"0.7\"/></filter><g filter=\"url(#b)\"><g filter=\"url(#s)\">";
            for (layer, fill) in fire.iter().enumerate() {
                let layer = layer as f64;
                let reach = (1.05 - layer * 0.23) * (0.5 + heat * 0.5) * H;
                let width = 46.0 - layer * 8.0;
                let mut d = String::new();
                let mut x = -30.0 + next.next() * 10.0;
                while x < W + 30.0 {
                    let h = reach * (0.5 + next.next() * 0.5);
                    let lean = (next.next() - 0.5) * width * 0.9;
                    let w = width * (0.7 + next.next() * 0.6);
                    let foot = n(H + 12.0);
                    let _ = write!(
                        d,
                        "M{} {foot}C{} {} {} {} {} {}C{} {} {} {} {} {foot}Z",
                        f(x - w / 2.0, 1),
                        f(x - w * 0.75, 1),
                        f(H - h * 0.35, 1),
                        f(x + lean * 0.3 - w * 0.12, 1),
                        f(H - h * 0.6, 1),
                        f(x + lean, 1),
                        f(H - h, 1),
                        f(x + lean * 0.5 + w * 0.3, 1),
                        f(H - h * 0.55, 1),
                        f(x + w * 0.75, 1),
                        f(H - h * 0.3, 1),
                        f(x + w / 2.0, 1),
                    );
                    x += width * (0.5 + next.next() * 0.3);
                }
                let _ = write!(out, "<path d=\"{d}\" fill=\"{fill}\"/>");
            }
            out += "</g></g>";
            let sparks = 6 + (heat * 10.0).round() as usize;
            for _ in 0..sparks {
                let cx = f(next.next() * W, 1);
                let cy = f(next.next() * H * 0.55, 1);
                let r = f(0.5 + next.next() * 0.8, 1);
                let o = f(0.4 + next.next() * 0.6, 2);
                let _ = write!(
                    out,
                    "<circle cx=\"{cx}\" cy=\"{cy}\" r=\"{r}\" fill=\"{}\" opacity=\"{o}\"/>",
                    fire[3]
                );
            }
            out
        }
        "ember" => {
            let mut out = "<linearGradient id=\"n\" x2=\"0\" y2=\"1\"><stop offset=\"0\" stop-color=\"#0c0605\"/><stop offset=\"1\" stop-color=\"#3a0d05\"/></linearGradient><rect width=\"300\" height=\"96\" fill=\"url(#n)\"/>\
<filter id=\"s\" x=\"-20%\" y=\"-20%\" width=\"140%\" height=\"140%\"><feGaussianBlur stdDeviation=\"2.4\"/></filter>"
                .to_owned();
            let count = 26 + (heat * 22.0).round() as usize;
            let coals: Vec<[f64; 4]> = (0..count)
                .map(|_| {
                    let x = next.next() * W;
                    let y = 12.0 + next.next() * (H - 12.0);
                    let r = 2.5 + next.next() * 6.0;
                    [x, y, r, next.next()]
                })
                .collect();
            out += "<g filter=\"url(#s)\">";
            for [x, y, r, glow] in &coals {
                let fill = if *glow > 0.5 { "#f2701c" } else { "#c7310f" };
                let _ = write!(
                    out,
                    "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{fill}\" opacity=\"{}\"/>",
                    f(*x, 1),
                    f(*y, 1),
                    f(r * 1.5, 1),
                    f(0.45 + glow * 0.5, 2)
                );
            }
            out += "</g>";
            for [x, y, r, glow] in &coals {
                let fill = if *glow > 0.7 { "#fff1b8" } else { "#ffb347" };
                let _ = write!(
                    out,
                    "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{fill}\" opacity=\"{}\"/>",
                    f(*x, 1),
                    f(*y, 1),
                    f(r * 0.45, 1),
                    f(0.5 + glow * 0.5, 2)
                );
            }
            out
        }
        "nebula" => {
            let mut out = sky.clone()
                + "<filter id=\"s\" x=\"-30%\" y=\"-30%\" width=\"160%\" height=\"160%\"><feGaussianBlur stdDeviation=\"10\"/></filter><g filter=\"url(#s)\">";
            for i in 0..5 {
                let cx = f(next.next() * W, 0);
                let cy = f(20.0 + next.next() * 56.0, 0);
                let rx = f(40.0 + next.next() * 50.0, 0);
                let ry = f(14.0 + next.next() * 20.0, 0);
                let opacity = f(0.45 + heat * 0.4, 2);
                let turn = f(next.next() * 50.0 - 25.0, 0);
                let _ = write!(
                    out,
                    "<ellipse cx=\"{cx}\" cy=\"{cy}\" rx=\"{rx}\" ry=\"{ry}\" fill=\"{}\" opacity=\"{opacity}\" transform=\"rotate({turn} 150 48)\"/>",
                    c[1 + (i % 3)]
                );
            }
            out + "</g>" + &lights(&mut next, 70)
        }
        "eclipse" => {
            let x = 90.0 + next.next() * 120.0;
            let y = 46.0 + next.next() * 6.0;
            let mut rays = String::new();
            for i in 0..14 {
                let turn = (f64::from(i) / 14.0) * 6.283 + next.next() * 0.3;
                let long = 30.0 + next.next() * (24.0 + heat * 40.0);
                let wide = 0.06 + next.next() * 0.07;
                let _ = write!(
                    rays,
                    "<path d=\"M{} {}L{} {}L{} {}Z\" fill=\"#ffe9a8\" opacity=\"0.55\"/>",
                    f(x + (turn - wide).cos() * 19.0, 1),
                    f(y + (turn - wide).sin() * 19.0, 1),
                    f(x + turn.cos() * long, 1),
                    f(y + turn.sin() * long, 1),
                    f(x + (turn + wide).cos() * 19.0, 1),
                    f(y + (turn + wide).sin() * 19.0, 1),
                );
            }
            let (x, y) = (n(x), n(y));
            format!(
                "{sky}{}<radialGradient id=\"m\" gradientUnits=\"userSpaceOnUse\" cx=\"{x}\" cy=\"{y}\" r=\"62\"><stop offset=\"0.28\" stop-color=\"#fff6d2\" stop-opacity=\"0.95\"/><stop offset=\"0.5\" stop-color=\"#f0c24a\" stop-opacity=\"0.5\"/><stop offset=\"1\" stop-color=\"{}\" stop-opacity=\"0\"/></radialGradient>\
<filter id=\"s\"><feGaussianBlur stdDeviation=\"1.6\"/></filter><circle cx=\"{x}\" cy=\"{y}\" r=\"62\" fill=\"url(#m)\"/><g filter=\"url(#s)\">{rays}</g>\
<circle cx=\"{x}\" cy=\"{y}\" r=\"20\" fill=\"#05050a\" stroke=\"#fff8dc\" stroke-width=\"1.1\"/>",
                lights(&mut next, 36),
                c[2]
            )
        }
        "meteors" => {
            let lean = 0.3 + next.next() * 0.35;
            let mut out = sky.clone()
                + &lights(&mut next, 46)
                + "<linearGradient id=\"t\"><stop offset=\"0\" stop-color=\"#fff\" stop-opacity=\"0\"/><stop offset=\"0.8\" stop-color=\"#f0c24a\" stop-opacity=\"0.8\"/><stop offset=\"1\" stop-color=\"#fff\"/></linearGradient>";
            let count = 5 + (heat * 9.0).round() as usize;
            let turn = lean.atan() * 57.3 + 180.0 - 2.0 * lean.atan() * 57.3;
            for _ in 0..count {
                let x = next.next() * (W + 60.0);
                let y = next.next() * H;
                let long = 24.0 + next.next() * 60.0;
                let _ = write!(
                    out,
                    "<g transform=\"translate({} {}) rotate({})\"><rect x=\"{}\" y=\"-0.7\" width=\"{}\" height=\"1.4\" rx=\"0.7\" fill=\"url(#t)\"/><circle r=\"1.4\" fill=\"#fff\"/></g>",
                    f(x, 0),
                    f(y, 0),
                    f(turn, 1),
                    n(-f(long, 0).parse::<f64>().unwrap_or(0.0)),
                    f(long, 0)
                );
            }
            out
        }
        "sunrise" => {
            let x = 80.0 + next.next() * 140.0;
            let mut rays = String::new();
            for i in 0..11 {
                let turn = 3.1416 + ((f64::from(i) + 0.5) / 11.0) * 3.1416;
                let _ = write!(
                    rays,
                    "<path d=\"M{} 78L{} {}L{} {}Z\" fill=\"#fff3c4\" opacity=\"{}\"/>",
                    n(x),
                    f(x + (turn - 0.06).cos() * 260.0, 0),
                    f(78.0 + (turn - 0.06).sin() * 260.0, 0),
                    f(x + (turn + 0.06).cos() * 260.0, 0),
                    f(78.0 + (turn + 0.06).sin() * 260.0, 0),
                    f(0.08 + heat * 0.14, 2)
                );
            }
            let mut hills = "M0 96L0 80".to_owned();
            let mut hx = 0.0;
            while hx <= W {
                let top = f(70.0 + next.next() * 12.0, 0);
                let foot = f(78.0 + next.next() * 6.0, 0);
                let _ = write!(hills, "Q{} {top} {} {foot}", n(hx + 15.0), n(hx + 30.0));
                hx += 30.0;
            }
            let x = n(x);
            format!(
                "<linearGradient id=\"n\" x2=\"0\" y2=\"1\"><stop offset=\"0\" stop-color=\"{}\"/><stop offset=\"0.55\" stop-color=\"{}\"/><stop offset=\"0.82\" stop-color=\"#f0a53a\"/><stop offset=\"1\" stop-color=\"#ffe9a0\"/></linearGradient>\
<rect width=\"300\" height=\"96\" fill=\"url(#n)\"/>{rays}\
<radialGradient id=\"m\" gradientUnits=\"userSpaceOnUse\" cx=\"{x}\" cy=\"78\" r=\"70\"><stop offset=\"0\" stop-color=\"#fff8dc\"/><stop offset=\"0.3\" stop-color=\"#ffd76a\" stop-opacity=\"0.8\"/><stop offset=\"1\" stop-color=\"#ffd76a\" stop-opacity=\"0\"/></radialGradient>\
<circle cx=\"{x}\" cy=\"78\" r=\"70\" fill=\"url(#m)\"/><circle cx=\"{x}\" cy=\"78\" r=\"17\" fill=\"#fffbe8\"/><path d=\"{hills}L300 96Z\" fill=\"#1a0f0a\"/>",
                c[0], c[2]
            )
        }
        "tempered" => {
            let (ox, oy) = ((seed % 40) * 90, (seed / 40) * 70);
            const STEEL: [[f64; 3]; 6] = [
                [0.15, 0.15, 0.19],
                [0.3, 0.28, 0.3],
                [0.79, 0.62, 0.2],
                [0.5, 0.26, 0.6],
                [0.2, 0.36, 0.82],
                [0.36, 0.7, 1.0],
            ];
            let table = |channel: usize| {
                [0, 1, 2, 2, 3, 4, 5, 4, 3, 1, 0]
                    .iter()
                    .map(|&i| f(STEEL[i][channel], 3))
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            let (ox, oy) = (i64::from(ox), i64::from(oy));
            format!(
                "<filter id=\"f\" x=\"0\" y=\"0\" width=\"100%\" height=\"100%\" color-interpolation-filters=\"sRGB\"><feTurbulence type=\"fractalNoise\" baseFrequency=\"0.011 0.014\" numOctaves=\"3\" seed=\"7\"/>\
<feColorMatrix values=\"2.4 0 0 0 -0.7  2.4 0 0 0 -0.7  2.4 0 0 0 -0.7  0 0 0 0 1\"/>\
<feComponentTransfer><feFuncR type=\"table\" tableValues=\"{}\"/><feFuncG type=\"table\" tableValues=\"{}\"/><feFuncB type=\"table\" tableValues=\"{}\"/></feComponentTransfer></filter>\
<g transform=\"translate({} {}) rotate({} {ox} {oy})\"><rect x=\"{}\" y=\"{}\" width=\"360\" height=\"360\" filter=\"url(#f)\"/></g>\
<rect width=\"300\" height=\"96\" fill=\"#000\" opacity=\"{}\"/>",
                table(0),
                table(1),
                table(2),
                150 - ox,
                48 - oy,
                (u64::from(seed) * 37) % 360,
                ox - 180,
                oy - 180,
                f((1.0 - heat) * 0.3, 2)
            )
        }
        "haze" => {
            let stops = [&c[0], &c[1], &c[0], &c[2], &c[1], &c[3], &c[2], &c[0]];
            let mut out = "<linearGradient id=\"g\" x2=\"0\" y2=\"1\">".to_owned();
            for (i, stop) in stops.iter().enumerate() {
                let _ = write!(
                    out,
                    "<stop offset=\"{}\" stop-color=\"{stop}\"/>",
                    f(i as f64 / 7.0, 2)
                );
            }
            out += "</linearGradient>";
            out += &bend(seed, "0.012 0.03", 34.0 + heat * 30.0);
            out + "<rect x=\"-40\" y=\"-40\" width=\"380\" height=\"176\" fill=\"url(#g)\" filter=\"url(#b)\"/>"
        }
        "ribbons" => {
            let mut out = sky.clone()
                + &lights(&mut next, 18)
                + "<filter id=\"s\"><feGaussianBlur stdDeviation=\"2.2\"/></filter>";
            for i in 0..4 {
                let base = 50.0 + next.next() * 34.0;
                let swing = 8.0 + next.next() * 14.0;
                let turns = 1.0 + next.next() * 2.0;
                let shift = next.next() * 6.3;
                let mut d = "M0 0".to_owned();
                let mut x = 0.0;
                while x <= W {
                    let _ = write!(
                        d,
                        "L{} {}",
                        n(x),
                        f(base + ((x / W) * turns * 6.3 + shift).sin() * swing, 1)
                    );
                    x += 10.0;
                }
                let colour = &c[2 + (i % 2)];
                let _ = write!(
                    out,
                    "<linearGradient id=\"r{i}\" x2=\"0\" y2=\"1\"><stop offset=\"0\" stop-color=\"{colour}\" stop-opacity=\"0\"/><stop offset=\"0.85\" stop-color=\"{colour}\" stop-opacity=\"0.75\"/>\
<stop offset=\"1\" stop-color=\"#fff\" stop-opacity=\"0.9\"/></linearGradient><path d=\"{d}L300 0Z\" fill=\"url(#r{i})\" filter=\"url(#s)\" opacity=\"{}\"/>",
                    f(0.5 + heat * 0.4, 2)
                );
            }
            out
        }
        "crystal" => {
            let hue = next.next() * 360.0;
            let at = |col: i32, row: i32| {
                let mut rnd = Dice::new(&format!("{id}:{col}:{row}"));
                let x = f64::from(col) * 30.0 - 15.0 + (rnd.next() - 0.5) * 16.0;
                let y = f64::from(row) * 32.0 - 16.0 + (rnd.next() - 0.5) * 16.0;
                [x, y]
            };
            let mut out = String::new();
            for row in 0..4 {
                for col in 0..11 {
                    let (p, q, r, t) = (
                        at(col, row),
                        at(col + 1, row),
                        at(col, row + 1),
                        at(col + 1, row + 1),
                    );
                    for tri in [[p, q, r], [q, t, r]] {
                        let d = tri
                            .iter()
                            .map(|v| format!("{} {}", f(v[0], 1), f(v[1], 1)))
                            .collect::<Vec<_>>()
                            .join("L");
                        let h = hue + next.next() * 50.0;
                        let light = 0.18 + next.next() * 0.5;
                        let _ = write!(out, "<path d=\"M{d}Z\" fill=\"{}\"/>", css(h, 0.6, light));
                    }
                }
            }
            out
        }
        "marble" => noise(skin, "0.011 0.018", false, &[0, 1, 2, 3, 1, 0]),
        "camo" => noise(skin, "0.022 0.03", true, &[0, 1, 2, 1, 3]),
        "ash" => {
            let mut out = format!(
                "<linearGradient id=\"g\" gradientTransform=\"rotate({} 0.5 0.5)\">",
                skin.angle % 60
            );
            for (i, stop) in c.iter().enumerate() {
                let _ = write!(
                    out,
                    "<stop offset=\"{}\" stop-color=\"{stop}\"/>",
                    f(i as f64 / 3.0, 2)
                );
            }
            out + "</linearGradient><rect width=\"300\" height=\"96\" fill=\"url(#g)\"/>"
        }
        // "blocks", and whatever a later finish would be: the commonest.
        _ => {
            let mut out = format!("<rect width=\"300\" height=\"96\" fill=\"{}\"/>", c[0]);
            for y in (0..96).step_by(12) {
                for x in (0..300).step_by(12) {
                    let throw = next.next();
                    if throw > 0.45 {
                        let colour = if throw > 0.93 {
                            &c[3]
                        } else if throw > 0.7 {
                            &c[2]
                        } else {
                            &c[1]
                        };
                        let _ = write!(
                            out,
                            "<rect x=\"{x}\" y=\"{y}\" width=\"12\" height=\"12\" fill=\"{colour}\"/>"
                        );
                    }
                }
            }
            out
        }
    }
}

/// What a tier lays over its picture (`SkinBand.svelte`): firelight for
/// the middle tier, a breath of foil for the two rarest (but on metal).
/// The gloss that follows the pointer is left out: it shows only under
/// the pointer there, and is drawn by the window (`ui/cases.rs`). So is
/// the foil of a picture that is not `still`, which drifts and follows
/// the pointer: without `foil`, it is left out here.
fn layers(tier: usize, metal: bool, foil: bool) -> String {
    let mut out = String::new();
    if tier == 2 {
        // radial-gradient(120% 110% at 50% 125%, …), blended as a screen.
        out += "<radialGradient id=\"fl\" gradientUnits=\"userSpaceOnUse\" cx=\"0\" cy=\"0\" r=\"1\" gradientTransform=\"translate(150 120) scale(360 105.6)\">\
<stop offset=\"0\" stop-color=\"rgb(255,170,70)\" stop-opacity=\"0.85\"/><stop offset=\"0.38\" stop-color=\"rgb(255,90,40)\" stop-opacity=\"0.35\"/><stop offset=\"0.66\" stop-color=\"#000\" stop-opacity=\"0\"/></radialGradient>\
<g style=\"mix-blend-mode:screen\"><rect width=\"300\" height=\"96\" fill=\"url(#fl)\"/></g>";
    }
    if tier >= 3 && !metal && foil {
        // repeating-linear-gradient(115deg, …) three times the band's size,
        // where the web client's foil rests (30 % 50 %), dodged into the
        // picture.
        let colours = [
            "#ff5f6d", "#ffc371", "#f9f871", "#6ff7b4", "#5ecbff", "#9d7bff", "#ff7bd5", "#ff5f6d",
        ];
        let turn = 115.0f64.to_radians();
        let (dx, dy) = (turn.sin(), -turn.cos());
        let length = 900.0 * dx.abs() + 288.0 * dy.abs();
        let (cx, cy) = (-180.0 + 450.0, -96.0 + 144.0);
        let (x1, y1) = (cx - dx * length / 2.0, cy - dy * length / 2.0);
        let period = length * 0.7;
        let (x2, y2) = (x1 + dx * period, y1 + dy * period);
        let _ = write!(
            out,
            "<linearGradient id=\"fo\" gradientUnits=\"userSpaceOnUse\" spreadMethod=\"repeat\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\">",
            f(x1, 2),
            f(y1, 2),
            f(x2, 2),
            f(y2, 2)
        );
        for (i, colour) in colours.iter().enumerate() {
            let _ = write!(
                out,
                "<stop offset=\"{}\" stop-color=\"{colour}\"/>",
                f(i as f64 / 7.0, 3)
            );
        }
        let _ = write!(
            out,
            "</linearGradient><g style=\"mix-blend-mode:color-dodge\" opacity=\"{}\"><rect width=\"300\" height=\"96\" fill=\"url(#fo)\"/></g>",
            if tier == 4 { "0.1" } else { "0.2" }
        );
    }
    out
}

/// The whole picture of `look` as an SVG of 300 by 96, the tier's layers
/// over it (its foil only with `foil`); `None` for liquid metal, which is
/// drawn point by point.
pub fn svg(look: &Look, foil: bool) -> Option<String> {
    let skin = skin_of(&look.seed, look.tier(), look.heat());
    if skin.finish == "liquid metal" {
        return None;
    }
    Some(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 300 96\" preserveAspectRatio=\"xMidYMid slice\">{}{}</svg>",
        body(&skin, &look.seed),
        layers(look.tier(), false, foil)
    ))
}

// ------------------------------------------------------- liquid metal

/// Liquid metal is one sheet, the same for everyone: 24 heights of a band
/// wide and 8 high. A pattern number says which piece of it a picture is.
const SHEET: (f64, f64) = (24.0, 8.0);

fn metal_piece(pattern: u32) -> (f64, f64) {
    let pattern = f64::from(pattern);
    (
        ((pattern % 40.0) / 39.0) * (SHEET.0 - W / H),
        ((pattern / 40.0).floor() / 24.0) * (SHEET.1 - 1.0),
    )
}

struct Swell {
    kx: f64,
    ky: f64,
    shift: f64,
    tall: f64,
}

fn swells() -> Vec<Swell> {
    let mut next = Dice::new("liquid metal");
    (0..8)
        .map(|i| {
            let turn = next.next() * 6.283;
            let long = i < 3;
            let length = if long { 1.1 } else { 0.4 } + next.next() * if long { 1.2 } else { 0.5 };
            let shift_seed = next.next();
            let tall = if long { 1.0 } else { 0.3 } * (0.6 + next.next() * 0.6);
            Swell {
                kx: (turn.cos() * 6.283) / (length * 1.8),
                ky: (turn.sin() * 6.283) / length,
                shift: shift_seed * 6.283,
                tall,
            }
        })
        .collect()
}

fn metal_height(swells: &[Swell], x: f64, y: f64) -> f64 {
    let u = x + 0.3 * (y * 3.1 + 0.4).sin() + 0.5 * (y * 0.7 + x * 0.23).sin();
    let v = y + 0.26 * (x * 2.3 + 1.9).sin() + 0.4 * (x * 0.45 + 2.2).sin();
    let rough = 0.75 + 0.45 * (x * 0.37 + 1.1).sin() * (y * 0.8 + 0.3).sin();
    let z: f64 = swells
        .iter()
        .map(|w| w.tall * (u * w.kx + v * w.ky + w.shift).sin())
        .sum();
    z * rough
}

fn edge(at: f64, x: f64, soft: f64) -> f64 {
    ((x - at) / soft + 0.5).clamp(0.0, 1.0)
}

fn metal_room(t: f64) -> f64 {
    let ceiling = (0.34 + 0.4 * ((t - 0.585) / 0.4).clamp(0.0, 1.0))
        .max(edge(0.7, t, 0.03) * (1.0 - edge(0.84, t, 0.05)));
    let floor = 0.03 + 0.2 * ((0.44 - t) / 0.44).clamp(0.0, 1.0);
    let lamp = 0.5 * edge(0.13, t, 0.03) * (1.0 - edge(0.2, t, 0.03));
    let dark = 0.008;
    dark + (floor.max(lamp) - dark) * (1.0 - edge(0.44, t, 0.012))
        + (ceiling - dark) * edge(0.585, t, 0.012)
}

const SILVER: [[f64; 3]; 5] = [
    [0.03, 0.03, 0.035],
    [0.3, 0.3, 0.31],
    [0.62, 0.62, 0.63],
    [0.88, 0.88, 0.89],
    [1.0, 1.0, 1.0],
];
const GOLD: [[f64; 3]; 5] = [
    [0.09, 0.05, 0.01],
    [0.4, 0.25, 0.05],
    [0.78, 0.56, 0.15],
    [0.97, 0.82, 0.42],
    [1.0, 0.97, 0.84],
];

/// Liquid metal of `look`, `w` by `h` pixels, cut from the band as a
/// cover is (`metalPaint`, drawn at the size it is shown).
fn metal(look: &Look, w: u32, h: u32) -> Vec<u8> {
    let skin = skin_of(&look.seed, look.tier(), look.heat());
    let (x0, y0) = metal_piece(skin.pattern);
    let swells = swells();
    let gold = skin.heat.powi(16);
    let ramp = |light: f64, c: usize| {
        let at = (light.max(0.0) * 4.0).min(3.999);
        let i = at.floor() as usize;
        let of = |set: &[[f64; 3]; 5]| set[i][c] + (set[i + 1][c] - set[i][c]) * (at - i as f64);
        of(&SILVER) + (of(&GOLD) - of(&SILVER)) * gold
    };
    let (scale, tx, ty) = cover(w, h);
    let mut out = Vec::with_capacity(w as usize * h as usize * 4);
    let e = 0.004;
    for py in 0..h {
        for px in 0..w {
            let u = (f64::from(px) + 0.5 - tx) / scale;
            let v = (f64::from(py) + 0.5 - ty) / scale;
            let (x, y) = (x0 + u / H, y0 + v / H);
            let z = metal_height(&swells, x, y);
            let lean = (metal_height(&swells, x, y + e) - z) / e;
            let side = (metal_height(&swells, x + e, y) - z) / e;
            let light = metal_room(0.5 - (lean * 0.3 + side * 0.12).atan() / 3.1416);
            for c in 0..3 {
                out.push((255.0 * ramp(light, c)).round().clamp(0.0, 255.0) as u8);
            }
            out.push(255);
        }
    }
    out
}

/// How a picture of 300 by 96 covers `w` by `h`: its scale, and where its
/// corner goes (`xMidYMid slice`).
fn cover(w: u32, h: u32) -> (f64, f64, f64) {
    let (w, h) = (f64::from(w), f64::from(h));
    let scale = (w / W).max(h / H);
    (scale, (w - W * scale) / 2.0, (h - H * scale) / 2.0)
}

/// The widest and highest a picture is made: a card's band at twice the
/// density of a screen.
pub const MAX_SIDE: (u32, u32) = (600, 192);

/// The picture of `look`, `w` by `h` pixels (at most [`MAX_SIDE`]), as
/// straight RGBA, its foil in it only with `foil`; `None` if resvg could
/// not read it, which an SVG made here never is.
pub fn paint(look: &Look, w: u32, h: u32, foil: bool) -> Option<Vec<u8>> {
    let (w, h) = (w.clamp(1, MAX_SIDE.0), h.clamp(1, MAX_SIDE.1));
    let Some(svg) = svg(look, foil) else {
        return Some(metal(look, w, h));
    };
    use resvg::{tiny_skia, usvg};
    // Somebody else's renderer: whatever else in it asserts costs this
    // picture, not the thread that makes all of them.
    let mut rgba = std::panic::catch_unwind(|| {
        let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).ok()?;
        let mut pixmap = tiny_skia::Pixmap::new(w, h)?;
        let (scale, tx, ty) = cover(w, h);
        let at = tiny_skia::Transform::from_row(
            scale as f32,
            0.0,
            0.0,
            scale as f32,
            tx as f32,
            ty as f32,
        );
        resvg::render(&tree, at, &mut pixmap.as_mut());
        Some(pixmap.take())
    })
    .ok()??;
    // tiny-skia keeps its colours premultiplied; Rune takes them straight.
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = u32::from(px[3]);
        if a != 0 && a != 255 {
            for c in &mut px[..3] {
                *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    Some(rgba)
}

// ------------------------------------------------------------ painting

/// Pictures the window keeps; beyond that the one drawn longest ago goes.
/// A large one is 600 × 192 × 4 bytes, so this is under 60 MB at worst.
pub const MAX_KEPT: usize = 128;
/// Pictures waiting to be made: one more is asked for at a later drawing.
pub const MAX_WAITING: usize = 32;

/// A picture asked for: what, how large, and whether its foil is in it
/// (else the window draws it, moving).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Wanted {
    pub look: Look,
    pub w: u32,
    pub h: u32,
    pub foil: bool,
}

type Job = (Wanted, Pixels);

/// The pictures out of cases the window has, and the thread that makes
/// them. Asked for while drawing (hence `&mut` through a cell in the
/// window): a picture asked for is an empty [`Pixels`] at once, which the
/// thread fills, and the window is drawn again by Rune when it is.
#[derive(Default)]
pub struct Painter {
    known: HashMap<Wanted, Pixels>,
    used: VecDeque<Wanted>,
    jobs: Option<mpsc::SyncSender<Job>>,
    /// The thread could not be started: nothing is asked of it again.
    broken: bool,
}

impl Painter {
    /// The picture `wanted`, empty until it is made. `None` when there is
    /// no room to ask for it now: it is asked for at a later drawing.
    pub fn want(&mut self, wanted: Wanted) -> Option<Pixels> {
        if let Some(at) = self.used.iter().position(|w| *w == wanted) {
            self.used.remove(at);
            self.used.push_back(wanted.clone());
            return self.known.get(&wanted).cloned();
        }
        let pixels = Pixels::new();
        if !self.ask(wanted.clone(), pixels.clone()) {
            return None;
        }
        while self.known.len() >= MAX_KEPT {
            let Some(oldest) = self.used.pop_front() else {
                break;
            };
            self.known.remove(&oldest);
        }
        self.known.insert(wanted.clone(), pixels.clone());
        self.used.push_back(wanted);
        Some(pixels)
    }

    fn ask(&mut self, wanted: Wanted, pixels: Pixels) -> bool {
        if self.broken {
            return false;
        }
        if self.jobs.is_none() {
            let (tx, rx) = mpsc::sync_channel::<Job>(MAX_WAITING);
            let started = std::thread::Builder::new()
                .name("skins".into())
                .spawn(move || {
                    while let Ok((wanted, pixels)) = rx.recv() {
                        if let Some(rgba) = paint(&wanted.look, wanted.w, wanted.h, wanted.foil) {
                            let (w, h) =
                                (wanted.w.clamp(1, MAX_SIDE.0), wanted.h.clamp(1, MAX_SIDE.1));
                            pixels.set(w, h, rgba);
                        }
                    }
                });
            if started.is_err() {
                self.broken = true;
                return false;
            }
            self.jobs = Some(tx);
        }
        self.jobs
            .as_ref()
            .is_some_and(|jobs| jobs.try_send((wanted, pixels)).is_ok())
    }

    /// How many pictures are kept.
    #[cfg(test)]
    pub fn kept(&self) -> usize {
        self.known.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the web client works out for these (`node` on
    /// `client/src/lib/skin.ts`): the same to the last bit.
    #[test]
    fn a_seed_gives_what_it_gives_in_the_web_client() {
        #[allow(clippy::type_complexity)]
        let cases: [(&str, usize, f64, &str, u32, u32, [f64; 3]); 6] = [
            (
                "abc",
                0,
                0.5,
                "smoke",
                659,
                0,
                [0.16705, 0.09295, 0.13769900166192092],
            ),
            (
                "ffffffff",
                1,
                0.25,
                "scales",
                984,
                79,
                [0.190125, 0.13105043769266922, 0.069875],
            ),
            (
                "1a2b",
                2,
                1.0,
                "tempered",
                887,
                11,
                [0.06927826482523233, 0.05525000000000001, 0.20475],
            ),
            (
                "0",
                3,
                0.0,
                "crystal",
                878,
                5,
                [0.18525, 0.07475000000000001, 0.1505566263042856],
            ),
            (
                "deadbeef",
                4,
                0.731,
                "sunrise",
                997,
                255,
                [0.06049550000000001, 0.18051142119820648, 0.1995045],
            ),
            (
                "Kx9-_identityKEY",
                0,
                0.5,
                "blocks",
                914,
                162,
                [0.16705, 0.09295, 0.1038921596937813],
            ),
        ];
        for (seed, tier, heat, finish, pattern, angle, first) in cases {
            let skin = skin_of(seed, tier, heat);
            assert_eq!(skin.finish, finish, "{seed}");
            assert_eq!(skin.pattern, pattern, "{seed}");
            assert_eq!(skin.angle, angle, "{seed}");
            assert_eq!(skin.colours[0], first, "{seed}");
        }
        let last = skin_of("deadbeef", 4, 0.731).colours[3];
        assert_eq!(
            last,
            [0.915412445056, 0.4118963549440002, 0.41555239810717326]
        );
        let gold: Vec<&str> = (0..12)
            .map(|i| skin_of(&format!("{i:x}"), 4, 0.5).finish)
            .collect();
        assert_eq!(
            gold,
            [
                "liquid metal",
                "sunrise",
                "sunrise",
                "meteors",
                "eclipse",
                "meteors",
                "sunrise",
                "liquid metal",
                "sunrise",
                "meteors",
                "liquid metal",
                "liquid metal"
            ]
        );
        let blue: Vec<&str> = (0..12)
            .map(|i| skin_of(&format!("{i:x}"), 2, 0.5).finish)
            .collect();
        assert_eq!(
            blue,
            [
                "ember", "ember", "haze", "tempered", "flames", "flames", "flames", "tempered",
                "flames", "flames", "flames", "flames"
            ]
        );
        let stars: Vec<(f64, f64, char)> = stars("deadbeef", 3)
            .iter()
            .map(|s| (s.x, s.y, s.sign))
            .collect();
        assert_eq!(
            stars,
            [(51.0, 21.0, '+'), (90.0, 20.0, '*'), (71.0, 69.0, '*')]
        );
    }

    /// The gold item `tests/look.rs` gives: one with stars and foil.
    #[test]
    fn the_gold_item_of_the_look_test_is_no_metal() {
        let look = Look::of_item(4, 0xdead_beef, 731).unwrap();
        assert_ne!(look.facts().0, "liquid metal");
    }

    #[test]
    fn a_seed_is_written_as_the_web_client_writes_it() {
        assert_eq!(Look::of_item(4, 0xdead_beef, 731).unwrap().seed, "deadbeef");
        assert_eq!(Look::of_item(0, 0, 0).unwrap().seed, "0");
        assert_eq!(Look::of_item(0, 15, 0).unwrap().seed, "f");
        assert!(Look::of_item(5, 1, 1).is_none());
        assert!(Look::of_item(1, 1, 1001).is_none());
        // Nothing worn, or nothing that can be: the key's own picture.
        let key = Look::card("key", Some((9, 1, 1)));
        assert_eq!((key.tier, key.seed.as_str(), key.heat), (0, "key", 500));
        assert_eq!(Look::of_item(1, 2, 3).unwrap().heat_text(), "0.003");
        // A key longer than a key is cut, and costs no more.
        assert_eq!(Look::card(&"k".repeat(100_000), None).seed.len(), 128);
    }

    /// Every finish of every tier is drawn, whatever the seed and heat:
    /// none fails to read, and none is larger than a band's few shapes.
    #[test]
    fn every_finish_draws_and_stays_small() {
        let mut seen = std::collections::HashSet::new();
        for tier in 0..=MAX_TIER {
            for seed in 0..40u32 {
                for heat in [0, 500, 1000] {
                    let look = Look::of_item(tier, seed.wrapping_mul(2_654_435_761), heat).unwrap();
                    let (finish, _) = look.facts();
                    match svg(&look, true) {
                        Some(svg) => {
                            assert!(svg.len() < 64 * 1024, "{finish}: {} bytes", svg.len());
                            if seen.insert(finish) {
                                let rgba = paint(&look, 60, 20, true).expect(finish);
                                assert_eq!(rgba.len(), 60 * 20 * 4);
                                // Something is drawn: not all of it one colour.
                                assert!(rgba.chunks(4).any(|p| p != &rgba[..4]), "{finish}");
                            }
                        }
                        None => assert_eq!(finish, "liquid metal"),
                    }
                }
            }
        }
        assert_eq!(seen.len(), 16);
    }

    #[test]
    fn metal_is_one_metal_and_covers_its_band() {
        let look = (0..64)
            .filter_map(|i| Look::of_item(4, i, 1000))
            .find(|l| l.facts().0 == "liquid metal")
            .unwrap();
        let rgba = paint(&look, 30, 30, true).unwrap();
        assert_eq!(rgba.len(), 30 * 30 * 4);
        assert!(rgba.chunks(4).all(|p| p[3] == 255));
        // Larger than a band is made no larger than one.
        assert_eq!(paint(&look, 5000, 5000, true).unwrap().len(), 600 * 192 * 4);
    }

    /// Each finish comes out as a browser draws it: `tests/skins` holds one
    /// picture of each as Chromium drew the SVG this program writes for it
    /// (which is the web client's, see above, with the tier's layers in
    /// it), at the band's size. resvg drew some wholly otherwise before
    /// third_party/resvg's fixes: haze all but empty, flames without their
    /// flames, the noise of smoke, camo, marble and tempered not turned.
    /// What is left is how the two smooth edges and round colours.
    /// How far a picture may be from the browser's: on average in the
    /// channel furthest off (of 255), and the share of points more than
    /// 48 off.
    const MEAN_OFF: f64 = 10.0;
    const FAR_OFF: f64 = 0.1;

    #[test]
    fn every_finish_is_drawn_as_a_browser_draws_it() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/skins");
        let mut finishes = std::collections::HashSet::new();
        let mut off = Vec::new();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_stem().unwrap().to_str().unwrap().to_owned();
            let mut parts = name.split('-');
            let mut part = || parts.next().unwrap();
            let tier: u32 = part().parse().unwrap();
            let seed = u32::from_str_radix(part(), 16).unwrap();
            let heat: u32 = part().parse().unwrap();
            let look = Look::of_item(tier, seed, heat).unwrap();
            let (finish, _) = look.facts();
            finishes.insert(finish);
            let browser = image::open(&path).unwrap().to_rgba8();
            let (w, h) = browser.dimensions();
            let ours = paint(&look, w, h, true).unwrap();
            // Both over grey, as a picture is seen over something.
            let over = |px: &[u8]| {
                let a = u32::from(px[3]);
                [0, 1, 2].map(|c| (u32::from(px[c]) * a + 128 * (255 - a)) / 255)
            };
            let (mut sum, mut far) = (0u64, 0usize);
            for (theirs, ours) in browser.as_raw().chunks(4).zip(ours.chunks(4)) {
                let (a, b) = (over(theirs), over(ours));
                let most = (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap();
                sum += u64::from(most);
                if most > 48 {
                    far += 1;
                }
            }
            let pixels = (w * h) as usize;
            let mean = sum as f64 / pixels as f64;
            let far = far as f64 / pixels as f64;
            println!(
                "{finish}: {mean:.2} on average, {:.2} % far off",
                far * 100.0
            );
            if mean >= MEAN_OFF || far >= FAR_OFF {
                off.push(format!("{finish} ({name}): {mean:.2}, {far:.4}"));
            }
        }
        assert!(off.is_empty(), "{off:#?}");
        assert_eq!(finishes.len(), 16, "{finishes:?}");
    }

    /// The pictures out of cases as this program draws them, for a person
    /// to set beside the web client's (`skin-compare.mjs`): for each tier,
    /// a few seeds at three heats, the SVG and the picture at the size of
    /// a card's band, into `$SKIN_COMPARE_OUT`.
    #[test]
    #[ignore = "writes pictures for skin-compare.mjs"]
    fn pictures_to_compare() {
        let out = std::path::PathBuf::from(
            std::env::var_os("SKIN_COMPARE_OUT").expect("SKIN_COMPARE_OUT"),
        );
        std::fs::create_dir_all(&out).unwrap();
        for tier in 0..=MAX_TIER {
            for seed in 0..24u32 {
                let seed = seed.wrapping_mul(2_654_435_761);
                for heat in [0, 500, 1000] {
                    let look = Look::of_item(tier, seed, heat).unwrap();
                    let name = format!("{tier}-{}-{heat}", look.seed);
                    if let Some(svg) = svg(&look, true) {
                        std::fs::write(out.join(format!("{name}.svg")), svg).unwrap();
                    }
                    let rgba = paint(&look, 600, 192, true).unwrap();
                    image::RgbaImage::from_raw(600, 192, rgba)
                        .unwrap()
                        .save(out.join(format!("{name}.png")))
                        .unwrap();
                }
            }
        }
    }

    #[test]
    fn the_painter_keeps_no_more_than_its_share() {
        let mut painter = Painter::default();
        let mut asked = 0;
        for seed in 0..(MAX_KEPT as u32 * 3) {
            let wanted = Wanted {
                look: Look::of_item(0, seed, 0).unwrap(),
                w: 4,
                h: 2,
                foil: true,
            };
            if painter.want(wanted).is_some() {
                asked += 1;
            }
            assert!(painter.kept() <= MAX_KEPT);
        }
        assert!(asked >= MAX_WAITING);
    }

    /// Marble whose noise (seed 514) draws a gradient of (0, 0): resvg
    /// divided it by its length, 0, and every pixel near it was NaN, which
    /// a debug build asserted on in the painter's thread. Chromium draws it
    /// as a gradient left at (0, 0), and so does this now.
    #[test]
    fn noise_with_a_gradient_of_nothing_is_drawn() {
        let marble = Look {
            tier: 1,
            seed: "4f5ace1e".into(),
            heat: 0,
        };
        assert_eq!(marble.facts().0, "marble");
        assert!(svg(&marble, true).unwrap().contains("seed=\"514\""));
        let rgba = paint(&marble, 76, 28, true).expect("drawn");
        assert!(rgba.chunks(4).any(|p| p != &rgba[..4]));
    }

    /// A tile a pixel wide, as one is for a moment while the window lays
    /// it out: resvg asserted on flames that small and the thread that
    /// makes the pictures was gone, every picture after it with it.
    #[test]
    fn a_picture_a_pixel_wide_leaves_the_painter_painting() {
        let flames = Look {
            tier: 2,
            seed: "8ff34739".into(),
            heat: 0,
        };
        assert_eq!(flames.facts().0, "flames");
        for (w, h) in [(1, 1), (1, 2), (2, 1), (3, 3), (4, 4), (0, 0)] {
            let rgba = paint(&flames, w, h, true).expect("drawn");
            assert_eq!(rgba.len(), (w.max(1) * h.max(1) * 4) as usize, "{w}x{h}");
        }
        let mut painter = Painter::default();
        let small = painter
            .want(Wanted {
                look: flames.clone(),
                w: 1,
                h: 2,
                foil: true,
            })
            .unwrap();
        let after = painter
            .want(Wanted {
                look: flames,
                w: 60,
                h: 20,
                foil: true,
            })
            .unwrap();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while after.size() != (60, 20) {
            assert!(std::time::Instant::now() < until, "the painter stopped");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(small.size(), (1, 2));
    }
}
