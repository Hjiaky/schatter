//! What lies over a picture out of a case and moves, as `SkinBand.svelte`
//! has it: the gloss that follows the pointer, the foil that drifts while
//! nothing points at it and follows the pointer when something does, and
//! the stars of the rarest tier, each twinkling in its own time.
//!
//! The web client burns the foil and the gloss into the picture
//! (`color-dodge`, `overlay`), which Rune's layers cannot: laid over, they
//! veil it. So a band that has them keeps a second picture, worked out from
//! the one under it by the same arithmetic ([`crate::skin::lay_foil`],
//! [`crate::skin::lay_gloss`]) whenever they move, some two milliseconds
//! for a card's. The stars are letters with a live strength each.
//!
//! None of it builds the window again. The pointer says where it is, and
//! the window's turn ([`Sheen::turn`]) works out what that changed, once a
//! frame at most; one tick ([`TICK`], ten times a second) moves the drift
//! and the stars. The tick runs only while such a band is in the
//! view last built, the window is the one in front and nobody asks for
//! less motion; otherwise everything stands where the web client's rests
//! (the foil where the pointer last was, 30 % 50 % before that; the stars
//! lit) and nothing wakes the window. At most [`MAX_BANDS`] bands move at
//! once; one past them has only its picture.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use rune::{Color, Easing, El, Live, Pixels, SurfaceFit, el, text};

use super::theme::*;
use crate::skin::{self, Look, REST, Star};

/// How often the drift and the stars are set: often enough for a drift of
/// nine seconds and a twinkle of 2.6, seldom enough to cost little. Each
/// is a frame of the window: on a processor that draws it (Vulkan in
/// software), some 20 ms of it (`RELEASE.md`, "What it costs").
pub const TICK: Duration = Duration::from_millis(100);
/// How often while the gloss comes or goes, and while a band waits for its
/// picture, and how long it waits at most (a picture takes well under a
/// second; one that never comes must not keep the window awake).
const FADING: Duration = Duration::from_millis(16);
const WAITING: Duration = Duration::from_millis(50);
const PATIENCE: Duration = Duration::from_secs(20);
/// Bands that move at once (a card, the prize, the item chosen and the
/// collection's own card are four). Each keeps a picture of its own, half a
/// megabyte.
pub const MAX_BANDS: usize = 8;
/// One way of the foil's drift, in seconds (`drift 9s alternate`).
const DRIFT: f64 = 9.0;
/// A star's twinkle, in seconds (`twinkle 2.6s`).
const TWINKLE: f64 = 2.6;
/// Stars of a band of the rarest tier (`stars(seed)`).
pub const STARS: usize = 16;
/// How long the gloss takes to come and to go, and how it does (`--dur`,
/// `--ease`).
const FADE: f32 = 0.14;
const FADE_EASE: Easing = Easing::cubic(0.2, 0.7, 0.3, 1.0);

/// A band that moves, as the view last built drew it.
struct Band {
    key: String,
    look: Look,
    /// The picture under it all, and the one with the foil and the gloss
    /// in it, empty while there is neither.
    picture: Pixels,
    over: Pixels,
    /// What the picture stands on, which shows between the facets of a
    /// crystal: the foil and the gloss are burnt into that too.
    ground: Color,
    foil: bool,
    /// Where the pointer is on it, or last was (`--px`, `--py`).
    at: [f32; 2],
    /// The gloss: how much of it there was when the pointer came or went,
    /// when that was, and whether it came.
    gloss: (f32, Instant, bool),
    /// How much each star shows, and its delay, in ms.
    stars: Vec<(Live<f32>, f64)>,
    /// The build it was last drawn in.
    built: u64,
    /// When it came into view, and when its drift last started (it starts
    /// over when the pointer leaves it, as the web's animation does).
    since: Instant,
    drift_since: Instant,
    /// What `over` was last made of: the picture, the foil's place and the
    /// gloss's, and how much of it.
    made: Option<Made>,
}

