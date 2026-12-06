//! How a shared screen follows its connection.
//!
//! The core says what the way to the server carries ([`Rate::estimate`]);
//! this decides what the share sends of it: how many bits, how many
//! pictures a second and whether at full size. *Text and code* stays as
//! large as it is and gives up pictures; *games and video* keeps its
//! pictures and gives up size, once, to the floor the web client has
//! (`client/src/lib/floor.ts`: two thirds of width and height, thirty
//! pictures a second at most), and gives up pictures from there on.
//!
//! Pictures and size are given up only by a share that uses what it has
//! ([`Rate::sent`]): the estimate grows by what is sent, so a screen that
//! stands still on a fast line has a small one, and that says nothing
//! about the line.
//!
//! Nothing here reads a clock or touches the encoder: times are handed in,
//! and the thread that encodes reads the outcome from a [`Steer`]. The
//! estimate is the server's word. The worst a wrong one does is a share
//! at [`LEAST`] bits or one that sends what its settings say, as every
//! share did before there was an estimate.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// The fewest bits a second a share's pictures are sent with.
pub const LEAST: u32 = 150_000;
/// How much of the estimate is used: the rest is room for what the
/// encoder overshoots by and for packets sent again.
const USE: f64 = 0.9;
/// What a voice takes of the way, and a screen's sound.
const VOICE: u64 = 40_000;
const SOUND: u64 = 140_000;
/// By how much width and height are divided while a share is held.
pub const FLOOR_SCALE: (u32, u32) = (2, 3);
/// Pictures a second a held share sends at most.
const FLOOR_FPS: u32 = 30;
/// A share is held when it has less than this much of its ceiling…
const FLOOR_BELOW: f64 = 0.4;
/// …for this long, and not while it is new: it starts with a voice's
/// worth of estimate, which says nothing about the connection yet.
const LOW_FOR: Duration = Duration::from_millis(1500);
const SETTLE: Duration = Duration::from_secs(5);
/// It is let go once the connection has carried this much of the ceiling
/// for this long, and not sooner than it was held for: thirty seconds,
/// twice as long each time it fell again, four minutes at most.
const ENOUGH: f64 = 0.5;
const GOOD_FOR: Duration = Duration::from_secs(10);
const HOLD: Duration = Duration::from_secs(30);
const HOLD_MOST: Duration = Duration::from_secs(240);
/// A share is short of bits when it sent this much of what it may, or
/// when its encoder left a picture out; and no longer after this many
/// seconds in a row with less than [`SLACK`] of it.
const TIGHT: f64 = 0.7;
const SLACK: f64 = 0.4;
const SLACK_FOR: u32 = 3;

/// What the share sends now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    /// Bits a second for the pictures.
    pub bitrate: u32,
    /// Pictures a second.
    pub fps: u32,
    /// At two thirds of its width and height.
    pub held: bool,
}

/// The plan, where the thread that captures and encodes reads it.
#[derive(Debug)]
pub struct Steer {
    bitrate: AtomicU32,
    fps: AtomicU32,
    held: AtomicBool,
}

impl Steer {
    pub fn new(plan: Plan) -> Self {
        Self {
            bitrate: AtomicU32::new(plan.bitrate),
            fps: AtomicU32::new(plan.fps),
            held: AtomicBool::new(plan.held),
        }
    }

    pub fn set(&self, plan: Plan) {
        self.bitrate.store(plan.bitrate, Ordering::Relaxed);
        self.fps.store(plan.fps, Ordering::Relaxed);
        self.held.store(plan.held, Ordering::Relaxed);
    }

    pub fn plan(&self) -> Plan {
        Plan {
            bitrate: self.bitrate.load(Ordering::Relaxed),
            fps: self.fps.load(Ordering::Relaxed).clamp(1, 60),
            held: self.held.load(Ordering::Relaxed),
        }
    }
}

