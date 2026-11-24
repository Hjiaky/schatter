//! A game in the window: the panel that draws its shapes, and the input it
//! is handed. The game itself runs on its own thread (`schatter-game`);
//! the window only takes the newest picture when it draws, and never
//! waits for the game.
//!
//! Also what an invitation is: an ordinary signed message whose `meta`
//! carries `{"game": …}` (`docs/design/games-proposal.md` §7.1), so that a
//! client without games shows its text, and one with games a way to join.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gpui::{
    App, BorderStyle, Bounds, ContentMask, Hsla, PathBuilder, Pixels, ScrollDelta, TextRun, Window,
    point, px, quad, rgba, size,
};
use schatter_audio::{Backend, Devices, Mixer};
use schatter_game::sound::Bank;
use schatter_game::{Event, GameHandle, Input, Picture, Shape, Sound, input};

/// Where a game is played.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Two players at this window.
    HotSeat,
    /// At a table on the server, with the people there.
    Table {
        table: String,
        /// This client's seat; `None` for someone who watches.
        seat: Option<u32>,
        /// Identity keys, in seat order.
        seats: Vec<String>,
    },
}

/// A game being played here.
pub struct Play {
    pub kind: Kind,
    pub handle: GameHandle,
    pub picture: Option<Arc<Picture>>,
    /// The line under the panel: whose turn, how it ended, why it stopped.
    pub status: Option<String>,
    pub over: bool,
    /// Where the panel was last drawn, for turning the pointer into the
    /// game's units.
    pub area: Rc<Cell<Area>>,
    /// Pixels the wheel was turned by that made no step yet (touchpads).
    wheel_rest: Cell<f32>,
    pub sounds: GameSounds,
}

/// A game's sounds: made here once, and played on a sound card opened for
/// playback only (the microphone is never touched) while the game is
/// open. Making them and opening the card happen on a thread of their
/// own, which ends when both are done: the sound card may take seconds to
/// answer, and the window does not wait for it. Until then, and where
/// there is no sound card, sounds go unheard.
pub struct GameSounds {
    ready: Arc<Mutex<Option<(Bank, Devices)>>>,
    mixer: Mixer,
    on: Cell<bool>,
    played: Cell<usize>,
}

impl GameSounds {
    pub fn open(on: bool, deafened: bool) -> Self {
        let mixer = Mixer::new();
        mixer.set_silent(deafened);
        let ready = Arc::new(Mutex::new(None));
        let opening = {
            let (ready, mixer) = (ready.clone(), mixer.clone());
            std::thread::Builder::new()
                .name("schatter-game-sound".into())
                .spawn(move || {
                    let bank = Bank::new();
                    let devices = Devices::open_output(mixer, Backend::from_env());
                    let Ok(mut slot) = ready.lock() else { return };
                    // The game may be gone already: then only this thread
                    // still holds `ready`, and the card closes with it.
                    *slot = Some((bank, devices));
                })
        };
        if let Err(e) = opening {
            log::warn!("no thread for a game's sounds: {e}");
        }
        Self {
            ready,
            mixer,
            on: Cell::new(on),
            played: Cell::new(0),
        }
    }

    /// Plays `sound`, if sounds are on and the sound card is open.
    pub fn play(&self, sound: Sound) {
        if !self.on.get() {
            return;
        }
        let Ok(ready) = self.ready.lock() else { return };
        let Some((bank, _)) = ready.as_ref() else {
            return;
        };
        let n = self.played.get().wrapping_add(1);
        self.played.set(n);
        self.mixer.play(bank.clip(sound.kind, n), sound.gain());
    }

    pub fn set_on(&self, on: bool) {
        self.on.set(on);
    }

    pub fn on(&self) -> bool {
        self.on.get()
    }

    /// Deafened, a game is not heard either.
    pub fn set_deafened(&self, deafened: bool) {
        self.mixer.set_silent(deafened);
    }
}

impl Drop for GameSounds {
    fn drop(&mut self) {
        // Closing a sound card waits for its threads: not on the window's.
        let open = self.ready.lock().ok().and_then(|mut slot| slot.take());
        if let Some(open) = open {
            let closing = std::thread::Builder::new()
                .name("schatter-game-sound".into())
                .spawn(move || drop(open));
            if let Err(e) = closing {
                log::warn!("no thread to close a game's sounds: {e}");
            }
        }
    }
}

