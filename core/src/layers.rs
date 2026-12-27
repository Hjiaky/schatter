//! Which size of someone's screen or camera to ask for (feature
//! `simulcast`): what its place on the screen has use for, no more than
//! this client's line carries, or what the person chose.
//!
//! The web client decides the same way by the same numbers
//! (`client/src/lib/layers.ts`); a change here is a change there.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::wire::{Layer, Video};

/// What a person chose for one picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Choice {
    /// What fits its place and the line.
    #[default]
    Auto,
    /// Always the large one, whatever becomes of it.
    Large,
    /// Always the small one, which takes the least.
    Small,
}

/// The largest layer a picture `height` pixels high on the screen (points
/// times scale) has use for. A camera's layers are some 180, 360 and 720
/// lines high; a screen's are the whole and the half, and as text is not to
/// be read off the half, that is for tiles that are thumbnails anyway.
/// `now`: the one it has, which it keeps while the height is only a little
/// off, so that a window being pulled at does not go back and forth.
pub fn for_height(kind: Video, height: f32, now: Option<Layer>) -> Layer {
    let past = |edge: f32, below: Layer| {
        // Above the edge by a tenth to leave what is below it.
        let edge = if now.is_some_and(|now| now <= below) {
            edge * 1.1
        } else {
            edge
        };
        height > edge
    };
    match kind {
        Video::Screen if past(360.0, Layer::Low) => Layer::High,
        Video::Screen => Layer::Low,
        Video::Camera if past(400.0, Layer::Mid) => Layer::High,
        Video::Camera if past(200.0, Layer::Low) => Layer::Mid,
        Video::Camera => Layer::Low,
    }
}

/// The layer to ask for.
pub fn ask(kind: Video, choice: Choice, fits: Layer, line: Layer) -> Layer {
    match choice {
        Choice::Large => Layer::High,
        Choice::Small => Layer::Low,
        Choice::Auto => match kind {
            // There is nothing between.
            Video::Screen if fits.min(line) < Layer::High => Layer::Low,
            Video::Screen => Layer::High,
            Video::Camera => fits.min(line),
        },
    }
}

/// Of a thousand packets, how many may be missed before the line is short,
/// and below how many it is fine.
const LOST_BAD: u16 = 80;
const LOST_FINE: u16 = 20;
/// How much longer than at best the way there and back may take, in
/// milliseconds: packets that wait in a queue on the way.
const LATE_BAD: u32 = 400;
const LATE_FINE: u32 = 150;
/// For how long it has to be short before less is asked for. After a
/// change that is given time to show.
const BAD_FOR: Duration = Duration::from_millis(1500);
const SETTLES: Duration = Duration::from_secs(4);
/// For how long it has to be fine before more is asked for again; twice as
/// long each time that was too early, up to the longest.
const FINE_FOR: Duration = Duration::from_secs(10);
const FINE_FOR_MOST: Duration = Duration::from_secs(240);
/// Short again this soon after more was asked for: that was too early.
const TOO_EARLY: Duration = Duration::from_secs(20);
/// The shortest way there and back is the shortest of the last one to two of
/// these. A line can go another, longer way from one moment to the next, and
/// what it was once is then nothing to hold it to for good.
const BEST_OF: Duration = Duration::from_secs(60);

/// What this client's line carries, as far as its own measurements say: one
/// for the whole connection, since all pictures come over the same line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    most: Layer,
    bad_since: Option<Instant>,
    fine_since: Option<Instant>,
    /// When it last changed, and whether that was up.
    changed: Option<(Instant, bool)>,
    wait: Duration,
    /// The shortest way there and back: since when, and of the time before
    /// that.
    best: Option<(Instant, u32)>,
    best_before: Option<u32>,
}

impl Default for Line {
    fn default() -> Self {
        Self {
            most: Layer::High,
            bad_since: None,
            fine_since: None,
            changed: None,
            wait: FINE_FOR,
            best: None,
            best_before: None,
        }
    }
}

impl Line {
    /// The largest layer to ask for.
    pub fn most(&self) -> Layer {
        self.most
    }

