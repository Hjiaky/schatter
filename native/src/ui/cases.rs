//! Cases, the collection and skins, as the web client has them
//! (`Collection.svelte`, `CaseOpening.svelte`, `ItemGrid.svelte`,
//! `GiftCases.svelte`, `SkinBand.svelte`, `UserCard.svelte`): the dialog
//! where a case is opened and the items are, the picture behind a card,
//! what the owner gives, and news of cases that came.
//!
//! What a server says of cases is held to what it can be twice over: the
//! core passes on only what adds up (`Shelf` in `core/src/session.rs`), and
//! [`crate::cases::Held`] takes it whole or not at all. Opening is the
//! server's: the button asks, and only its answer, the item, starts the
//! picture. The tiles around it are thrown here and mean nothing.
//!
//! Pictures are made on a thread of their own from three bounded numbers
//! ([`crate::skin::Painter`]: a bounded queue, a bounded number kept), so
//! nothing a server sends makes more of them, or larger ones. Only the rows
//! of the shelf in view are built. The sound of an opening is made on one
//! short thread at a time ([`CasesUi::sound`]).

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use rune::{
    Anim, Cursor, Cx, El, GrowthSpec, Pixels, Shadow, Spring, SurfaceFit, TextStyle, Tx, col, el,
    row, text,
};
use schatter_core::State;
use schatter_core::wire::{Action, AuditEntry, CaseState, Frame, Request, Role};

use super::fuse::Fuse;
use super::i18n::{self, t, tn, tp};
use super::icons::icon;
use super::parts::{self, Kind, Named, Reach};
use super::theme::*;
use super::{Acting, Client, Dialog, cut};
use crate::cases::{By, Held, clock, not_fused, refusal};
use crate::fetch::Wanted as Picture;
use crate::net::{Cmd, Key};
use crate::skin::{self, Look, ODDS, TIER_COLOUR, TIERS, Wanted};
use crate::unbox::{self, HOLD, JOLT, Plan, ROLL};

/// How long the server is waited for before it is said that it has not
/// answered.
pub(super) const PATIENCE: Duration = Duration::from_secs(10);

/// How large a picture out of a case is drawn, in points, and whether it is
/// one among many, which stand still (`still` in the web client). It is
/// made for the window's density ([`Shown::pixels`]), as a browser draws
/// one: made larger and shown smaller, its hard edges went soft.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Shown {
    pub(super) w: f32,
    pub(super) h: f32,
    still: bool,
}

impl Shown {
    /// The pixels it is made of: those of the window it covers, at most
    /// twice its points.
    fn pixels(self, density: f32) -> (u32, u32) {
        let d = density.clamp(1.0, 2.0);
        ((self.w * d).round() as u32, (self.h * d).round() as u32)
    }
}

const fn shown(w: f32, h: f32, still: bool) -> Shown {
    Shown { w, h, still }
}

/// A tile of the shelf, a tile of the strip, and the band of a card. Few
/// sizes, so that one picture serves several places.
pub(super) const TILE: Shown = shown(141.0, TILE_BAND, true);
const STRIP: Shown = shown(150.0, 52.0, true);
/// A tile of the strip as it flies past: a quarter of that each way, which
/// resvg makes some sixteen times faster, and which nobody sees sharper at
/// that speed.
const FLYING: Shown = shown(STRIP.w / 4.0, STRIP.h / 4.0, true);
const LARGE: Shown = shown(300.0, 96.0, false);
/// The item picked, in its column.
const PICKED: Shown = shown(SIDE - 2.0 * S3, 88.0, false);

/// How large the collection is where the window has room (`.panel.vast` in
/// `Modal.svelte`).
pub(super) const DIALOG: (f32, f32) = (1240.0, 960.0);

/// The shelf: the fewest tiles in a row, how wide one is at least, the
/// height of a picture on one, and what stands under it (its tier's colour,
/// two lines) (`ItemGrid.svelte`).
const FEWEST: usize = 4;
const LEAST: f32 = 132.0;
const TILE_BAND: f32 = 45.0;
const UNDER: f32 = 44.0;

/// The strip (`CaseOpening.svelte`): tiles before where it starts, so that
/// it starts full; a tile and the gap after it.
const LEAD: usize = 4;
const PITCH: f32 = 158.0;

/// Under this height a window has no room for the crucible and, under it, a
/// shelf that scrolls.
const LOW_WINDOW: f32 = 680.0;

/// The right-hand column of the collection.
const SIDE: f32 = 300.0;

/// How many tiles the shelf has in a row, in a window this wide.
fn columns(window: f32) -> usize {
    let dialog = (window - 2.0 * S4).min(DIALOG.0);
    let shelf = dialog - 2.0 * S5 - SIDE - S5;
    // (A width that is no number counts as none.)
    (((shelf + S2) / (LEAST + S2)) as usize).max(FEWEST)
}

/// The crate, shut and open.
const CLOSED: [&str; 5] = [
    "  ___________ ",
    " /__________/|",
    " |          ||",
    " |    ??    ||",
    " |__________|/",
];
const OPEN: [&str; 5] = [
    " \\__________\\ ",
    "  ___________ ",
    " /  .    .  /|",
    " |    ..    ||",
    " |__________|/",
];

/// Sparks at the reveal, by tier: none for the commonest, a shower for the
/// rarest.
const SPARKS: [usize; 5] = [0, 6, 12, 22, 36];

/// What the window keeps of cases.
#[derive(Default)]
pub struct CasesUi {
    /// What we have of cases, by server.
    held: HashMap<Key, Held>,
    /// The pictures, asked for while drawing.
    painter: RefCell<skin::Painter>,
    /// The shelf as last drawn, for the rows built as they come into view.
    shelf: RefCell<Rc<Vec<Shelved>>>,
    /// Its tiles in a row, as the window has room.
    columns: std::cell::Cell<usize>,
    /// Goes up with every opening and whenever its dialog goes: the sound
    /// of an opening that is not the last is not played.
    turn: Arc<AtomicU64>,
    /// A thread makes the sound of an opening: one at a time.
    sounding: Arc<AtomicBool>,
    /// The form for giving cases.
    gift: Gift,
    /// What lies over a picture and moves: gloss, foil, stars.
    pub(super) sheen: super::sheen::Sheen,
    /// How many of them moved, as last said.
    sheen_said: Cell<usize>,
}

impl CasesUi {
    /// The next sound of the collection: whatever sounded before it is not
    /// wanted any more.
    fn next_sound(&self) -> u64 {
        self.turn.fetch_add(1, Ordering::AcqRel) + 1
    }
}

/// The owner's form for giving cases, on one server.
#[derive(Default)]
struct Gift {
    server: Key,
    picked: Option<String>,
    /// How many are typed (none where the field says nothing), and the
    /// field.
    count: u32,
    count_text: rune::TextEdit,
    choosing: bool,
    /// The action sent last, what it gave, and why the server refused it.
    act: Option<String>,
    given: Option<(String, u32)>,
    refused: Option<String>,
}

/// An item on the shelf: what it is, how it looks, and what is said of it.
#[derive(Clone)]
struct Shelved {
    id: String,
    look: Look,
    finish: String,
    pattern: u32,
    heat: String,
}

/// The collection, open for one server.
pub struct Collection {
    pub server: Key,
    /// The tier shown alone, and whether the rarest come first.
    pub(super) only: Option<u32>,
    rare: bool,
    pub(super) chosen: Option<String>,
    pub(super) discarding: bool,
    /// The select whose options are open: `tier` or `order`.
    pub(super) choosing: Option<&'static str>,
    /// Since when the server has been asked to open a case.
    asking: Option<Instant>,
    pub(super) refusal: Option<&'static str>,
    /// The ids held when a case was asked for: until its picture has been
    /// shown, nothing newer is.
    before: Option<HashSet<String>>,
    /// What was in the case opened last, and whether the shelf has been
    /// turned to it.
    won: Option<String>,
    offered: bool,
    pub(super) scene: Option<Scene>,
    /// The strip, thrown when a case was asked for, so that its pictures
    /// are made while the server answers.
    thrown: Option<unbox::Thrown>,
    /// Items being fused ([`super::fuse`]): the crucible stands where the
    /// case does.
    pub(super) fuse: Option<Fuse>,
    /// "Fuse…" was pressed and nothing can be fused: why is said.
    pub(super) explain: bool,
}

impl Collection {
    pub fn new(server: Key) -> Self {
        Self {
            server,
            only: None,
            rare: false,
            chosen: None,
            discarding: false,
            choosing: None,
            asking: None,
            refusal: None,
            before: None,
            won: None,
            offered: false,
            scene: None,
            thrown: None,
            fuse: None,
            explain: false,
        }
    }

    /// Whether a case is on its way or being opened.
    fn busy(&self, now: Instant) -> bool {
        self.asking.is_some() || self.scene.as_ref().is_some_and(|s| !s.revealed(now))
    }
}

/// The owner gives one member cases (`gift-cases` on the web).
pub struct GiftCases {
    pub server: Key,
    pub user: String,
}

/// An opening, from the answer on.
pub(super) struct Scene {
    start: Instant,
    /// Without motion, what was in it is shown at once.
    motion: bool,
    plan: Plan,
    lead: Vec<Look>,
    won: Look,
    sparks: Vec<Spark>,
    /// Said once, for the trace.
    shown: bool,
    /// The tile whose edge passed the mark last, and when: the mark jumps
    /// at each.
    mark: Cell<(i64, Instant)>,
    /// Tiles seen at the mark, and of them those that had their picture;
    /// the same of the last ten, which pass slowly enough to be looked at.
    /// For the trace.
    passed: Cell<[u32; 4]>,
}

/// A letter that rises from what was in the case, or came out of the
/// crucible, and goes.
pub(super) struct Spark {
    x: f32,
    sign: char,
    rise: f32,
    wait: f32,
}

impl Spark {
    /// When it is gone, in seconds after the reveal.
    pub(super) fn gone(&self) -> f64 {
        f64::from(self.wait + 1400.0) / 1000.0
    }
}

/// The sparks of `tier`: none for the commonest, a shower for the rarest.
pub(super) fn sparks(tier: u32, next: &mut impl FnMut() -> f64) -> Vec<Spark> {
    let rank = tier.min(skin::MAX_TIER) as usize;
    (0..SPARKS[rank])
        .map(|_| Spark {
            x: (next() * 100.0) as f32,
            sign: ['\'', '.', '*', '+'][((next() * 4.0) as usize).min(3)],
            rise: (50.0 + next() * 110.0) as f32,
            wait: (next() * (300.0 + rank as f64 * 250.0)) as f32,
        })
        .collect()
}

/// Where an opening is.
enum Phase {
    /// The latch, this far in (seconds).
    Opening(f64),
    /// The strip, this far along (in tiles).
    Rolling(f64),
    /// What was in it, shown this long ago (seconds).
    Reveal(f64),
}

impl Scene {
    fn phase(&self, now: Instant) -> Phase {
        let t = now.saturating_duration_since(self.start).as_secs_f64();
        if !self.motion || t >= JOLT + ROLL + HOLD {
            return Phase::Reveal((t - JOLT - ROLL - HOLD).max(0.0));
        }
        if t < JOLT {
            return Phase::Opening(t);
        }
        Phase::Rolling(self.plan.travel * unbox::ease((t - JOLT) / ROLL))
    }

    fn revealed(&self, now: Instant) -> bool {
        matches!(self.phase(now), Phase::Reveal(_))
    }

    /// Whether anything still moves: the strip, the prize, the sparks.
    fn moving(&self, now: Instant) -> bool {
        match self.phase(now) {
            Phase::Reveal(t) => {
                let rank = self.won.tier as f64;
                let prize = (420.0 + rank * 60.0) / 1000.0;
                let sparks = self.sparks.iter().map(Spark::gone).fold(0.0, f64::max);
                self.motion && t < prize.max(sparks)
            }
            _ => true,
        }
    }
}

/// Whether the picture of `look` on a band that moves has its foil in it:
/// not where the foil moves over it ([`super::sheen`]).
fn band_foil(look: &Look) -> bool {
    !(look.tier >= 3 && look.facts().0 != "liquid metal")
}

