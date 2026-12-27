//! How long ago a call was last known to be up, by the clock on the wall.
//!
//! A client joins a call again by itself when its connection comes back,
//! and with it the microphone goes on. That is right after a moment in a
//! tunnel, and wrong for a laptop that was closed in a call and is opened
//! the next day. The clocks that time a program's waits do not count the
//! time a machine sleeps, so this is told the time of day.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::wire::Ready;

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

/// How many of its own calls a client knows by name: the server may still
/// hold one from before the last few joins.
const KNOWN: usize = 8;

/// What this client told a server of the calls it joined, to tell a call of
/// its own the server still holds from one on another device.
#[derive(Debug, Clone, Default)]
pub struct OwnCalls {
    /// What they were called, the newest first, over every join there was: a
    /// way that is gone unnoticed takes a leaving along with it, and the
    /// server holds the call from before.
    names: Vec<String>,
    /// How many of those are of the stay there is now: joined since a person
    /// last pressed something.
    stay: usize,
    /// The channels they were for, the newest last, from the last join that a
    /// server is known to have taken on.
    channels: Vec<String>,
    /// A person wants to be in a call, and no join was sent for it yet.
    asked: bool,
}

impl OwnCalls {
    /// A person joins: whatever call they are in is to end for this one.
    pub fn by_hand(&mut self) {
        self.stay = 0;
        self.asked = true;
    }

    /// A join called `name` (empty: without one) for `channel` is sent.
    pub fn sent(&mut self, name: &str, channel: &str) {
        self.asked = false;
        self.stay = (self.stay + 1).min(KNOWN);
        self.names.insert(0, name.to_owned());
        self.names.truncate(KNOWN);
        if self.channels.len() == KNOWN {
            self.channels.remove(0);
        }
        self.channels.push(channel.to_owned());
    }

    /// The server took the last join: it holds none from before it.
    pub fn taken(&mut self) {
        let before = self.channels.len().saturating_sub(1);
        self.channels.drain(..before);
    }

    /// Whether `name` is a call of the stay there is now, made anew or not.
    pub fn of_this_stay(&self, name: &str) -> bool {
        !name.is_empty() && self.names.iter().take(self.stay).any(|n| n == name)
    }

    /// Whether `ready` says that this member is in a call on another device,
    /// which coming back here would end. What is left of this client's own
    /// calls, until the server notices, is none. A server without the feature
    /// `call` does not tell the two apart; there it is one if it is in a
    /// channel this client was not in. Nor does it matter once a person asked
    /// to be in the call here.
    pub fn elsewhere(&self, ready: &Ready) -> bool {
        if self.asked {
            return false;
        }
        let there = ready.voice.iter().find(|state| state.user == ready.me.id);
        let there = there.and_then(|state| state.channel.as_ref());
        if !ready.server.has("call") {
            return there.is_some_and(|there| !self.channels.contains(there));
        }
        match &ready.call {
            Some(call) => call.is_empty() || !self.names.contains(call),
            // Joined by a client that does not name its calls.
            None => there.is_some(),
        }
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

    #[test]
    fn a_call_is_of_the_stay_it_was_joined_in() {
        let mut own = OwnCalls::default();
        own.by_hand();
        own.sent("a", "x");
        own.sent("b", "x");
        assert!(own.of_this_stay("a") && own.of_this_stay("b"));
        own.by_hand();
        assert!(!own.of_this_stay("a") && !own.of_this_stay("b"));
        own.sent("c", "y");
        assert!(!own.of_this_stay("b") && own.of_this_stay("c"));
        for n in 0..100 {
            own.sent(&n.to_string(), "y");
        }
        assert!(own.names.len() == KNOWN && own.channels.len() == KNOWN);
        assert!(!own.of_this_stay("c") && !own.of_this_stay(""));
    }
}
