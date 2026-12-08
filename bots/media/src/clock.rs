//! Where in the media we are, on a clock that does not drift.
//!
//! Every frame has its time in the media (a song, a film): frame `n` of
//! sound at `n × 20 ms`, picture `n` at `n / fps`. The clock maps media
//! time to the moment it is due, from one fixed point (where the media was
//! when it last started, resumed or moved). Frames are due at that point
//! plus their distance from it, never at "the last one plus 20 ms", so
//! timers that are late now and then add up to nothing.
//!
//! A pause holds the point; resuming sets a new one. A sender that is late
//! by more than [`MAX_LATE`] (a machine that stalled) sets a new one where
//! it is instead of sending everything it missed at once.

use std::time::{Duration, Instant};

/// How late a frame may be before the clock gives up on catching up.
pub const MAX_LATE: Duration = Duration::from_millis(200);

/// Samples a second, of everything sent as Opus.
pub const RATE: u32 = 48_000;

#[derive(Debug, Clone)]
pub struct Clock {
    /// When the media was at `at`.
    base: Instant,
    at: Duration,
    paused: bool,
}

impl Clock {
    /// A clock at media time zero from `now`, running.
    pub fn new(now: Instant) -> Self {
        Self {
            base: now,
            at: Duration::ZERO,
            paused: false,
        }
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    /// Where the media is at `now`.
    pub fn position(&self, now: Instant) -> Duration {
        if self.paused {
            self.at
        } else {
            self.at + now.saturating_duration_since(self.base)
        }
    }

    /// When media time `t` is due; `None` while paused.
    pub fn due(&self, t: Duration) -> Option<Instant> {
        if self.paused {
            return None;
        }
        Some(match t.checked_sub(self.at) {
            Some(ahead) => self.base + ahead,
            None => self.base.checked_sub(self.at - t).unwrap_or(self.base),
        })
    }

    /// Whether `t` is so late at `now` that the clock should move on to
    /// it ([`Clock::catch_up`]) rather than send what it missed.
    pub fn too_late(&self, t: Duration, now: Instant) -> bool {
        self.due(t)
            .is_some_and(|due| now.saturating_duration_since(due) > MAX_LATE)
    }

    /// Makes `t` due at `now`.
    pub fn catch_up(&mut self, t: Duration, now: Instant) {
        self.base = now;
        self.at = t;
    }

    pub fn pause(&mut self, now: Instant) {
        if !self.paused {
            self.at = self.position(now);
            self.paused = true;
        }
    }

    pub fn resume(&mut self, now: Instant) {
        if self.paused {
            self.base = now;
            self.paused = false;
        }
    }

    /// Moves to media time `to` (paused or not).
    pub fn seek(&mut self, to: Duration, now: Instant) {
        self.at = to;
        self.base = now;
    }
}

/// Samples at [`RATE`] from `from` to `to` (none if `to` is earlier): the
/// stamp of a frame due at `to` in a stream that began at `from`. A pause
/// is in it as the time that passed.
pub fn samples_between(from: Instant, to: Instant) -> u64 {
    let nanos = to.saturating_duration_since(from).as_nanos();
    u64::try_from(nanos.saturating_mul(u128::from(RATE)) / 1_000_000_000).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const F: Duration = Duration::from_millis(20);

    #[test]
    fn frames_are_due_from_one_point_and_late_timers_add_nothing() {
        let t0 = Instant::now();
        let clock = Clock::new(t0);
        // However late each frame went out, the next is due on the grid.
        for n in 0..10_000u32 {
            assert_eq!(clock.due(F * n), Some(t0 + F * n));
        }
        assert_eq!(clock.position(t0 + F * 7), F * 7);
    }

    #[test]
    fn a_pause_holds_the_media_and_shows_as_time_in_the_stamps() {
        let t0 = Instant::now();
        let mut clock = Clock::new(t0);
        clock.pause(t0 + F * 10);
        assert_eq!(clock.due(F * 10), None);
        assert_eq!(clock.position(t0 + Duration::from_secs(9)), F * 10);
        let back = t0 + F * 10 + Duration::from_millis(500);
        clock.resume(back);
        assert_eq!(clock.due(F * 10), Some(back));
        assert_eq!(clock.due(F * 11), Some(back + F));
        // The frame after the pause is stamped half a second (24 000
        // samples) after where it would have been.
        let before = samples_between(t0, t0 + F * 9);
        let after = samples_between(t0, clock.due(F * 10).unwrap());
        assert_eq!(after - before, 960 + 24_000);
    }

    #[test]
    fn a_stalled_sender_moves_on_instead_of_bursting() {
        let t0 = Instant::now();
        let mut clock = Clock::new(t0);
        let now = t0 + Duration::from_secs(3);
        assert!(clock.too_late(F, now));
        clock.catch_up(F, now);
        assert!(!clock.too_late(F, now));
        assert_eq!(clock.due(F * 2), Some(now + F));
    }

    #[test]
    fn a_seek_moves_the_media_not_the_clock() {
        let t0 = Instant::now();
        let mut clock = Clock::new(t0);
        let now = t0 + Duration::from_secs(5);
        clock.seek(Duration::from_secs(60), now);
        assert_eq!(clock.position(now), Duration::from_secs(60));
        assert_eq!(
            clock.due(Duration::from_secs(61)),
            Some(now + Duration::from_secs(1))
        );
        clock.pause(now);
        clock.seek(Duration::from_secs(30), now + F);
        assert!(clock.paused());
        assert_eq!(
            clock.position(now + Duration::from_secs(9)),
            Duration::from_secs(30)
        );
    }

    #[test]
    fn stamps_never_overflow_or_go_back() {
        let t0 = Instant::now();
        assert_eq!(samples_between(t0 + F, t0), 0);
        assert_eq!(samples_between(t0, t0 + F), 960);
    }
}