/// The tiles of a strip of `n` whose pictures are asked for with the strip
/// at `here` (in tiles): from the one leaving the view on the left to the
/// last, in the order they come by.
fn strip_wanted(here: f64, n: usize) -> std::ops::Range<usize> {
    let from = if here.is_finite() {
        (here - 3.0).max(0.0) as usize
    } else {
        0
    };
    from.min(n)..n
}

/// The pictures a strip asks for, of the tiles `wanted`, in order: each
/// tile small ([`FLYING`]) in the order they come by, then those that
/// pass slowly at the end (the last ten before what was in the case, and
/// what follows it) at their size ([`STRIP`]), shown once made.
fn strip_asks<'a>(
    tiles: &'a [&'a Look],
    wanted: std::ops::Range<usize>,
) -> impl Iterator<Item = (&'a Look, Shown)> + 'a {
    let slow = (LEAD + unbox::WON).saturating_sub(10);
    let flying = wanted
        .clone()
        .filter_map(move |i| Some((*tiles.get(i)?, FLYING)));
    let large = wanted
        .filter(move |i| *i >= slow)
        .filter_map(move |i| Some((*tiles.get(i)?, STRIP)));
    flying.chain(large)
}

/// How tall the strip's mark is, a share of its own height, `since` seconds
/// after a tile's edge passed it: a quarter taller at once, back within
/// 90 ms (`scaleY(1.25)` to `scaleY(1)`, ease-out).
fn mark_jump(since: f64) -> f32 {
    let u = if since.is_finite() {
        (since / 0.09).clamp(0.0, 1.0)
    } else {
        1.0
    } as f32;
    1.25 - 0.25 * rune::Easing::EASE_OUT.eval(u)
}

/// The crate as it squashes and stretches at `u` of its jolt: its scale,
/// which is its height's (`scale(1.04, 0.94)`, then `scale(0.98, 1.05)`),
/// and what is added between its letters so that its width is its own.
fn squash(u: f64) -> (f32, f32) {
    let at = [0.0, 0.1, 0.22, 0.36, 0.5, 0.72, 0.86, 1.0];
    let wide = keyframes(&at, &[1.0, 1.0, 1.0, 1.0, 1.0, 1.04, 0.98, 1.0], u) as f32;
    let tall = keyframes(&at, &[1.0, 1.0, 1.0, 1.0, 1.0, 0.94, 1.05, 1.0], u) as f32;
    // A letter of the monospace is about six tenths of its size wide.
    let advance = FS_M * 0.6;
    (tall, advance * (wide / tall - 1.0))
}

/// A value along keyframes at `offsets`, `u` from 0 to 1.
pub(super) fn keyframes(offsets: &[f64], values: &[f64], u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    for i in 1..offsets.len().min(values.len()) {
        if u <= offsets[i] {
            let span = (offsets[i] - offsets[i - 1]).max(1e-9);
            let k = (u - offsets[i - 1]) / span;
            return values[i - 1] + (values[i] - values[i - 1]) * k;
        }
    }
    values.last().copied().unwrap_or(0.0)
}

/// A tier's colour.
pub(super) fn colour(tier: u32) -> rune::Color {
    rgb(TIER_COLOUR[tier.min(skin::MAX_TIER) as usize])
}

pub(super) fn tier_name(tier: u32) -> String {
    t(&format!(
        "cases.tier.{}",
        TIERS[tier.min(skin::MAX_TIER) as usize]
    ))
}

/// A finish in the language in use; one it has no word for goes by its id.
pub(super) fn finish_name(finish: &str) -> String {
    let key = format!("cases.finish.{finish}");
    let said = t(&key);
    if said == key { finish.to_owned() } else { said }
}

/// A heat as the language in use writes it: three places after the point.
pub(super) fn heat_of(look: &Look) -> String {
    i18n::localized(&look.heat_text())
}

fn shelved(id: &str, look: Look) -> Shelved {
    let (finish, pattern) = look.facts();
    Shelved {
        id: id.to_owned(),
        finish: finish_name(finish),
        pattern,
        heat: heat_of(&look),
        look,
    }
}

/// What `item` looks like; were it not an item, it is shown as the
/// commonest.
pub(super) fn look_of(item: &schatter_core::wire::Item) -> Look {
    Look::of_item(item.tier, item.seed, item.heat).unwrap_or(Look {
        tier: 0,
        seed: item.id.clone(),
        heat: 500,
    })
}

/// How an audit entry about cases or tables reads (`Moderation.svelte`);
/// `None` for one about something else.
pub fn audit(e: &AuditEntry, state: &State) -> Option<String> {
    let action = serde_json::from_str::<serde_json::Value>(&e.act).ok()?;
    let kind = action.get("k")?.as_str()?;
    let on = action.get("on").and_then(serde_json::Value::as_bool);
    let group = action.get("group").and_then(serde_json::Value::as_str);
    Some(match kind {
        "tables" if on == Some(true) => t("dialogs.audit.tablesOn"),
        "tables" => t("dialogs.audit.tablesOff"),
        "cases" => match (on, group) {
            (Some(true), None) => t("dialogs.audit.casesOn"),
            (Some(false), None) => t("dialogs.audit.casesOff"),
            (Some(_), Some(_)) | (None, None) => t("dialogs.audit.casesChange"),
            (None, Some("")) => t("dialogs.audit.casesGroupNone"),
            (None, Some(id)) => match state.groups.iter().find(|g| g.id == id) {
                Some(g) => tp("dialogs.audit.casesGroup", &[("group", &cut(&g.name, 32))]),
                None => t("dialogs.audit.casesGroupGone"),
            },
        },
        "case_gift" => {
            let user = action.get("user").and_then(serde_json::Value::as_str)?;
            let n = action
                .get("n")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0)
                .min(u64::from(u32::MAX));
            tp(
                "dialogs.audit.caseGift",
                &[
                    ("name", &cut(&state.name_of(user), 32)),
                    ("n", &n.to_string()),
                ],
            )
        }
        _ => return None,
    })
}

/// A sound that is made on the thread for it ([`sound`]): handed what
/// plays a part of it, after what plays already, and what says whether it
/// is still wanted.
type Making = Box<dyn FnOnce(&dyn Fn(Vec<f32>), &dyn Fn() -> bool) + Send>;

