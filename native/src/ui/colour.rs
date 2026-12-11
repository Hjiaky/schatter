//! A colour to choose, as a browser draws `<input type="color">` (the
//! groups' dialog has one): a small box with the colour in it, and, once it
//! is pressed, the picker under it: a field of saturation and brightness, a
//! bar of hues, and the colour in hex to type. What is chosen is always
//! `#rrggbb`, the form a server takes.

use rune::{Align, Color, Cursor, Drag, El, Side, TextEdit, el, row, text, text_input};

use super::Client;
use super::parts;
use super::theme::*;

/// The picker, while it is open: the colour as hue (0 to 360), saturation
/// and brightness (0 to 1), and the field its hex is written in.
pub struct Picker {
    pub h: f32,
    pub s: f32,
    pub v: f32,
    pub hex: TextEdit,
}

impl Picker {
    /// Opened on `hex` (anything that is not `#rrggbb` is taken as grey).
    pub fn new(hex: &str) -> Self {
        let (r, g, b) = parse(hex).unwrap_or((128, 128, 128));
        let (h, s, v) = to_hsv(r, g, b);
        Self {
            h,
            s,
            v,
            hex: TextEdit::new(format(r, g, b)),
        }
    }

    /// The colour, `#rrggbb`.
    pub fn colour(&self) -> String {
        let (r, g, b) = from_hsv(self.h, self.s, self.v);
        format(r, g, b)
    }

    fn moved(&mut self) {
        self.hex = TextEdit::new(self.colour());
    }

    /// What is typed is taken once it is a colour.
    fn typed(&mut self) {
        let text = self.hex.text.trim().to_owned();
        let with = if text.starts_with('#') {
            text
        } else {
            format!("#{text}")
        };
        if let Some((r, g, b)) = parse(&with) {
            let (h, s, v) = to_hsv(r, g, b);
            // A grey has no hue of its own: the bar stays where it was.
            if s > 0.0 {
                self.h = h;
            }
            self.s = s;
            self.v = v;
        }
    }
}

/// `#rrggbb` as its three parts.
pub fn parse(hex: &str) -> Option<(u8, u8, u8)> {
    let h = hex.strip_prefix('#')?;
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let p = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
    Some((p(0)?, p(2)?, p(4)?))
}

fn format(r: u8, g: u8, b: u8) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn to_hsv(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let (r, g, b) = (
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
    );
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d <= 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let s = if max <= 0.0 { 0.0 } else { d / max };
    (h, s, max)
}

