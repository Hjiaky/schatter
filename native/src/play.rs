//! A game in the window: the panel that draws its shapes, and the input it
//! is handed. The game itself runs on its own thread (`schatter-game`);
//! the window only takes the newest picture when it draws, and never
//! waits for the game.
//!
//! Also what an invitation is: an ordinary signed message whose `meta`
//! carries `{"game": …}` (`docs/design/games-proposal.md` §7.1), so that a
//! client without games shows its text, and one with games a way to join.

use std::cell::Cell;
use std::sync::Arc;

use rune::{El, FillRule, LineCap, Path, canvas, el, text};
use schatter_game::{Event, GameHandle, Input, Picture, Shape, input};

use crate::apps::{AppFile, Listing};

use crate::ui::theme::{rgba, text_of};

/// Where a game is played.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// So many players at this window; one alone.
    HotSeat { game: App, players: u32 },
    /// At a table on a server, with the people there.
    Table {
        game: App,
        server: crate::net::Key,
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
    /// Pixels the wheel was turned by that made no step yet (touchpads).
    wheel_rest: Cell<f32>,
}

/// Pixels of smooth scrolling that make one step of the wheel.
const WHEEL_PIXELS: f32 = 40.0;

/// Where a picture lies in the panel: its view scaled to fit, and centred.
#[derive(Clone, Copy, Debug, Default)]
pub struct Area {
    pub origin: (f32, f32),
    pub scale: f32,
}

impl Area {
    /// Where a picture of `view` lies in a panel of `size`. A panel that
    /// has no size yet shows nothing (`scale` 0).
    pub fn fit(view: (i32, i32), size: [f32; 2]) -> Self {
        let (vw, vh) = (view.0.max(1) as f32, view.1.max(1) as f32);
        let [bw, bh] = size;
        let s = (bw / vw).min(bh / vh);
        // (The lesser of a number and none is the number: ask each.)
        if !(bw.is_finite() && bh.is_finite() && s.is_finite() && s > 0.0) {
            return Self::default();
        }
        Self {
            origin: ((bw - vw * s) / 2.0, (bh - vh * s) / 2.0),
            scale: s,
        }
    }

    /// A point of the panel in the game's units, if the game is drawn.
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
    /// `game` for `players` at this window, from `wasm`, its bytes as
    /// they were read when it was opened. One player is alone, over the
    /// loopback, with the app's blob; two or more are hot-seat, and keep
    /// nothing (whose would it be?).
    pub fn here(game: &App, wasm: Arc<[u8]>, players: u32) -> Result<Self, String> {
        let players = game.seats(players);
        let handle = if players == 1 {
            alone(wasm, game.blob())?
        } else {
            schatter_game::hot_seat(wasm, players as usize)?
        };
        Ok(Self::new(
            Kind::HotSeat {
                game: game.clone(),
                players,
            },
            handle,
        ))
    }

    /// What is played.
    pub fn game(&self) -> &App {
        match &self.kind {
            Kind::HotSeat { game, .. } | Kind::Table { game, .. } => game,
        }
    }

    pub fn new(kind: Kind, handle: GameHandle) -> Self {
        Self {
            kind,
            handle,
            picture: None,
            status: None,
            over: false,
            wheel_rest: Cell::new(0.0),
        }
    }

    /// The table this game is played at, if it is played at one.
    pub fn table(&self) -> Option<&str> {
        match &self.kind {
            Kind::Table { table, .. } => Some(table),
            Kind::HotSeat { .. } => None,
        }
    }

    /// The server of the table, if it is played at one.
    pub fn server(&self) -> Option<&str> {
        match &self.kind {
            Kind::Table { server, .. } => Some(server),
            Kind::HotSeat { .. } => None,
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
        // The game's next picture is for the window's next look: one
        // clock for both, so that no picture is shown twice and none left
        // out while balls move.
        self.handle.frame();
        // A game at rest draws the same picture again: nothing to build
        // the window anew for.
        let same = match (&newest, &self.picture) {
            (Some(a), Some(b)) => {
                Arc::ptr_eq(a, b)
                    || (a.view == b.view
                        && a.seat == b.seat
                        && a.your_turn == b.your_turn
                        && a.shapes == b.shapes)
            }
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
                Event::Log { .. } | Event::Refused(_) | Event::Sound(_) => {}
            }
        }
        Looked { changed, events }
    }

    /// The pointer at `x`, `y` of a panel of `size`, in the panel's own
    /// points.
    pub fn input(&self, kind: i32, x: f32, y: f32, size: [f32; 2]) {
        let Some(picture) = &self.picture else {
            return;
        };
        if let Some((x, y)) = Area::fit(picture.view, size).in_game(x, y) {
            self.handle.input(Input { kind, x, y, key: 0 });
        }
    }

