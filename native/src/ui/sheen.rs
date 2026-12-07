//! What lies over a picture out of a case and moves, as `SkinBand.svelte`
//! has it: the gloss that follows the pointer, the foil that drifts while
//! nothing points at it and follows the pointer when something does, and
//! the stars of the rarest tier, each twinkling in its own time.
//!
//! None of it builds the window again. Each band that moves has a few of
//! Rune's live values ([`Lives`]); the pointer sets them as it moves, and
//! one tick of the window's own ([`TICK`], ten times a second) sets the
//! drift and the stars. The tick runs only while such a band is in the
//! view last built, the window is the one in front and nobody asks for
//! less motion; otherwise everything stands where the web client's rests
//! (the foil at 30 % 50 %, the stars lit) and nothing wakes the window.
//! At most [`MAX_BANDS`] bands move at once; one past them stands still.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use rune::{Color, Easing, El, Live, Spring, el, text};

use super::theme::*;
use crate::skin::{Look, Star};

/// How often the drift and the stars are set: often enough for a drift of
/// nine seconds and a twinkle of 2.6, seldom enough to cost little. Each
/// is a frame of the window: on a processor that draws it (Vulkan in
/// software), some 20 ms of it (`RELEASE.md`, "What it costs").
pub const TICK: Duration = Duration::from_millis(100);
/// Bands that move at once (a card, the prize, the item chosen and the
/// collection's own card are four).
pub const MAX_BANDS: usize = 8;
/// One way of the foil's drift, in seconds (`drift 9s alternate`).
const DRIFT: f64 = 9.0;
/// A star's twinkle, in seconds (`twinkle 2.6s`).
const TWINKLE: f64 = 2.6;
/// Stars of a band of the rarest tier (`stars(seed)`).
pub const STARS: usize = 16;
/// Where the foil rests while it does not drift (`--px`, `--py`).
const REST: [f32; 2] = [0.3, 0.5];

/// The foil's colours (`FOIL` in `skin.ts`), one period of them, the first
/// again at its end.
const FOIL: [u32; 8] = [
    0xff5f6d, 0xffc371, 0xf9f871, 0x6ff7b4, 0x5ecbff, 0x9d7bff, 0xff7bd5, 0xff5f6d,
];
/// The foil's angle (115°) and how much of it shows: the web burns it into
/// the picture (`color-dodge`) at 0.2, and at 0.1 on the night sky of the
/// rarest; Rune lays it over, which shows more of it at the same strength.
const FOIL_TURN: f32 = 115.0;
const FOIL_ALPHA: [f32; 2] = [0.13, 0.07];
/// The gloss: white at its middle (0.55 in the web's `overlay`, which
/// lightens about half as much as laid over), gone at 55 % of the way to
/// the farthest corner.
const GLOSS_ALPHA: f32 = 0.3;
const GLOSS_REACH: f32 = 0.55;

/// The live values of one band.
pub struct Lives {
    /// The gloss: where its middle is (points from the band's corner), how
    /// far it reaches (a scale of its largest), and how much it shows.
    gloss_at: Live<[f32; 2]>,
    gloss_reach: Live<f32>,
    gloss_seen: Live<f32>,
    /// Where the foil lies (points from the band's corner).
    foil: Live<[f32; 2]>,
    /// How much each star shows.
    stars: Vec<Live<f32>>,
}

impl Lives {
    fn new(w: f32, h: f32) -> Lives {
        Lives {
            gloss_at: Live::new([w / 2.0, h / 2.0]),
            gloss_reach: Live::new(1.0),
            gloss_seen: Live::new(0.0),
            foil: Live::new(foil_at(w, h, REST)),
            stars: (0..STARS).map(|_| Live::new(1.0)).collect(),
        }
    }
}