/// The sound of an opening: the latch and the strip at once, what was in it
/// when it shows. Made after the picture started, so what was missed is
/// left out.
fn opening_sound(start: Instant, plan: Plan, won: Look, motion: bool, volume: f64) -> Making {
    Box::new(move |play, wanted| {
        let mut reveal_at = Duration::ZERO;
        if motion {
            let mut roll = unbox::roll_sound(&plan, volume);
            let late = (start.elapsed().as_secs_f64() * 48_000.0) as usize;
            roll.drain(..late.min(roll.len()));
            play(roll);
            reveal_at = Duration::from_secs_f64(JOLT + ROLL + HOLD);
        }
        let reveal = unbox::reveal_sound(&won, volume);
        // Handed over a little early: it is played after what is left of
        // the strip, and no more than ten seconds are held.
        let due = start + reveal_at.saturating_sub(Duration::from_millis(250));
        while Instant::now() < due {
            if !wanted() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        play(reveal);
    })
}

/// Makes a sound of the collection on a thread of its own, one at a time.
/// Another one after it, or the dialog going, silences it.
fn sound(
    net: tokio::sync::mpsc::UnboundedSender<Cmd>,
    turn: Arc<AtomicU64>,
    sounding: Arc<AtomicBool>,
    mine: u64,
    making: Making,
) {
    if sounding.swap(true, Ordering::AcqRel) {
        return;
    }
    struct Done(Arc<AtomicBool>);
    impl Drop for Done {
        fn drop(&mut self) {
            self.0.store(false, Ordering::Release);
        }
    }
    let done = Done(sounding.clone());
    let started = std::thread::Builder::new()
        .name("unbox".into())
        .spawn(move || {
            let _done = done;
            let wanted = || turn.load(Ordering::Acquire) == mine;
            let play = |part: Vec<f32>| {
                if wanted() {
                    let _ = net.send(Cmd::Unbox(Some(part)));
                }
            };
            making(&play, &wanted);
        });
    if let Err(e) = started {
        log::warn!("no sound for the case: {e}");
        sounding.store(false, Ordering::Release);
    }
}

impl Client {
    // -------------------------------------------------------- the state

    pub(super) fn held_mut(&mut self, key: &str) -> &mut Held {
        self.cases.held.entry(key.to_owned()).or_default()
    }

    /// Makes a sound of the collection on the thread for it.
    pub(super) fn collection_sound(
        &self,
        making: impl FnOnce(&dyn Fn(Vec<f32>), &dyn Fn() -> bool) + Send + 'static,
    ) {
        let (turn, sounding) = (self.cases.turn.clone(), self.cases.sounding.clone());
        let mine = self.cases.next_sound();
        sound(self.net.clone(), turn, sounding, mine, Box::new(making));
    }

    pub(super) fn held(&self, key: &str) -> Option<&Held> {
        self.cases.held.get(key)
    }

    fn trace_cases(&self, key: &str) {
        if let Some(h) = self.held(key) {
            self.trace(|| {
                format!(
                    "cases n={} today={} items={} worn={}",
                    h.n,
                    h.today,
                    h.items.len(),
                    h.worn.as_deref().unwrap_or("-")
                )
            });
        }
    }

    /// What `ready` says of our cases.
    pub(super) fn cases_ready(&mut self, key: &str, cases: Option<&CaseState>) {
        self.held_mut(key).ready(cases);
        if let Some(Dialog::Collection(d)) = &mut self.dialog
            && d.server == key
        {
            d.asking = None;
        }
        // A new connection answers nothing asked on the old one.
        self.fuse_refused(key, "cases.fuse.refused.silent");
        self.trace_cases(key);
    }

    /// A frame about cases: whether it was taken here, and nothing else is
    /// to be done with it.
    pub(super) fn cases_frame(&mut self, key: &str, frame: &Frame) -> bool {
        match frame {
            Frame::Ready(ready) => {
                self.cases_ready(key, ready.cases.as_ref());
                false
            }
            Frame::Cases {
                cases,
                add,
                drop,
                gained,
                by,
            } => {
                let open = matches!(&self.dialog, Some(Dialog::Collection(d)) if d.server == key);
                let held = self.held_mut(key);
                if !held.change(cases, add.as_ref(), drop.as_deref(), *gained, by.as_deref()) {
                    self.trace(|| "cases refused".into());
                    return true;
                }
                // Whoever looks at the collection sees the news.
                if open {
                    held.saw();
                }
                if let Some(g) = held.news()
                    && !open
                {
                    let by = if g.by == By::Gift { "gift" } else { "time" };
                    self.trace(|| format!("case news {} {by}", g.n));
                }
                self.trace_cases(key);
                true
            }
            Frame::CaseOpened { item } => {
                if !self.held_mut(key).answered(item) {
                    return true;
                }
                self.trace(|| format!("case opened {} {:x} {}", item.tier, item.seed, item.heat));
                let motion = !self.system_calm.get();
                let volume = if self.prefs.sounds {
                    f64::from(self.prefs.cue_volume.clamp(0.0, 1.0))
                } else {
                    0.0
                };
                let Some(Dialog::Collection(d)) = &mut self.dialog else {
                    return true;
                };
                if d.server != key || d.asking.is_none() {
                    return true;
                }
                d.asking = None;
                d.won = Some(item.id.clone());
                d.offered = false;
                let won = look_of(item);
                let mut next = unbox::chance();
                let thrown = d
                    .thrown
                    .take()
                    .unwrap_or_else(|| unbox::throw(LEAD, &mut next));
                let plan = thrown.plan(won.clone());
                let lead = thrown.lead;
                let sparks = sparks(won.tier, &mut next);
                let start = Instant::now();
                let mine = self.cases.next_sound();
                if volume > 0.0 {
                    sound(
                        self.net.clone(),
                        self.cases.turn.clone(),
                        self.cases.sounding.clone(),
                        mine,
                        opening_sound(start, plan.clone(), won.clone(), motion, volume),
                    );
                }
                d.scene = Some(Scene {
                    start,
                    motion,
                    plan,
                    lead,
                    won,
                    sparks,
                    shown: false,
                    mark: Cell::new((0, start - Duration::from_secs(1))),
                    passed: Cell::new([0; 4]),
                });
                true
            }
            Frame::CaseCrafted { item } => {
                if self.held_mut(key).fused(item) {
                    self.fuse_answered(key, item);
                }
                true
            }
            Frame::Error {
                code,
                message,
                reference: Some(r),
                ..
            } => {
                if r == "case_craft" {
                    self.held_mut(key).fusing = false;
                    self.trace(|| format!("fuse refused {}", cut(code, 32)));
                    self.fuse_refused(key, not_fused(code));
                    return true;
                }
                if r == "case_open" {
                    self.held_mut(key).refused_with(code);
                    self.trace(|| format!("case refused {}", cut(code, 32)));
                    if let Some(Dialog::Collection(d)) = &mut self.dialog
                        && d.server == key
                        && d.asking.take().is_some()
                    {
                        d.refusal = Some(refusal(code));
                        d.before = None;
                    }
                    return true;
                }
                if self.cases.gift.server == key
                    && self.cases.gift.act.as_deref() == Some(r.as_str())
                {
                    let why = if message.is_empty() { code } else { message };
                    self.cases.gift.refused = Some(cut(why, 200));
                    self.cases.gift.given = None;
                    self.cases.gift.act = None;
                    if let Some(s) = self.server_mut(key) {
                        s.acting.remove(r);
                    }
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    /// Whether the server counts our time towards a case now, as it decides
    /// (`casesCounting`, `server/src/cases.rs`).
    fn counting(&self, key: &str) -> bool {
        let Some(s) = self.server(key) else {
            return false;
        };
        let Some(state) = &s.state else { return false };
        let daily = state.server.limits.cases_daily;
        state.me.role >= Role::Regular
            && s.has("cases")
            && !self
                .held(key)
                .is_some_and(|h| daily > 0 && h.today >= daily)
            && state
                .voice
                .get(&state.me.id)
                .is_some_and(|v| v.channel.is_some())
    }

    /// Time towards the next case that makes one, as the server says.
    fn step_ms(&self, key: &str) -> Option<u32> {
        let minutes = self.server(key)?.state.as_ref()?.server.limits.case_minutes;
        (minutes > 0).then(|| minutes.saturating_mul(60_000))
    }

    /// Once a second: the timer to the next case runs where it counts.
    /// Says whether what is shown changed.
    pub(super) fn cases_second(&mut self) -> bool {
        let servers: Vec<Key> = self.servers.iter().map(|s| s.key.clone()).collect();
        self.cases.held.retain(|k, _| servers.contains(k));
        let mut ticked = false;
        for key in servers {
            if let Some(step) = self.step_ms(&key)
                && self.counting(&key)
                && let Some(h) = self.cases.held.get_mut(&key)
            {
                h.tick(step);
                ticked |= matches!(&self.dialog, Some(Dialog::Collection(d)) if d.server == key);
            }
        }
        ticked
    }

    /// While an opening moves and the window is in front: woken for every
    /// frame. And the server that
    /// does not answer, the shelf that turns to what came out.
    pub(super) fn cases_poll(&mut self, tx: &mut Tx) -> bool {
        let now = Instant::now();
        // Behind other windows nothing is drawn for it: the opening goes on
        // by the clock, and is where it is when the window comes back.
        let seen = self.window_active;
        let Some(Dialog::Collection(d)) = &mut self.dialog else {
            return false;
        };
        let key = d.server.clone();
        let mut changed = self.fuse_poll(tx, seen);
        let Some(Dialog::Collection(d)) = &mut self.dialog else {
            return changed;
        };
        if d.asking
            .is_some_and(|at| now.duration_since(at) >= PATIENCE)
        {
            d.asking = None;
            d.refusal = Some("cases.refused.silent");
            d.before = None;
            changed = true;
            if let Some(h) = self.cases.held.get_mut(&key) {
                h.given_up();
            }
            self.trace(|| "case unanswered".into());
        }
        let Some(Dialog::Collection(d)) = &mut self.dialog else {
            return changed;
        };
        let mut said = None;
        if let Some(scene) = &mut d.scene {
            if scene.moving(now) && seen {
                tx.wake_after(Duration::from_millis(16));
                changed = true;
            }
            if scene.revealed(now) {
                d.before = None;
                if !scene.shown {
                    scene.shown = true;
                    changed = true;
                    said = Some((scene.won.tier, scene.passed.get()));
                }
            }
        }
        // What was in it is the chosen one on the shelf, once it is shown
        // and the shelf has it.
        if d.before.is_none()
            && !d.offered
            && let Some(won) = d.won.clone()
            && d.scene.as_ref().is_some_and(|s| s.revealed(now))
            && self
                .cases
                .held
                .get(&key)
                .is_some_and(|h| h.item(&won).is_some())
            && let Some(Dialog::Collection(d)) = &mut self.dialog
        {
            d.offered = true;
            d.only = None;
            d.chosen = Some(won);
            d.discarding = false;
            changed = true;
        }
        if let Some((tier, [seen, pictured, late_seen, late_pictured])) = said {
            self.trace(|| {
                format!(
                    "case strip {pictured}/{seen} pictured, {late_pictured}/{late_seen} of the last"
                )
            });
            self.trace(|| format!("case shown {tier}"));
        }
        changed
    }

    /// What lies over the pictures out of cases in view and moves: set
    /// from the window's turn, without building anything again. Says how
    /// many move, for the trace, when that changes.
    pub(super) fn sheen_turn(&self, tx: &mut Tx, clock: f64) {
        let still = !self.window_active || self.system_calm.get();
        self.cases.sheen.turn(tx, clock, still);
        let moving = if still { 0 } else { self.cases.sheen.moving() };
        if self.cases.sheen_said.replace(moving) != moving {
            self.trace(|| format!("sheen {moving}"));
        }
    }

    /// The dialog goes, or another takes its place: nothing of an opening
    /// goes on sounding.
    pub(super) fn cases_closing(&mut self) {
        if let Some(Dialog::Collection(d)) = &self.dialog
            && (d.scene.is_some() || d.fuse.is_some())
        {
            self.cases.turn.fetch_add(1, Ordering::AcqRel);
            self.send(Cmd::Unbox(None));
        }
    }

    // -------------------------------------------------------- doing

    /// Opens what we have of cases on `key`.
    pub(super) fn open_collection(&mut self, key: Key, tx: &mut Tx) {
        self.menu = None;
        self.held_mut(&key).saw();
        if self.active.as_deref() != Some(key.as_str()) {
            self.go_to(key.clone(), tx);
        }
        self.open(Dialog::Collection(Collection::new(key)), tx);
    }

    /// Why no case can be opened on `key` now, if none can.
    fn blocked(&self, key: &str) -> Option<&'static str> {
        let s = self.server(key)?;
        let held = self.held(key);
        let room = s.state.as_ref().map_or(0, |st| st.server.limits.items);
        if !s.has("cases") {
            Some("cases.refused.off")
        } else if held.is_none_or(|h| h.n == 0) {
            Some("cases.refused.none")
        } else if room > 0 && held.is_some_and(|h| h.items.len() >= room) {
            Some("cases.refused.full")
        } else {
            None
        }
    }

    /// Asks the server to open a case.
    fn open_case(&mut self) {
        let now = Instant::now();
        let Some(Dialog::Collection(d)) = &self.dialog else {
            return;
        };
        let key = d.server.clone();
        if d.busy(now) {
            return;
        }
        let blocked = self.blocked(&key);
        let online = self
            .server(&key)
            .is_some_and(|s| s.status == crate::net::ConnStatus::Online);
        if blocked.is_some() || !online {
            if let Some(Dialog::Collection(d)) = &mut self.dialog {
                d.refusal = Some(blocked.unwrap_or("cases.refused.silent"));
            }
            return;
        }
        self.cases_closing();
        self.send(Cmd::Request {
            server: key.clone(),
            request: Request::CaseOpen,
        });
        let held = self.held_mut(&key);
        held.asked();
        let ids = held.items.iter().map(|i| i.id.clone()).collect();
        self.trace(|| "case asked".into());
        // The strip means nothing: it is thrown now, and its pictures are
        // asked for while the server answers (what does not fit the
        // painter's queue is asked for at a later drawing).
        let thrown = unbox::throw(LEAD, &mut unbox::chance());
        let strip: Vec<&Look> = thrown.lead.iter().chain(&thrown.tiles).collect();
        for (look, size) in strip_asks(&strip, 0..strip.len()) {
            if self.skin_pixels(look, size, true).is_none() {
                break;
            }
        }
        if let Some(Dialog::Collection(d)) = &mut self.dialog {
            d.refusal = None;
            d.scene = None;
            d.won = None;
            d.offered = false;
            d.before = Some(ids);
            d.asking = Some(now);
            d.thrown = Some(thrown);
        }
    }

    /// Wears the item `id`, or none.
    pub(super) fn wear(&self, key: &str, id: Option<String>) {
        if !self.server(key).is_some_and(|s| s.has("cases_switch")) {
            return;
        }
        if let Some(id) = &id
            && !self.held(key).is_some_and(|h| h.item(id).is_some())
        {
            return;
        }
        self.trace(|| format!("case wear {}", id.as_deref().unwrap_or("-")));
        self.send(Cmd::Request {
            server: key.to_owned(),
            request: Request::CaseWear { id },
        });
    }

    fn discard(&mut self, key: &str, id: String) {
        if !self.server(key).is_some_and(|s| s.has("cases_switch"))
            || !self.held(key).is_some_and(|h| h.item(&id).is_some())
        {
            return;
        }
        self.trace(|| format!("case drop {id}"));
        self.send(Cmd::Request {
            server: key.to_owned(),
            request: Request::CaseDrop { id },
        });
        if let Some(Dialog::Collection(d)) = &mut self.dialog {
            d.discarding = false;
        }
    }

    pub(super) fn collection(&self) -> Option<&Collection> {
        match &self.dialog {
            Some(Dialog::Collection(d)) => Some(d),
            _ => None,
        }
    }

    pub(super) fn collection_mut(&mut self) -> Option<&mut Collection> {
        match &mut self.dialog {
            Some(Dialog::Collection(d)) => Some(d),
            _ => None,
        }
    }

    /// Whether we may switch cases and give some away: the owner, on a
    /// server that has cases.
    fn can_switch_cases(&self, key: &str) -> bool {
        self.server(key)
            .is_some_and(|s| s.role() == Role::Owner && s.has("cases_switch"))
    }

    /// Cases one gift gives at most, as the server says; ten where it says
    /// nothing.
    fn gift_most(&self, key: &str) -> u32 {
        let most = self
            .server(key)
            .and_then(|s| s.state.as_ref())
            .map_or(0, |st| st.server.limits.case_gift);
        if most > 0 { most.min(1000) } else { 10 }
    }

    /// The form for `key`, from nothing where it was another server's.
    fn gift_for(&mut self, key: &str) -> &mut Gift {
        if self.cases.gift.server != key {
            self.cases.gift = Gift {
                server: key.to_owned(),
                count: 1,
                count_text: rune::TextEdit::new("1"),
                ..Gift::default()
            };
        }
        &mut self.cases.gift
    }

    fn give(&mut self, key: &str, to: Option<String>) {
        let most = self.gift_most(key);
        let gift = self.gift_for(key);
        // As many as are typed, where that is one to the most.
        let n = gift.count;
        if !(1..=most).contains(&n) {
            return;
        }
        let Some(to) = to.or_else(|| gift.picked.clone()) else {
            return;
        };
        let Some(name) = self
            .server(key)
            .and_then(|s| s.state.as_ref())
            .filter(|st| st.members.contains_key(&to))
            .map(|st| cut(&super::shown_name(st, &to), 32))
        else {
            return;
        };
        if !self.can_switch_cases(key) || !self.server(key).is_some_and(|s| s.has("cases")) {
            return;
        }
        let id = self.act(key, Action::CaseGift { user: to, n }, Acting::Other);
        self.trace(|| format!("gift {name} {n}"));
        let gift = self.gift_for(key);
        gift.given = id.is_some().then_some((name, n));
        gift.refused = None;
        gift.act = id;
    }

    // -------------------------------------------------------- pictures

    /// The picture of `look` for where it is shown (its foil in it with
    /// `foil`), if there is room to make it.
    pub(super) fn skin_pixels(&self, look: &Look, shown: Shown, foil: bool) -> Option<Pixels> {
        let (w, h) = shown.pixels(crate::fetch::density());
        self.cases.painter.borrow_mut().want(Wanted {
            look: look.clone(),
            w,
            h,
            foil,
            small: shown.still,
        })
    }

    /// Asks for every picture of `look` that is shown once it is: the large
    /// one, the one beside the shelf and the one on it. Made while the
    /// pieces still run together, they are there when it is struck.
    pub(super) fn picture_ahead(&self, look: &Look) {
        let foil = band_foil(look);
        for (shown, foil) in [(LARGE, foil), (PICKED, foil), (TILE, true)] {
            self.skin_pixels(look, shown, foil);
        }
    }

    /// A picture out of a case, as `SkinBand` draws it: on the ground of
    /// the rail until it is made; but on small pictures among many, with what its tier lays over it and moves
    /// ([`super::sheen`]): the gloss under the pointer, the foil that
    /// drifts, the stars of the rarest. `key` names it among the bands in
    /// view.
    fn band(&self, key: &str, look: &Look, shown: Shown, drawn: (f32, f32)) -> El {
        let th = &self.th;
        let metal = look.facts().0 == "liquid metal";
        let mut band = el().w(drawn.0).h(drawn.1).fill(th.surface_rail);
        // A foil that moves is drawn over the picture, not in it.
        let still = shown.still;
        let foil = !still && !band_foil(look);
        let Some(p) = self.skin_pixels(look, shown, !foil) else {
            return band;
        };
        band = band.pixels_fit(&p, SurfaceFit::Fill);
        if still {
            return band;
        }
        let stars = if look.tier >= 4 && !metal {
            skin::stars(&look.seed, super::sheen::STARS)
        } else {
            Vec::new()
        };
        let key = format!("{key}:{}x{}", drawn.0, drawn.1);
        let layers = super::sheen::layers(
            &self.cases.sheen,
            &key,
            look,
            (&p, th.surface_rail),
            drawn,
            foil,
            &stars,
            th.on_media,
        );
        if layers.is_empty() {
            return band;
        }
        let (k1, k2) = (key.clone(), key);
        band.clip_soft(0.0)
            .children(layers)
            .on_pointer_move_local(move |s: &mut Client, p, tx| {
                s.cases.sheen.point(&k1, [p.x, p.y], [p.w, p.h]);
                tx.live_only();
                tx.request_poll();
            })
            .on_hover_change(move |s: &mut Client, on, tx| {
                if !on {
                    s.cases.sheen.leave(&k2);
                }
                tx.live_only();
                tx.request_poll();
            })
    }

    /// What stands behind the card of `user` on `key`: the picture they
    /// chose, else what they wear, else the picture of their key.
    pub(super) fn card_picture(&self, key: &str, user: &str, drawn: (f32, f32)) -> El {
        let th = &self.th;
        let member = self
            .server(key)
            .and_then(|s| s.state.as_ref())
            .and_then(|st| {
                st.members
                    .get(user)
                    .or((st.me.id == user).then_some(&st.me))
            });
        let has_card = self.server(key).is_some_and(|s| s.has("card"));
        if has_card
            && let Some(hash) = member.and_then(|m| m.card.clone())
            && let Some(p) = self.picture(Picture::Card {
                server: key.to_owned(),
                hash,
            })
        {
            return el()
                .w(drawn.0)
                .h(drawn.1)
                .fill(th.surface_rail)
                .pixels_fit(&p, SurfaceFit::Fill);
        }
        let worn = member
            .and_then(|m| m.skin)
            .map(|s| (s.tier, s.seed, s.heat));
        self.band(
            &format!("card-{}", cut(user, 64)),
            &Look::card(user, worn),
            LARGE,
            drawn,
        )
    }

    // -------------------------------------------------------- drawing

    /// What a member's card offers of cases: one's own collection, and for
    /// the owner, cases to give.
    pub(super) fn card_cases(&self, key: &str, user: &str) -> Vec<El> {
        let th = &self.th;
        let mut out = Vec::new();
        let Some(s) = self.server(key) else {
            return out;
        };
        let mine = s.state.as_ref().is_some_and(|st| st.me.id == user);
        if mine && s.has("cases_switch") {
            let k = key.to_owned();
            let waiting = if s.has("cases") {
                self.held(key).map_or(0, |h| h.n)
            } else {
                0
            };
            let mut item = parts::menu_item(
                format!("card-collection-{user}"),
                None,
                t("people.collection"),
                false,
                th,
            )
            .on_press_tx(move |c: &mut Client, tx| c.open_collection(k.clone(), tx));
            if waiting > 0 {
                item = item
                    .child(el().grow(1.0))
                    .child(parts::count(waiting, th).label(tn(
                        "cases.waiting",
                        i64::from(waiting),
                        &[],
                    )));
            }
            out.push(item);
        }
        if !mine && self.can_switch_cases(key) && s.has("cases") {
            let (k, u) = (key.to_owned(), user.to_owned());
            out.push(
                parts::menu_item(
                    format!("card-gift-{user}"),
                    None,
                    t("people.giveCases"),
                    false,
                    th,
                )
                .on_press_tx(move |c: &mut Client, tx| {
                    c.menu = None;
                    c.gift_for(&k).given = None;
                    c.cases.gift.refused = None;
                    c.open(
                        Dialog::GiftCases(GiftCases {
                            server: k.clone(),
                            user: u.clone(),
                        }),
                        tx,
                    );
                }),
            );
        }
        out
    }

    /// The button for the collection, beside oneself at the foot of the
    /// column: a count where cases wait to be opened.
    pub(super) fn collection_button(&self) -> Option<El> {
        let th = &self.th;
        let key = self.active.clone()?;
        let s = self.server(&key)?;
        if s.state.is_none() || !s.has("cases_switch") {
            return None;
        }
        let waiting = if s.has("cases") {
            self.held(&key).map_or(0, |h| h.n)
        } else {
            0
        };
        let label = if waiting > 0 {
            tn("sidebar.user.collectionWaiting", i64::from(waiting), &[])
        } else {
            t("sidebar.user.collection")
        };
        // `.icon-btn.shelf`: as tall as a control, its icon 20 pixels, the
        // count on its corner, a quarter of itself out (`translate(25%,
        // -25%)`).
        let mut button = el()
            .key("open-collection")
            .reachable()
            .center()
            .size(H_CONTROL, H_CONTROL)
            .radius(RADIUS_S)
            .hover_fill(th.fill)
            .hover_group()
            .cursor(Cursor::Pointer)
            .child(super::icons::icon_hover("case", 20.0, th.text_3, th.text))
            .named(label)
            .on_press_tx(move |c: &mut Client, tx| c.open_collection(key.clone(), tx));
        if waiting > 0 {
            let out = -H_COUNT / 4.0;
            button = button.child(
                el().pin(None, Some(out), Some(out), None)
                    .child(parts::count(waiting, th)),
            );
        }
        Some(button)
    }

    /// News of cases that came (`Pokes.svelte`): said once, with the way
    /// to them.
    pub(super) fn case_news(&self) -> Vec<El> {
        let th = &self.th;
        let several = self.servers.len() > 1;
        let mut out = Vec::new();
        for s in &self.servers {
            let Some(gain) = self.held(&s.key).and_then(Held::news) else {
                continue;
            };
            if !s.has("cases") {
                continue;
            }
            let n = i64::from(gain.n);
            let words = match (gain.by, several) {
                (By::Gift, true) => tn("cases.news.giftOn", n, &[("server", &s.name())]),
                (By::Time, true) => tn("cases.news.timeOn", n, &[("server", &s.name())]),
                (By::Gift, false) => tn("cases.news.gift", n, &[]),
                (By::Time, false) => tn("cases.news.time", n, &[]),
            };
            let (k1, k2) = (s.key.clone(), s.key.clone());
            out.push(
                parts::float(true, th)
                    .key(format!("case-news-{}", s.key))
                    .child(news_line(
                        words,
                        parts::btn("case-news-show", t("cases.news.show"), Kind::Plain, th)
                            .on_press_tx(move |c: &mut Client, tx| {
                                c.open_collection(k1.clone(), tx)
                            }),
                        parts::btn("case-news-dismiss", t("sidebar.dismiss"), Kind::Quiet, th)
                            .on_press(move |c: &mut Client| c.held_mut(&k2).saw()),
                        th,
                    )),
            );
        }
        out
    }

    /// The owner's part of the server's settings: cases on or off, and
    /// cases to give.
    pub(super) fn cases_settings(&self, key: &str) -> Vec<El> {
        let th = &self.th;
        if !self.can_switch_cases(key) {
            return Vec::new();
        }
        let on = self.server(key).is_some_and(|s| s.has("cases"));
        let k = key.to_owned();
        vec![
            col()
                .gap(S1)
                .child(
                    parts::check("cases-switch", t("dialogs.serverSettings.cases"), on, th)
                        .on_press(move |c: &mut Client| {
                            c.trace(|| format!("cases switch {}", !on));
                            c.act(
                                &k,
                                Action::Cases {
                                    on: Some(!on),
                                    group: None,
                                },
                                Acting::Other,
                            );
                        }),
                )
                .child(parts::hint(t("dialogs.serverSettings.casesNote"), th)),
            parts::field(
                t("dialogs.serverSettings.casesGive"),
                self.gift_form(key, None),
                th,
            ),
        ]
    }

    /// The dialog in which the owner gives one member cases.
    pub(super) fn gift_cases_view(&self, d: &GiftCases, cx: &mut Cx<Client>) -> El {
        let name = self
            .server(&d.server)
            .and_then(|s| s.state.as_ref())
            .map(|st| cut(&super::shown_name(st, &d.user), 32))
            .unwrap_or_default();
        col()
            .gap(S4)
            .child(self.title(tp("dialogs.giftCases.title", &[("name", &name)]), cx))
            .child(self.gift_form(&d.server, Some(&d.user)))
    }

    /// To whom (unless `user` says), how many, and the button
    /// (`GiftCases.svelte`).
    fn gift_form(&self, key: &str, user: Option<&str>) -> El {
        let th = &self.th;
        let most = self.gift_most(key);
        let same = self.cases.gift.server == key;
        let gift = &self.cases.gift;
        // The web's: what is typed, rounded, and whether it is one to the
        // most (`sound`); the button says so.
        let n = if same { gift.count } else { 1 };
        let sound = (1..=most).contains(&n);
        let picked = if same { gift.picked.clone() } else { None };
        let to = user.map(str::to_owned).or(picked.clone());
        let on = self.server(key).is_some_and(|s| s.has("cases"));
        let state = self.server(key).and_then(|s| s.state.as_ref());
        let mut line = row().gap(S2).items_end().flex_wrap();
        let mut list = None;
        if user.is_none() {
            let chosen = picked
                .as_ref()
                .and_then(|p| state.map(|st| cut(&super::shown_name(st, p), 32)))
                .unwrap_or_else(|| t("cases.gift.choose"));
            if same && gift.choosing {
                let mut people: Vec<(String, String)> = state
                    .map(|st| {
                        st.members
                            .keys()
                            .map(|id| (id.clone(), cut(&super::shown_name(st, id), 32)))
                            .collect()
                    })
                    .unwrap_or_default();
                people.sort_by_key(|p| p.1.to_lowercase());
                let k = key.to_owned();
                let options = people
                    .into_iter()
                    .enumerate()
                    .map(|(i, (id, name))| {
                        let k = k.clone();
                        let chosen = picked.as_deref() == Some(id.as_str());
                        parts::select_option(format!("gift-member-{i}"), name, chosen, th).on_press(
                            move |c: &mut Client| {
                                let gift = c.gift_for(&k);
                                gift.picked = Some(id.clone());
                                gift.choosing = false;
                            },
                        )
                    })
                    .collect();
                let k = key.to_owned();
                list = Some(
                    parts::select_list("gift-member", options, th)
                        .modal(true, move |c: &mut Client| c.gift_for(&k).choosing = false),
                );
            }
            let k = key.to_owned();
            // `.who`: the room the count leaves, 160 at least before the
            // count goes to the next line.
            line = line.child(
                parts::field(
                    t("cases.gift.to"),
                    parts::select("gift-member", chosen, th)
                        .on_press(move |c: &mut Client| c.gift_for(&k).choosing = true),
                    th,
                )
                .grow(1.0)
                .min_w(160.0),
            );
        }
        // A number typed, as many digits as the most has; the form is this
        // server's as soon as it has the keys.
        let (focus, typed) = (key.to_owned(), key.to_owned());
        let fresh = rune::TextEdit::new("1");
        let digits = most.to_string().len();
        let count_label = tp("cases.gift.count", &[("most", &most.to_string())]);
        line = line.child(
            parts::field(
                count_label.clone(),
                super::dialogs::number_box(
                    if same { &gift.count_text } else { &fresh },
                    "gift-count",
                    count_label,
                    digits,
                    |c| Some(&mut c.cases.gift.count_text),
                    th,
                )
                .w_full()
                .on_focus_change(move |c: &mut Client, focused, _tx| {
                    if focused {
                        c.gift_for(&focus);
                    }
                })
                .on_input_change(move |c: &mut Client, _tx| {
                    let most = c.gift_most(&typed);
                    let gift = c.gift_for(&typed);
                    parts::digits(&mut gift.count_text, most.to_string().len());
                    gift.count = parts::number_in(&gift.count_text.text, u32::MAX);
                })
                .on_submit({
                    let (k, u) = (key.to_owned(), user.map(str::to_owned));
                    move |c: &mut Client, _tx| c.give(&k, u.clone())
                }),
                th,
            )
            // `.n`: 112 wide, its box as wide.
            .w(112.0),
        );
        let ready = to.is_some() && on && sound;
        let give = parts::btn(
            "gift-give",
            if sound {
                tn("cases.gift.give", i64::from(n), &[])
            } else {
                t("cases.gift.giveNone")
            },
            Kind::Primary,
            th,
        );
        let give = if ready {
            let (k, u) = (key.to_owned(), user.map(str::to_owned));
            give.on_press(move |c: &mut Client| c.give(&k, u.clone()))
        } else {
            give.disabled(true)
                .opacity(0.5)
                .hover_fill(th.accent)
                .cursor(Cursor::Default)
        };
        line = line.child(give);
        let note = if !on {
            parts::hint(t("cases.gift.off"), th)
        } else if let Some(why) = gift.refused.as_ref().filter(|_| same) {
            parts::error_text(why.clone(), th).key("gift-refused")
        } else if let Some((name, n)) = gift.given.as_ref().filter(|_| same) {
            parts::hint(tn("cases.gift.given", i64::from(*n), &[("name", name)]), th)
                .key("gift-given")
        } else {
            parts::hint(t("cases.gift.note"), th)
        };
        col().gap(S2).child(line).child(note).children(list)
    }

    /// The collection (`Collection.svelte`): the case and opening it, the
    /// items, and one's own card as the others see it.
    pub(super) fn collection_view(&self, d: &Collection, cx: &mut Cx<Client>) -> El {
        let th = &self.th;
        let now = Instant::now();
        let key = d.server.clone();
        let Some(s) = self.server(&key) else {
            return col().child(self.title(t("cases.title"), cx));
        };
        let none = Held::default();
        let held = self.held(&key).unwrap_or(&none);
        let limits = s
            .state
            .as_ref()
            .map(|st| st.server.limits)
            .unwrap_or_default();
        let on = s.has("cases");
        let room = limits.items;
        let blocked = self.blocked(&key);
        let busy = d.busy(now);

        // The shelf: until what was in the case has been shown, not it; and
        // what was given to be fused, until what came of it is.
        let fuse = d.fuse.as_ref();
        let picking = fuse.is_some_and(|f| f.picking(now));
        let items: Vec<&schatter_core::wire::Item> = fuse
            .and_then(Fuse::frozen)
            .unwrap_or(&held.items)
            .iter()
            .filter(|i| d.before.as_ref().is_none_or(|b| b.contains(&i.id)))
            .collect();
        let tiers_held: Vec<u32> = (0..=skin::MAX_TIER)
            .filter(|t| items.iter().any(|i| i.tier == *t))
            .collect();
        let only = d.only.filter(|t| tiers_held.contains(t));
        let mut shelf: Vec<Shelved> = items
            .iter()
            .rev()
            .filter(|i| only.is_none_or(|t| i.tier == t))
            .map(|i| shelved(&i.id, look_of(i)))
            .collect();
        if let Some(f) = fuse.filter(|_| picking) {
            // Picking what to give up: one tier, and the oldest first, as
            // the server lists them.
            shelf = items
                .iter()
                .filter(|i| i.tier == f.rank())
                .map(|i| shelved(&i.id, look_of(i)))
                .collect();
        } else if d.rare {
            // A sort keeps the order of equals: within a tier the newest
            // stay first.
            shelf.sort_by(|a, b| {
                b.look
                    .tier
                    .cmp(&a.look.tier)
                    .then(b.look.heat.cmp(&a.look.heat))
            });
        }
        let picked = d
            .chosen
            .as_ref()
            // What came of fusing stands large in the crucible: it is marked
            // on the shelf, and not shown a second time beside it.
            .filter(|c| !picking && fuse.and_then(Fuse::made) != Some(c.as_str()))
            .and_then(|c| shelf.iter().find(|i| i.id == *c))
            .cloned();
        let count = shelf.len();
        *self.cases.shelf.borrow_mut() = Rc::new(shelf);

        // ---- the stage
        let stage = col()
            .key("case-stage")
            .w_full()
            .min_h(200.0)
            .py(S3)
            .center()
            .radius(RADIUS_S)
            .fill(th.surface_rail)
            .clip_rounded(RADIUS_S)
            .motion(Spring::NONE)
            .child(self.scene_view(d, now));
        let mut foot = row()
            .key("case-foot")
            .w_full()
            .center_y()
            .gap(S3)
            .flex_wrap();
        if on {
            let label = if d.asking.is_some() {
                t("cases.asking")
            } else if d.scene.as_ref().is_some_and(|s| s.revealed(now)) {
                t("cases.openAnother")
            } else {
                t("cases.open")
            };
            let open = parts::btn("case-open", label, Kind::Primary, th);
            foot = foot.child(if busy || blocked.is_some() {
                open.disabled(true)
                    .opacity(0.5)
                    .hover_fill(th.accent)
                    .cursor(Cursor::Default)
            } else {
                open.on_press(|c: &mut Client| c.open_case())
            });
        }
        // What was in it is put on the card from beside the stage, where
        // it stands picked once it is shown (`picked_view`): not here too.
        foot = foot.child(el().grow(1.0)).child(
            parts::words(
                if held.n == 0 {
                    t("cases.heldNone")
                } else {
                    tn("cases.held", i64::from(held.n), &[])
                },
                th.text_2,
            )
            .key("cases-held")
            .nowrap(),
        );
        let max = room.to_string();
        let mut stage_part = match fuse {
            Some(f) => self.fuse_stage(&key, f, cx),
            None => col().gap(S3).child(stage).child(foot),
        };
        let on = on && fuse.is_none();
        if fuse.is_some() {
            // What is refused and what a case may hold is said of a case.
        } else if let Some(r) = d.refusal {
            stage_part = stage_part
                .child(parts::error_text(tp(r, &[("max", &max)]), th).key("case-refused"));
        } else if blocked == Some("cases.refused.full") {
            stage_part = stage_part.child(
                parts::hint(tp("cases.refused.full", &[("max", &max)]), th).key("case-full"),
            );
        }
        if on {
            let mut odds = row()
                .key("case-odds")
                .center_y()
                .flex_wrap()
                .gap(S3)
                .child(parts::small(t("cases.odds.title"), th.text_2));
            for (tier, share) in ODDS.iter().enumerate() {
                odds = odds.child(
                    row()
                        .center_y()
                        .gap(S1)
                        .child(parts::swatch(Some(colour(tier as u32)), true, th))
                        .child(parts::small(tier_name(tier as u32), th.text_2))
                        .child(parts::small(share.to_string(), th.text)),
                );
            }
            stage_part = stage_part.child(odds);
        }

        // ---- the shelf
        let title = if room > 0 {
            tp(
                "cases.items.titleOf",
                &[("count", &items.len().to_string()), ("max", &max)],
            )
        } else {
            tp("cases.items.title", &[("count", &items.len().to_string())])
        };
        let mut header = row().center_y().flex_wrap().gap(S3).child(
            text(title)
                .font(weight(TEXT_M, BOLD))
                .color(th.text)
                .key("items-count")
                // Whole, or the filters go under it: in a narrow window
                // they would lie on it.
                .nowrap()
                .grow(1.0),
        );
        let mut list = None;
        if items.len() > 1 {
            let tier_label = only.map_or_else(|| t("cases.items.all"), tier_name);
            let order_label = if d.rare {
                t("cases.items.rarest")
            } else {
                t("cases.items.newest")
            };
            header = header.child(
                row()
                    .gap(S2)
                    .child(
                        row().w(150.0).child(
                            parts::select("items-tier", tier_label, th)
                                .label(t("cases.items.show"))
                                .on_press(|c: &mut Client| {
                                    if let Some(d) = c.collection_mut() {
                                        d.choosing = Some("items-tier");
                                    }
                                }),
                        ),
                    )
                    .child(
                        row().w(150.0).child(
                            parts::select("items-order", order_label, th)
                                .label(t("cases.items.order"))
                                .on_press(|c: &mut Client| {
                                    if let Some(d) = c.collection_mut() {
                                        d.choosing = Some("items-order");
                                    }
                                }),
                        ),
                    ),
            );
            let close = |c: &mut Client| {
                if let Some(d) = c.collection_mut() {
                    d.choosing = None;
                }
            };
            list = match d.choosing {
                Some("items-tier") => {
                    let mut options = vec![
                        parts::select_option(
                            "items-tier-all",
                            t("cases.items.all"),
                            only.is_none(),
                            th,
                        )
                        .on_press(|c: &mut Client| {
                            if let Some(d) = c.collection_mut() {
                                d.only = None;
                                d.choosing = None;
                            }
                        }),
                    ];
                    for tier in tiers_held.iter().copied() {
                        options.push(
                            parts::select_option(
                                format!("items-tier-{tier}"),
                                tier_name(tier),
                                only == Some(tier),
                                th,
                            )
                            .on_press(move |c: &mut Client| {
                                if let Some(d) = c.collection_mut() {
                                    d.only = Some(tier);
                                    d.choosing = None;
                                }
                            }),
                        );
                    }
                    Some(parts::select_list("items-tier", options, th).modal(true, close))
                }
                Some("items-order") => {
                    let options = [
                        (false, t("cases.items.newest")),
                        (true, t("cases.items.rarest")),
                    ]
                    .into_iter()
                    .map(|(rare, label)| {
                        parts::select_option(
                            format!("items-order-{rare}"),
                            label,
                            d.rare == rare,
                            th,
                        )
                        .on_press(move |c: &mut Client| {
                            if let Some(d) = c.collection_mut() {
                                d.rare = rare;
                                d.choosing = None;
                            }
                        })
                    })
                    .collect();
                    Some(parts::select_list("items-order", options, th).modal(true, close))
                }
                _ => None,
            };
        }
        let mut shelf_part = col().gap(S3);
        if !picking {
            shelf_part = shelf_part.child(header);
        }
        // What the shelf is for, and the other thing one can do with it.
        let hint = if items.is_empty() {
            parts::hint(t("cases.items.none"), th).key("items-none")
        } else {
            parts::hint(
                t(match fuse {
                    Some(f) if picking && !f.locked() && !f.has_room() => "cases.fuse.full",
                    _ if picking => "cases.fuse.hint",
                    _ => "cases.items.hint",
                }),
                th,
            )
        };
        let mut lead = row().center_y().flex_wrap().gap(S3).child(hint.grow(1.0));
        if self.fuse_takes(&key) > 0 && fuse.is_none() {
            let start = parts::btn("fuse-start", t("cases.fuse.start"), Kind::Plain, th)
                .h(H_ICON)
                .px(S3);
            lead = lead.child(if busy {
                start.disabled(true).opacity(0.5).cursor(Cursor::Default)
            } else {
                start.on_press_tx(|c: &mut Client, tx| c.fuse_start(None, tx))
            });
        }
        shelf_part = shelf_part.child(lead);
        if d.explain && fuse.is_none() {
            let why = if on {
                self.fuse_too_few(&key)
            } else {
                t("cases.refused.off")
            };
            shelf_part = shelf_part.child(
                row()
                    .key("fuse-why")
                    .w_full()
                    .padding(S3)
                    .radius(RADIUS_S)
                    .fill(th.surface_side)
                    .child(parts::small(why, th.text).wrap().shrink()),
            );
        }
        if !items.is_empty() {
            let in_row = columns(cx.layout_size("schatter").map_or(DIALOG.0, |size| size[0]));
            self.cases.columns.set(in_row);
            let rows = count.div_ceil(in_row);
            let version = {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                in_row.hash(&mut h);
                for i in self.cases.shelf.borrow().iter() {
                    i.id.hash(&mut h);
                }
                h.finish()
            };
            shelf_part = shelf_part.child(
                col()
                    .key("items")
                    .w_full()
                    .growth(GrowthSpec::default())
                    .virtual_rows(
                        rows,
                        TILE_BAND + S1 + UNDER + S2,
                        |c: &Client, i| Cow::Owned(c.shelf_row_key(i)),
                        |c: &Client, i| c.shelf_row(i),
                    )
                    .virtual_rows_version(version),
            );
        }

        // ---- the side
        let mut side = col().w(SIDE).gap(S5);
        let beside = picked.is_some();
        if let Some(p) = picked {
            side = side.child(self.picked_view(&key, &p, held, d.discarding));
        }
        side = side.child(self.mine_view(&key, held, beside));
        side = side.child(self.how_view(&key, held, &limits, s.has("cases")));

        // The shelf and what stands beside it scroll each by themselves, so
        // that what is picked is seen from anywhere on the shelf.
        let scrolled = |key: &'static str| {
            col()
                .key(key)
                .shrink()
                .min_h(0.0)
                .scroll(rune::ScrollSpec::default())
                // What is below the fold (how cases are earned) shows that
                // it is there.
                .scroll_edge_fade(24.0)
                // What the keyboard goes to is clear of where it fades.
                .scroll_margin(28.0)
        };
        if let Some(f) = fuse {
            let shelf_part = shelf_part.opacity(f.around(now));
            // Another shelf once it is told what came of it: from its top.
            // The crucible stays in view, and the shelf goes by under it; in
            // a low window there is no room for both, and it goes by too.
            let low = cx
                .layout_size("schatter")
                .is_some_and(|size| size[1] < LOW_WINDOW);
            let main = if low {
                scrolled(if picking { "fuse-all" } else { "made-all" })
                    .child(col().w_full().gap(S4).child(stage_part).child(shelf_part))
            } else {
                col().min_h(0.0).gap(S4).child(stage_part).child(
                    scrolled(if picking { "fuse-shelf" } else { "made-shelf" }).child(shelf_part),
                )
            };
            return col()
                .key("fuse-root")
                .gap(S4)
                .shrink()
                .min_h(0.0)
                .child(self.title(t("cases.title"), cx))
                .child(
                    row()
                        .key("collection-fuse")
                        .gap(S5)
                        .shrink()
                        .min_h(0.0)
                        .child(main.grow(1.0).min_w(0.0))
                        .child(scrolled("fuse-side").child(side)),
                )
                .children(self.fuse_flights(f, now));
        }
        col()
            .gap(S4)
            .shrink()
            .min_h(0.0)
            .child(self.title(t("cases.title"), cx))
            .child(
                row()
                    .key("collection")
                    .gap(S5)
                    .shrink()
                    .min_h(0.0)
                    .child(
                        scrolled("collection-main")
                            .grow(1.0)
                            .min_w(0.0)
                            .child(col().w_full().gap(S5).child(stage_part).child(shelf_part)),
                    )
                    .child(scrolled("collection-side").child(side)),
            )
            .children(list)
    }

    /// What the stage shows: the crate, the strip, or what was in it.
    fn scene_view(&self, d: &Collection, now: Instant) -> El {
        let th = &self.th;
        let crate_of = |lines: [&str; 5]| {
            let style: TextStyle = TEXT_M.mono().lh((FS_M * 1.15).round());
            col().children(
                lines
                    .iter()
                    .map(|l| text(*l).font(style).color(th.text_2).nowrap()),
            )
        };
        let Some(scene) = &d.scene else {
            return crate_of(CLOSED).key("crate");
        };
        // Every tile has its picture, asked for in the order they come by
        // from where the strip is (those passed are not asked again), and
        // what was in the case first. The painter makes them one after
        // another within its queue and what it keeps; a tile whose picture
        // is not made yet is its tier's colour on the rail's ground.
        let tiles: Vec<&Look> = scene.lead.iter().chain(scene.plan.tiles.iter()).collect();
        self.skin_pixels(&scene.won, LARGE, band_foil(&scene.won));
        let phase = scene.phase(now);
        let here = match phase {
            Phase::Opening(_) => 0.0,
            Phase::Rolling(at) => at + LEAD as f64,
            Phase::Reveal(_) => tiles.len() as f64,
        };
        let mut pictures: Vec<Option<Pixels>> = vec![None; tiles.len()];
        for (look, size) in strip_asks(&tiles, strip_wanted(here, tiles.len())) {
            let Some(p) = self.skin_pixels(look, size, true) else {
                break;
            };
            // The larger, once made, in place of the smaller.
            let i = tiles.iter().position(|t| std::ptr::eq(*t, look));
            if let Some(i) = i
                && (pictures[i].is_none() || p.size().0 > 0)
            {
                pictures[i] = Some(p);
            }
        }
        match phase {
            Phase::Opening(t) => {
                let u = 1.0 - (1.0 - t / JOLT).powi(2);
                let at = [0.0, 0.1, 0.22, 0.36, 0.5, 0.72, 0.86, 1.0];
                let x = keyframes(&at, &[0.0, -3.0, 3.0, -2.0, 0.0, 0.0, 0.0, 0.0], u);
                let y = keyframes(&at, &[0.0, 0.0, 0.0, 0.0, 0.0, 4.0, -8.0, 0.0], u);
                let turn = keyframes(&at, &[0.0, -2.0, 2.0, -1.0, 0.0, 0.0, 0.0, 0.0], u);
                // Squashed unevenly: as tall as its scale, as wide as the
                // room between its letters makes it.
                let (size, tracking) = squash(u);
                let style: TextStyle = TEXT_M.mono().lh((FS_M * 1.15).round()).tracking(tracking);
                col()
                    .children(
                        OPEN.iter()
                            .map(|l| text(*l).font(style).color(th.text_2).nowrap()),
                    )
                    .key("crate")
                    .offset(x as f32, y as f32)
                    .offset_motion(Anim::INSTANT)
                    .rotate((turn as f32).to_radians())
                    .scale(size)
                    .scale_motion(Anim::INSTANT)
            }
            Phase::Rolling(at) => {
                let width = tiles.len() as f32 * PITCH - S2;
                let shift = width / 2.0 - here as f32 * PITCH;
                // The mark jumps as each tile's edge passes it.
                let edge = at.floor() as i64;
                if edge != scene.mark.get().0 {
                    scene.mark.set((edge, now));
                    let under = pictures
                        .get(here as usize)
                        .and_then(Option::as_ref)
                        .is_some_and(|p| p.size().0 > 0);
                    let late = edge + 10 >= unbox::WON as i64;
                    let [seen, pictured, late_seen, late_pictured] = scene.passed.get();
                    scene.passed.set([
                        seen + 1,
                        pictured + u32::from(under),
                        late_seen + u32::from(late),
                        late_pictured + u32::from(late && under),
                    ]);
                }
                let since = now.saturating_duration_since(scene.mark.get().1);
                let mark_h = (64.0 * mark_jump(since.as_secs_f64())).round();
                let strip = row()
                    .key("case-strip")
                    .gap(S2)
                    .offset(shift, 0.0)
                    .offset_motion(Anim::INSTANT)
                    .children(tiles.into_iter().enumerate().map(|(i, look)| {
                        let mut picture = el().w(STRIP.w).h(STRIP.h).fill(th.surface_rail);
                        if let Some(p) = &pictures[i] {
                            picture = picture.pixels_fit(p, SurfaceFit::Fill);
                        }
                        col()
                            .key(format!("strip-{i}"))
                            .w(150.0)
                            .h(56.0)
                            .radius(RADIUS_XS)
                            .clip_rounded(RADIUS_XS)
                            .child(picture)
                            .child(el().w(150.0).h(S1).fill(colour(look.tier)))
                    }));
                // The mark stands over the strip, outside what fades it at
                // its ends, so that its jump is seen whole.
                el().key("case-roll")
                    .w_full()
                    .h(64.0)
                    .child(
                        el().key("case-view")
                            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                            .clip_fade(80.0, 0.0, 80.0, 0.0)
                            .child(
                                row()
                                    .pin(Some(0.0), Some(4.0), Some(0.0), Some(4.0))
                                    .justify_center()
                                    .child(strip),
                            ),
                    )
                    .child(
                        row()
                            .key("case-mark")
                            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                            .justify_center()
                            .center_y()
                            .child(el().w(2.0).h(mark_h).radius(1.0).fill(th.text)),
                    )
            }
            Phase::Reveal(t) => {
                let won = &scene.won;
                let rank = won.tier.min(skin::MAX_TIER);
                let tint = colour(rank);
                let prize = self
                    .prize_view(
                        won,
                        t,
                        scene.motion,
                        &scene.sparks,
                        (300.0, 96.0),
                        self.th.text,
                    )
                    .mb(S2);
                // Its finish, pattern and heat stand beside the stage,
                // where it is picked once shown (`picked_view`): not twice.
                col()
                    .key("unbox-reveal")
                    .center()
                    .gap(S2)
                    .px(S4)
                    .pt(S3)
                    .child(prize)
                    .child(
                        row()
                            .key("unbox-tier")
                            .center_y()
                            .gap(S2)
                            .child(parts::swatch(Some(tint), true, th))
                            .child(text(tier_name(rank)).font(TEXT_L).color(th.text)),
                    )
            }
        }
    }

    /// What was in the case, or came out of the crucible, `t` seconds after
    /// it was struck: its picture with a ring and a glow in its tier's
    /// colour, the wider the rarer, and the sparks that rise from it
    /// (`Prize.svelte`).
    pub(super) fn prize_view(
        &self,
        won: &Look,
        t: f64,
        motion: bool,
        sparks: &[Spark],
        (w, h): (f32, f32),
        ink: rune::Color,
    ) -> El {
        let rank = won.tier.min(skin::MAX_TIER);
        let tint = colour(rank);
        let (size, seen) = if motion {
            let length = (420.0 + f64::from(rank) * 60.0) / 1000.0;
            let u = (t / length).clamp(0.0, 1.0);
            let u = 1.0 - (1.0 - u).powi(3);
            let peak = 1.08 + f64::from(rank) * 0.03;
            (
                keyframes(&[0.0, 0.55, 1.0], &[0.55, peak, 1.0], u),
                keyframes(&[0.0, 0.55, 1.0], &[0.0, 1.0, 1.0], u),
            )
        } else {
            (1.0, 1.0)
        };
        let mut prize = el()
            .key("unbox-won")
            .w(w)
            .h(h)
            .radius(RADIUS_S)
            .box_shadow(Shadow {
                spread: 2.0,
                color: tint,
                ..Shadow::default()
            })
            .box_shadow(Shadow {
                blur: 24.0 + rank as f32 * 14.0,
                color: tint,
                ..Shadow::default()
            })
            .scale(size as f32)
            .scale_motion(Anim::INSTANT)
            .opacity(seen as f32)
            .child(
                el().radius(RADIUS_S)
                    .clip_rounded(RADIUS_S)
                    .child(self.band("unbox-won", won, LARGE, (w, h))),
            );
        if motion {
            let ms = (t * 1000.0) as f32;
            for s in sparks {
                let u = ((ms - s.wait) / 1400.0).clamp(0.0, 1.0);
                if u <= 0.0 || u >= 1.0 {
                    continue;
                }
                let eased = 1.0 - (1.0 - u) * (1.0 - u);
                let alpha = if u < 0.2 {
                    u / 0.2
                } else {
                    1.0 - (u - 0.2) / 0.8
                };
                prize = prize.child(
                    text(s.sign.to_string())
                        .font(TEXT_M.mono())
                        .color(ink)
                        .nowrap()
                        .absolute(s.x / 100.0 * w, 0.0)
                        .offset(0.0, -s.rise * eased)
                        .offset_motion(Anim::INSTANT)
                        .opacity(alpha),
                );
            }
        }
        prize
    }

    /// The tiles in a row of the shelf.
    fn columns(&self) -> usize {
        self.cases.columns.get().max(FEWEST)
    }

    fn shelf_row_key(&self, i: usize) -> String {
        let shelf = self.cases.shelf.borrow();
        match shelf.get(i.saturating_mul(self.columns())) {
            Some(first) => format!("items-row-{}", first.id),
            None => format!("items-row-at-{i}"),
        }
    }

    /// One row of the shelf, built when it comes into view.
    fn shelf_row(&self, i: usize) -> El {
        let th = &self.th;
        let shelf = self.cases.shelf.borrow().clone();
        let Some(d) = self.collection() else {
            return row();
        };
        let (key, chosen) = (d.server.clone(), d.chosen.clone());
        let fuse = d.fuse.as_ref().filter(|f| f.picking(Instant::now()));
        let worn = self.held(&key).and_then(|h| h.worn.clone());
        let mut line = row().w_full().gap(S2).pb(S2);
        let start = i.saturating_mul(self.columns());
        for slot in 0..self.columns() {
            let Some(item) = shelf.get(start + slot) else {
                line = line.child(el().grow(1.0).min_w(0.0));
                continue;
            };
            let on_card = worn.as_deref() == Some(item.id.as_str());
            // One that lies in the crucible has left its place here, which
            // stays free for it; the one on the card cannot go there.
            let taken = fuse.is_some_and(|f| f.holds(&item.id));
            let barred = fuse.is_some_and(|f| on_card || f.locked());
            // The crucible has no place left for it: pressed, it says so.
            let over = !taken && !barred && fuse.is_some_and(|f| !f.has_room());
            let picked = fuse.is_none() && chosen.as_deref() == Some(item.id.as_str());
            let said = tp(
                if on_card {
                    "cases.item.saidWorn"
                } else {
                    "cases.item.said"
                },
                &[
                    ("tier", &tier_name(item.look.tier)),
                    ("finish", &item.finish),
                    ("pattern", &item.pattern.to_string()),
                    ("heat", &item.heat),
                ],
            );
            let under = if on_card {
                parts::small(t("cases.item.worn"), th.accent)
            } else {
                parts::small(
                    tp(
                        "cases.item.short",
                        &[("pattern", &item.pattern.to_string()), ("heat", &item.heat)],
                    ),
                    th.text_3,
                )
            };
            let id = item.id.clone();
            let mut tile =
                col()
                    .key(format!("item-{}", item.id))
                    .role("button")
                    .label(said)
                    .checked(picked || taken)
                    .focusable(!barred)
                    .press_on_return()
                    .grow(1.0)
                    .min_w(0.0)
                    .radius(RADIUS_S)
                    .focus_ring(2.0, 0.0, th.accent)
                    .fill(if picked {
                        th.fill_hover
                    } else {
                        th.surface_side
                    })
                    .hover_fill(if picked {
                        th.fill_hover
                    } else if barred || over {
                        th.surface_side
                    } else {
                        th.fill
                    })
                    .cursor(if barred || over {
                        Cursor::Default
                    } else {
                        Cursor::Pointer
                    })
                    // Cut to the tile's shape inside it: cut itself, it would lose
                    // the ring of the keyboard's focus.
                    .child(
                        col()
                            .w_full()
                            .radius(RADIUS_S)
                            .clip_rounded(RADIUS_S)
                            .child(
                                el().w_full()
                                    .h(TILE_BAND)
                                    .fill(th.surface_rail)
                                    .opacity(if taken {
                                        0.12
                                    } else if fuse.is_some() && on_card || over {
                                        0.4
                                    } else {
                                        1.0
                                    })
                                    .children(self.skin_pixels(&item.look, TILE, true).map(|p| {
                                        el().w_full().h(TILE_BAND).pixels_fit(&p, SurfaceFit::Fill)
                                    })),
                            )
                            .child(el().w_full().h(S1).fill(colour(item.look.tier)).opacity(
                                if taken {
                                    0.12
                                } else if over {
                                    0.4
                                } else {
                                    1.0
                                },
                            ))
                            .child(
                                col()
                                    .h(UNDER)
                                    .px(S2)
                                    .opacity(if taken { 0.55 } else { 1.0 })
                                    .justify_center()
                                    .child(
                                        parts::small(
                                            item.finish.clone(),
                                            if over { th.text_2 } else { th.text },
                                        )
                                        .truncate(),
                                    )
                                    .child(under.truncate()),
                            ),
                    )
                    .disabled(barred)
                    .aria_disabled(over)
                    .on_press_tx(move |c: &mut Client, tx| {
                        if c.collection()
                            .and_then(|d| d.fuse.as_ref())
                            .is_some_and(|f| f.picking(Instant::now()))
                        {
                            c.fuse_toggle(&id, tx);
                        } else if let Some(d) = c.collection_mut() {
                            d.chosen = if d.chosen.as_deref() == Some(id.as_str()) {
                                None
                            } else {
                                Some(id.clone())
                            };
                            d.discarding = false;
                            // It stands at the top of the other column; the
                            // shelf stays where it is.
                            tx.scroll_to("collection-side", 0.0, 0.0);
                        }
                    });
            if on_card || picked {
                tile = tile.box_shadow(Shadow {
                    spread: 2.0,
                    color: if picked { th.text } else { th.accent },
                    inset: true,
                    ..Shadow::default()
                });
            }
            line = line.child(tile);
        }
        line
    }

    /// The item picked: large, what it is, and what can be done with it.
    fn picked_view(&self, key: &str, p: &Shelved, held: &Held, discarding: bool) -> El {
        let th = &self.th;
        let tier = p.look.tier;
        let mut panel = col()
            .key("item-picked")
            .label(t("cases.picked.label"))
            .gap(S3)
            .padding(S3)
            .radius(RADIUS)
            .fill(th.surface_side)
            .child(
                el().radius(RADIUS_S)
                    .clip_rounded(RADIUS_S)
                    .box_shadow(Shadow {
                        spread: 2.0,
                        color: colour(tier),
                        ..Shadow::default()
                    })
                    .child(self.band(
                        &format!("picked-{}", cut(&p.id, 64)),
                        &p.look,
                        PICKED,
                        (PICKED.w, PICKED.h),
                    )),
            )
            .child(
                col()
                    .gap(S1)
                    .child(
                        row()
                            .center_y()
                            .gap(S2)
                            .child(parts::swatch(Some(colour(tier)), true, th))
                            .child(text(tier_name(tier)).font(TEXT_L).color(th.text)),
                    )
                    .child(parts::hint(
                        format!(
                            "{} {}",
                            tp(
                                "cases.item.about",
                                &[
                                    ("finish", &p.finish),
                                    ("pattern", &p.pattern.to_string()),
                                    ("heat", &p.heat),
                                ],
                            ),
                            tp(
                                "cases.odds.of",
                                &[("n", &ODDS[tier.min(skin::MAX_TIER) as usize].to_string())]
                            ),
                        ),
                        th,
                    )),
            );
        let (k1, k2, id1, id2) = (key.to_owned(), key.to_owned(), p.id.clone(), p.id.clone());
        if discarding {
            panel = panel
                .child(parts::words(t("cases.discard.ask"), th.text).wrap())
                .child(
                    row()
                        .gap(S2)
                        .flex_wrap()
                        .child(
                            parts::btn(
                                "item-discard-confirm",
                                t("cases.discard.do"),
                                Kind::Danger,
                                th,
                            )
                            .on_press(move |c: &mut Client| c.discard(&k1, id1.clone())),
                        )
                        .child(
                            parts::btn(
                                "item-discard-keep",
                                t("cases.discard.keep"),
                                Kind::Quiet,
                                th,
                            )
                            .on_press(|c: &mut Client| {
                                if let Some(d) = c.collection_mut() {
                                    d.discarding = false;
                                }
                            }),
                        ),
                );
        } else {
            let wear = if held.worn.as_deref() == Some(p.id.as_str()) {
                parts::btn("item-take-off", t("cases.takeOff"), Kind::Plain, th)
                    .on_press(move |c: &mut Client| c.wear(&k2, None))
            } else {
                parts::btn("item-wear", t("cases.wear"), Kind::Primary, th)
                    .on_press(move |c: &mut Client| c.wear(&k2, Some(id2.clone())))
            };
            panel = panel.child(row().gap(S2).flex_wrap().child(wear).child(
                parts::btn("item-discard", t("cases.discard"), Kind::Quiet, th).on_press(
                    |c: &mut Client| {
                        if let Some(d) = c.collection_mut() {
                            d.discarding = true;
                        }
                    },
                ),
            ));
        }
        panel
    }

    /// One's own card as the others see it (`UserCard`).
    fn mine_view(&self, key: &str, held: &Held, picking: bool) -> El {
        let th = &self.th;
        let me = self.me_on(key);
        let name = cut(&self.self_on(key).name, 32);
        let state = self.server(key).and_then(|s| s.state.as_ref());
        let has_picture = self.server(key).is_some_and(|s| s.has("card"))
            && state
                .and_then(|st| st.members.get(&me).or(Some(&st.me)))
                .is_some_and(|m| m.card.is_some());
        let wearing = held.worn.is_some();
        let short = format!(
            "{}·{}",
            me.chars().take(4).collect::<String>(),
            me.chars().skip(4).take(4).collect::<String>()
        );
        let card =
            parts::float(true, th)
                .key("collection-card")
                .w(SIDE)
                .clip_rounded(RADIUS)
                .child(self.card_picture(key, &me, (SIDE, 96.0)))
                .child(
                    row()
                        .px(S4)
                        .gap(S3)
                        .mt(-32.0)
                        .items_start()
                        .child(el().radius(36.0).padding(4.0).fill(th.surface).child(
                            parts::avatar(
                                parts::Face {
                                    user: &me,
                                    name: &name,
                                    picture: self.face(key, &me),
                                    size: 64.0,
                                    online: true,
                                    speaking: false,
                                    bot: self.is_bot(key, &me),
                                },
                                th,
                            ),
                        ))
                        .child(
                            col()
                                .mt(36.0)
                                .min_w(0.0)
                                .grow(1.0)
                                .child(
                                    text(name.clone())
                                        .font(weight(TEXT_L, BOLD))
                                        .color(th.text)
                                        .truncate(),
                                )
                                .child(text(short).font(TEXT_S.mono()).color(th.text_3)),
                        ),
                )
                .child(
                    row()
                        .px(S4)
                        .pt(S2)
                        .pb(S4)
                        .child(parts::words(t("people.status.online"), th.text_2)),
                );
        let hint = match (has_picture, wearing) {
            (true, true) => t("cases.card.covered"),
            (true, false) => t("cases.card.picture"),
            (false, true) => t("cases.card.wearing"),
            (false, false) => t("cases.card.plain"),
        };
        let mut part = col()
            .gap(S3)
            .child(
                text(t("cases.card.title"))
                    .font(weight(TEXT_M, BOLD))
                    .color(th.text),
            )
            .child(card)
            .child(parts::hint(hint, th));
        if wearing && !picking {
            let k = key.to_owned();
            part = part.child(
                row().child(
                    parts::btn("card-take-off", t("cases.takeOff"), Kind::Plain, th)
                        .on_press(move |c: &mut Client| c.wear(&k, None)),
                ),
            );
        }
        part
    }

    /// How cases are earned, and the time to the next.
    fn how_view(
        &self,
        key: &str,
        held: &Held,
        limits: &schatter_core::wire::Limits,
        on: bool,
    ) -> El {
        let th = &self.th;
        let mut part = col().key("cases-how").gap(S3).child(
            text(t("cases.how.title"))
                .font(weight(TEXT_M, BOLD))
                .color(th.text),
        );
        let line = |words: String| parts::small(words, th.text_2).wrap();
        if !on {
            return part.child(line(t("cases.off")).key("cases-off"));
        }
        let daily = limits.cases_daily;
        let minutes = limits.case_minutes;
        let mut how = if minutes > 0 && daily > 0 {
            tn(
                "cases.earn",
                i64::from(minutes),
                &[("daily", &daily.to_string())],
            )
        } else {
            t("cases.earnPlain")
        };
        if daily > 0 {
            how = format!(
                "{how} {}",
                tp(
                    "cases.today",
                    &[
                        ("today", &held.today.min(daily).to_string()),
                        ("daily", &daily.to_string())
                    ]
                )
            );
        }
        part = part.child(line(how));
        let earning = self.server(key).is_some_and(|s| s.role() >= Role::Regular);
        part = part.child(line(if earning {
            t("cases.group.in")
        } else {
            t("cases.group.out")
        }));
        if earning && let Some(step) = self.step_ms(key) {
            if daily > 0 && held.today >= daily {
                part = part.child(line(t("cases.timer.done")).key("cases-timer"));
            } else {
                let done = (f64::from(held.ms.min(step)) / f64::from(step)) as f32;
                let left = clock(step.saturating_sub(held.ms));
                let words = if self.counting(key) {
                    tp("cases.timer.running", &[("time", &left)])
                } else {
                    tp("cases.timer.paused", &[("time", &left)])
                };
                part = part.child(
                    col()
                        .key("cases-timer")
                        .gap(S2)
                        .child(
                            row()
                                .w_full()
                                .h(6.0)
                                .radius(3.0)
                                .fill(th.fill)
                                .clip_rounded(3.0)
                                .child(el().w_frac(done.clamp(0.0, 1.0)).h(6.0).fill(th.accent)),
                        )
                        .child(line(words)),
                );
            }
        }
        part
    }
}

/// The line of a news card: the case, the words, and its two buttons. The
/// words keep their line where the buttons leave it room; where not, the
/// buttons go under them, at the right, rather than squeeze them until a
/// word runs out of its box.
fn news_line(words: String, show: El, dismiss: El, th: &Theme) -> El {
    row()
        .key("case-news-line")
        .w_full()
        .flex_wrap()
        .center_y()
        .gap(S3)
        .py(S3)
        .pr(S3)
        .pl(S4)
        .child(
            row()
                .key("case-news-words")
                .center_y()
                .gap(S3)
                // As wide as the words, which decides whether the buttons
                // fit beside them; narrower only where the card is.
                .shrink()
                .child(icon("case", 20.0, th.text_2))
                .child(
                    text(words)
                        .font(weight(TEXT_M, MEDIUM))
                        .color(th.text)
                        .wrap()
                        .shrink(),
                ),
        )
        .child(
            row()
                .key("case-news-buttons")
                .center_y()
                .justify_end()
                .gap(S3)
                // The rest of the line, or a line of its own: at the right
                // either way, never narrower than the buttons.
                .grow(1.0)
                .child(show)
                .child(dismiss),
        )
}

#[cfg(test)]
mod tests {
    /// A news card's words are not squeezed under their buttons: where
    /// both do not fit one line, the buttons go under the words.
    #[test]
    fn the_words_of_a_news_card_keep_their_room() {
        // Rune hands a view its state as it is kept: a `String` here.
        #[allow(clippy::ptr_arg)]
        fn view(words: &String, _: &mut rune::Cx<String>) -> El {
            let th = Theme::new(&super::super::theme::Look::default(), false);
            col().child(el().w(420.0).child(news_line(
                words.clone(),
                parts::btn("show", "Sammlung zeigen", Kind::Plain, &th),
                parts::btn("dismiss", "Ausblenden", Kind::Quiet, &th),
                &th,
            )))
        }
        fn long() -> String {
            "Du hast 3 Kisten geschenkt bekommen.".to_owned()
        }
        fn short() -> String {
            "A case.".to_owned()
        }
        for (words, under) in [(long as fn() -> String, true), (short, false)] {
            let spec = rune::AppSpec::new("news", (600.0, 300.0), words, view);
            let mut rt =
                rune::App::new(spec).headless_runtime((600.0, 300.0), rune::Env::default());
            rt.frame(0.0);
            let words_at = rt.presented("case-news-words").unwrap().0;
            let buttons = rt.presented("case-news-buttons").unwrap().0;
            // At the right of the card, inside it.
            assert_eq!(buttons[0] + buttons[2], 420.0 - S3, "{}", words());
            assert!(words_at[0] + words_at[2] <= 420.0, "{}", words());
            assert_eq!(
                buttons[1] >= words_at[1] + words_at[3] - 0.5,
                under,
                "{}: {words_at:?} {buttons:?}",
                words()
            );
        }
    }

    use super::*;

    #[test]
    fn a_wider_window_has_more_tiles_in_a_row_and_none_too_narrow() {
        for (window, tiles) in [
            (1920.0, 6),
            (1272.0, 6),
            (1100.0, 5),
            (900.0, 4),
            (300.0, 4),
        ] {
            assert_eq!(columns(window), tiles, "{window}");
        }
        assert_eq!(columns(f32::NAN), 6);
        assert_eq!(columns(f32::INFINITY), 6);
        assert_eq!(columns(-1.0), FEWEST);
    }

    #[test]
    fn keyframes_run_between_their_ends_whatever_they_are_given() {
        let at = [0.0, 0.5, 1.0];
        assert_eq!(keyframes(&at, &[0.0, 10.0, 0.0], 0.25), 5.0);
        assert_eq!(keyframes(&at, &[0.0, 10.0, 0.0], 2.0), 0.0);
        assert_eq!(keyframes(&at, &[0.0, 10.0, 0.0], -1.0), 0.0);
        assert_eq!(keyframes(&at, &[1.0, 2.0, 3.0], f64::NAN.max(0.75)), 2.5);
        assert_eq!(keyframes(&[], &[], 0.5), 0.0);
    }

    #[test]
    fn an_opening_ends_and_stands_still() {
        let won = Look::of_item(4, 7, 500).unwrap();
        let start = Instant::now();
        let scene = Scene {
            start,
            motion: true,
            plan: unbox::plan(won.clone(), &mut unbox::dice("t")),
            lead: Vec::new(),
            won,
            sparks: vec![Spark {
                x: 50.0,
                sign: '*',
                rise: 80.0,
                wait: 1300.0,
            }],
            shown: false,
            mark: Cell::new((0, start)),
            passed: Cell::new([0; 4]),
        };
        assert!(matches!(scene.phase(start), Phase::Opening(_)));
        let rolling = start + Duration::from_secs_f64(JOLT + 1.0);
        assert!(matches!(scene.phase(rolling), Phase::Rolling(_)));
        assert!(scene.moving(rolling));
        let end = start + Duration::from_secs_f64(JOLT + ROLL + HOLD + 0.1);
        assert!(scene.revealed(end));
        assert!(scene.moving(end));
        assert!(!scene.moving(end + Duration::from_secs(3)));
        // Without motion: shown at once, and nothing moves.
        let calm = Scene {
            motion: false,
            ..scene
        };
        assert!(calm.revealed(start));
        assert!(!calm.moving(start));
    }

    #[test]
    fn the_mark_jumps_at_each_tile_and_settles() {
        assert_eq!(mark_jump(0.0), 1.25);
        assert_eq!(mark_jump(0.09), 1.0);
        assert_eq!(mark_jump(5.0), 1.0);
        let mid = mark_jump(0.045);
        assert!(mid > 1.0 && mid < 1.25);
        assert_eq!(mark_jump(f64::NAN), 1.0);
        assert_eq!(mark_jump(-1.0), 1.25);
    }

    #[test]
    fn the_crate_squashes_unevenly() {
        // At rest it is as it is.
        assert_eq!(squash(0.0), (1.0, 0.0));
        assert_eq!(squash(1.0), (1.0, 0.0));
        // Squashed: lower, and wider than its scale makes it.
        let (tall, wider) = squash(0.72);
        assert!((tall - 0.94).abs() < 1e-6);
        assert!(wider > 0.0);
        let width = |tall: f32, wider: f32| tall * (FS_M * 0.6 + wider);
        assert!((width(tall, wider) - 1.04 * FS_M * 0.6).abs() < 1e-3);
        // Stretched: taller, and narrower than its scale makes it.
        let (tall, narrower) = squash(0.86);
        assert!((tall - 1.05).abs() < 1e-6);
        assert!(narrower < 0.0);
        assert!((width(tall, narrower) - 0.98 * FS_M * 0.6).abs() < 1e-3);
    }

    #[test]
    fn every_tile_of_the_strip_is_asked_for_from_where_it_is() {
        let n = LEAD + unbox::TILES;
        assert_eq!(strip_wanted(0.0, n), 0..n);
        assert_eq!(strip_wanted(10.4, n), 7..n);
        assert_eq!(strip_wanted(1e9, n), n..n);
        assert_eq!(strip_wanted(f64::NAN, n), 0..n);
        assert_eq!(strip_wanted(-3.0, n), 0..n);
        // Every tile small, in the order they come by; then the slow end
        // at its size.
        let thrown = unbox::throw(LEAD, &mut unbox::dice("order"));
        let tiles: Vec<&Look> = thrown.lead.iter().chain(&thrown.tiles).collect();
        let asks: Vec<(&Look, Shown)> = strip_asks(&tiles, 0..n).collect();
        let slow = LEAD + unbox::WON - 10;
        assert_eq!(asks.len(), n + (n - slow));
        assert!(asks.len() < skin::MAX_KEPT);
        assert!(asks[..n].iter().all(|(_, size)| *size == FLYING));
        assert!(asks[n..].iter().all(|(_, size)| *size == STRIP));
        assert!(std::ptr::eq(asks[0].0, tiles[0]));
        assert!(std::ptr::eq(asks[n].0, tiles[slow]));
        // Past what was passed, and past the strip, nothing.
        assert_eq!(strip_asks(&tiles, 50..n).count(), (n - 50) * 2);
        assert_eq!(strip_asks(&tiles, n..n + 5).count(), 0);
        // Every picture of a strip fits what the painter keeps, and what it
        // takes at once is its queue: the rest is asked for later.
        assert!(n < skin::MAX_KEPT / 2);
        let thrown = unbox::throw(LEAD, &mut unbox::dice("asked"));
        let mut painter = skin::Painter::default();
        let asked = thrown
            .lead
            .iter()
            .chain(&thrown.tiles)
            .map_while(|look| {
                painter.want(Wanted {
                    look: look.clone(),
                    w: STRIP.pixels(2.0).0,
                    h: STRIP.pixels(2.0).1,
                    foil: true,
                    small: true,
                })
            })
            .count();
        assert!(asked >= skin::MAX_WAITING.min(n) && asked <= n);
        assert!(painter.kept() <= skin::MAX_KEPT);
    }

    #[test]
    fn every_finish_and_tier_has_words() {
        for tier in 0..=skin::MAX_TIER {
            assert_ne!(
                tier_name(tier),
                format!("cases.tier.{}", TIERS[tier as usize])
            );
        }
        for seed in 0..64u32 {
            for tier in 0..=skin::MAX_TIER {
                let look = Look::of_item(tier, seed, 500).unwrap();
                let finish = look.facts().0;
                assert_ne!(finish_name(finish), finish, "{finish}");
            }
        }
        assert_eq!(finish_name("none such"), "none such");
    }
}