    /// The wheel, as steps: a notch is one, smooth scrolling (`precise`)
    /// one for so many points. Away from the person is up.
    pub fn wheel(&self, dy: f32, precise: bool) {
        let steps = if !dy.is_finite() || dy == 0.0 {
            // (The sign of 0.0 is 1.0: a turn sideways would be a step.)
            0.0
        } else if precise {
            let rest = self.wheel_rest.get() + dy;
            let steps = (rest / WHEEL_PIXELS).trunc();
            self.wheel_rest.set(rest - steps * WHEEL_PIXELS);
            steps
        } else {
            dy.signum()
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

    /// A key let go of: a game that goes by how long one is held is told.
    pub fn key_up(&self, key: i32) {
        self.handle.input(Input {
            kind: input::KEY_UP,
            x: 0,
            y: 0,
            key,
        });
    }

    /// The window's language, for a game with words of its own: 0 for
    /// English, 1 for German.
    pub fn language(&self, language: i32) {
        self.handle.input(Input {
            kind: input::LANGUAGE,
            x: 0,
            y: 0,
            key: language,
        });
    }

    pub fn key(&self, key: i32) {
        self.handle.input(Input {
            kind: input::KEY,
            x: 0,
            y: 0,
            key,
        });
    }

    /// A character typed (`typed`): for an app that takes text.
    pub fn text(&self, character: i32) {
        self.handle.input(Input {
            kind: input::TEXT,
            x: 0,
            y: 0,
            key: character,
        });
    }
}

/// A game this program ships: a module built from `games/<id>`, named in
/// invitations by `name` and by the SHA-256 of its bytes. A new game is a
/// line in `GAMES`, its module in `crates/game/modules` and its words in
/// the locales (`games.name.<id>` and the keys beside it).
pub struct Builtin {
    pub id: &'static str,
    /// As an invitation names it.
    pub name: &'static str,
    pub wasm: &'static [u8],
    sha256: &'static str,
    /// How many may play: an invitation says how many will.
    pub min: u32,
    pub max: u32,
}

pub static GAMES: [Builtin; 2] = [
    Builtin {
        id: "pool",
        name: "Pool",
        wasm: schatter_game::POOL,
        sha256: schatter_game::POOL_SHA256,
        min: 2,
        max: 2,
    },
    Builtin {
        id: "schrottdrift",
        name: "Schrottdrift",
        wasm: schatter_game::SCHROTTDRIFT,
        sha256: schatter_game::SCHROTTDRIFT_SHA256,
        min: 2,
        max: 8,
    },
];

impl Builtin {
    /// The SHA-256 of its module, hex.
    pub fn hash(&self) -> &'static str {
        self.sha256.trim()
    }
}

/// The game with this id, if this program has it compiled in.
pub fn game(id: &str) -> Option<&'static Builtin> {
    GAMES.iter().find(|g| g.id == id)
}

/// Where the bytes of something that can be opened come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// Compiled in: `GAMES`, by id.
    Builtin(&'static str),
    /// A file of the apps folder, read again when it is opened.
    Folder(AppFile),
}

/// Something the Games menu can open: a game this program ships, or a
/// module of the apps folder. Its name and seats are what the program
/// says of a built-in game and what the module says of itself (or its
/// file's name and one seat); its hash is that of the bytes as they were
/// read last, when listed or when opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    /// As an invitation names it.
    pub name: String,
    /// SHA-256 of the module, hex.
    pub sha256: String,
    pub min: u32,
    pub max: u32,
    pub source: Source,
}

impl std::hash::Hash for App {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        self.name.hash(h);
        self.sha256.hash(h);
        (self.min, self.max).hash(h);
        match &self.source {
            Source::Builtin(id) => id.hash(h),
            Source::Folder(file) => file.path.hash(h),
        }
    }
}

impl App {
    pub fn builtin(game: &'static Builtin) -> Self {
        Self {
            name: game.name.into(),
            sha256: game.hash().into(),
            min: game.min,
            max: game.max,
            source: Source::Builtin(game.id),
        }
    }

    pub fn folder(file: &AppFile) -> Self {
        let (min, max) = file.seats();
        Self {
            name: file.name().into(),
            sha256: file.sha256.clone(),
            min,
            max,
            source: Source::Folder(file.clone()),
        }
    }

    /// What it is known by in the window: a built-in game's id, or
    /// `app:` and the path of its file.
    pub fn id(&self) -> String {
        match &self.source {
            Source::Builtin(id) => (*id).to_owned(),
            Source::Folder(file) => format!("app:{}", file.path.display()),
        }
    }

    /// The built-in game this is, if it is one.
    pub fn shipped(&self) -> Option<&'static Builtin> {
        match &self.source {
            Source::Builtin(id) => game(id),
            Source::Folder(_) => None,
        }
    }

    /// The file of the folder this is, if it is one.
    pub fn file(&self) -> Option<&AppFile> {
        match &self.source {
            Source::Folder(file) => Some(file),
            Source::Builtin(_) => None,
        }
    }

    /// Where the person's own seat keeps its blob: beside a folder app's
    /// file; none for a built-in game, which has no file.
    pub fn blob(&self) -> Option<std::path::PathBuf> {
        self.file().map(AppFile::blob)
    }

    /// `n` players, held to how many it takes.
    pub fn seats(&self, n: u32) -> u32 {
        n.clamp(self.min, self.max)
    }

    /// This app as its file is now: `bytes` read when it was opened, with
    /// their hash. What the module says of itself is read again from
    /// them, as the file may have changed since it was listed. A built-in
    /// game stays as it is.
    pub fn opened(&self, bytes: &[u8], sha256: String) -> Self {
        let Source::Folder(file) = &self.source else {
            return self.clone();
        };
        let mut file = file.clone();
        file.about = schatter_game::manifest::read(bytes);
        file.sha256 = sha256;
        Self::folder(&file)
    }

    /// Its module's bytes, where they can be had without the disk: a
    /// built-in game's.
    pub fn compiled_in(&self) -> Option<&'static [u8]> {
        self.shipped().map(|g| g.wasm)
    }
}