/// A band that moves, as the view last built drew it.
struct Band {
    key: String,
    lives: Rc<Lives>,
    w: f32,
    h: f32,
    /// What of it moves: its foil, its stars (their delays, in ms).
    foil: bool,
    stars: Vec<f64>,
    /// The build it was last drawn in.
    built: u64,
    /// When it came into view, and when its drift last started (it starts
    /// over when the pointer leaves it, as the web's animation does).
    since: Instant,
    drift_since: Instant,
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

/// Where the foil lies for the pointer at `p` (parts of the band, 0 to 1):
/// a sheet three times the band, as `background-size: 300%` and
/// `background-position: p` place it.
pub fn foil_at(w: f32, h: f32, p: [f32; 2]) -> [f32; 2] {
    let p = p.map(|v| {
        if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.5
        }
    });
    [-2.0 * w * p[0], -2.0 * h * p[1]]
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

/// The gloss's reach for the pointer at `at` (points): 55 % of the way to
/// the band's farthest corner, as `radial-gradient(circle at …)` sizes it.
pub fn reach(w: f32, h: f32, at: [f32; 2]) -> f32 {
    let x = at[0].clamp(0.0, w.max(0.0));
    let y = at[1].clamp(0.0, h.max(0.0));
    let far = x.max(w - x).hypot(y.max(h - y));
    let r = GLOSS_REACH * far;
    if r.is_finite() { r.max(1.0) } else { 1.0 }
}

/// The stops of the foil over its sheet (`repeating-linear-gradient` with
/// its colours over seven tenths of the way, again after that).
pub fn foil_stops(alpha: f32) -> Vec<(f32, Color)> {
    let mut out = Vec::with_capacity(11);
    for k in 0..11usize {
        let at = k as f32 * 0.1;
        out.push((at, rgb(FOIL[k % 7]).alpha(alpha)));
    }
    out
}

impl Sheen {
    /// A build of the window begins: bands not drawn in it stop moving.
    pub fn begin_view(&self) {
        self.build.set(self.build.get().wrapping_add(1));
    }

