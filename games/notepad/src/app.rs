//! The notepad: what it does with input, the clock and the host, and the
//! frame it draws. It talks to the host only through [`Host`], so that the
//! tests run it with a fake one.

use crate::draw::{Shapes, colour};
use crate::text::{COLS, LIMIT, Page, Refused};

/// The view, in the app's own units.
pub const VIEW_W: i32 = 960;
pub const VIEW_H: i32 = 640;
/// Where the text starts, and how far apart its rows are.
pub const LEFT: i32 = 24;
pub const TOP: i32 = 48;
pub const LINE_H: i32 = 24;
/// The size of the text. A module cannot measure text; this is the size
/// at which [`COLS`] columns fit even when every character is a whole em
/// wide (44 × 20 = 880 of the 912 between the margins), so that the
/// widest text clips at the margin and never runs into anything.
pub const SIZE: i32 = 20;
/// How far the caret is taken to move for one character: the width of an
/// average letter of the proportional font the host draws with, about
/// 0.55 em. It is a guess: narrower and wider letters make the caret and
/// a click drift from the text by a few units a character.
pub const ADVANCE: i32 = 11;
/// Rows the view shows.
pub const VISIBLE: usize = 24;
/// Rows a notch of the wheel scrolls.
const WHEEL_ROWS: i64 = 3;

/// The caret is on for this long, then off for as long.
const BLINK_MS: i64 = 530;
/// A change is saved when the page has been quiet for this long, or has
/// gone this long since the first unsaved change, whichever comes first.
const QUIET_MS: i64 = 1500;
const LONGEST_UNSAVED_MS: i64 = 10_000;
/// After a refused save, the first wait; it doubles up to the second. The
/// host allows one save every 5 seconds once its first two are used.
const RETRY_MS: i64 = 5_000;
const RETRY_LONGEST_MS: i64 = 60_000;

/// The most bytes of a blob that are read.
pub const LOAD_READ: usize = LIMIT;

/// The most a blob may be (the host's end): what `load` is given room for.
pub const BLOB: usize = 64 * 1024;

/// Keys of input kind 4 (`native/crates/game/src/runtime.rs`, `input`).
const KEY_BACKSPACE: i32 = 8;
const KEY_TAB: i32 = 9;
const KEY_ENTER: i32 = 13;
const KEY_LEFT: i32 = 37;
const KEY_UP: i32 = 38;
const KEY_RIGHT: i32 = 39;
const KEY_DOWN: i32 = 40;
const KEY_DELETE: i32 = 127;

/// Input kinds.
const IN_DOWN: i32 = 2;
const IN_KEY: i32 = 4;
const IN_WHEEL: i32 = 6;
const IN_LANGUAGE: i32 = 7;
const IN_TEXT: i32 = 8;

/// What the module is given by its host.
pub trait Host {
    /// Hands a frame's shapes over.
    fn draw(&mut self, shapes: &[u8]);
    /// Fills `into` with what was saved and answers its length: 0 for
    /// nothing saved, below 0 for more than fits.
    fn load(&mut self, into: &mut [u8]) -> i32;
    /// Keeps `bytes` (none forgets): 1 kept, 0 refused.
    fn save(&mut self, bytes: &[u8]) -> i32;
}

const BG: u32 = colour(0x1e, 0x1f, 0x22);
const BAR: u32 = colour(0x2b, 0x2d, 0x31);
const INK: u32 = colour(0xe6, 0xe6, 0xe6);
const MUTED: u32 = colour(0x8e, 0x92, 0x99);
const WARN: u32 = colour(0xe0, 0xa0, 0x40);
const CARET: u32 = colour(0xff, 0xff, 0xff);
const TRACK: u32 = colour(0x2b, 0x2d, 0x31);
const THUMB: u32 = colour(0x5a, 0x5e, 0x66);

/// The words, English and German.
struct Words {
    title: &'static str,
    saved: &'static str,
    not_saved: &'static str,
    full: &'static str,
    hint: &'static str,
}

