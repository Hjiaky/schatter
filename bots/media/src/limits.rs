//! Staying under what the server allows, by itself: the server drops what
//! is over its caps silently (`docs/design/bots-media-spike.md` §3, §4),
//! so a bot that wants to be seen and heard keeps below them.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// The bit rate of a share's picture: what the bot asks for, held to 80 %
/// of the server's cap (`limits.screen_mbit`, which counts packets'
/// headers too and allows a second of burst, a keyframe's worth), and to
/// at least 200 kbit/s.
pub fn video_kbit(asked: u32, screen_mbit: u32) -> u32 {
    let cap = screen_mbit.saturating_mul(800);
    asked.min(cap).max(200)
}

/// Opus at its highest is 510 kbit/s; the server passes on 640 kbit/s of a
/// voice or a screen's sound. A bot asks for at most this.
pub const MOST_AUDIO_KBIT: u32 = 256;

/// Edits of a panel: at most one per `gap`, and at most `daily` in any 24
/// hours. Every edit counts against the member's text of the day (5000 kB
/// by default, a panel about 1 kB), so a panel changes when what it says
/// changes (a new track, paused), never to move a bar; between edits what
/// was asked for is folded into the next.
#[derive(Debug, Clone)]
pub struct EditGate {
    gap: Duration,
    daily: usize,
    done: VecDeque<Instant>,
    wanted: bool,
}

impl EditGate {
    pub fn new(gap: Duration, daily: usize) -> Self {
        Self {
            gap,
            daily,
            done: VecDeque::new(),
            wanted: false,
        }
    }

    /// The panel should change.
    pub fn want(&mut self) {
        self.wanted = true;
    }

    /// When the wanted edit may go, if one is wanted.
    pub fn due(&self, now: Instant) -> Option<Instant> {
        if !self.wanted {
            return None;
        }
        let after_gap = self.done.back().map_or(now, |last| *last + self.gap);
        let after_day = if self.done.len() >= self.daily {
            self.done
                .front()
                .map_or(now, |first| *first + Duration::from_secs(86_400))
        } else {
            now
        };
        Some(after_gap.max(after_day).max(now))
    }

    /// An edit made without asking (a last one, say): counted all the same.
    pub fn note(&mut self, now: Instant) {
        self.wanted = false;
        self.done.push_back(now);
        while self.done.len() > self.daily.max(1) {
            self.done.pop_front();
        }
    }

    /// Whether the edit may go now; if so it counts as made.
    pub fn take(&mut self, now: Instant) -> bool {
        while self
            .done
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) >= Duration::from_secs(86_400))
        {
            self.done.pop_front();
        }
        if self.due(now).is_some_and(|due| due <= now) {
            self.wanted = false;
            self.done.push_back(now);
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_stays_under_the_cap() {
        assert_eq!(video_kbit(2500, 20), 2500);
        assert_eq!(video_kbit(2500, 2), 1600);
        assert_eq!(video_kbit(2500, 0), 200);
    }

    #[test]
    fn edits_are_folded_and_counted() {
        let t0 = Instant::now();
        let mut gate = EditGate::new(Duration::from_secs(2), 3);
        assert!(!gate.take(t0), "nothing wanted");
        gate.want();
        assert!(gate.take(t0));
        // Asked for three times within the gap: one edit after it.
        gate.want();
        gate.want();
        gate.want();
        assert!(!gate.take(t0 + Duration::from_secs(1)));
        assert_eq!(gate.due(t0), Some(t0 + Duration::from_secs(2)));
        assert!(gate.take(t0 + Duration::from_secs(2)));
        assert!(!gate.take(t0 + Duration::from_secs(9)));
        gate.want();
        assert!(gate.take(t0 + Duration::from_secs(10)));
        // Three in a day: the fourth waits for the first to be a day old.
        gate.want();
        assert!(!gate.take(t0 + Duration::from_secs(20)));
        assert_eq!(
            gate.due(t0 + Duration::from_secs(20)),
            Some(t0 + Duration::from_secs(86_400))
        );
        assert!(gate.take(t0 + Duration::from_secs(86_400)));
    }
}
