//! A game in the window: the panel that draws its shapes, and the input it
//! is handed. The game itself runs on its own thread (`schatter-game`);
//! the window only takes the newest picture when it draws, and never
//! waits for the game.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    App, BorderStyle, Bounds, ContentMask, Hsla, PathBuilder, Pixels, TextRun, Window, point, px,
    quad, rgba, size,
};
use schatter_game::{Event, GameHandle, Input, Picture, Shape, input};

/// A game being played here.
pub struct Play {
    pub handle: GameHandle,
    pub picture: Option<Arc<Picture>>,
    /// The line under the panel: whose turn, how it ended, why it stopped.
    pub status: Option<String>,
    pub over: bool,
    /// Where the panel was last drawn, for turning the pointer into the
    /// game's units.
    pub area: Rc<Cell<Area>>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Area {
    pub origin: (f32, f32),
    pub scale: f32,
}

impl Area {
    /// A point of the window in the game's units, if the game is drawn.
    pub fn in_game(self, x: f32, y: f32) -> Option<(i32, i32)> {
        if self.scale <= 0.0 {
            return None;
        }
        let gx = (x - self.origin.0) / self.scale;
        let gy = (y - self.origin.1) / self.scale;
        let reach = schatter_game::shapes::REACH as f32;
        Some((
            gx.clamp(-reach, reach) as i32,
            gy.clamp(-reach, reach) as i32,
        ))
    }
}

/// What changed when the window looked.
pub struct Looked {
    pub changed: bool,
    pub events: Vec<Event>,
}

impl Play {
    pub fn hot_seat() -> Result<Self, String> {
        let handle = schatter_game::hot_seat(Arc::from(schatter_game::POOL))?;
        Ok(Self {
            handle,
            picture: None,
            status: None,
            over: false,
            area: Rc::new(Cell::new(Area::default())),
        })
    }

    /// Takes what the game thread has for the window.
    pub fn look(&mut self) -> Looked {
        let mut changed = false;
        let newest = self.handle.newest();
        let same = match (&newest, &self.picture) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.picture = newest;
            changed = true;
        }
        let events = self.handle.events();
        for event in &events {
            match event {
                Event::Finished(text) => {
                    self.status = Some(text.clone());
                    self.over = true;
                    changed = true;
                }
                Event::Stopped(why) => {
                    self.status = Some(why.clone());
                    self.over = true;
                    changed = true;
                }
                Event::Log { .. } | Event::Refused(_) => {}
            }
        }
        Looked { changed, events }
    }

    pub fn input(&self, kind: i32, x: f32, y: f32, key: i32) {
        if let Some((x, y)) = self.area.get().in_game(x, y) {
            self.handle.input(Input { kind, x, y, key });
        }
    }

    pub fn key(&self, key: i32) {
        self.handle.input(Input {
            kind: input::KEY,
            x: 0,
            y: 0,
            key,
        });
    }
}

/// The keys a game gets, by GPUI's names.
pub fn key_code(key: &str) -> Option<i32> {
    Some(match key {
        "left" => input::LEFT,
        "right" => input::RIGHT,
        "up" => input::UP_KEY,
        "down" => input::DOWN_KEY,
        "space" => input::SPACE,
        "enter" => input::ENTER,
        "escape" => input::ESCAPE,
        k if k.len() == 1 && k.bytes().all(|b| b.is_ascii_alphanumeric()) => {
            i32::from(k.as_bytes()[0].to_ascii_lowercase())
        }
        _ => return None,
    })
}

fn colour(c: u32) -> Hsla {
    rgba(((c & 0x00ff_ffff) << 8) | (c >> 24)).into()
}

/// Draws `picture` into `bounds`, its view scaled to fit and centred.
pub fn paint(
    picture: &Picture,
    bounds: Bounds<Pixels>,
    area: &Cell<Area>,
    window: &mut Window,
    cx: &mut App,
) {
    let (vw, vh) = (picture.view.0.max(1) as f32, picture.view.1.max(1) as f32);
    let (bw, bh) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let s = (bw / vw).min(bh / vh);
    let ox = f32::from(bounds.origin.x) + (bw - vw * s) / 2.0;
    let oy = f32::from(bounds.origin.y) + (bh - vh * s) / 2.0;
    area.set(Area {
        origin: (ox, oy),
        scale: s,
    });
    let at = |x: i32, y: i32| point(px(ox + x as f32 * s), px(oy + y as f32 * s));
    let len = |v: i32| px(v as f32 * s);
    let view = Bounds::new(at(0, 0), size(len(picture.view.0), len(picture.view.1)));
    let none = Hsla::transparent_black();
    window.with_content_mask(Some(ContentMask { bounds: view }), |window| {
        for shape in picture.shapes.iter() {
            match shape {
                Shape::Clear { colour: c } => {
                    window.paint_quad(quad(
                        view,
                        px(0.),
                        colour(*c),
                        px(0.),
                        none,
                        BorderStyle::Solid,
                    ));
                }
                Shape::Rect {
                    x,
                    y,
                    w,
                    h,
                    colour: c,
                    radius,
                    outline,
                } => {
                    let b = Bounds::new(at(*x, *y), size(len(*w), len(*h)));
                    let (fill, border) = if *outline == 0 {
                        (colour(*c), px(0.))
                    } else {
                        (none, len(*outline).max(px(1.)))
                    };
                    window.paint_quad(quad(
                        b,
                        len(*radius),
                        fill,
                        border,
                        colour(*c),
                        BorderStyle::Solid,
                    ));
                }
                Shape::Circle {
                    x,
                    y,
                    r,
                    colour: c,
                    outline,
                } => {
                    let b = Bounds::new(at(x - r, y - r), size(len(2 * r), len(2 * r)));
                    let (fill, border) = if *outline == 0 {
                        (colour(*c), px(0.))
                    } else {
                        (none, len(*outline).max(px(1.)))
                    };
                    window.paint_quad(quad(
                        b,
                        len(*r),
                        fill,
                        border,
                        colour(*c),
                        BorderStyle::Solid,
                    ));
                }
                Shape::Line {
                    x1,
                    y1,
                    x2,
                    y2,
                    width,
                    colour: c,
                } => {
                    let mut path = PathBuilder::stroke(len(*width).max(px(1.)));
                    path.move_to(at(*x1, *y1));
                    path.line_to(at(*x2, *y2));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, colour(*c));
                    }
                }
                Shape::Polygon { colour: c, points } => {
                    if points.len() >= 3 {
                        let mut path = PathBuilder::fill();
                        let points: Vec<_> = points.iter().map(|(x, y)| at(*x, *y)).collect();
                        path.add_polygon(&points, true);
                        if let Ok(path) = path.build() {
                            window.paint_path(path, colour(*c));
                        }
                    }
                }
                Shape::Text {
                    x,
                    y,
                    size: font,
                    colour: c,
                    text,
                } => {
                    if text.is_empty() || *font == 0 {
                        continue;
                    }
                    let font_size = len(*font);
                    let style = window.text_style();
                    let run = TextRun {
                        len: text.len(),
                        font: style.font(),
                        color: colour(*c),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let line = window.text_system().shape_line(
                        text.clone().into(),
                        font_size,
                        &[run],
                        None,
                    );
                    let _ = line.paint(at(*x, *y), font_size * 1.2, window, cx);
                }
            }
        }
    });
}