/// One share's following of its connection.
#[derive(Debug)]
pub struct Rate {
    /// The most the pictures may take: the settings', under the server's.
    ceiling: u32,
    /// Pictures a second, as the settings say.
    fps: u32,
    motion: bool,
    sound: bool,
    began: Instant,
    estimate: Option<u64>,
    held: bool,
    held_at: Instant,
    holds: u32,
    low_since: Option<Instant>,
    good_since: Option<Instant>,
    /// Whether the share uses the bits it may, and for how many seconds
    /// in a row it did not.
    tight: bool,
    slack: u32,
}

impl Rate {
    /// A share that begins at `now`. `estimate`: the last one the call
    /// heard, if it heard one.
    pub fn new(
        now: Instant,
        ceiling: u32,
        fps: u32,
        motion: bool,
        sound: bool,
        estimate: Option<u64>,
    ) -> Self {
        Self {
            ceiling: ceiling.max(LEAST),
            fps: fps.clamp(1, 60),
            motion,
            sound,
            began: now,
            estimate,
            held: false,
            held_at: now,
            holds: 0,
            low_since: None,
            good_since: None,
            tight: false,
            slack: 0,
        }
    }

    /// What the share sent in the second that ended: so many bits of
    /// pictures, and so many pictures its encoder left out.
    pub fn sent(&mut self, bits: u64, skipped: u32) {
        let may = f64::from(self.bitrate());
        if skipped > 0 || bits as f64 >= may * TIGHT {
            self.tight = true;
            self.slack = 0;
        } else if (bits as f64) < may * SLACK {
            self.slack = self.slack.saturating_add(1);
            if self.slack >= SLACK_FOR {
                self.tight = false;
            }
        } else {
            self.slack = 0;
        }
    }

    /// What to ask the core to look for room for: all the share would
    /// send, with what else goes the same way.
    pub fn wanted(&self) -> u64 {
        (u64::from(self.ceiling) + self.beside()) * 10 / 9
    }

    fn beside(&self) -> u64 {
        VOICE + if self.sound { SOUND } else { 0 }
    }

    /// The connection is now thought to carry `bits` a second.
    pub fn estimate(&mut self, now: Instant, bits: u64) -> Plan {
        self.estimate = Some(bits);
        self.tick(now)
    }

    /// Time has passed: a share that was held may be let go.
    pub fn tick(&mut self, now: Instant) -> Plan {
        let bitrate = self.bitrate();
        let part = f64::from(bitrate) / f64::from(self.ceiling);
        if self.motion {
            self.hold(now, part);
        }
        let fps = if self.motion {
            // Smooth: every picture, until it is held and still short.
            let most = if self.held { FLOOR_FPS } else { self.fps };
            let most = most.min(self.fps);
            if self.held && self.tight {
                // Held, it has 4/9 of the pixels: a part of the ceiling
                // that would have been a quarter is now more than half.
                fewer(most, part * 2.25)
            } else {
                most
            }
        } else if self.tight {
            // Sharp: the size stays, pictures go.
            fewer(self.fps, part)
        } else {
            self.fps
        };
        Plan {
            bitrate,
            fps,
            held: self.held,
        }
    }

    /// Bits a second for the pictures: what the estimate leaves, between
    /// [`LEAST`] and the ceiling; the ceiling while nothing was measured.
    fn bitrate(&self) -> u32 {
        let Some(estimate) = self.estimate else {
            return self.ceiling;
        };
        let room = (estimate as f64 * USE) as u64;
        let room = room.saturating_sub(self.beside());
        u32::try_from(room)
            .unwrap_or(u32::MAX)
            .clamp(LEAST, self.ceiling)
    }

