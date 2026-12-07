//! What to do about one side of the sound card (the microphone, or the
//! output) while it is in use: when to open it again, and what to tell
//! the person. Nothing here touches a sound card; [`Devices::tend`](crate::Devices::tend)
//! shows it what there is and does what it says.
//!
//! - A device that is lost is opened again at once: the one chosen if it
//!   is still there, the system's default otherwise. The person is told
//!   once, with what is used now.
//! - While nothing can be opened, it is tried again with growing waits
//!   ([`AGAIN`] at most), never in a loop.
//! - On another device than the one chosen, the chosen one is gone back
//!   to once it is listed again: a few times ([`RETURNS`]) with growing
//!   waits, then not before it was gone from the list or is chosen anew.

use std::time::{Duration, Instant};

/// The first wait before a side is opened again; each one after it is
/// twice as long.
const FIRST: Duration = Duration::from_secs(1);
/// The longest wait between two tries to open a side that does not open.
pub(crate) const AGAIN: Duration = Duration::from_secs(30);
/// A side that worked for this long has not "kept failing": its next loss
/// is told and opened at once like a first one.
pub(crate) const CALM: Duration = Duration::from_secs(30);
/// How often a chosen device that is listed and does not open is gone
/// back to. Each try is a short break in what plays on the default.
pub(crate) const RETURNS: u32 = 5;

/// Tries with growing waits between them.
#[derive(Debug, Default)]
struct Backoff {
    tries: u32,
    due: Option<Instant>,
}

impl Backoff {
    fn due(&self, now: Instant) -> bool {
        self.due.is_none_or(|due| now >= due)
    }

    /// A try is made now: the next one is due after a wait twice the last.
    fn used(&mut self, now: Instant) {
        let wait = FIRST
            .saturating_mul(1u32.checked_shl(self.tries).unwrap_or(u32::MAX))
            .min(AGAIN);
        self.tries = self.tries.saturating_add(1);
        self.due = Some(now + wait);
    }

    fn reset(&mut self) {
        *self = Backoff::default();
    }
}

/// A loss the person is still to be told of.
#[derive(Debug, PartialEq)]
enum Lost {
    No,
    /// Seen, and not yet opened again.
    Seen,
    /// Opened again; how that went is told at the next look.
    Tried,
}

/// One side of the sound card as it is found at a look.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Seen<'a> {
    /// Whether it is being opened right now.
    pub busy: bool,
    /// The device that is open and works, if one is.
    pub open: Option<&'a str>,
    /// The device chosen; empty is the system's default.
    pub wanted: &'a str,
    /// Whether the chosen device is among those there are.
    pub listed: bool,
}

/// What the person is told.
#[derive(Debug, PartialEq)]
pub(crate) enum Tell {
    /// The device in use was lost. What is open now, if anything, is in
    /// what was seen.
    Lost,
    /// The device chosen did not open; another one is used.
    NotTaken,
}

/// What a look leads to.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Step {
    /// Open this side again: the chosen device if it is there and opens,
    /// the default otherwise.
    pub reopen: bool,
    pub tell: Option<Tell>,
}

/// The state of one side.
#[derive(Debug)]
pub(crate) struct Recover {
    /// The device chosen at the last look.
    wanted: String,
    /// Since when this side works, if it does.
    ok_since: Option<Instant>,
    lost: Lost,
    /// A device was chosen anew and how that went is not yet looked at.
    chose: bool,
    /// Opening it again while nothing is open.
    again: Backoff,
    /// Going back to the chosen device from another.
    back: Backoff,
}

impl Recover {
    /// For a side just opened with `wanted` chosen.
    pub(crate) fn new(wanted: &str) -> Self {
        Recover {
            wanted: wanted.to_owned(),
            ok_since: None,
            lost: Lost::No,
            chose: false,
            again: Backoff::default(),
            back: Backoff::default(),
        }
    }