    /// The shortest way there and back lately ([`BEST_OF`]), now that `rtt`
    /// was measured.
    fn best(&mut self, now: Instant, rtt: u32) -> u32 {
        let (since, best) = match self.best {
            Some((since, best)) if now.saturating_duration_since(since) < BEST_OF => {
                (since, best.min(rtt))
            }
            before => {
                self.best_before = before.map(|(_, best)| best);
                (now, rtt)
            }
        };
        self.best = Some((since, best));
        self.best_before.map_or(best, |before| before.min(best))
    }

    /// One more measurement at `now`: of a thousand packets sent to this
    /// client, how many were missed, and how long the way there and back
    /// takes. `None` for what was not measured. Returns whether
    /// [`Line::most`] changed.
    pub fn read(&mut self, now: Instant, lost: Option<u16>, rtt_ms: Option<u32>) -> bool {
        let late = rtt_ms.map_or(0, |rtt| rtt.saturating_sub(self.best(now, rtt)));
        let lost = lost.unwrap_or(0);
        let bad = lost >= LOST_BAD || late >= LATE_BAD;
        let fine = lost < LOST_FINE && late < LATE_FINE;
        let since = |at: Instant| now.saturating_duration_since(at);
        self.bad_since = bad.then(|| self.bad_since.unwrap_or(now));
        self.fine_since = fine.then(|| self.fine_since.unwrap_or(now));

        let settling = self.changed.is_some_and(|(at, _)| since(at) < SETTLES);
        if let Some(at) = self.bad_since
            && since(at) >= BAD_FOR
            && !settling
            && self.most > Layer::Low
        {
            self.wait = match self.changed {
                Some((at, true)) if since(at) < TOO_EARLY => (self.wait * 2).min(FINE_FOR_MOST),
                // Up for long: what was short then is over.
                Some((_, true)) => FINE_FOR,
                _ => self.wait,
            };
            self.most = if self.most == Layer::High {
                Layer::Mid
            } else {
                Layer::Low
            };
            self.changed = Some((now, false));
            self.bad_since = None;
            return true;
        }
        if let Some(at) = self.fine_since
            && since(at) >= self.wait
            && self.most < Layer::High
        {
            self.most = if self.most == Layer::Low {
                Layer::Mid
            } else {
                Layer::High
            };
            self.changed = Some((now, true));
            self.fine_since = Some(now);
            return true;
        }
        false
    }
}

/// Why a picture is not in the size that was wished for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// This client's own line is slow.
    Line,
    /// The large one does not arrive from who sends it.
    Sender,
    /// The small one does not, which was chosen or is all the line carries:
    /// they get the large one, and with it more data than they wished for.
    Large,
}

/// What a person is told of a watched picture's size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SizeSeen {
    /// It comes in several: there is something to choose.
    pub several: bool,
    pub choice: Choice,
    pub why: Option<Why>,
}

/// For how long a size that was asked for may be on its way before it is
/// said that it does not come.
const COMES_WITHIN: Duration = Duration::from_secs(5);
/// How long after a refusal another size is asked for again: twice as long
/// each time that is refused too, up to the longest, and after a time without
/// one as at first.
const AGAIN: Duration = Duration::from_secs(2);
const AGAIN_MOST: Duration = Duration::from_secs(30);
const FORGIVEN: Duration = Duration::from_secs(60);
/// Choices kept: more people than one watches in an evening.
const MAX_CHOICES: usize = 256;

/// One picture that is watched.
#[derive(Debug)]
struct One {
    kind: Video,
    user: String,
    fits: Layer,
    asked: Layer,
    asked_at: Instant,
    shown: Option<(Layer, Vec<Layer>)>,
    /// The server refused what was asked and has not sent a picture in any
    /// size yet: perhaps it would not have this client watch at all. Nothing
    /// is asked for then, since asking for a size is asking to watch.
    refused: bool,
    /// Another size was refused: when one is asked for again. Until then it
    /// is not known which one the server holds to, as it does not say which
    /// of several requests it refused.
    again: Option<Instant>,
    /// When the last refusal came, and how long was waited after it.
    waited: Option<(Instant, Duration)>,
    told: SizeSeen,
}