    /// Whether a share for games is at the floor, after this reading.
    fn hold(&mut self, now: Instant, part: f64) {
        if !self.held {
            let new = now.saturating_duration_since(self.began) < SETTLE;
            if new || !self.tight || part >= FLOOR_BELOW {
                self.low_since = None;
                return;
            }
            let since = *self.low_since.get_or_insert(now);
            if now.saturating_duration_since(since) >= LOW_FOR {
                self.held = true;
                self.held_at = now;
                self.holds = self.holds.saturating_add(1);
                self.low_since = None;
                self.good_since = None;
            }
            return;
        }
        if part < ENOUGH {
            self.good_since = None;
            return;
        }
        let since = *self.good_since.get_or_insert(now);
        let over = now.saturating_duration_since(self.held_at) >= held_for(self.holds);
        if over && now.saturating_duration_since(since) >= GOOD_FOR {
            self.held = false;
            self.good_since = None;
        }
    }
}

/// How long a share held for the `holds`th time stays held at least.
fn held_for(holds: u32) -> Duration {
    let step = holds.saturating_sub(1).min(16);
    HOLD.saturating_mul(1 << step).min(HOLD_MOST)
}

/// Pictures a second for a share that has `part` of its ceiling: all of
/// them with half or more, and from there one of 30, 15, 10 and 5, each
/// for half as much again; never more than `fps`.
fn fewer(fps: u32, part: f64) -> u32 {
    let steps = [(0.5, 60), (0.25, 30), (0.12, 15), (0.06, 10)];
    let most = steps
        .iter()
        .find(|(least, _)| part >= *least)
        .map_or(5, |(_, fps)| *fps);
    fps.min(most).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MBIT: u64 = 1_000_000;

    fn after(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    #[test]
    fn the_bit_rate_follows_the_estimate_between_its_ends() {
        let start = Instant::now();
        let mut rate = Rate::new(start, 8_000_000, 60, false, false, None);
        // Nothing measured: as the settings say.
        assert_eq!(rate.tick(start).bitrate, 8_000_000);
        // Nine tenths of the estimate, less a voice.
        assert_eq!(rate.estimate(start, 4 * MBIT).bitrate, 3_560_000);
        // Never more than the ceiling, never less than the least.
        assert_eq!(rate.estimate(start, 100 * MBIT).bitrate, 8_000_000);
        assert_eq!(rate.estimate(start, 0).bitrate, LEAST);
        assert_eq!(rate.estimate(start, u64::MAX).bitrate, 8_000_000);
        // A screen's sound takes its part.
        let mut loud = Rate::new(start, 8_000_000, 60, false, true, None);
        assert_eq!(loud.estimate(start, 4 * MBIT).bitrate, 3_420_000);
        assert!(loud.wanted() > rate.wanted());
        assert!(rate.wanted() > 8_000_000);
    }

    #[test]
    fn text_stays_as_large_as_it_is_and_gives_up_pictures() {
        let start = Instant::now();
        let mut rate = Rate::new(start, 8_000_000, 60, false, false, None);
        // A screen that stands still sends next to nothing: a small
        // estimate takes no pictures from it.
        rate.sent(30_000, 0);
        assert_eq!(rate.estimate(start, MBIT).fps, 60);
        let mut seen = Vec::new();
        for (n, mbit) in [10.0, 5.0, 3.0, 1.5, 0.8, 0.3].into_iter().enumerate() {
            let at = after(start, 60_000 * n as u64);
            // It moves, and uses all it may.
            let may = rate.estimate(at, (mbit * 1e6) as u64).bitrate;
            rate.sent(u64::from(may), 0);
            let plan = rate.tick(at);
            assert!(!plan.held, "text is never made smaller");
            seen.push(plan.fps);
        }
        assert_eq!(seen, [60, 60, 30, 15, 10, 5]);
        // Still again for three seconds: all its pictures are back.
        rate.sent(10_000, 0);
        rate.sent(10_000, 0);
        assert_eq!(rate.tick(start).fps, 5);
        rate.sent(10_000, 0);
        assert_eq!(rate.tick(start).fps, 60);
        // A picture the encoder left out says the same as bits do.
        rate.sent(10_000, 1);
        assert_eq!(rate.tick(start).fps, 5);
        // Never more pictures than were asked for.
        let mut slow = Rate::new(start, 8_000_000, 15, false, false, None);
        slow.sent(u64::MAX, 0);
        assert_eq!(slow.estimate(start, 100 * MBIT).fps, 15);
        assert_eq!(slow.estimate(start, MBIT / 2).fps, 5);
    }

    #[test]
    fn a_game_keeps_its_pictures_and_is_held_at_the_floor() {
        let start = Instant::now();
        let mut rate = Rate::new(start, 12_000_000, 60, true, false, Some(600_000));
        // A game moves: it sends all it may, all the time.
        rate.sent(u64::MAX, 0);
        // New: a voice's worth of estimate holds nothing yet.
        assert_eq!(
            rate.tick(after(start, 100)),
            Plan {
                bitrate: 500_000,
                fps: 60,
                held: false
            }
        );
        assert!(!rate.estimate(after(start, 4000), 2 * MBIT).held);
        // The connection is found to carry it: nothing happens.
        assert!(!rate.estimate(after(start, 6000), 14 * MBIT).held);
        // It falls: not held at the first reading, held at one 1.5 s on.
        assert!(!rate.estimate(after(start, 20_000), 3 * MBIT).held);
        assert!(!rate.estimate(after(start, 21_000), 3 * MBIT).held);
        let plan = rate.estimate(after(start, 21_600), 3 * MBIT);
        assert!(plan.held);
        assert_eq!(plan.fps, 30, "held: thirty at most");
        // Held and shorter still: pictures go.
        assert_eq!(rate.estimate(after(start, 22_000), MBIT).fps, 15);
        // Enough again, but for ten seconds and thirty since it was held.
        assert!(rate.estimate(after(start, 30_000), 9 * MBIT).held);
        assert!(rate.estimate(after(start, 45_000), 9 * MBIT).held);
        let free = rate.estimate(after(start, 52_000), 9 * MBIT);
        assert_eq!((free.held, free.fps), (false, 60));
        // A dip in between starts the ten seconds anew.
        let mut rate = Rate::new(start, 12_000_000, 60, true, false, Some(MBIT));
        // Paused, it sends little, and a small estimate holds nothing.
        rate.sent(20_000, 0);
        rate.tick(after(start, 6000));
        assert!(!rate.tick(after(start, 9000)).held);
        let start = after(start, 9000);
        rate.sent(u64::MAX, 0);
        rate.tick(after(start, 6000));
        assert!(rate.tick(after(start, 8000)).held);
        rate.estimate(after(start, 30_000), 9 * MBIT);
        rate.estimate(after(start, 38_000), 4 * MBIT);
        rate.estimate(after(start, 39_000), 9 * MBIT);
        assert!(rate.tick(after(start, 45_000)).held);
        assert!(!rate.tick(after(start, 49_500)).held);
    }

    #[test]
    fn a_share_that_falls_again_is_held_for_longer() {
        assert_eq!(held_for(0), HOLD);
        assert_eq!(held_for(1), HOLD);
        assert_eq!(held_for(2), HOLD * 2);
        assert_eq!(held_for(3), HOLD * 4);
        assert_eq!(held_for(4), HOLD_MOST);
        assert_eq!(held_for(u32::MAX), HOLD_MOST);
    }

    #[test]
    fn a_steer_hands_on_the_plan() {
        let plan = Plan {
            bitrate: 1,
            fps: 0,
            held: true,
        };
        let steer = Steer::new(plan);
        // The thread that sleeps a picture's time never divides by none.
        assert_eq!(steer.plan().fps, 1);
        steer.set(Plan {
            bitrate: 2_000_000,
            fps: 600,
            held: false,
        });
        assert_eq!(
            steer.plan(),
            Plan {
                bitrate: 2_000_000,
                fps: 60,
                held: false
            }
        );
    }
}
