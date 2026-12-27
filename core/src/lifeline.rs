//! How long ago a call was last known to be up, by the clock on the wall.
//!
//! A client joins a call again by itself when its connection comes back,
//! and with it the microphone goes on. That is right after a moment in a
//! tunnel, and wrong for a laptop that was closed in a call and is opened
//! the next day. The clocks that time a program's waits do not count the
//! time a machine sleeps, so this is told the time of day.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How long after the last sign of life a call is still joined again
/// without anybody asking for it. The web client's (`lifeline.ts`) is the
/// same.
pub const AWAY: Duration = Duration::from_secs(120);

/// Nobody looked for longer than this: the machine slept. (A page in the
/// background is let look once a minute at times.)
const SLEPT: Duration = Duration::from_secs(75);

/// Told every now and then (well within [`SLEPT`]) whether the call is
/// up. All times are milliseconds since 1970 ([`now`]).
#[derive(Debug, Clone)]
pub struct Lifeline {
    alive: u64,
    seen: u64,
    /// Since when what looks like a call that is up is not believed: the
    /// machine slept ([`SLEPT`]), and the connection may only not have
    /// noticed yet that it is gone.
    doubted: Option<u64>,
}

/// The time of day.
pub fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn longer(from: u64, to: u64, than: Duration) -> bool {
    u128::from(to.saturating_sub(from)) > than.as_millis()
}

impl Lifeline {
    /// Someone joins a call.
    pub fn new(now: u64) -> Self {
        Self {
            alive: now,
            seen: now,
            doubted: None,
        }
    }

    /// `up`: the call and the connection to its server are there.
    pub fn tick(&mut self, now: u64, up: bool) {
        if longer(self.seen, now, SLEPT) {
            self.doubted = Some(now);
        } else if now < self.seen {
            // The clock was set back: nothing is known of before.
            self.alive = self.alive.min(now);
            self.doubted = None;
        }
        self.seen = now;
        // A connection still up that long after is one: then it was the
        // clock that jumped, not the machine that slept.
        if up && self.doubted.is_none_or(|since| longer(since, now, AWAY)) {
            self.alive = now;
            self.doubted = None;
        }
    }

    /// Whether the call has been away for too long to be joined again
    /// without asking.
    pub fn gone(&self, now: u64) -> bool {
        longer(self.alive, now, AWAY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: u64 = 1000;
    const DAY: u64 = 24 * 60 * 60 * SECOND;

    #[test]
    fn a_short_break_is_come_back_from_and_a_long_one_is_not() {
        let mut life = Lifeline::new(DAY);
        for s in 0..3600 {
            life.tick(DAY + s * SECOND, true);
        }
        let lost = DAY + 3599 * SECOND;
        life.tick(lost + SECOND, false);
        assert!(!life.gone(lost + 120 * SECOND));
        assert!(life.gone(lost + 121 * SECOND));
    }

    #[test]
    fn a_machine_that_slept_is_not_fooled_by_a_connection_that_has_not_noticed() {
        let mut life = Lifeline::new(DAY);
        life.tick(DAY + SECOND, true);
        // Awake again the next day; the old connection looks up for a while.
        let woke = 2 * DAY;
        assert!(life.gone(woke));
        for s in 0..90 {
            life.tick(woke + s * SECOND, true);
        }
        life.tick(woke + 90 * SECOND, false);
        assert!(life.gone(woke + 91 * SECOND));
    }

    #[test]
    fn a_clock_that_is_set_does_not_end_a_call_that_goes_on() {
        let mut life = Lifeline::new(DAY);
        for s in 0..=122 {
            life.tick(2 * DAY + s * SECOND, true);
        }
        assert!(!life.gone(2 * DAY + 123 * SECOND));
        // Set back.
        life.tick(DAY, true);
        assert!(!life.gone(DAY + SECOND));
        life.tick(DAY + SECOND, false);
        assert!(life.gone(DAY + 122 * SECOND));
    }

    #[test]
    fn a_short_nap_is_a_short_break() {
        let mut life = Lifeline::new(DAY);
        life.tick(DAY + 70 * SECOND, true);
        life.tick(DAY + 71 * SECOND, false);
        assert!(!life.gone(DAY + 190 * SECOND));
        assert!(life.gone(DAY + 191 * SECOND));
        // One nearly as long as a call may be away: what looks up after it
        // does not begin the two minutes anew.
        let mut life = Lifeline::new(DAY);
        life.tick(DAY + 110 * SECOND, true);
        assert!(!life.gone(DAY + 120 * SECOND));
        assert!(life.gone(DAY + 121 * SECOND));
    }
}