/// The pictures that are watched and the size each is asked for in, by a
/// name the application gives them. It holds one for each [`Sizes::begin`]
/// that no [`Sizes::end`] followed: as many as are watched.
#[derive(Debug, Default)]
pub struct Sizes {
    line: Line,
    of: HashMap<String, One>,
    choices: HashMap<String, Choice>,
}

impl Sizes {
    fn choice(&self, key: &str) -> Choice {
        self.choices.get(key).copied().unwrap_or_default()
    }

    /// Nothing is watched any more, and the next connection's line is
    /// another. What was chosen stays, for as long as the program runs.
    pub fn clear(&mut self) {
        self.of.clear();
        self.line = Line::default();
    }

    pub fn is_empty(&self) -> bool {
        self.of.is_empty()
    }

    pub fn keys(&self) -> Vec<String> {
        self.of.keys().cloned().collect()
    }

    /// The size to ask for as a picture begins to be watched.
    pub fn begin(&mut self, key: &str, kind: Video, user: &str, now: Instant) -> Layer {
        // Its place is drawn only after this: guessed until then, as a
        // stage lays it out.
        let screens = self.of.values().any(|one| one.kind == Video::Screen);
        let fits = match (kind, self.of.len()) {
            (Video::Screen, _) => Layer::High,
            _ if screens => Layer::Low,
            (Video::Camera, 0) => Layer::High,
            (Video::Camera, 1..=3) => Layer::Mid,
            (Video::Camera, _) => Layer::Low,
        };
        let asked = ask(kind, self.choice(key), fits, self.line.most());
        let one = One {
            kind,
            user: user.to_owned(),
            fits,
            asked,
            asked_at: now,
            shown: None,
            refused: false,
            again: None,
            waited: None,
            told: SizeSeen::default(),
        };
        self.of.insert(key.to_owned(), one);
        asked
    }

    pub fn end(&mut self, key: &str) {
        self.of.remove(key);
    }

    pub fn choose(&mut self, key: &str, choice: Choice) {
        if choice == Choice::Auto {
            self.choices.remove(key);
        } else if self.choices.len() < MAX_CHOICES || self.choices.contains_key(key) {
            self.choices.insert(key.to_owned(), choice);
        }
    }

    /// A picture is drawn `height` of the screen's pixels high.
    pub fn place(&mut self, key: &str, height: f32) {
        if let Some(one) = self.of.get_mut(key) {
            one.fits = for_height(one.kind, height, Some(one.fits));
        }
    }

    /// The server says which size is sent now, and which there are.
    pub fn shown(&mut self, key: &str, layer: Layer, layers: &[Layer]) {
        if let Some(one) = self.of.get_mut(key) {
            one.shown = Some((layer, layers.to_vec()));
            one.refused = false;
        }
    }

    /// The server would not hear of another size of a picture of `user`
    /// just now, or of our watching it. It is asked for again a little later,
    /// where it is known that we do watch: whether it was refused before or
    /// after the first word on what is sent.
    pub fn refused(&mut self, user: &str, now: Instant) {
        for one in self.of.values_mut().filter(|one| one.user == user) {
            one.refused |= one.shown.is_none();
            // Asked for before the last refusal came, and refused with it.
            if one.again.is_some() {
                continue;
            }
            let wait = match one.waited {
                Some((at, wait)) if now.saturating_duration_since(at) < FORGIVEN => {
                    (wait * 2).min(AGAIN_MOST)
                }
                _ => AGAIN,
            };
            one.waited = Some((now, wait));
            one.again = now.checked_add(wait);
        }
    }

    /// One more measurement of the line ([`Line::read`]).
    pub fn measured(&mut self, now: Instant, lost: Option<u16>, rtt_ms: Option<u32>) -> bool {
        self.line.read(now, lost, rtt_ms)
    }