type Made = ((u64, u64), Option<[f32; 2]>, ([f32; 2], f32));

impl Band {
    fn new(
        key: &str,
        look: &Look,
        (picture, ground): (&Pixels, Color),
        foil: bool,
        stars: &[Star],
    ) -> Band {
        let now = Instant::now();
        Band {
            key: key.to_owned(),
            look: look.clone(),
            picture: picture.clone(),
            over: Pixels::new(),
            ground,
            foil,
            at: REST,
            gloss: (0.0, now, false),
            stars: stars.iter().map(|s| (Live::new(1.0), s.delay)).collect(),
            built: 0,
            since: now,
            drift_since: now,
            made: None,
        }
    }

    /// How much of the gloss shows at `now`, and whether that still changes.
    fn gloss(&self, now: Instant) -> (f32, bool) {
        let (from, when, on) = self.gloss;
        let to = f32::from(u8::from(on));
        // A fade turned round takes as long back as it had come.
        let long = FADE * (to - from).abs();
        let t = now.saturating_duration_since(when).as_secs_f32();
        if long <= 0.0 || t >= long {
            return (to, false);
        }
        (from + (to - from) * FADE_EASE.eval(t / long), true)
    }

    fn point(&mut self, on: bool, now: Instant) {
        if self.gloss.2 != on {
            self.gloss = (self.gloss(now).0, now, on);
        }
    }

    /// Works out the picture with the foil and the gloss in it, if anything
    /// of that changed. False while the picture under it is not made yet.
    fn compose(&mut self, foil: Option<[f32; 2]>, gloss: f32) -> bool {
        if self.picture.size() == (0, 0) {
            return false;
        }
        let made: Made = (self.picture.signature(), foil, (self.at, gloss));
        let same = |m: &Made| {
            // Where the gloss is matters only while there is any.
            m.0 == made.0 && m.1 == made.1 && m.2.1 == gloss && (gloss == 0.0 || m.2.0 == self.at)
        };
        if self.made.as_ref().is_some_and(same) {
            return true;
        }
        if foil.is_none() && gloss == 0.0 {
            self.over.set(0, 0, Vec::new());
        } else if let Some((w, h, mut rgba)) = self.picture.to_rgba() {
            stand(&mut rgba, self.ground);
            if let Some(at) = foil {
                let strength = skin::foil_strength(self.look.tier as usize);
                skin::lay_foil(&mut rgba, w, h, at, strength);
            }
            skin::lay_gloss(&mut rgba, w, h, self.at, gloss);
            self.over.set(w, h, rgba);
        }
        self.made = Some(made);
        true
    }
}

/// The points of a picture on `ground`, none of them seen through (but on a
/// ground that is itself).
fn stand(rgba: &mut [u8], ground: Color) {
    let [r, g, b] = [ground.r, ground.g, ground.b].map(|v| {
        (rune::color::srgb_encode(v) * 255.0)
            .round()
            .clamp(0.0, 255.0)
    });
    if ground.a < 1.0 {
        return;
    }
    for px in rgba.as_chunks_mut::<4>().0 {
        if px[3] == 255 {
            continue;
        }
        let a = f32::from(px[3]) / 255.0;
        for (c, under) in px.iter_mut().zip([r, g, b]) {
            *c = (f32::from(*c) * a + under * (1.0 - a)).round() as u8;
        }
        px[3] = 255;
    }
}

/// The bands that move, and the pointer on one of them.
#[derive(Default)]
pub struct Sheen {
    bands: RefCell<Vec<Band>>,
    /// The band under the pointer, by its key.
    pointed: RefCell<Option<String>>,
    /// Goes up with every build of the window.
    build: Cell<u64>,
    /// The window's clock when the tick is next due.
    due: Cell<f64>,
}