const EN: Words = Words {
    title: "Notepad",
    saved: "Saved",
    not_saved: "Not saved",
    full: "The page is full",
    hint: "Type to write.",
};

const DE: Words = Words {
    title: "Notizblock",
    saved: "Gespeichert",
    not_saved: "Nicht gespeichert",
    full: "Die Seite ist voll",
    hint: "Tippe, um zu schreiben.",
};

pub struct App {
    page: Page,
    /// The first row shown.
    scroll: usize,
    /// The column Up and Down keep.
    goal: usize,
    german: bool,
    /// An insert was refused for want of room, and nothing was changed
    /// since.
    refused: bool,
    /// The page is not what was last kept.
    changed: bool,
    /// Something was kept on this machine, or loaded from it.
    kept: bool,
    /// The text changed since the last frame: it sets the clocks.
    edited: bool,
    /// Anything moved since the last frame: the caret starts to blink over.
    moved: bool,
    first_unsaved: Option<i64>,
    last_edit: i64,
    /// Failed saves in a row, and when the next try may be.
    fails: u32,
    next_try: i64,
    /// Where the caret's blinking started.
    epoch: i64,
    /// What a frame shows changes when this does, or the blink does.
    version: u32,
    drawn: Option<(u32, bool)>,
    shapes: Shapes,
    scratch: [u8; BLOB],
}

impl App {
    pub const fn new() -> App {
        App {
            page: Page::new(),
            scroll: 0,
            goal: 0,
            german: false,
            refused: false,
            changed: false,
            kept: false,
            edited: false,
            moved: true,
            first_unsaved: None,
            last_edit: 0,
            fails: 0,
            next_try: 0,
            epoch: 0,
            version: 1,
            drawn: None,
            shapes: Shapes::new(),
            scratch: [0; BLOB],
        }
    }

    pub fn page(&self) -> &Page {
        &self.page
    }

    /// Whether the page is not yet kept.
    pub fn unsaved(&self) -> bool {
        self.changed
    }

    /// Starts: takes what was kept, if the host has it.
    pub fn start(&mut self, host: &mut dyn Host) {
        let n = host.load(&mut self.scratch);
        // What the host answers is a length, and held to what was given.
        let n = usize::try_from(n).unwrap_or(0).min(self.scratch.len());
        // Only so much is read: what this notepad kept is at most `LIMIT`
        // bytes, so a longer blob is someone else's, and is cut. (The host
        // gives one call 20 million units of fuel and a byte read costs
        // 250 to 600 of them: 64 kB of bad bytes would stop the app.)
        let n = n.min(LOAD_READ);
        if n > 0 {
            let cleaned = self.page.load(&self.scratch[..n]);
            self.kept = true;
            // A page that was cut or cleaned is kept again as it is now.
            self.changed = cleaned;
            if cleaned {
                self.edited = true;
            }
        }
        self.scroll = 0;
        self.goal = self.page.caret_row().2;
        self.ensure_visible();
        self.version = self.version.wrapping_add(1);
    }