fn from_hsv(h: f32, s: f32, v: f32) -> (u8, u8, u8) {
    let finite = |x: f32, max: f32| {
        if x.is_finite() {
            x.clamp(0.0, max)
        } else {
            0.0
        }
    };
    let (h, s, v) = (finite(h, 360.0) % 360.0, finite(s, 1.0), finite(v, 1.0));
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let to = |c: f32| ((c + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    (to(r), to(g), to(b))
}

fn colour_of(hex: &str) -> Color {
    chosen(hex).unwrap_or(Color::WHITE)
}

/// The closed field, keyed `key`: the colour in a box on a grey button, as
/// Chromium draws one (34 by 27; the button is the system's grey, a light
/// one in the light themes).
pub fn field(key: impl Into<String>, hex: &str, th: &Theme) -> El {
    let (face, hover) = if th.dark {
        (rgb(0x6b6b6b), rgb(0x7b7b7b))
    } else {
        (rgb(0xefefef), rgb(0xe5e5e5))
    };
    row()
        .key(key)
        .role("button")
        .focusable(true)
        .press_on_return()
        .self_start()
        .w(34.0)
        .h(27.0)
        .px(5.0)
        .py(6.0)
        .radius(RADIUS_XS)
        .fill(face)
        .hover_fill(hover)
        .cursor(Cursor::Pointer)
        .child(el().w_full().h_full().fill(colour_of(hex)))
}

/// The picker open under the field keyed `anchor`. `at` finds it in the
/// window's state each time something is moved (`hex_at` its field); the caller closes it
/// (`.modal(true, ..)`) and takes the colour (`Picker::colour`).
pub fn picker(
    anchor: &str,
    p: &Picker,
    at: fn(&mut Client) -> Option<&mut Picker>,
    hex_at: fn(&mut Client) -> Option<&mut TextEdit>,
    th: &Theme,
) -> El {
    const W: f32 = 216.0;
    let hue = from_hsv(p.h, 1.0, 1.0);
    let hue = colour_of(&format(hue.0, hue.1, hue.2));
    // The field: the hue, white to the left, black below.
    let marker = 12.0;
    let sv = el()
        .key(format!("{anchor}-sv"))
        .w(W)
        .h(144.0)
        .radius(RADIUS_XS)
        .fill(hue)
        .linear_gradient(
            std::f32::consts::FRAC_PI_2,
            [(0.0, Color::WHITE), (1.0, transparent_white())],
        )
        .cursor(Cursor::Pointer)
        .child(
            el().w_full()
                .h_full()
                .radius(RADIUS_XS)
                .gradient(transparent(), rgb(0x000000)),
        )
        .child(
            el().absolute(p.s * W - marker / 2.0, (1.0 - p.v) * 144.0 - marker / 2.0)
                .size(marker, marker)
                .radius(marker / 2.0)
                .border(2.0, Color::WHITE)
                .box_shadow(rune::Shadow {
                    spread: 1.0,
                    color: rgb(0x000000),
                    ..rune::Shadow::default()
                }),
        )
        .on_drag(move |c: &mut Client, d: &mut Drag, _tx| {
            if let Some(p) = at(c) {
                if d.w > 0.0 && d.h > 0.0 && d.x.is_finite() && d.y.is_finite() {
                    p.s = (d.x / d.w).clamp(0.0, 1.0);
                    p.v = 1.0 - (d.y / d.h).clamp(0.0, 1.0);
                }
                p.moved();
            }
        });
    // The hues, red to red.
    let stops: Vec<(f32, Color)> = (0..=6)
        .map(|i| {
            let (r, g, b) = from_hsv(i as f32 * 60.0, 1.0, 1.0);
            (i as f32 / 6.0, colour_of(&format(r, g, b)))
        })
        .collect();
    let thumb = 14.0;
    let bar_w = W - 24.0 - S3;
    let bar = el()
        .key(format!("{anchor}-hue"))
        .role("slider")
        .w(bar_w)
        .h(12.0)
        .radius(6.0)
        .fill(rgb(0xff0000))
        .linear_gradient(std::f32::consts::FRAC_PI_2, stops)
        .cursor(Cursor::Pointer)
        .child(
            el().absolute(p.h / 360.0 * bar_w - thumb / 2.0, -1.0)
                .size(thumb, thumb)
                .radius(thumb / 2.0)
                .fill(hue)
                .border(2.0, Color::WHITE)
                .box_shadow(rune::Shadow {
                    spread: 1.0,
                    color: th.ring,
                    ..rune::Shadow::default()
                }),
        )
        .on_drag(move |c: &mut Client, d: &mut Drag, _tx| {
            if let Some(p) = at(c) {
                if d.w > 0.0 && d.x.is_finite() {
                    p.h = (d.x / d.w).clamp(0.0, 1.0) * 359.9;
                }
                p.moved();
            }
        });
    let now = p.colour();
    parts::float(false, th)
        .key(format!("{anchor}-picker"))
        .padding(S3)
        .gap(S3)
        .w(W + 2.0 * S3)
        .anchored(anchor.to_owned(), Side::Bottom, Align::Start, S1)
        .child(sv)
        .child(
            row()
                .center_y()
                .gap(S3)
                .child(
                    el().size(24.0, 24.0)
                        .radius(12.0)
                        .fill(colour_of(&now))
                        .border(1.0, th.ring),
                )
                .child(bar),
        )
        .child(
            row()
                .center_y()
                .gap(S2)
                .child(
                    row().grow(1.0).min_w(0.0).child(parts::input(
                        text_input(&p.hex, TEXT_M.mono())
                            .key(format!("{anchor}-hex"))
                            .single_line()
                            .on_edit(rune::edit_access(move |c: &mut Client| c.edit(hex_at)))
                            .on_input_change(move |c: &mut Client, _tx| {
                                if let Some(p) = at(c) {
                                    parts::cap(&mut p.hex, 7);
                                    p.typed();
                                }
                            }),
                        th,
                    )),
                )
                .child(text("HEX").font(TEXT_S).color(th.text_3)),
        )
}

fn transparent_white() -> Color {
    Color {
        a: 0.0,
        ..Color::WHITE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_goes_round_and_comes_back() {
        for hex in [
            "#5b8c5a", "#000000", "#ffffff", "#ff0000", "#123456", "#8c5a7a",
        ] {
            let (r, g, b) = parse(hex).unwrap();
            let (h, s, v) = to_hsv(r, g, b);
            let (r, g, b) = from_hsv(h, s, v);
            assert_eq!(format(r, g, b), hex);
        }
    }

    // What is typed in the picker's hex field is the colour that is kept,
    // not one a step off it from the round trip through hue, saturation
    // and brightness (the server takes `#rrggbb` as it is written).
    #[test]
    fn every_colour_comes_back_as_it_was_typed() {
        for n in (0..=0xff_ffffu32)
            .step_by(97)
            .chain([0xff_ffff, 0, 0x01_0101])
        {
            let hex = format!("#{n:06x}");
            let mut p = Picker::new("#808080");
            p.hex = TextEdit::new(hex.to_uppercase().replace('#', ""));
            p.typed();
            assert_eq!(p.colour(), hex);
        }
    }

    #[test]
    fn only_a_colour_is_taken() {
        for bad in ["", "#", "#12345", "#1234567", "#12345g", "123456", "#ффф"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        // Whatever is dragged to, the colour is one.
        for (h, s, v) in [(f32::NAN, 2.0, -1.0), (720.0, 0.5, 0.5), (-5.0, 1.0, 1.0)] {
            let (r, g, b) = from_hsv(h, s, v);
            assert!(parse(&format(r, g, b)).is_some());
        }
    }
}