/// What can be opened: the games this program ships, first, then the
/// folder's files, but none with the hash of a built-in game (that one
/// stands, under its own name).
pub fn apps(listing: &Listing) -> Vec<App> {
    let mut apps: Vec<App> = GAMES.iter().map(App::builtin).collect();
    apps.extend(
        listing
            .apps
            .iter()
            .filter(|f| GAMES.iter().all(|g| g.hash() != f.sha256))
            .map(App::folder),
    );
    apps
}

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
    /// An invitation to `game` for `seats` players, as this client plays
    /// it, at `table`; none for one: an app for one is played alone.
    pub fn to(game: &App, seats: u32, table: &str, channel: &str) -> Option<Self> {
        let seats = game.seats(seats);
        (seats >= 2).then(|| Self {
            v: 1,
            name: game.name.clone(),
            wasm: game.sha256.clone(),
            table: table.into(),
            channel: channel.into(),
            seats,
        })
    }

    /// The `meta` of the message that carries it.
    pub fn meta(&self) -> String {
        serde_json::to_string(&Meta { game: self.clone() }).unwrap_or_default()
    }

    /// The text of that message, for clients without games.
    pub fn text(&self, from: &str) -> String {
        format!(
            "{from} invites you to a game of {} ({} players). Join it from Schatter, on the web or the desktop program.",
            self.name, self.seats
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
            // Shown to whoever lacks the module, beside its hash.
            && !game
                .name
                .chars()
                .any(|c| c.is_control() || crate::fetch::turns(c))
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

    /// The invitation a message in `channel` carries. One for a table in
    /// another channel is none: whoever took it up would sit down somewhere
    /// other than where it was offered, among whoever can see that channel.
    pub fn read_in(meta: &str, channel: &str) -> Option<Self> {
        Self::read(meta).filter(|i| i.channel == channel)
    }

    /// What of `apps` (built-in games and the folder's last listing) the
    /// invitation is for, if this program has it: the module's hash, the
    /// name that module goes by, and a number of players it takes.
    pub fn playable<'a>(&self, apps: &'a [App]) -> Option<&'a App> {
        apps.iter().find(|g| {
            g.sha256 == self.wasm && g.name == self.name && (g.min..=g.max).contains(&self.seats)
        })
    }

    /// The first 8 digits of the hash it names: enough for two people to
    /// tell whether they hold the same file.
    pub fn short_hash(&self) -> &str {
        self.wasm.get(..8).unwrap_or(&self.wasm)
    }
}