    fn words(&self) -> &'static Words {
        if self.german { &DE } else { &EN }
    }

    /// The text was changed.
    fn edit(&mut self) {
        self.changed = true;
        self.edited = true;
        self.refused = false;
        self.moved();
    }

    /// The caret moved or the text changed.
    fn moved(&mut self) {
        self.moved = true;
        let (r, _, col) = self.page.caret_row();
        self.goal = col;
        self.show(r);
        self.version = self.version.wrapping_add(1);
    }

    /// Scrolls so that the caret's row is shown.
    fn ensure_visible(&mut self) {
        let (r, _, _) = self.page.caret_row();
        self.show(r);
    }

    /// Scrolls so that row `r` is shown, and no further than the last row
    /// allows.
    fn show(&mut self, r: usize) {
        if r < self.scroll {
            self.scroll = r;
        } else if r >= self.scroll + VISIBLE {
            self.scroll = r + 1 - VISIBLE;
        }
        self.clamp_scroll();
    }

    fn clamp_scroll(&mut self) {
        // (Counting the rows is a walk over the text: not when at the top.)
        if self.scroll > 0 {
            let most = self.page.rows().saturating_sub(VISIBLE);
            self.scroll = self.scroll.min(most);
        }
    }

    pub fn input(&mut self, kind: i32, x: i32, y: i32, key: i32) {
        match kind {
            IN_LANGUAGE => {
                self.german = key == 1;
                self.version = self.version.wrapping_add(1);
            }
            IN_TEXT => {
                // Typed text only; a number that is not a character, or
                // is a control character, is nothing.
                if let Some(c) = u32::try_from(key).ok().and_then(char::from_u32)
                    && c != '\n'
                {
                    self.type_char(c);
                }
            }
            IN_KEY => self.key(key),
            IN_DOWN => self.click(x, y),
            IN_WHEEL => {
                let steps = i64::from(key.clamp(-10, 10));
                // Away from the person (positive) is up: towards the start.
                let to = (self.scroll as i64)
                    .saturating_sub(steps * WHEEL_ROWS)
                    .max(0);
                let before = self.scroll;
                self.scroll = usize::try_from(to).unwrap_or(0);
                self.clamp_scroll();
                if self.scroll != before {
                    self.version = self.version.wrapping_add(1);
                }
            }
            // The pointer moving, a key let go of, kinds a later host
            // may add: nothing.
            _ => {}
        }
    }

    fn type_char(&mut self, c: char) {
        match self.page.insert(c) {
            Ok(()) => self.edit(),
            Err(Refused::Full) => {
                if !self.refused {
                    self.refused = true;
                    self.version = self.version.wrapping_add(1);
                }
            }
            Err(Refused::Char) => {}
        }
    }

    fn key(&mut self, key: i32) {
        match key {
            KEY_BACKSPACE => {
                if self.page.backspace() {
                    self.edit();
                }
            }
            KEY_DELETE => {
                if self.page.delete() {
                    self.edit();
                }
            }
            KEY_ENTER => self.type_char('\n'),
            KEY_TAB => {
                // Two spaces; all or nothing.
                if LIMIT - self.page.len() >= 2 {
                    self.type_char(' ');
                    self.type_char(' ');
                } else {
                    self.type_char(' ');
                }
            }
            KEY_LEFT => {
                if self.page.left() {
                    self.moved();
                }
            }
            KEY_RIGHT => {
                if self.page.right() {
                    self.moved();
                }
            }
            KEY_UP | KEY_DOWN => {
                let goal = self.goal;
                let went = if key == KEY_UP {
                    self.page.up(goal)
                } else {
                    self.page.down(goal)
                };
                if went {
                    // Up and Down keep the column they started with.
                    self.moved = true;
                    self.ensure_visible();
                    self.version = self.version.wrapping_add(1);
                }
            }
            // Letters, digits and Space also arrive here as keys; the
            // text arrives as kind 8, once. Escape and the rest: nothing.
            _ => {}
        }
    }

    fn click(&mut self, x: i32, y: i32) {
        if y < TOP {
            return;
        }
        let row = (y.saturating_sub(TOP) / LINE_H) as usize;
        let col = (x.saturating_sub(LEFT).saturating_add(ADVANCE / 2)).max(0) / ADVANCE;
        self.page
            .put_caret(self.scroll.saturating_add(row), col as usize);
        self.moved();
    }

    /// Time passes: saves when it is time, and draws when what is shown
    /// has changed. Always asks to be called again, for the caret.
    pub fn frame(&mut self, now: i64, host: &mut dyn Host) -> i32 {
        if self.moved {
            self.moved = false;
            self.epoch = now;
        }
        if self.edited {
            self.edited = false;
            self.last_edit = now;
        }
        if self.changed {
            self.first_unsaved.get_or_insert(now);
        } else {
            self.first_unsaved = None;
        }
        if self.changed
            && now >= self.next_try
            && (now - self.last_edit >= QUIET_MS
                || self
                    .first_unsaved
                    .is_some_and(|t| now - t >= LONGEST_UNSAVED_MS))
        {
            self.save(now, host);
        }
        let on = (now - self.epoch).max(0) / BLINK_MS % 2 == 0;
        if self.drawn != Some((self.version, on)) {
            self.drawn = Some((self.version, on));
            self.paint(on);
            host.draw(self.shapes.bytes());
        }
        crate::FRAME_AGAIN
    }

    fn save(&mut self, now: i64, host: &mut dyn Host) {
        if host.save(self.page.bytes()) == 1 {
            self.changed = false;
            self.kept = true;
            self.fails = 0;
            self.first_unsaved = None;
        } else {
            self.fails = self.fails.saturating_add(1);
            let wait = RETRY_MS << self.fails.min(5).saturating_sub(1);
            self.next_try = now + wait.min(RETRY_LONGEST_MS);
        }
        self.version = self.version.wrapping_add(1);
    }

    fn paint(&mut self, caret_on: bool) {
        let words = self.words();
        let s = &mut self.shapes;
        s.clear();
        s.fill(BG);
        s.rect(0, 0, VIEW_W, 36, BAR, 0);
        s.text(LEFT, 8, 18, INK, words.title.as_bytes());
        let (state, colour) = if self.changed {
            (words.not_saved, if self.fails > 0 { WARN } else { MUTED })
        } else if self.kept {
            (words.saved, MUTED)
        } else {
            ("", MUTED)
        };
        s.text(230, 10, 16, colour, state.as_bytes());
        if self.page.is_full() || self.refused {
            s.text(540, 10, 16, WARN, words.full.as_bytes());
        }
        let mut count = [0u8; 32];
        let n = count_text(&mut count, self.page.len());
        s.text(780, 10, 16, MUTED, &count[..n]);

        if self.page.is_empty() {
            s.text(LEFT, TOP, SIZE, MUTED, words.hint.as_bytes());
        }
        let bytes = self.page.bytes();
        let (mut r, mut row) = self.page.row(self.scroll);
        let (caret_r, _, caret_col) = self.page.caret_row();
        for i in 0..VISIBLE {
            let y = TOP + i as i32 * LINE_H;
            if row.end > row.start {
                s.text(LEFT, y, SIZE, INK, &bytes[row.start..row.end]);
            }
            if caret_on && r == caret_r {
                let x = LEFT + (caret_col as i32).min(COLS as i32 + 1) * ADVANCE;
                s.rect(x, y + 1, 2, LINE_H - 3, CARET, 0);
            }
            let Some(next) = row.next else { break };
            row = self.page.row_at(next);
            r += 1;
        }
        let rows = self.page.rows();
        if rows > VISIBLE {
            let track = i64::from(VIEW_H - TOP - 16);
            let thumb = (track * VISIBLE as i64 / rows as i64).max(24);
            let travel = track - thumb;
            let at = travel * self.scroll as i64 / (rows - VISIBLE) as i64;
            s.rect(VIEW_W - 14, TOP, 6, track as i32, TRACK, 3);
            s.rect(VIEW_W - 14, TOP + at as i32, 6, thumb as i32, THUMB, 3);
        }
    }
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

/// "123 / 16000", as bytes, and how many.
fn count_text(out: &mut [u8; 32], used: usize) -> usize {
    let mut n = 0;
    n += number(&mut out[n..], used);
    for b in b" / " {
        out[n] = *b;
        n += 1;
    }
    n + number(&mut out[n..], LIMIT)
}

fn number(out: &mut [u8], mut v: usize) -> usize {
    let mut digits = [0u8; 20];
    let mut k = 0;
    loop {
        digits[k] = b'0' + (v % 10) as u8;
        k += 1;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    for i in 0..k {
        out[i] = digits[k - 1 - i];
    }
    k
}