/// Where the foil is in its drift `t` seconds after it began: from 0 % 40 %
/// to 100 % 60 % and back, eased each way.
pub fn drift(t: f64) -> [f32; 2] {
    let t = if t.is_finite() { t.max(0.0) } else { 0.0 };
    let u = (t % (2.0 * DRIFT)) / DRIFT;
    let along = if u <= 1.0 { u } else { 2.0 - u } as f32;
    let k = Easing::EASE_IN_OUT.eval(along.clamp(0.0, 1.0));
    [k, 0.4 + 0.2 * k]
}

/// How much a star shows `t` seconds after its band came into view, with
/// `delay` ms of its own: lit until its delay is over, then from 0.15 to 1
/// and back, eased each way.
pub fn twinkle(t: f64, delay: f64) -> f32 {
    let t = if t.is_finite() { t } else { 0.0 };
    let since = t - delay / 1000.0;
    if since < 0.0 || !delay.is_finite() {
        return 1.0;
    }
    let u = (since % TWINKLE) / TWINKLE;
    let along = (if u <= 0.5 { u * 2.0 } else { 2.0 - u * 2.0 }) as f32;
    0.15 + 0.85 * Easing::EASE_IN_OUT.eval(along.clamp(0.0, 1.0))
}

impl Sheen {
    /// A build of the window begins: bands not drawn in it stop moving.
    pub fn begin_view(&self) {
        self.build.set(self.build.get().wrapping_add(1));
        // What this build draws is looked at in the turn after it.
        self.due.set(0.0);
    }

    /// The band `key`, made the first time it is drawn and again when it
    /// shows another picture out of a case: its upper picture and its
    /// stars' strengths. `None` past [`MAX_BANDS`] bands of this build: it
    /// has only its picture.
    fn band(
        &self,
        key: &str,
        look: &Look,
        picture: (&Pixels, Color),
        foil: bool,
        stars: &[Star],
    ) -> Option<(Pixels, Vec<Live<f32>>)> {
        let build = self.build.get();
        let mut bands = self.bands.borrow_mut();
        let at = match bands.iter().position(|b| b.key == key) {
            Some(at) => at,
            None => {
                if bands.iter().filter(|b| b.built == build).count() >= MAX_BANDS {
                    return None;
                }
                // Those of earlier builds make room, the oldest first.
                while bands.len() >= MAX_BANDS {
                    let at = bands.iter().position(|b| b.built != build)?;
                    bands.remove(at);
                }
                bands.push(Band::new(key, look, picture, foil, stars));
                bands.len() - 1
            }
        };
        let b = &mut bands[at];
        // Another theme is another ground.
        if b.look != *look || b.foil != foil || b.ground != picture.1 {
            *b = Band::new(key, look, picture, foil, stars);
        }
        b.built = build;
        // The painter may have forgotten the picture and made it again.
        b.picture = picture.0.clone();
        Some((
            b.over.clone(),
            b.stars.iter().map(|(live, _)| live.clone()).collect(),
        ))
    }

    /// How many bands of the last build move.
    pub fn moving(&self) -> usize {
        let build = self.build.get();
        self.bands
            .borrow()
            .iter()
            .filter(|b| b.built == build && (b.foil || !b.stars.is_empty()))
            .count()
    }

    /// The pointer moved on the band `key`, to `at` of `size` (points): the
    /// window's next turn shows it.
    pub fn point(&self, key: &str, at: [f32; 2], size: [f32; 2]) {
        let mut bands = self.bands.borrow_mut();
        let Some(b) = bands.iter_mut().find(|b| b.key == key) else {
            return;
        };
        let (w, h) = (size[0], size[1]);
        if !(w > 0.0 && h > 0.0 && at[0].is_finite() && at[1].is_finite()) {
            return;
        }
        b.at = [(at[0] / w).clamp(0.0, 1.0), (at[1] / h).clamp(0.0, 1.0)];
        b.point(true, Instant::now());
        drop(bands);
        *self.pointed.borrow_mut() = Some(key.to_owned());
        self.due.set(0.0);
    }