    /// The live values of the band `key`, drawn `w` by `h`, made the first
    /// time it is drawn. `None` past [`MAX_BANDS`] bands of this build: it
    /// stands still.
    fn lives(&self, key: &str, w: f32, h: f32, foil: bool, stars: &[Star]) -> Option<Rc<Lives>> {
        let build = self.build.get();
        let mut bands = self.bands.borrow_mut();
        if let Some(b) = bands.iter_mut().find(|b| b.key == key) {
            if b.built != build {
                b.built = build;
            }
            if (b.w, b.h) != (w, h) {
                (b.w, b.h) = (w, h);
            }
            return Some(b.lives.clone());
        }
        if bands.iter().filter(|b| b.built == build).count() >= MAX_BANDS {
            return None;
        }
        // Those of earlier builds make room, the oldest first.
        while bands.len() >= MAX_BANDS {
            let Some(at) = bands.iter().position(|b| b.built != build) else {
                return None;
            };
            bands.remove(at);
        }
        let lives = Rc::new(Lives::new(w, h));
        let now = Instant::now();
        bands.push(Band {
            key: key.to_owned(),
            lives: lives.clone(),
            w,
            h,
            foil,
            stars: stars.iter().map(|s| s.delay).collect(),
            built: build,
            since: now,
            drift_since: now,
        });
        Some(lives)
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

    /// The pointer moved on the band `key`, to `at` of `size` (points).
    pub fn point(&self, key: &str, at: [f32; 2], size: [f32; 2]) {
        let bands = self.bands.borrow();
        let Some(b) = bands.iter().find(|b| b.key == key) else {
            return;
        };
        let (w, h) = (size[0], size[1]);
        if !(w > 0.0 && h > 0.0 && at[0].is_finite() && at[1].is_finite()) {
            return;
        }
        let at = [at[0].clamp(0.0, w), at[1].clamp(0.0, h)];
        b.lives.gloss_at.set(at);
        b.lives.gloss_reach.set(reach(w, h, at) / reach_most(w, h));
        b.lives.gloss_seen.set(1.0);
        if b.foil {
            b.lives.foil.set(foil_at(w, h, [at[0] / w, at[1] / h]));
        }
        drop(bands);
        *self.pointed.borrow_mut() = Some(key.to_owned());
    }

    /// The pointer left the band `key`: the gloss goes, the drift starts
    /// over.
    pub fn leave(&self, key: &str) {
        let mut bands = self.bands.borrow_mut();
        if let Some(b) = bands.iter_mut().find(|b| b.key == key) {
            b.lives.gloss_seen.set(0.0);
            b.drift_since = Instant::now();
        }
        drop(bands);
        let mut pointed = self.pointed.borrow_mut();
        if pointed.as_deref() == Some(key) {
            *pointed = None;
        }
    }

    /// Sets the drift and the stars of every band in view, at `now`; with
    /// `still`, the poses they rest in. Says when it is due again: `None`
    /// when nothing moves.
    pub fn tick(&self, now: Instant, still: bool) -> Option<Duration> {
        let build = self.build.get();
        let pointed = self.pointed.borrow().clone();
        let mut any = false;
        for b in self.bands.borrow().iter() {
            if b.built != build {
                continue;
            }
            let on = pointed.as_deref() == Some(b.key.as_str());
            if b.foil && !on {
                let p = if still {
                    REST
                } else {
                    drift(now.saturating_duration_since(b.drift_since).as_secs_f64())
                };
                b.lives.foil.set(foil_at(b.w, b.h, p));
                any |= !still;
            }
            let t = now.saturating_duration_since(b.since).as_secs_f64();
            for (live, delay) in b.lives.stars.iter().zip(&b.stars) {
                live.set(if still { 1.0 } else { twinkle(t, *delay) });
                any |= !still;
            }
        }
        any.then_some(TICK)
    }

    /// From the window's turn: the tick, when due, asked for once (Rune
    /// keeps every wake asked for). Only live values change.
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

/// The largest the gloss reaches on a band: from a corner to the other.
fn reach_most(w: f32, h: f32) -> f32 {
    (GLOSS_REACH * w.max(0.0).hypot(h.max(0.0))).max(1.0)
}

/// What a band of `drawn` size lays over its picture and moves: the foil
/// (`foil`), the gloss (tiers above the commonest) and the stars (the
/// rarest but metal), bound to the live values of `key`. `moves`: whether
/// the drift and the stars may move (not with less motion, nor with the
/// window behind others: then they rest, as the tick leaves them).
#[allow(clippy::too_many_arguments)]
pub fn layers(
    sheen: &Sheen,
    key: &str,
    look: &Look,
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
    let Some(lives) = sheen.lives(key, w, h, foil, stars) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if foil {
        let alpha = FOIL_ALPHA[usize::from(look.tier >= 4)];
        out.push(
            el().absolute(0.0, 0.0)
                .size(3.0 * w, 3.0 * h)
                .linear_gradient(FOIL_TURN.to_radians(), foil_stops(alpha))
                .live_offset(&lives.foil),
        );
    }
    if gloss {
        let most = reach_most(w, h);
        out.push(
            el().absolute(-most, -most)
                .size(2.0 * most, 2.0 * most)
                .radial_gradient(
                    [0.5, 0.5],
                    most,
                    [
                        (0.0, Color::WHITE.alpha(GLOSS_ALPHA)),
                        (1.0, Color::WHITE.alpha(0.0)),
                    ],
                )
                .live_offset(&lives.gloss_at)
                .live_scale(&lives.gloss_reach)
                .live_opacity(lives.gloss_seen.smooth(Spring::new(0.2, 0.0))),
        );
    }
    for (star, live) in stars.iter().zip(&lives.stars) {
        out.push(
            text(star.sign.to_string())
                .font(TEXT_S.mono())
                .color(on_media)
                .nowrap()
                .absolute(
                    (star.x as f32 / 100.0 * w).round(),
                    (star.y as f32 / 100.0 * h).round(),
                )
                .live_opacity(live),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_foil_drifts_there_and_back_and_rests_where_the_web_rests_it() {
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
        // A sheet three times the band, placed as `background-position`.
        assert_eq!(foil_at(300.0, 96.0, [0.0, 0.0]), [0.0, 0.0]);
        assert_eq!(foil_at(300.0, 96.0, [1.0, 1.0]), [-600.0, -192.0]);
        assert_eq!(foil_at(300.0, 96.0, REST), [-180.0, -96.0]);
        assert_eq!(foil_at(300.0, 96.0, [f32::NAN, 9.0]), [-300.0, -192.0]);
        let stops = foil_stops(0.1);
        assert_eq!(stops.len(), 11);
        assert_eq!(stops[0].1, stops[7].1);
        assert_eq!(stops[10].1, stops[3].1);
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
    fn the_gloss_reaches_as_far_as_a_browser_draws_it() {
        // From the middle, 55 % of the way to a corner; from a corner, of
        // the way to the other.
        assert!((reach(300.0, 96.0, [150.0, 48.0]) - 0.55 * 150f32.hypot(48.0)).abs() < 1e-3);
        assert!((reach(300.0, 96.0, [0.0, 0.0]) - reach_most(300.0, 96.0)).abs() < 1e-3);
        assert!(reach(300.0, 96.0, [f32::NAN, 1e30]).is_finite());
        assert_eq!(reach(0.0, 0.0, [0.0, 0.0]), 1.0);
    }

    #[test]
    fn bands_move_while_in_view_and_never_more_than_their_share() {
        let sheen = Sheen::default();
        let look = Look::of_item(4, 0xdead_beef, 500).unwrap();
        let stars = crate::skin::stars(&look.seed, STARS);
        sheen.begin_view();
        for i in 0..MAX_BANDS + 3 {
            let drawn = layers(
                &sheen,
                &format!("b{i}"),
                &look,
                (300.0, 96.0),
                true,
                &stars,
                Color::WHITE,
            );
            // Past the share, a band has nothing that moves.
            assert_eq!(drawn.is_empty(), i >= MAX_BANDS, "{i}");
        }
        assert_eq!(sheen.moving(), MAX_BANDS);
        let now = Instant::now();
        assert_eq!(sheen.tick(now, false), Some(TICK));
        // Still: everything at rest, nothing due.
        assert_eq!(sheen.tick(now, true), None);
        {
            let bands = sheen.bands.borrow();
            assert_eq!(bands[0].lives.foil.get(), foil_at(300.0, 96.0, REST));
            assert!(bands[0].lives.stars.iter().all(|s| s.get() == 1.0));
        }
        // A build without them: nothing moves, nothing wakes the window.
        sheen.begin_view();
        assert_eq!(sheen.moving(), 0);
        assert_eq!(sheen.tick(now, false), None);
        // The pointer on one: the gloss shows and the foil follows it.
        sheen.begin_view();
        layers(
            &sheen,
            "b0",
            &look,
            (300.0, 96.0),
            true,
            &stars,
            Color::WHITE,
        );
        sheen.point("b0", [300.0, 96.0], [300.0, 96.0]);
        {
            let bands = sheen.bands.borrow();
            assert_eq!(bands[0].lives.gloss_seen.get(), 1.0);
            assert_eq!(bands[0].lives.foil.get(), [-600.0, -192.0]);
        }
        // Ticks leave a pointed foil where the pointer put it.
        sheen.tick(now + Duration::from_secs(3), false);
        assert_eq!(sheen.bands.borrow()[0].lives.foil.get(), [-600.0, -192.0]);
        sheen.leave("b0");
        assert_eq!(sheen.bands.borrow()[0].lives.gloss_seen.get(), 0.0);
        assert!(sheen.pointed.borrow().is_none());
        // Whatever the pointer says.
        sheen.point("b0", [f32::NAN, 0.0], [300.0, 96.0]);
        sheen.point("b0", [5.0, 5.0], [0.0, -1.0]);
        sheen.point("nobody", [5.0, 5.0], [300.0, 96.0]);
        assert!(sheen.bands.borrow().len() <= MAX_BANDS);
    }

    #[test]
    fn a_band_of_the_commonest_tier_has_nothing_over_it() {
        let sheen = Sheen::default();
        sheen.begin_view();
        let grey = Look::of_item(0, 1, 500).unwrap();
        assert!(layers(&sheen, "g", &grey, (300.0, 96.0), false, &[], Color::WHITE).is_empty());
        assert_eq!(sheen.moving(), 0);
        let green = Look::of_item(1, 1, 500).unwrap();
        // The gloss alone, which moves only with the pointer.
        assert_eq!(
            layers(&sheen, "h", &green, (300.0, 96.0), false, &[], Color::WHITE).len(),
            1
        );
        assert_eq!(sheen.moving(), 0);
        assert_eq!(sheen.tick(Instant::now(), false), None);
    }
}