    /// Whether a picture is to be asked for in another size now: whose,
    /// which of theirs, and in which.
    pub fn asks(&mut self, key: &str, now: Instant) -> Option<(String, Video, Layer)> {
        let choice = self.choice(key);
        let most = self.line.most();
        let one = self.of.get_mut(key)?;
        let layer = ask(one.kind, choice, one.fits, most);
        if one.refused || one.again.map_or(layer == one.asked, |at| now < at) {
            return None;
        }
        one.again = None;
        (one.asked, one.asked_at) = (layer, now);
        Some((one.user.clone(), one.kind, layer))
    }

    /// What the person is to be told of a picture, where that is news.
    pub fn news(&mut self, key: &str, now: Instant) -> Option<SizeSeen> {
        let choice = self.choice(key);
        let one = self.of.get_mut(key)?;
        let seen = SizeSeen {
            several: one.shown.as_ref().is_some_and(|(_, all)| all.len() > 1),
            choice,
            why: one.why(choice, now),
        };
        (seen != one.told).then(|| {
            one.told = seen;
            seen
        })
    }
}

impl One {
    fn why(&self, choice: Choice, now: Instant) -> Option<Why> {
        let (layer, all) = self.shown.as_ref()?;
        // Of what the server would not hear of nobody's line is to blame.
        if all.len() < 2 || self.again.is_some() {
            return None;
        }
        let late = now.saturating_duration_since(self.asked_at) >= COMES_WITHIN;
        // What there is of a size: it, or the next larger.
        let there = |of: Layer| all.iter().filter(|l| **l >= of).min().unwrap_or(layer);
        // Less was asked for than its place has use for, and more comes.
        let less = choice == Choice::Small || (choice == Choice::Auto && self.asked < self.fits);
        if less && layer > there(self.asked) {
            return late.then_some(Why::Large);
        }
        if choice == Choice::Small {
            return None;
        }
        let fits = if choice == Choice::Large {
            Layer::High
        } else {
            self.fits
        };
        if layer >= there(fits) {
            return None;
        }
        if choice == Choice::Auto && self.asked < fits {
            return Some(Why::Line);
        }
        late.then_some(Why::Sender)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Layer::*;

    #[test]
    fn a_picture_has_use_for_what_its_place_shows() {
        let camera = |h, now| for_height(Video::Camera, h, now);
        assert_eq!(camera(82.0, None), Low);
        assert_eq!(camera(213.0, None), Mid);
        assert_eq!(camera(432.0, None), High);
        // A little over the edge leaves it as it is, either way.
        assert_eq!(camera(210.0, Some(Low)), Low);
        assert_eq!(camera(230.0, Some(Low)), Mid);
        assert_eq!(camera(210.0, Some(Mid)), Mid);
        assert_eq!(camera(420.0, Some(Mid)), Mid);
        assert_eq!(camera(420.0, Some(High)), High);
        assert_eq!(camera(900.0, Some(Low)), High);
        // A screen that is looked at is the whole one.
        let screen = |h, now| for_height(Video::Screen, h, now);
        assert_eq!(screen(432.0, None), High);
        assert_eq!(screen(180.0, Some(High)), Low);
        assert_eq!(screen(380.0, Some(Low)), Low);
        // What is no size.
        assert_eq!(camera(f32::NAN, None), Low);
    }

    #[test]
    fn what_is_asked_for() {
        let auto = |kind, fits, line| ask(kind, Choice::Auto, fits, line);
        assert_eq!(auto(Video::Camera, High, Mid), Mid);
        assert_eq!(auto(Video::Camera, Low, High), Low);
        // A screen has none between, and a line that is short gets the half.
        assert_eq!(auto(Video::Screen, High, Mid), Low);
        assert_eq!(auto(Video::Screen, High, High), High);
        // Chosen is chosen.
        assert_eq!(ask(Video::Screen, Choice::Large, Low, Low), High);
        assert_eq!(ask(Video::Camera, Choice::Small, High, High), Low);
    }

    /// Seconds in which each second is measured, as (lost, rtt).
    fn over(
        line: &mut Line,
        from: Instant,
        secs: std::ops::Range<u64>,
        lost: u16,
        rtt: u32,
    ) -> Vec<(u64, Layer)> {
        let mut changes = Vec::new();
        for s in secs {
            if line.read(from + Duration::from_secs(s), Some(lost), Some(rtt)) {
                changes.push((s, line.most()));
            }
        }
        changes
    }

    #[test]
    fn a_short_line_is_asked_for_less_and_later_for_more() {
        let start = Instant::now();
        let mut line = Line::default();
        assert_eq!(over(&mut line, start, 0..10, 0, 30), []);
        // One bad second is no line that is short.
        assert_eq!(over(&mut line, start, 10..11, 300, 30), []);
        assert_eq!(over(&mut line, start, 11..12, 0, 30), []);
        assert_eq!(
            over(&mut line, start, 12..25, 120, 30),
            [(14, Mid), (18, Low)]
        );
        // Neither good nor bad changes nothing.
        assert_eq!(over(&mut line, start, 25..60, 50, 30), []);
        assert_eq!(
            over(&mut line, start, 60..90, 0, 30),
            [(70, Mid), (80, High)]
        );
    }

    #[test]
    fn a_queue_on_the_way_is_a_short_line_too() {
        let start = Instant::now();
        let mut line = Line::default();
        assert_eq!(over(&mut line, start, 0..5, 0, 40), []);
        assert_eq!(over(&mut line, start, 5..8, 0, 700), [(7, Mid)]);
        // A line that is far away is not.
        let mut far = Line::default();
        assert_eq!(over(&mut far, start, 0..20, 0, 700), []);
        assert_eq!(over(&mut far, start, 20..40, 0, 800), []);
    }

    /// The line goes another way from here on, that is longer for good.
    #[test]
    fn a_longer_way_is_no_queue_for_ever() {
        let start = Instant::now();
        let mut line = Line::default();
        assert_eq!(over(&mut line, start, 0..100, 0, 30), []);
        assert_eq!(over(&mut line, start, 100..107, 200, 30).len(), 2);
        // Neither short nor fine, against what it was before.
        let ups = over(&mut line, start, 107..400, 0, 280);
        assert_eq!(ups.iter().map(|(_, l)| *l).collect::<Vec<_>>(), [Mid, High]);
        assert!(ups[1].0 <= 107 + 2 * 60 + 30, "{ups:?}");
        // One that is in a queue for a while is found out all the same.
        assert_eq!(over(&mut line, start, 400..403, 0, 700), [(402, Mid)]);
    }

    #[test]
    fn more_too_early_is_waited_for_longer_each_time() {
        let start = Instant::now();
        let mut line = Line::default();
        let (mut at, mut ups) = (0u64, Vec::new());
        // It carries the middle one and never the large one.
        for _ in 0..1200 {
            let lost = if line.most() == High { 200 } else { 0 };
            let before = line.most();
            if line.read(start + Duration::from_secs(at), Some(lost), None) && line.most() > before
            {
                ups.push(at);
            }
            at += 1;
        }
        let waits: Vec<u64> = ups.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(ups.len() <= 9, "{ups:?}");
        assert!(waits.windows(2).all(|w| w[1] >= w[0]), "{waits:?}");
        assert!(*waits.last().unwrap() >= 240, "{waits:?}");
    }

    #[test]
    fn nothing_measured_is_nothing_wrong() {
        let start = Instant::now();
        let mut line = Line::default();
        for s in 0..100 {
            assert!(!line.read(start + Duration::from_secs(s), None, None));
        }
        // Nor does a clock that stands still or a number that is none.
        assert!(!line.read(start, Some(u16::MAX), Some(u32::MAX)));
        assert!(!line.read(start, Some(u16::MAX), Some(u32::MAX)));
    }

    #[test]
    fn a_picture_is_asked_for_as_its_place_and_the_choice_say() {
        let now = Instant::now();
        let mut sizes = Sizes::default();
        assert_eq!(
            sizes.begin("camera:a", Video::Camera, "a", now),
            Layer::High
        );
        assert_eq!(sizes.begin("camera:b", Video::Camera, "b", now), Layer::Mid);
        assert_eq!(sizes.begin("a", Video::Screen, "a", now), Layer::High);
        assert_eq!(sizes.begin("camera:c", Video::Camera, "c", now), Layer::Low);
        // The screen and the camera of one person are two.
        assert_eq!(sizes.of.len(), 4);
        let key = "camera:a";
        assert_eq!(
            sizes.asks(key, now).map(|(_, _, layer)| layer),
            None,
            "asked for as it is"
        );
        sizes.place(key, 90.0);
        assert_eq!(
            sizes.asks(key, now).map(|(_, _, layer)| layer),
            Some(Layer::Low)
        );
        sizes.choose(key, Choice::Large);
        assert_eq!(
            sizes.asks(key, now).map(|(_, _, layer)| layer),
            Some(Layer::High)
        );
        assert_eq!(sizes.asks(key, now).map(|(_, _, layer)| layer), None);
        assert_eq!(sizes.asks("nobody", now), None);
    }

    #[test]
    fn a_picture_that_is_small_against_its_place_says_why() {
        let now = Instant::now();
        let later = now + COMES_WITHIN;
        let mut sizes = Sizes::default();
        sizes.begin("a", Video::Screen, "a", now);
        assert_eq!(sizes.news("a", now), None);
        let both = vec![Layer::Low, Layer::High];
        let one = sizes.of.get_mut("a").unwrap();
        one.shown = Some((Layer::High, both.clone()));
        let seen = sizes.news("a", now).unwrap();
        assert!(seen.several && seen.why.is_none());
        assert_eq!(sizes.news("a", now), None, "said once");
        // The small one although the large one was asked for: said once it
        // has had the time to come.
        let one = sizes.of.get_mut("a").unwrap();
        one.shown = Some((Layer::Low, both));
        assert_eq!(sizes.news("a", now), None);
        assert_eq!(sizes.news("a", later).unwrap().why, Some(Why::Sender));
        // Asked for because of the line.
        sizes.of.get_mut("a").unwrap().asked = Layer::Low;
        assert_eq!(sizes.news("a", later).unwrap().why, Some(Why::Line));
        // What one chose is no fault.
        sizes.choose("a", Choice::Small);
        assert_eq!(sizes.news("a", later).unwrap().why, None);
    }

    /// The small one is asked for and the large one comes: the sender's line
    /// has no room for both.
    #[test]
    fn who_wanted_less_is_told_that_more_comes() {
        let now = Instant::now();
        let later = now + COMES_WITHIN;
        let mut sizes = Sizes::default();
        sizes.begin("a", Video::Screen, "a", now);
        sizes.shown("a", High, &[Low, High]);
        sizes.choose("a", Choice::Small);
        assert!(sizes.asks("a", now).is_some());
        assert_eq!(sizes.news("a", now).unwrap().why, None, "on its way");
        assert_eq!(sizes.news("a", later).unwrap().why, Some(Why::Large));
        sizes.shown("a", Low, &[Low, High]);
        assert_eq!(sizes.news("a", later).unwrap().why, None);
        // The line carries no more than that, says this client.
        sizes.shown("a", High, &[Low, High]);
        sizes.choose("a", Choice::Auto);
        assert_eq!(sizes.news("a", later).unwrap().why, Some(Why::Large));
        // A small tile is no wish for less data; and a sender that has no
        // middle one sends the large one as it should.
        sizes.place("a", 100.0);
        assert_eq!(sizes.news("a", later).unwrap().why, None);
        sizes.begin("camera:a", Video::Camera, "a", now);
        sizes.shown("camera:a", High, &[Low, High]);
        sizes.of.get_mut("camera:a").unwrap().asked = Mid;
        assert_eq!(sizes.news("camera:a", later).unwrap().why, None);
        // Started again in one size: nothing to choose, nothing to say.
        sizes.choose("a", Choice::Small);
        sizes.news("a", later);
        sizes.shown("a", High, &[High]);
        let seen = sizes.news("a", later).unwrap();
        assert!(!seen.several && seen.why.is_none());
    }

    /// The server would not have us watch: asking for a size would be asking
    /// for that again, behind the back of who has given up on it.
    #[test]
    fn what_was_refused_is_not_asked_for_by_itself() {
        let now = Instant::now();
        let mut sizes = Sizes::default();
        sizes.begin("camera:a", Video::Camera, "a", now);
        sizes.refused("a", now);
        sizes.place("camera:a", 90.0);
        assert_eq!(sizes.asks("camera:a", now + AGAIN_MOST), None);
        // Another size of what does come is asked for again.
        sizes.shown("camera:a", High, &[Low, High]);
        assert!(sizes.asks("camera:a", now + AGAIN).is_some());
        // As is what is watched anew.
        sizes.end("camera:a");
        sizes.begin("camera:a", Video::Camera, "a", now);
        sizes.place("camera:a", 90.0);
        assert!(sizes.asks("camera:a", now).is_some());
    }

    /// Another size is refused before the first word on what is sent: it is
    /// asked for again all the same, or the picture would stay small for good
    /// and its sender be blamed for that.
    #[test]
    fn a_size_that_was_refused_is_asked_for_again() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let key = "camera:a";
        for shown_first in [true, false] {
            let mut sizes = Sizes::default();
            sizes.choose(key, Choice::Small);
            assert_eq!(sizes.begin(key, Video::Camera, "a", start), Low);
            if shown_first {
                sizes.shown(key, Low, &[Low, High]);
            }
            sizes.choose(key, Choice::Auto);
            assert_eq!(sizes.asks(key, at(100)).unwrap().2, High);
            sizes.refused("a", at(200));
            sizes.shown(key, Low, &[Low, High]);
            // Not at once, and it is nobody's fault meanwhile.
            assert_eq!(sizes.asks(key, at(2_100)), None);
            assert_eq!(sizes.news(key, at(2_100)).unwrap().why, None);
            assert_eq!(sizes.asks(key, at(2_200)).unwrap().2, High);
            assert_eq!(sizes.asks(key, at(2_300)), None, "once");
            // The next wait is twice as long, however many are refused at once.
            sizes.refused("a", at(2_300));
            sizes.refused("a", at(2_301));
            assert_eq!(sizes.asks(key, at(6_200)), None);
            assert_eq!(sizes.news(key, at(20_000)), None);
            assert_eq!(sizes.asks(key, at(6_300)).unwrap().2, High);
            // Taken, and it does not come: now that is said.
            assert_eq!(sizes.news(key, at(11_300)).unwrap().why, Some(Why::Sender));
            sizes.shown(key, High, &[Low, High]);
            assert_eq!(sizes.news(key, at(11_400)).unwrap().why, None);
            assert_eq!(sizes.asks(key, at(60_000)), None);
        }
        // Refused without end, it is asked for every half a minute.
        let mut sizes = Sizes::default();
        sizes.begin(key, Video::Camera, "a", start);
        sizes.shown(key, High, &[Low, High]);
        sizes.place(key, 90.0);
        let mut asked = 0;
        for s in 0..600 {
            if sizes.asks(key, at(s * 1_000)).is_some() {
                asked += 1;
                sizes.refused("a", at(s * 1_000));
            }
        }
        assert!((20..30).contains(&asked), "{asked}");
    }

    /// Bad every other second is neither short nor fine. The web client is
    /// told of what was lost when that changes, and reads it the same.
    #[test]
    fn a_line_that_is_bad_every_other_second_stays_as_it_is() {
        let start = Instant::now();
        let mut line = Line::default();
        assert_eq!(over(&mut line, start, 0..10, 200, 30).len(), 2);
        for s in 10..100 {
            let lost = if s % 2 == 0 { 200 } else { 0 };
            assert!(!line.read(start + Duration::from_secs(s), Some(lost), Some(30)));
        }
        assert_eq!(line.most(), Low);
        assert_eq!(over(&mut line, start, 100..130, 0, 30).len(), 2);
    }
}