    /// The pointer left the band `key`: the gloss goes, the drift starts
    /// over.
    pub fn leave(&self, key: &str) {
        let now = Instant::now();
        if let Some(b) = self.bands.borrow_mut().iter_mut().find(|b| b.key == key) {
            b.point(false, now);
            b.drift_since = now;
        }
        let mut pointed = self.pointed.borrow_mut();
        if pointed.as_deref() == Some(key) {
            *pointed = None;
        }
        self.due.set(0.0);
    }

    /// Sets the drift, the gloss and the stars of every band in view, at
    /// `now`; with `still`, the poses they rest in. Says when it is due
    /// again: `None` when nothing moves.
    pub fn tick(&self, now: Instant, still: bool) -> Option<Duration> {
        let build = self.build.get();
        let pointed = self.pointed.borrow().clone();
        let mut next: Option<Duration> = None;
        let mut again = |after: Duration| next = Some(next.map_or(after, |n| n.min(after)));
        for b in self.bands.borrow_mut().iter_mut() {
            if b.built != build {
                continue;
            }
            let on = pointed.as_deref() == Some(b.key.as_str());
            let drifts = b.foil && !on && !still;
            let foil = b.foil.then(|| {
                if drifts {
                    drift(now.saturating_duration_since(b.drift_since).as_secs_f64())
                } else {
                    b.at
                }
            });
            let (gloss, fading) = b.gloss(now);
            let there = b.compose(foil, gloss);
            let t = now.saturating_duration_since(b.since);
            if fading {
                again(FADING);
            }
            if !there && (b.foil || b.gloss.2) && t < PATIENCE {
                again(WAITING);
            }
            for (live, delay) in &b.stars {
                live.set(if still {
                    1.0
                } else {
                    twinkle(t.as_secs_f64(), *delay)
                });
            }
            if drifts || (!still && !b.stars.is_empty()) {
                again(TICK);
            }
        }
        next
    }

    /// From the window's turn: the tick, when due, asked for once (Rune
    /// keeps every wake asked for). Nothing is built again.
    pub fn turn(&self, tx: &mut rune::Tx, clock: f64, still: bool) {
        if clock + 0.001 < self.due.get() {
            return;
        }
        match self.tick(Instant::now(), still) {
            Some(next) => {
                tx.wake_after(next);
                self.due.set(clock + next.as_secs_f64());
            }
            None => self.due.set(0.0),
        }
    }
}