    /// Looks at the side as it is `now`. To be called every now and then,
    /// a few times a second or less; it asks for no more than its waits
    /// allow however often it is called.
    pub(crate) fn step(&mut self, now: Instant, seen: Seen<'_>) -> Step {
        let mut step = Step::default();
        if seen.wanted != self.wanted {
            // Chosen anew: taken at once, and everything before is past.
            let ok_since = self.ok_since;
            *self = Recover::new(seen.wanted);
            self.ok_since = ok_since;
            self.chose = true;
            step.reopen = true;
            return step;
        }
        if seen.busy {
            return step;
        }
        let Some(open) = seen.open else {
            let worked = self.ok_since.take().is_some();
            // A device that keeps failing is told once, not every time.
            if (worked && self.again.tries == 0) || self.chose {
                self.lost = Lost::Seen;
            }
            self.chose = false;
            if self.lost == Lost::Tried {
                self.lost = Lost::No;
                step.tell = Some(Tell::Lost);
            }
            if self.again.due(now) {
                self.again.used(now);
                step.reopen = true;
                if self.lost == Lost::Seen {
                    self.lost = Lost::Tried;
                }
            }
            return step;
        };
        let chosen = seen.wanted.is_empty() || open == seen.wanted;
        if self.lost != Lost::No {
            self.lost = Lost::No;
            step.tell = Some(Tell::Lost);
        } else if self.chose && !chosen {
            step.tell = Some(Tell::NotTaken);
        }
        self.chose = false;
        let since = *self.ok_since.get_or_insert(now);
        if now.saturating_duration_since(since) >= CALM {
            self.again.reset();
        }
        if chosen || !seen.listed {
            // On the chosen one, or it is not there: when it comes, it is
            // new and gets all its tries.
            self.back.reset();
        } else if self.back.tries < RETURNS && self.back.due(now) {
            self.back.used(now);
            step.reopen = true;
        }
        step
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIC: &str = "Headset";
    const BUILT_IN: &str = "Built-in";

    fn seen<'a>(open: Option<&'a str>, wanted: &'a str, listed: bool) -> Seen<'a> {
        Seen {
            busy: false,
            open,
            wanted,
            listed,
        }
    }

    fn reopen() -> Step {
        Step {
            reopen: true,
            tell: None,
        }
    }

    fn tell(tell: Tell) -> Step {
        Step {
            reopen: false,
            tell: Some(tell),
        }
    }

    /// Looks every 200 ms from `from` for `long` and counts the reopens.
    fn reopens(
        side: &mut Recover,
        from: Instant,
        long: Duration,
        seen: Seen<'_>,
    ) -> (u32, Vec<Tell>) {
        let (mut count, mut told) = (0, Vec::new());
        let mut at = Duration::ZERO;
        while at < long {
            let step = side.step(from + at, seen);
            count += u32::from(step.reopen);
            told.extend(step.tell);
            at += Duration::from_millis(200);
        }
        (count, told)
    }

    #[test]
    fn a_side_that_works_is_left_alone() {
        let t0 = Instant::now();
        for (open, wanted) in [(BUILT_IN, ""), (MIC, MIC)] {
            let mut side = Recover::new(wanted);
            let (count, told) = reopens(
                &mut side,
                t0,
                Duration::from_secs(600),
                seen(Some(open), wanted, true),
            );
            assert_eq!((count, told), (0, vec![]));
        }
    }

    #[test]
    fn a_lost_device_is_opened_again_at_once_and_told_once() {
        let t0 = Instant::now();
        let mut side = Recover::new(MIC);
        assert_eq!(side.step(t0, seen(Some(MIC), MIC, true)), Step::default());
        // Unplugged.
        let t1 = t0 + Duration::from_secs(100);
        assert_eq!(side.step(t1, seen(None, MIC, true)), reopen());
        // While it is being opened, nothing more is asked or said.
        let busy = Seen {
            busy: true,
            ..seen(None, MIC, true)
        };
        for ms in 1..50 {
            let at = t1 + Duration::from_millis(ms * 100);
            assert_eq!(side.step(at, busy), Step::default());
        }
        // The default took over: said once.
        let t2 = t1 + Duration::from_secs(5);
        assert_eq!(
            side.step(t2, seen(Some(BUILT_IN), MIC, false)),
            tell(Tell::Lost)
        );
        let (count, told) = reopens(
            &mut side,
            t2,
            Duration::from_secs(600),
            seen(Some(BUILT_IN), MIC, false),
        );
        assert_eq!((count, told), (0, vec![]));
    }

    #[test]
    fn nothing_to_fall_back_to_is_told_once_and_tried_with_growing_waits() {
        let t0 = Instant::now();
        let mut side = Recover::new("");
        side.step(t0, seen(Some(BUILT_IN), "", false));
        let t1 = t0 + Duration::from_secs(60);
        let mut times = Vec::new();
        let mut told = Vec::new();
        for ms in (0..300_000).step_by(100) {
            let step = side.step(t1 + Duration::from_millis(ms), seen(None, "", false));
            if step.reopen {
                times.push(ms / 1000);
            }
            told.extend(step.tell);
        }
        assert_eq!(told, vec![Tell::Lost]);
        // At once, then after 1, 2, 4, 8, 16 s, then every 30 s.
        assert_eq!(times[..8], [0, 1, 3, 7, 15, 31, 61, 91]);
        assert!(times.len() <= 16, "{times:?}");
        // And it comes back by itself: nothing more is said.
        let t2 = t1 + Duration::from_secs(300);
        assert_eq!(
            side.step(t2, seen(Some(BUILT_IN), "", false)),
            Step::default()
        );
    }

    #[test]
    fn a_side_that_never_worked_is_tried_and_not_told() {
        // A machine without a microphone: the panel says so already.
        let t0 = Instant::now();
        let mut side = Recover::new("");
        let (count, told) = reopens(
            &mut side,
            t0,
            Duration::from_secs(120),
            seen(None, "", false),
        );
        assert_eq!(told, vec![]);
        assert!((6..=8).contains(&count), "{count}");
        // One is plugged in: taken at the next try, without a word.
        let t1 = t0 + Duration::from_secs(120);
        assert_eq!(
            side.step(t1, seen(Some(BUILT_IN), "", false)),
            Step::default()
        );
    }

    #[test]
    fn a_device_that_keeps_failing_is_no_loop_and_one_notice() {
        // Works for a second, fails, is opened, works for a second, ...
        let t0 = Instant::now();
        let mut side = Recover::new("");
        let (mut count, mut told) = (0, Vec::new());
        for ms in (0..120_000u64).step_by(100) {
            let works = (ms / 1000) % 2 == 0;
            let open = works.then_some(BUILT_IN);
            let step = side.step(t0 + Duration::from_millis(ms), seen(open, "", false));
            count += u32::from(step.reopen);
            told.extend(step.tell);
        }
        assert_eq!(told, vec![Tell::Lost]);
        assert!(count <= 9, "{count}");
        // Calm for a while, the next loss is a first one again.
        let t1 = t0 + Duration::from_secs(120);
        side.step(t1, seen(Some(BUILT_IN), "", false));
        side.step(t1 + CALM, seen(Some(BUILT_IN), "", false));
        let t2 = t1 + CALM + Duration::from_secs(1);
        assert_eq!(side.step(t2, seen(None, "", false)), reopen());
        assert_eq!(
            side.step(t2 + Duration::from_millis(200), seen(None, "", false)),
            tell(Tell::Lost)
        );
    }

    #[test]
    fn the_chosen_device_is_gone_back_to_when_it_is_listed_again() {
        let t0 = Instant::now();
        let mut side = Recover::new(MIC);
        side.step(t0, seen(Some(MIC), MIC, true));
        side.step(t0, seen(None, MIC, false));
        assert_eq!(
            side.step(t0, seen(Some(BUILT_IN), MIC, false)),
            tell(Tell::Lost)
        );
        // Away for an hour: nothing is opened.
        let (count, _) = reopens(
            &mut side,
            t0,
            Duration::from_secs(3600),
            seen(Some(BUILT_IN), MIC, false),
        );
        assert_eq!(count, 0);
        // Plugged in again.
        let t1 = t0 + Duration::from_secs(3600);
        assert_eq!(side.step(t1, seen(Some(BUILT_IN), MIC, true)), reopen());
        let (count, told) = reopens(
            &mut side,
            t1 + Duration::from_secs(1),
            Duration::from_secs(600),
            seen(Some(MIC), MIC, true),
        );
        assert_eq!((count, told), (0, vec![]));
    }

    #[test]
    fn a_chosen_device_that_is_listed_and_does_not_open_is_given_up() {
        let t0 = Instant::now();
        let mut side = Recover::new(MIC);
        // Opened on the default from the start: the chosen one is broken.
        let mut times = Vec::new();
        for ms in (0..3_600_000u64).step_by(200) {
            let step = side.step(
                t0 + Duration::from_millis(ms),
                seen(Some(BUILT_IN), MIC, true),
            );
            assert_eq!(step.tell, None);
            if step.reopen {
                times.push(ms / 1000);
            }
        }
        assert_eq!(times, [0, 1, 3, 7, 15]);
        assert_eq!(times.len() as u32, RETURNS);
        // Gone from the list and back (plugged in again): tried anew.
        let t1 = t0 + Duration::from_secs(3600);
        assert_eq!(
            side.step(t1, seen(Some(BUILT_IN), MIC, false)),
            Step::default()
        );
        assert_eq!(side.step(t1, seen(Some(BUILT_IN), MIC, true)), reopen());
    }

    #[test]
    fn another_choice_is_taken_at_once() {
        let t0 = Instant::now();
        let mut side = Recover::new("");
        side.step(t0, seen(Some(BUILT_IN), "", true));
        // Also while something is being opened.
        let busy = Seen {
            busy: true,
            ..seen(Some(BUILT_IN), MIC, true)
        };
        assert_eq!(side.step(t0, busy), reopen());
        assert_eq!(side.step(t0, busy), Step::default());
        assert_eq!(side.step(t0, seen(Some(MIC), MIC, true)), Step::default());
        // Back to the default.
        assert_eq!(side.step(t0, seen(Some(MIC), "", true)), reopen());
        assert_eq!(
            side.step(t0, seen(Some(BUILT_IN), "", true)),
            Step::default()
        );
    }

    #[test]
    fn a_choice_that_does_not_open_is_told() {
        let t0 = Instant::now();
        let mut side = Recover::new("");
        side.step(t0, seen(Some(BUILT_IN), "", true));
        assert_eq!(side.step(t0, seen(Some(BUILT_IN), MIC, true)), reopen());
        // The default was opened in its place. It is gone back to as any
        // other is.
        let step = side.step(t0, seen(Some(BUILT_IN), MIC, true));
        assert_eq!(step.tell, Some(Tell::NotTaken));
        let (count, told) = reopens(
            &mut side,
            t0,
            Duration::from_secs(600),
            seen(Some(BUILT_IN), MIC, true),
        );
        assert!(count <= RETURNS, "{count}");
        assert_eq!(told, vec![]);
        // And one after which nothing is open is a loss.
        let mut side = Recover::new("");
        side.step(t0, seen(Some(BUILT_IN), "", true));
        side.step(t0, seen(Some(BUILT_IN), MIC, true));
        assert_eq!(side.step(t0, seen(None, MIC, true)), reopen());
        assert_eq!(
            side.step(t0 + Duration::from_millis(200), seen(None, MIC, true)),
            tell(Tell::Lost)
        );
    }

    #[test]
    fn the_waits_have_an_end() {
        let mut backoff = Backoff::default();
        let t0 = Instant::now();
        for _ in 0..10_000 {
            backoff.used(t0);
            assert!(backoff.due.unwrap() <= t0 + AGAIN);
        }
        assert!(!backoff.due(t0));
        assert!(backoff.due(t0 + AGAIN));
    }
}