/// A new table's id: 32 hex digits nobody else will pick, or `None` if the
/// system has no random numbers.
pub fn new_table_id() -> Option<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).ok()?;
    Some(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// One seat at this window, alone: an identity made for this run, the
/// loopback, and `blob` for the app to keep what it saves in. Started as
/// `schatter_game::hot_seat` starts a game, with one seat and a blob.
fn alone(wasm: Arc<[u8]>, blob: Option<std::path::PathBuf>) -> Result<GameHandle, String> {
    use sha2::Digest;
    let identity = schatter_core::Identity::generate("Player 1").map_err(|e| e.to_string())?;
    let table = hex(&sha2::Sha256::digest(identity.id().as_bytes()))[..24].to_owned();
    let setup = schatter_game::Setup {
        wasm,
        server: "alone".into(),
        table,
        seats: vec![identity.id().to_owned()],
        locals: vec![(0, identity)],
        blob,
    };
    let hub = schatter_game::Loopback::new();
    let handle = GameHandle::spawn(setup, |_| Box::new(hub.link()));
    hub.attach(handle.inlet());
    Ok(handle)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// What the panel hands `game` for `key`: the key (kind 4) and the
/// characters it typed (kind 8). A built-in game gets what it got before
/// apps came: no typed text, and not Backspace, Tab or Delete, so that Tab
/// leaves its panel as it did. An app of the folder gets all of it.
pub fn keys_for(game: &App, key: &rune::Key) -> (Option<i32>, Vec<i32>) {
    if game.shipped().is_some() {
        let code =
            key_code(key).filter(|c| ![input::BACKSPACE, input::TAB, input::DELETE].contains(c));
        return (code, Vec::new());
    }
    (key_code(key), typed(key))
}

/// The key a game gets for `key` (input kind 4), if it gets one.
pub fn key_code(key: &rune::Key) -> Option<i32> {
    use rune::Key;
    Some(match key {
        Key::Left => input::LEFT,
        Key::Right => input::RIGHT,
        Key::Up => input::UP_KEY,
        Key::Down => input::DOWN_KEY,
        Key::Enter => input::ENTER,
        Key::Escape => input::ESCAPE,
        Key::Backspace => input::BACKSPACE,
        Key::Tab => input::TAB,
        Key::Delete => input::DELETE,
        Key::Text(k) if k == " " => input::SPACE,
        Key::Text(k) if k.len() == 1 && k.bytes().all(|b| b.is_ascii_alphanumeric()) => {
            i32::from(k.as_bytes()[0].to_ascii_lowercase())
        }
        _ => return None,
    })
}

/// Characters handed over for one key, at most: what a dead key and the
/// key after it make is one or two.
pub const TYPED: usize = 16;

/// The characters `key` typed (input kind 8): each a Unicode scalar
/// value, Space among them, never a control character, at most
/// [`TYPED`]. A key that is not text types none.
///
/// Rune hands over typed text as the layout made it: a dead key gives
/// nothing, and the key after it the character they make together (two,
/// where they make none). An input method is on only for a text field or
/// a caret the window marks (`ime_cursor`), which a panel is not: what one
/// composes does not reach a game.
pub fn typed(key: &rune::Key) -> Vec<i32> {
    match key {
        rune::Key::Text(text) => text
            .chars()
            .filter(|c| !c.is_control())
            .take(TYPED)
            .map(|c| c as i32)
            .collect(),
        _ => Vec::new(),
    }
}

/// The text shapes of `picture`, in the order they are drawn, joined by
/// ` | `: what it says in words, on one line, for `--trace`. Shape 6 is
/// at most 128 characters and holds no line break a game could make
/// count twice: control characters are left out.
pub fn words(picture: &Picture) -> String {
    let mut out = String::new();
    for shape in picture.shapes.iter() {
        if let Shape::Text { text, .. } = shape {
            if !out.is_empty() {
                out.push_str(" | ");
            }
            out.extend(text.chars().filter(|c| !c.is_control()));
        }
    }
    out
}

/// `0xaarrggbb`, as a game says a colour.
fn colour(c: u32) -> rune::Color {
    rgba(((c & 0x00ff_ffff) << 8) | (c >> 24))
}

/// The outline of a rectangle with round corners, no point of it twice.
fn rounded([x, y, w, h]: [f32; 4], r: f32) -> Vec<[f32; 2]> {
    let r = r.clamp(0.0, w.min(h) / 2.0);
    if r <= 0.0 {
        return vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
    }
    // Steps of about two points along a corner, within an end.
    let steps = (r * 0.8).ceil().clamp(2.0, 48.0) as usize;
    let mut points: Vec<[f32; 2]> = Vec::with_capacity(4 * (steps + 1));
    // The corners' centres, from the top right clockwise.
    let centres = [
        [x + w - r, y + r],
        [x + w - r, y + h - r],
        [x + r, y + h - r],
        [x + r, y + r],
    ];
    for (corner, [cx, cy]) in centres.into_iter().enumerate() {
        for step in 0..=steps {
            let turn =
                (corner as f32 - 1.0 + step as f32 / steps as f32) * std::f32::consts::FRAC_PI_2;
            let point = [cx + r * turn.cos(), cy + r * turn.sin()];
            let near = |p: &[f32; 2]| (p[0] - point[0]).abs() + (p[1] - point[1]).abs() < 1e-3;
            if !points.last().is_some_and(near) {
                points.push(point);
            }
        }
    }
    if points.len() > 3
        && points.first().is_some_and(|f| {
            points
                .last()
                .is_some_and(|l| (f[0] - l[0]).abs() + (f[1] - l[1]).abs() < 1e-3)
        })
    {
        points.pop();
    }
    points
}

/// A rectangle with round corners (a circle is one), filled, or with
/// `outline` > 0 only its border, drawn inside it.
fn boxed(shape: rune::Shape, rect: [f32; 4], r: f32, outline: f32, c: rune::Color) -> rune::Shape {
    let [x, y, w, h] = rect;
    if w <= 0.0 || h <= 0.0 {
        return shape;
    }
    let r = r.clamp(0.0, w.min(h) / 2.0);
    if outline <= 0.0 || 2.0 * outline >= w.min(h) {
        return shape.rounded_rect(rect, r, c);
    }
    let inner = [
        x + outline,
        y + outline,
        w - 2.0 * outline,
        h - 2.0 * outline,
    ];
    let ring = Path::new()
        .polygon(rounded(rect, r))
        .polygon(rounded(inner, r - outline));
    shape.fill_path_with(&ring, FillRule::EvenOdd, c)
}

/// `picture` as an element for a panel of `size`: its view scaled to fit
/// and centred, and nothing drawn outside the view. What a game asks for
/// is held to its ends where it is read (`schatter_game::shapes`); here
/// every number is a finite one of points.
pub fn paint(picture: &Picture, size: [f32; 2]) -> El {
    let area = Area::fit(picture.view, size);
    let s = area.scale;
    if s <= 0.0 {
        return el();
    }
    let len = |v: i32| v as f32 * s;
    let (w, h) = (len(picture.view.0.max(1)), len(picture.view.1.max(1)));
    // Nothing in it is pressed (the panel takes the pointer), and what
    // moves from one picture to the next is there at once.
    let mut view = el()
        .absolute(area.origin.0, area.origin.1)
        .size(w, h)
        .clip_rounded(0.0)
        .inert()
        .instant_changes();
    // Shapes are drawn in the game's order: those between two texts are
    // one canvas, and a text lies over what came before it.
    let layer = |shape: rune::Shape| canvas(shape).absolute(0.0, 0.0).size(w, h);
    let mut shape = rune::Shape::new();
    for item in picture.shapes.iter() {
        match item {
            Shape::Clear { colour: c } => {
                shape = shape.rect([0.0, 0.0, w, h], colour(*c));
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
                let border = if *outline == 0 {
                    0.0
                } else {
                    len(*outline).max(1.0)
                };
                let rect = [len(*x), len(*y), len(*w), len(*h)];
                shape = boxed(shape, rect, len(*radius), border, colour(*c));
            }
            Shape::Circle {
                x,
                y,
                r,
                colour: c,
                outline,
            } => {
                let border = if *outline == 0 {
                    0.0
                } else {
                    len(*outline).max(1.0)
                };
                let rect = [len(x - r), len(y - r), len(2 * r), len(2 * r)];
                shape = boxed(shape, rect, len(*r), border, colour(*c));
            }
            Shape::Line {
                x1,
                y1,
                x2,
                y2,
                width,
                colour: c,
            } => {
                shape = shape.line(
                    [len(*x1), len(*y1)],
                    [len(*x2), len(*y2)],
                    len(*width).max(1.0),
                    LineCap::Butt,
                    colour(*c),
                );
            }
            Shape::Polygon { colour: c, points } => {
                if points.len() >= 3 {
                    let points: Vec<_> = points.iter().map(|(x, y)| [len(*x), len(*y)]).collect();
                    // As a path: a game's polygon may cross itself.
                    shape = shape.fill_path_with(
                        &Path::new().polygon(points),
                        FillRule::EvenOdd,
                        colour(*c),
                    );
                }
            }
            Shape::Text {
                x,
                y,
                size: font,
                colour: c,
                text: words,
            } => {
                if words.is_empty() || *font == 0 {
                    continue;
                }
                if !shape.is_empty() {
                    view = view.child(layer(std::mem::take(&mut shape)));
                }
                // Letters taller than the view show nothing of themselves.
                let font = len(*font).min(h);
                view = view.child(
                    text(words.clone())
                        .font(text_of(font).lh(font * 1.2))
                        .color(colour(*c))
                        .nowrap()
                        .absolute(len(*x), len(*y)),
                );
            }
        }
    }
    if !shape.is_empty() {
        view = view.child(layer(shape));
    }
    view
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_of_the_panel_is_one_of_the_game() {
        // A view half as tall as the panel is wide: fitted to the width,
        // centred down the panel.
        let area = Area::fit((1200, 600), [600.0, 400.0]);
        assert_eq!(area.scale, 0.5);
        assert_eq!(area.origin, (0.0, 50.0));
        assert_eq!(area.in_game(300.0, 200.0), Some((600, 300)));
        // Far outside is held to the reach; no panel, no point.
        let reach = schatter_game::shapes::REACH;
        assert_eq!(area.in_game(-1e9, 1e9), Some((-reach, reach)));
        for none in [[0.0, 0.0], [f32::NAN, 100.0], [-5.0, 100.0]] {
            assert_eq!(Area::fit((1200, 600), none).in_game(1.0, 1.0), None);
        }
        assert!(Area::fit((0, -3), [10.0, 10.0]).scale > 0.0);
    }

    #[test]
    fn a_game_gets_its_keys_and_no_others() {
        use rune::Key;
        assert_eq!(key_code(&Key::Left), Some(input::LEFT));
        assert_eq!(key_code(&Key::Text(" ".into())), Some(input::SPACE));
        assert_eq!(key_code(&Key::Text("A".into())), Some(i32::from(b'a')));
        assert_eq!(key_code(&Key::Text("ä".into())), None);
        assert_eq!(key_code(&Key::Text("ab".into())), None);
        assert_eq!(key_code(&Key::Home), None);
        assert_eq!(key_code(&Key::Function(5)), None);
        // An app that takes text edits it with these, as kind 4.
        assert_eq!(key_code(&Key::Backspace), Some(input::BACKSPACE));
        assert_eq!(key_code(&Key::Tab), Some(input::TAB));
        assert_eq!(key_code(&Key::Delete), Some(input::DELETE));
        assert_eq!([input::BACKSPACE, input::TAB, input::DELETE], [8, 9, 127]);
    }

    #[test]
    fn what_is_typed_goes_as_characters_and_never_as_control() {
        use rune::Key;
        assert_eq!(input::TEXT, 8);
        // Space too, and a letter as it was typed: a game reads the same
        // press as kind 4, lowercased.
        assert_eq!(typed(&Key::Text(" ".into())), [32]);
        assert_eq!(typed(&Key::Text("A".into())), [65]);
        assert_eq!(key_code(&Key::Text("A".into())), Some(i32::from(b'a')));
        // What a keyboard makes beyond ASCII, a dead key and its letter
        // among it, and what lies beyond the first plane.
        assert_eq!(typed(&Key::Text("é".into())), [0xe9]);
        assert_eq!(typed(&Key::Text("ß".into())), [0xdf]);
        assert_eq!(typed(&Key::Text("😀".into())), [0x1f600]);
        assert_eq!(typed(&Key::Text("´a".into())), [0xb4, 97]);
        // Control characters never; nor keys that are not text.
        assert_eq!(typed(&Key::Text("\u{7}x\n\u{7f}\u{9b}".into())), [120]);
        for none in [
            Key::Enter,
            Key::Backspace,
            Key::Tab,
            Key::Delete,
            Key::Escape,
            Key::Left,
        ] {
            assert!(typed(&none).is_empty(), "{none:?}");
        }
        // However much text comes with one key, so many characters at most.
        assert_eq!(typed(&Key::Text("x".repeat(1000))).len(), TYPED);
        // Every one is a scalar value a module can turn back into one.
        for c in typed(&Key::Text("aé😀 ".into())) {
            assert!(char::from_u32(c as u32).is_some());
        }
    }

    fn file(dir: &str, name: &str, sha256: &str, about: Option<(&str, u32, u32)>) -> AppFile {
        AppFile {
            file: name.into(),
            path: std::path::Path::new(dir).join(format!("{name}.wasm")),
            sha256: sha256.into(),
            about: about.map(|(name, min, max)| schatter_game::About {
                name: name.into(),
                min,
                max,
                about: String::new(),
            }),
        }
    }

    #[test]
    fn one_list_built_in_games_first_and_none_twice() {
        let pool = GAMES[0].hash();
        let listing = Listing {
            apps: vec![
                // Pool from the folder: the same bytes, another name.
                file("/apps", "my-pool", pool, Some(("Billiards", 1, 4))),
                file("/apps", "notes", &"a".repeat(64), None),
                file(
                    "/apps",
                    "board",
                    &"b".repeat(64),
                    Some(("Whiteboard", 1, 8)),
                ),
            ],
            left_out: 3,
        };
        let list = apps(&listing);
        let ids: Vec<String> = list.iter().map(App::id).collect();
        assert_eq!(
            ids,
            [
                "pool",
                "schrottdrift",
                "app:/apps/notes.wasm",
                "app:/apps/board.wasm"
            ]
        );
        // The built-in pool stands, by its own name and seats, and has no
        // blob; the folder's file of that hash is not listed.
        assert_eq!(list[0].name, "Pool");
        assert_eq!((list[0].min, list[0].max), (2, 2));
        assert_eq!(list[0].blob(), None);
        assert!(list[0].compiled_in().is_some());
        assert!(list.iter().filter(|a| a.sha256 == pool).count() == 1);
        // A file without words of its own: its name, for one.
        assert_eq!(list[2].name, "notes");
        assert_eq!((list[2].min, list[2].max), (1, 1));
        assert_eq!(
            list[2].blob(),
            Some(std::path::PathBuf::from("/apps/notes.data"))
        );
        assert!(list[2].compiled_in().is_none());
        assert_eq!(list[3].name, "Whiteboard");
        assert_eq!(list[3].seats(0), 1);
        assert_eq!(list[3].seats(99), 8);
        // Nothing in the folder: the built-in games alone.
        assert_eq!(apps(&Listing::default()).len(), GAMES.len());
    }

    #[test]
    fn an_app_opened_is_named_by_its_file_as_it_is_then() {
        let listed = App::folder(&file(
            "/apps",
            "board",
            &"b".repeat(64),
            Some(("Whiteboard", 1, 8)),
        ));
        // Changed since it was listed: no words in it now, another hash.
        let opened = listed.opened(b"\0asm\x01\0\0\0", "c".repeat(64));
        assert_eq!(opened.sha256, "c".repeat(64));
        assert_eq!(opened.name, "board");
        assert_eq!((opened.min, opened.max), (1, 1));
        assert_eq!(opened.id(), listed.id());
        assert_eq!(opened.blob(), listed.blob());
        // A built-in game is what it is.
        let pool = App::builtin(&GAMES[0]);
        assert_eq!(pool.opened(b"anything", "d".repeat(64)), pool);
    }

    /// The notepad as a person gets it: a file in the folder, listed,
    /// read again when opened, alone at this window with its blob, typed
    /// into as the panel hands keys over (both kinds for one press); what
    /// was typed is kept beside its file.
    #[test]
    fn the_notepad_from_the_folder_runs_alone_and_keeps_what_was_typed() {
        let dir =
            std::env::temp_dir().join(format!("schatter-native-notepad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let module = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("crates/game/modules/notepad.wasm");
        std::fs::copy(module, dir.join("notes.wasm")).unwrap();
        let list = apps(&crate::apps::list(&dir));
        let notes = list.iter().find(|a| a.file().is_some()).unwrap();
        // Its own words: the name the module claims, for one.
        assert_eq!(notes.name, "Notepad");
        assert_eq!((notes.min, notes.max), (1, 1));
        let (wasm, hash) = crate::apps::open(notes.file().unwrap()).unwrap();
        let notes = notes.opened(&wasm, hash);
        let mut play = Play::here(&notes, wasm, 1).unwrap();
        assert!(matches!(play.kind, Kind::HotSeat { players: 1, .. }));
        play.language(0);
        for key in "Hi there".chars() {
            let key = rune::Key::Text(key.to_string());
            if let Some(code) = key_code(&key) {
                play.key(code);
            }
            for c in typed(&key) {
                play.text(c);
            }
        }
        // Kind-4 letters and Space are left aside by it; kind 8 carries
        // them. It saves once it has been quiet a moment.
        let blob = dir.join("notes.data");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let kept = loop {
            let looked = play.look();
            assert!(!play.over, "{:?} {:?}", play.status, looked.events);
            if let Ok(kept) = std::fs::read(&blob)
                && !kept.is_empty()
            {
                break kept;
            }
            assert!(std::time::Instant::now() < deadline, "nothing was kept");
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        assert_eq!(String::from_utf8_lossy(&kept), "Hi there");
        drop(play);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Review of the apps window: an invitation's name is now shown to
    // whoever lacks the module, beside the digits of its hash; a name that
    // turns the text around would turn those digits around with it.
    #[test]
    fn an_invitation_whose_name_turns_the_text_around_is_none() {
        let id = new_table_id().unwrap();
        let invitation = Invitation::to(&App::builtin(&GAMES[0]), 2, &id, "c0ffee").unwrap();
        for name in ["Pool\u{202E}", "\u{2066}Pool", "a\u{2028}b", "a\u{2029}b"] {
            let mut i = invitation.clone();
            i.name = name.into();
            assert_eq!(Invitation::read(&i.meta()), None, "{name:?}");
        }
    }

    // Review of the apps window: Ctrl+Shift+O invites to whatever is
    // picked, and an app for one is picked by opening it: no table is made
    // and no invitation sent for one.
    #[test]
    fn nobody_is_invited_to_an_app_for_one() {
        let id = new_table_id().unwrap();
        let notes = App::folder(&file("/apps", "notes", &"a".repeat(64), None));
        assert_eq!(Invitation::to(&notes, 4, &id, "c0ffee"), None);
        let board = App::folder(&file(
            "/apps",
            "board",
            &"b".repeat(64),
            Some(("Whiteboard", 1, 8)),
        ));
        assert_eq!(Invitation::to(&board, 1, &id, "c0ffee"), None);
        assert_eq!(
            Invitation::to(&board, 2, &id, "c0ffee").map(|i| i.seats),
            Some(2)
        );
    }

    // Review of the apps window: Tab left a built-in game's panel before
    // apps came, and Backspace, Delete and typed text never reached one;
    // they are an app's, and pool and Schrottdrift are played as before.
    #[test]
    fn a_built_in_game_gets_the_keys_it_got_before() {
        use rune::Key;
        for shipped in &GAMES {
            let game = App::builtin(shipped);
            for key in [Key::Tab, Key::Backspace, Key::Delete] {
                assert_eq!(keys_for(&game, &key), (None, Vec::new()), "{key:?}");
            }
            assert_eq!(
                keys_for(&game, &Key::Text("A".into())),
                (Some(i32::from(b'a')), Vec::new())
            );
            assert_eq!(
                keys_for(&game, &Key::Text(" ".into())),
                (Some(input::SPACE), Vec::new())
            );
            assert_eq!(keys_for(&game, &Key::Left), (Some(input::LEFT), Vec::new()));
            assert_eq!(keys_for(&game, &Key::Text("é".into())), (None, Vec::new()));
        }
        let notes = App::folder(&file("/apps", "notes", &"a".repeat(64), None));
        assert_eq!(keys_for(&notes, &Key::Tab), (Some(input::TAB), Vec::new()));
        assert_eq!(
            keys_for(&notes, &Key::Text("A".into())),
            (Some(i32::from(b'a')), vec![65])
        );
        assert_eq!(keys_for(&notes, &Key::Text("é".into())), (None, vec![0xe9]));
    }

    #[test]
    fn an_invitation_to_an_app_is_held_to_what_the_file_says() {
        let hash = "b".repeat(64);
        let listing = Listing {
            apps: vec![file("/apps", "board", &hash, Some(("Whiteboard", 1, 8)))],
            left_out: 0,
        };
        let list = apps(&listing);
        let board = &list[2];
        let id = new_table_id().unwrap();
        let invitation = Invitation::to(board, 4, &id, "c0ffee").unwrap();
        assert_eq!(invitation.wasm, hash);
        assert_eq!(invitation.name, "Whiteboard");
        let read = Invitation::read_in(&invitation.meta(), "c0ffee").unwrap();
        assert_eq!(read.playable(&list), Some(board));
        assert_eq!(read.short_hash(), "bbbbbbbb");
        let with = |change: &dyn Fn(&mut Invitation)| {
            let mut i = invitation.clone();
            change(&mut i);
            Invitation::read(&i.meta()).and_then(|i| i.playable(&list).cloned())
        };
        // That hash under another name: not the file's, not playable.
        assert_eq!(with(&|i| i.name = "Pool".into()), None);
        assert_eq!(with(&|i| i.name = "whiteboard".into()), None);
        // More seats than the file takes.
        assert_eq!(with(&|i| i.seats = 9), None);
        assert_eq!(with(&|i| i.seats = 8).map(|a| a.id()), Some(board.id()));
        // Another hash under its name.
        assert_eq!(with(&|i| i.wasm = "c".repeat(64)), None);
        // In another channel it is no invitation here.
        assert_eq!(Invitation::read_in(&invitation.meta(), "beef"), None);
        // A built-in game's name with the app's hash is not pool either.
        let mut pool = invitation.clone();
        pool.name = "Pool".into();
        pool.seats = 2;
        assert_eq!(pool.playable(&list), None);
        // From a listing without the file: only the built-in games.
        assert_eq!(read.playable(&apps(&Listing::default())), None);
        assert_eq!(read.playable(&[]), None);
        let pool = Invitation::to(&list[0], 2, &id, "c0ffee").unwrap();
        assert_eq!(pool.playable(&[]), None);
    }

    #[test]
    fn whatever_a_game_draws_is_drawn() {
        use std::sync::Arc;
        let big = schatter_game::shapes::MAX_SIZE;
        let reach = schatter_game::shapes::REACH;
        let shapes = vec![
            Shape::Clear {
                colour: 0xff00_0000,
            },
            Shape::Rect {
                x: -reach,
                y: reach,
                w: big,
                h: 0,
                colour: 1,
                radius: big,
                outline: big,
            },
            Shape::Rect {
                x: 10,
                y: 10,
                w: 100,
                h: 50,
                colour: 1,
                radius: 8,
                outline: 2,
            },
            Shape::Circle {
                x: 0,
                y: 0,
                r: 0,
                colour: 1,
                outline: 3,
            },
            Shape::Circle {
                x: 50,
                y: 50,
                r: 20,
                colour: 1,
                outline: 1,
            },
            Shape::Text {
                x: 0,
                y: 0,
                size: big,
                colour: 1,
                text: "x".repeat(128),
            },
            Shape::Line {
                x1: 5,
                y1: 5,
                x2: 5,
                y2: 5,
                width: 0,
                colour: 1,
            },
            // One that crosses itself, and one of no area.
            Shape::Polygon {
                colour: 1,
                points: vec![(0, 0), (10, 10), (10, 0), (0, 10)],
            },
            Shape::Polygon {
                colour: 1,
                points: vec![(3, 3); 64],
            },
        ];
        let picture = Picture {
            view: (1200, 720),
            shapes: Arc::new(shapes),
            seat: None,
            your_turn: false,
        };
        for size in [
            [600.0, 360.0],
            [0.0, 0.0],
            [f32::INFINITY, 1.0],
            [1e-3, 1e9],
        ] {
            let _ = paint(&picture, size);
        }
    }

    #[test]
    fn an_invitation_says_what_it_says_and_nothing_else() {
        let id = new_table_id().unwrap();
        assert!(schatter_proto::valid_id(&id));
        let apps = apps(&Listing::default());
        let invitation = Invitation::to(&apps[0], 2, &id, "c0ffee").unwrap();
        let meta = invitation.meta();
        assert!(!meta.contains('\n'));
        assert_eq!(Invitation::read(&meta), Some(invitation.clone()));
        assert_eq!(
            invitation.playable(&apps).map(App::id).as_deref(),
            Some("pool")
        );
        assert!(
            invitation
                .text("Mo")
                .starts_with("Mo invites you to a game of Pool (2 players)")
        );
        // Every game this program ships is one it can be invited to, by
        // as many as the game takes and no more.
        for shipped in &GAMES {
            assert_eq!(shipped.hash().len(), 64);
            let game = &App::builtin(shipped);
            for (asked, seats) in [(0, game.min), (game.max, game.max), (99, game.max)] {
                let i = Invitation::to(game, asked, &id, "c0ffee").unwrap();
                assert_eq!(i.seats, seats);
                assert_eq!(
                    Invitation::read(&i.meta())
                        .and_then(|i| i.playable(&apps).cloned())
                        .map(|g| g.id()),
                    Some(shipped.id.to_owned())
                );
            }
            let mut many = Invitation::to(game, game.max, &id, "c0ffee").unwrap();
            many.seats = game.max + 1;
            assert!(many.playable(&apps).is_none(), "{}", shipped.id);
            assert_eq!(super::game(shipped.id).map(|g| g.name), Some(shipped.name));
        }
        assert!(game("chess").is_none());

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
        assert!(other.playable(&apps).is_none());
    }

    // fix-12: games. An invitation is offered only in the channel it is
    // for (R14-6).
    #[test]
    fn an_invitation_is_one_only_in_its_own_channel() {
        let id = new_table_id().unwrap();
        let meta = Invitation::to(&App::builtin(&GAMES[0]), 2, &id, "c0ffee")
            .unwrap()
            .meta();
        assert_eq!(
            Invitation::read_in(&meta, "c0ffee").map(|i| i.table),
            Some(id)
        );
        assert_eq!(Invitation::read_in(&meta, "beef"), None);
        assert_eq!(Invitation::read_in(&meta, ""), None);
        assert_eq!(Invitation::read_in("{}", "c0ffee"), None);
    }

    #[test]
    fn a_picture_in_words_is_its_text_on_one_line() {
        let text = |text: &str| Shape::Text {
            x: 0,
            y: 0,
            size: 10,
            colour: 0,
            text: text.into(),
        };
        let picture = Picture {
            view: (10, 10),
            shapes: Arc::new(vec![
                Shape::Clear { colour: 0 },
                text("Notepad"),
                text("ab\ncd"),
                Shape::Circle {
                    x: 0,
                    y: 0,
                    r: 1,
                    colour: 0,
                    outline: 0,
                },
                text("Grüße"),
            ]),
            seat: None,
            your_turn: false,
        };
        assert_eq!(words(&picture), "Notepad | abcd | Grüße");
        let empty = Picture {
            shapes: Arc::new(vec![Shape::Clear { colour: 0 }]),
            ..picture
        };
        assert_eq!(words(&empty), "");
    }
}