/// What a band of `drawn` size lays over its `picture`, which stands on the
/// colour beside it, and moves: the foil
/// (`foil`) and the gloss (tiers above the commonest), burnt into a picture
/// of their own, and the stars (the rarest but metal), kept under `key`.
#[allow(clippy::too_many_arguments)]
pub fn layers(
    sheen: &Sheen,
    key: &str,
    look: &Look,
    picture: (&Pixels, Color),
    drawn: (f32, f32),
    foil: bool,
    stars: &[Star],
    on_media: Color,
) -> Vec<El> {
    let (w, h) = drawn;
    let gloss = look.tier >= 1;
    if !(foil || gloss || !stars.is_empty()) || !(w > 0.0 && h > 0.0) {
        return Vec::new();
    }
    let Some((over, lives)) = sheen.band(key, look, picture, foil, stars) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if foil || gloss {
        out.push(
            el().absolute(0.0, 0.0)
                .size(w, h)
                .pixels_fit(&over, SurfaceFit::Fill),
        );
    }
    for (star, live) in stars.iter().zip(&lives) {
        out.push(
            text(star.sign.to_string())
                // A line as high as its letters, as the web client's is
                // (`line-height: 1`): the letter hangs from its place.
                .font(TEXT_S.mono().lh(FS_S))
                .color(on_media)
                .nowrap()
                .absolute(star.x as f32 / 100.0 * w, star.y as f32 / 100.0 * h)
                .live_opacity(live),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture made already: 30 by 10 of one colour.
    fn picture() -> Pixels {
        let p = Pixels::new();
        p.set(30, 10, [100, 80, 60, 255].repeat(300));
        p
    }

    fn over(sheen: &Sheen, i: usize) -> Option<Vec<u8>> {
        sheen.bands.borrow()[i].over.to_rgba().map(|p| p.2)
    }

    /// The picture with its foil lying at `at`, and `seen` of the gloss.
    fn laid(tier: usize, foil: [f32; 2], gloss: ([f32; 2], f32)) -> Vec<u8> {
        let (w, h, mut rgba) = picture().to_rgba().unwrap();
        skin::lay_foil(&mut rgba, w, h, foil, skin::foil_strength(tier));
        skin::lay_gloss(&mut rgba, w, h, gloss.0, gloss.1);
        rgba
    }

    #[test]
    fn the_foil_drifts_there_and_back() {
        assert_eq!(drift(0.0), [0.0, 0.4]);
        let there = drift(DRIFT);
        assert!((there[0] - 1.0).abs() < 1e-4 && (there[1] - 0.6).abs() < 1e-4);
        let back = drift(2.0 * DRIFT);
        assert!(back[0].abs() < 1e-4);
        // Halfway each way, eased: the middle.
        let mid = drift(DRIFT / 2.0);
        assert!((mid[0] - 0.5).abs() < 0.01);
        assert_eq!(drift(DRIFT * 0.25), drift(DRIFT * 1.75));
        // Whatever the clock says.
        for t in [f64::NAN, -5.0, f64::INFINITY, 1e300] {
            let p = drift(t);
            assert!(p.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v)));
        }
    }

    #[test]
    fn a_star_waits_for_its_turn_then_twinkles() {
        assert_eq!(twinkle(0.5, 1000.0), 1.0);
        assert!((twinkle(1.0, 1000.0) - 0.15).abs() < 1e-4);
        assert!((twinkle(1.0 + TWINKLE / 2.0, 1000.0) - 1.0).abs() < 1e-4);
        assert!((twinkle(1.0 + TWINKLE, 1000.0) - 0.15).abs() < 1e-3);
        for t in [f64::NAN, -1.0, 1e300] {
            let v = twinkle(t, 100.0);
            assert!((0.15..=1.0).contains(&v));
        }
        assert_eq!(twinkle(3.0, f64::NAN), 1.0);
    }

    #[test]
    fn bands_move_while_in_view_and_never_more_than_their_share() {
        let sheen = Sheen::default();
        let look = Look::of_item(4, 0xdead_beef, 500).unwrap();
        let stars = skin::stars(&look.seed, STARS);
        let under = picture();
        let draw = |key: &str, look: &Look, under: &Pixels| {
            let under = (under, Color::WHITE);
            layers(
                &sheen,
                key,
                look,
                under,
                (300.0, 96.0),
                true,
                &stars,
                Color::WHITE,
            )
        };
        sheen.begin_view();
        for i in 0..MAX_BANDS + 3 {
            // Past the share, a band has nothing that moves.
            assert_eq!(
                draw(&format!("b{i}"), &look, &under).is_empty(),
                i >= MAX_BANDS,
                "{i}"
            );
        }
        assert_eq!(sheen.moving(), MAX_BANDS);
        let now = Instant::now();
        assert_eq!(sheen.tick(now, false), Some(TICK));
        // Still: everything at rest, nothing due.
        assert_eq!(sheen.tick(now, true), None);
        assert_eq!(over(&sheen, 0), Some(laid(4, REST, (REST, 0.0))));
        assert!(
            sheen.bands.borrow()[0]
                .stars
                .iter()
                .all(|s| s.0.get() == 1.0)
        );
        // A build without them: nothing moves, nothing wakes the window.
        sheen.begin_view();
        assert_eq!(sheen.moving(), 0);
        assert_eq!(sheen.tick(now, false), None);
        // The pointer on one: the gloss comes and the foil follows it.
        sheen.begin_view();
        draw("b0", &look, &under);
        sheen.point("b0", [300.0, 96.0], [300.0, 96.0]);
        let now = Instant::now();
        assert_eq!(sheen.tick(now, false), Some(FADING));
        let later = now + Duration::from_secs(3);
        assert_eq!(sheen.tick(later, false), Some(TICK));
        let corner = [1.0, 1.0];
        assert_eq!(over(&sheen, 0), Some(laid(4, corner, (corner, 1.0))));
        // Ticks leave a pointed foil where the pointer put it.
        sheen.tick(later + Duration::from_secs(3), false);
        assert_eq!(over(&sheen, 0), Some(laid(4, corner, (corner, 1.0))));
        // It leaves: the gloss goes; with less motion the foil stays there,
        // else it drifts from its start.
        sheen.leave("b0");
        assert!(sheen.pointed.borrow().is_none());
        let since = sheen.bands.borrow()[0].drift_since;
        assert_eq!(sheen.tick(since + Duration::from_secs(1), true), None);
        assert_eq!(over(&sheen, 0), Some(laid(4, corner, (corner, 0.0))));
        assert_eq!(
            sheen.tick(since + Duration::from_secs(1), false),
            Some(TICK)
        );
        assert_eq!(over(&sheen, 0), Some(laid(4, drift(1.0), (corner, 0.0))));
        // Whatever the pointer says.
        sheen.point("b0", [f32::NAN, 0.0], [300.0, 96.0]);
        sheen.point("b0", [5.0, 5.0], [0.0, -1.0]);
        sheen.point("nobody", [5.0, 5.0], [300.0, 96.0]);
        assert!(sheen.pointed.borrow().is_none());
        // The same place shows another item: its own foil and stars.
        let other = Look::of_item(3, 7, 500).unwrap();
        sheen.begin_view();
        draw("b0", &other, &under);
        assert_eq!(sheen.tick(Instant::now(), true), None);
        assert_eq!(over(&sheen, 0), Some(laid(3, REST, (REST, 0.0))));
        assert!(sheen.bands.borrow().len() <= MAX_BANDS);
    }

    #[test]
    fn what_is_seen_through_stands_on_the_ground() {
        let mut rgba = vec![200, 100, 0, 255, 200, 100, 0, 51, 9, 9, 9, 0];
        stand(&mut rgba, rgb(0x0a141e));
        assert_eq!(rgba, [200, 100, 0, 255, 48, 36, 24, 255, 10, 20, 30, 255]);
    }

    #[test]
    fn a_band_waits_for_its_picture_but_not_for_ever() {
        let sheen = Sheen::default();
        let look = Look::of_item(3, 7, 500).unwrap();
        let empty = Pixels::new();
        sheen.begin_view();
        layers(
            &sheen,
            "a",
            &look,
            (&empty, Color::WHITE),
            (300.0, 96.0),
            true,
            &[],
            Color::WHITE,
        );
        let since = sheen.bands.borrow()[0].since;
        assert_eq!(sheen.tick(since, true), Some(WAITING));
        assert_eq!(over(&sheen, 0), None);
        assert_eq!(sheen.tick(since + PATIENCE, true), None);
        empty.set(30, 10, [100, 80, 60, 255].repeat(300));
        assert_eq!(sheen.tick(since, true), None);
        assert_eq!(over(&sheen, 0), Some(laid(3, REST, (REST, 0.0))));
    }

    #[test]
    fn a_band_of_the_commonest_tier_has_nothing_over_it() {
        let sheen = Sheen::default();
        let under = picture();
        sheen.begin_view();
        let draw = |key: &str, tier: u32| {
            let look = Look::of_item(tier, 1, 500).unwrap();
            layers(
                &sheen,
                key,
                &look,
                (&under, Color::WHITE),
                (300.0, 96.0),
                false,
                &[],
                Color::WHITE,
            )
            .len()
        };
        assert_eq!(draw("g", 0), 0);
        assert_eq!(sheen.moving(), 0);
        // The gloss alone, which moves only with the pointer.
        assert_eq!(draw("h", 1), 1);
        assert_eq!(sheen.moving(), 0);
        assert_eq!(sheen.tick(Instant::now(), false), None);
        assert_eq!(over(&sheen, 0).unwrap_or_default().len(), 0);
    }
}