/// Pixels of smooth scrolling that make one step of the wheel.
const WHEEL_PIXELS: f32 = 40.0;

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
    pub fn hot_seat(sounds: GameSounds) -> Result<Self, String> {
        let handle = schatter_game::hot_seat(Arc::from(schatter_game::POOL))?;
        Ok(Self::new(Kind::HotSeat, handle, sounds))
    }

    pub fn new(kind: Kind, handle: GameHandle, sounds: GameSounds) -> Self {
        Self {
            kind,
            handle,
            picture: None,
            status: None,
            over: false,
            area: Rc::new(Cell::new(Area::default())),
            wheel_rest: Cell::new(0.0),
            sounds,
        }
    }

    /// The table this game is played at, if it is played at one.
    pub fn table(&self) -> Option<&str> {
        match &self.kind {
            Kind::Table { table, .. } => Some(table),
            Kind::HotSeat => None,
        }
    }

    /// The game ended from outside: the table is gone, or games were
    /// switched off. What was drawn last stays.
    pub fn end(&mut self, why: &str) {
        self.status = Some(why.to_owned());
        self.over = true;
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
                Event::Sound(sound) => self.sounds.play(*sound),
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

    /// The wheel, as steps: a notch is one, smooth scrolling one for so
    /// many pixels. Away from the person is up.
    pub fn wheel(&self, delta: ScrollDelta) {
        let steps = match delta {
            // (The sign of 0.0 is 1.0: a turn sideways would be a step.)
            ScrollDelta::Lines(lines) if lines.y == 0.0 => 0.0,
            ScrollDelta::Lines(lines) => lines.y.signum(),
            ScrollDelta::Pixels(pixels) => {
                let rest = self.wheel_rest.get() + f32::from(pixels.y);
                let steps = (rest / WHEEL_PIXELS).trunc();
                self.wheel_rest.set(rest - steps * WHEEL_PIXELS);
                steps
            }
        };
        if steps != 0.0 {
            self.handle.input(Input {
                kind: input::WHEEL,
                x: 0,
                y: 0,
                key: steps.clamp(-10.0, 10.0) as i32,
            });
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

/// The one game there is, as an invitation names it.
pub const POOL_NAME: &str = "Pool";
/// Seats at a game of pool.
pub const POOL_SEATS: u32 = 2;

/// An invitation to a game: what `meta.game` of a message says.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Invitation {
    pub v: u32,
    pub name: String,
    /// SHA-256 of the module, hex: the game and its version.
    pub wasm: String,
    pub table: String,
    pub channel: String,
    pub seats: u32,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Meta {
    game: Invitation,
}

impl Invitation {
    /// An invitation to pool, as this client plays it, at `table`.
    pub fn pool(table: &str, channel: &str) -> Self {
        Self {
            v: 1,
            name: POOL_NAME.into(),
            wasm: schatter_game::POOL_SHA256.trim().into(),
            table: table.into(),
            channel: channel.into(),
            seats: POOL_SEATS,
        }
    }

    /// The `meta` of the message that carries it.
    pub fn meta(&self) -> String {
        serde_json::to_string(&Meta { game: self.clone() }).unwrap_or_default()
    }

    /// The text of that message, for clients without games.
    pub fn text(&self, from: &str) -> String {
        format!(
            "{from} invites you to a game of pool ({} players). Join it from the Schatter desktop program.",
            self.seats
        )
    }

    /// The invitation in a message's `meta`, if it carries one that reads.
    /// What a message says is the author's, signed, but not to be trusted
    /// for that: every field is held to what an invitation can be.
    pub fn read(meta: &str) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_str(meta).ok()?;
        let game: Invitation = serde_json::from_value(value.get("game")?.clone()).ok()?;
        let sound = game.v == 1
            && !game.name.is_empty()
            && game.name.chars().count() <= 32
            && !game.name.chars().any(char::is_control)
            && game.wasm.len() == 64
            && game
                .wasm
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            && schatter_proto::valid_id(&game.table)
            && !game.channel.is_empty()
            && game.channel.len() <= 64
            && game.channel.bytes().all(|b| b.is_ascii_alphanumeric())
            && (1..=16).contains(&game.seats);
        sound.then_some(game)
    }

    /// Whether this client has the game the invitation is for.
    pub fn playable(&self) -> bool {
        self.name == POOL_NAME && self.wasm == schatter_game::POOL_SHA256.trim()
    }
}

/// A new table's id: 32 hex digits nobody else will pick, or `None` if the
/// system has no random numbers.
pub fn new_table_id() -> Option<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).ok()?;
    Some(bytes.iter().map(|b| format!("{b:02x}")).collect())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_invitation_says_what_it_says_and_nothing_else() {
        let id = new_table_id().unwrap();
        assert!(schatter_proto::valid_id(&id));
        let invitation = Invitation::pool(&id, "c0ffee");
        let meta = invitation.meta();
        assert!(!meta.contains('\n'));
        assert_eq!(Invitation::read(&meta), Some(invitation.clone()));
        assert!(invitation.playable());
        assert!(invitation.text("Mo").starts_with("Mo invites you"));

        // What does not read as an invitation is none.
        for bad in [
            "",
            "{}",
            r#"{"game":null}"#,
            r#"{"game":{"v":1}}"#,
            r#"{"reply":"x"}"#,
        ] {
            assert_eq!(Invitation::read(bad), None, "{bad}");
        }
        let with = |change: &dyn Fn(&mut Invitation)| {
            let mut i = invitation.clone();
            change(&mut i);
            Invitation::read(&i.meta())
        };
        assert_eq!(with(&|i| i.v = 2), None);
        assert_eq!(with(&|i| i.name = "x".repeat(33)), None);
        assert_eq!(with(&|i| i.name = "Po\nol".into()), None);
        assert_eq!(with(&|i| i.wasm = "AB".repeat(32)), None);
        assert_eq!(with(&|i| i.table = "short".into()), None);
        assert_eq!(with(&|i| i.channel = "../x".into()), None);
        assert_eq!(with(&|i| i.seats = 0), None);
        assert_eq!(with(&|i| i.seats = 17), None);
        // Another version of pool reads, and is not playable here.
        let other = with(&|i| i.wasm = "0".repeat(64)).unwrap();
        assert!(!other.playable());
    }
}
