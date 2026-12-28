//! Cases: what a member earns by being in a voice channel, opens, and
//! gets a picture for their card out of (features `cases`, `cases_switch`),
//! and fuses ten of a tier into one of the next (`case_craft`).
//!
//! The rules, all of them the server's:
//!
//! - **Who earns.** Everyone with the role `regular` ("Mitglied") or
//!   above. Guests (`member`) do not; groups play no part.
//! - **What counts.** Time in a voice channel, alone too; with
//!   [`NEEDS_COMPANY`] only while another member is in the same channel. Muted, deafened,
//!   listening only: it counts all the same. The server measures it, in
//!   steps of [`TICK`]; no frame of a client says anything about time.
//! - **How much.** [`CASE_MS`] of counted time is one case, at most
//!   [`DAILY_CASES`] a day. The day is the UTC day (unix time divided by
//!   86 400 seconds). A member holds at most [`MAX_CASES`] unopened; at
//!   either end no time is counted, and what was counted towards the next
//!   case starts again from nothing.
//! - **What is kept.** In the database, per member: the cases, the time
//!   counted towards the next, the day and how many that day gave, the
//!   items. In memory only: who was counting at the last step, so a
//!   restart costs everyone at most two steps.
//!
//! This is the arithmetic and the dice; who may do what, the budgets and
//! telling people are `ws.rs` and `app.rs`, what is stored is `db.rs`.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

/// Whether time in a voice channel counts only while someone else is in
/// the same channel. `false`: being there alone counts too.
// The owner asked for time alone to count too (2026-12-01).
pub const NEEDS_COMPANY: bool = false;

/// Counted time that gives one case, in milliseconds.
pub const CASE_MS: i64 = 30 * 60 * 1000;
/// Cases a member earns on one UTC day at most. Gifts are not counted.
pub const DAILY_CASES: u32 = 4;
/// Unopened cases one member holds at most, earned and given together.
pub const MAX_CASES: u32 = 200;
/// Items one member holds at most. `ready` lists them all, at 65 bytes
/// each at most (about 42 kB); nothing else does.
pub const MAX_ITEMS: usize = 640;
/// Cases the owner gives with one action at most.
pub const MAX_GIFT: u32 = 10;
/// Items of one tier that are fused into one of the next.
pub const CRAFT: usize = 10;
/// The highest heat, in per mille.
pub const MAX_HEAT: u32 = 1000;

/// How often the server looks who is in voice with whom. Time is counted
/// for whoever was counting at the last look and still is at this one, so
/// going in and out between two looks earns nothing.
pub const TICK: Duration = Duration::from_secs(20);

/// The key in `meta` of whether cases are on: `on`, or anything else
/// (and nothing, on a new server) for off. Opening a case is a game of
/// chance, so a server has it only when its owner went looking for it.
pub const SETTING: &str = "cases";
/// The key in `meta` of the group whose members earn cases.
pub const GROUP_SETTING: &str = "cases_group";

/// How many of a hundred items are of each tier. A tier is its rank, a
/// number from 0, the commonest, to [`MAX_TIER`]; what the tiers are
/// called and look like is the client's alone (`client/src/lib/skin.ts`,
/// which says the same odds wherever a case is opened).
pub const ODDS: [u32; 5] = [60, 25, 10, 4, 1];
/// The rarest tier.
pub const MAX_TIER: u32 = ODDS.len() as u32 - 1;

/// The tier a number from 0 to 99 falls into; anything higher is the
/// rarest, which no caller relies on.
fn tier_at(n: u32) -> u32 {
    let mut left = n;
    for (tier, share) in (0u32..).zip(ODDS) {
        if left < share {
            return tier;
        }
        left -= share;
    }
    MAX_TIER
}

/// What came out of a case. Nothing here means anything to the server:
/// what an item looks like is the client's business.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Roll {
    /// 0 to [`MAX_TIER`].
    pub tier: u32,
    pub seed: u32,
    /// 0 to [`MAX_HEAT`].
    pub heat: u32,
}

/// A number below `n` (which is not 0), each as likely as the other, from
/// the operating system's generator. Numbers from the uneven end of the
/// range are thrown again, so nothing leans towards the low ones.
fn below(n: u32) -> u32 {
    let n = n.max(1);
    let fair = u32::MAX - u32::MAX % n;
    loop {
        let x = u32::from_le_bytes(crate::auth::random_bytes::<4>());
        if x < fair {
            return x % n;
        }
    }
}

/// Rolls an item. Nothing a client sent goes into it, and nothing of it
/// follows from what a client can see.
pub fn roll() -> Roll {
    roll_of(tier_at(below(100)))
}

/// Rolls an item of `tier`, which is given: what [`CRAFT`] items are fused
/// into. The rest of it is thrown as for one out of a case.
pub fn roll_of(tier: u32) -> Roll {
    Roll {
        tier: tier.min(MAX_TIER),
        seed: u32::from_le_bytes(crate::auth::random_bytes::<4>()),
        heat: below(MAX_HEAT + 1),
    }
}

/// Of those in voice (`user`, `channel`; a member is in one channel at
/// most), the ones whose time there counts.
pub fn counting<'a>(voice: impl IntoIterator<Item = (&'a str, &'a str)>) -> HashSet<String> {
    let voice: Vec<(&str, &str)> = voice.into_iter().collect();
    let mut people: HashMap<&str, usize> = HashMap::new();
    for (_, channel) in &voice {
        *people.entry(channel).or_default() += 1;
    }
    voice
        .iter()
        .filter(|(_, channel)| !NEEDS_COMPANY || people.get(channel).is_some_and(|n| *n > 1))
        .map(|(user, _)| (*user).to_owned())
        .collect()
}

/// Who was counting at the last look.
#[derive(Default)]
pub struct Counter {
    before: HashSet<String>,
}

impl Counter {
    /// `now` is who counts at this look. Returns those of them who counted
    /// at the last one as well: the time between the two is theirs.
    pub fn step(&mut self, now: HashSet<String>) -> Vec<String> {
        let mut both: Vec<String> = now.intersection(&self.before).cloned().collect();
        both.sort();
        self.before = now;
        both
    }
}

/// What a member has of cases after `add` more milliseconds were counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tally {
    /// Unopened cases.
    pub cases: u32,
    /// Counted towards the next case, below [`CASE_MS`].
    pub ms: i64,
    /// The UTC day `today` is about.
    pub day: i64,
    /// Cases earned on `day`.
    pub today: u32,
}

impl Tally {
    /// Counts `add` milliseconds on `day`. Returns how many cases that
    /// gave. At the day's most or with as many cases as one holds, no time
    /// is counted and none is kept for later.
    pub fn count(&mut self, add: i64, day: i64) -> u32 {
        if day != self.day {
            self.day = day;
            self.today = 0;
        }
        let full = |t: &Tally| t.today >= DAILY_CASES || t.cases >= MAX_CASES;
        if full(self) {
            self.ms = 0;
            return 0;
        }
        self.ms = self.ms.clamp(0, CASE_MS).saturating_add(add.max(0));
        let mut gained = 0u32;
        while self.ms >= CASE_MS && !full(self) {
            self.ms -= CASE_MS;
            self.cases = self.cases.saturating_add(1);
            self.today = self.today.saturating_add(1);
            gained += 1;
        }
        if full(self) {
            self.ms = 0;
        }
        gained
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_odds_are_of_a_hundred_and_every_number_has_its_tier() {
        assert_eq!(ODDS.iter().sum::<u32>(), 100);
        assert_eq!(ODDS, [60, 25, 10, 4, 1]);
        let count = |tier: u32| (0..100).filter(|n| tier_at(*n) == tier).count() as u32;
        for (tier, share) in ODDS.into_iter().enumerate() {
            assert_eq!(count(tier as u32), share, "{tier}");
        }
        assert_eq!(tier_at(0), 0);
        assert_eq!(tier_at(59), 0);
        assert_eq!(tier_at(60), 1);
        assert_eq!(tier_at(98), 3);
        assert_eq!(tier_at(99), MAX_TIER);
        // Out of range is not a panic.
        assert_eq!(tier_at(u32::MAX), MAX_TIER);
    }

    #[test]
    fn a_roll_is_within_its_ranges_and_not_the_same_each_time() {
        let rolls: Vec<Roll> = (0..2000).map(|_| roll()).collect();
        assert!(
            rolls
                .iter()
                .all(|r| r.heat <= MAX_HEAT && r.tier <= MAX_TIER)
        );
        let seeds: HashSet<u32> = rolls.iter().map(|r| r.seed).collect();
        assert!(seeds.len() > 1990, "{}", seeds.len());
        // Sixty of a hundred are the commonest: of 2000, far more than
        // 1000 and far fewer than 1400 (some forty standard deviations).
        let commonest = rolls.iter().filter(|r| r.tier == 0).count();
        assert!((1000..1400).contains(&commonest), "{commonest}");
        assert!(rolls.iter().any(|r| r.tier != 0));
        // Of a tier that is given: that tier, and no two alike.
        let given: Vec<Roll> = (0..200).map(|_| roll_of(3)).collect();
        assert!(given.iter().all(|r| r.tier == 3 && r.heat <= MAX_HEAT));
        let seeds: HashSet<u32> = given.iter().map(|r| r.seed).collect();
        assert!(seeds.len() > 190, "{}", seeds.len());
        assert_eq!(roll_of(u32::MAX).tier, MAX_TIER);
        for n in [1, 2, 3, 100, 1001] {
            assert!((0..200).all(|_| below(n) < n));
        }
        assert_eq!(below(0), 0);
    }

    #[test]
    fn time_alone_counts_as_the_rule_says() {
        let voice = [("a", "x"), ("b", "x"), ("c", "y")];
        let counting = counting(voice);
        assert!(counting.contains("a"));
        assert!(counting.contains("b"));
        assert_eq!(counting.contains("c"), !NEEDS_COMPANY);
        assert!(super::counting([]).is_empty());
    }

    #[test]
    fn only_who_counted_at_both_looks_is_counted() {
        let set = |users: &[&str]| users.iter().map(|u| (*u).to_owned()).collect();
        let mut counter = Counter::default();
        assert!(counter.step(set(&["a", "b"])).is_empty());
        assert_eq!(counter.step(set(&["a", "b", "c"])), ["a", "b"]);
        assert_eq!(counter.step(set(&["c"])), ["c"]);
        assert!(counter.step(set(&[])).is_empty());
        // Out and in again between two looks: nothing for the time between.
        assert!(counter.step(set(&["c"])).is_empty());
    }

    #[test]
    fn half_an_hour_is_a_case_and_four_are_a_day() {
        let mut t = Tally {
            cases: 0,
            ms: 0,
            day: 0,
            today: 0,
        };
        assert_eq!(t.count(CASE_MS - 1, 10), 0);
        assert_eq!(t.count(1, 10), 1);
        assert_eq!((t.cases, t.ms, t.today), (1, 0, 1));
        // What is left over is kept towards the next.
        assert_eq!(t.count(CASE_MS + 5, 10), 1);
        assert_eq!(t.ms, 5);
        // A day gives four, however long it is, and keeps nothing over.
        assert_eq!(t.count(CASE_MS * 100, 10), 2);
        assert_eq!((t.cases, t.ms, t.today), (4, 0, 4));
        assert_eq!(t.count(CASE_MS * 100, 10), 0);
        assert_eq!((t.cases, t.ms), (4, 0));
        // The next day starts from nothing.
        assert_eq!(t.count(CASE_MS - 1, 11), 0);
        assert_eq!((t.today, t.ms), (0, CASE_MS - 1));
        assert_eq!(t.count(1, 11), 1);
        // Nobody holds more than the most; nothing waits behind it.
        t.cases = MAX_CASES;
        t.today = 0;
        assert_eq!(t.count(CASE_MS * 3, 11), 0);
        assert_eq!((t.cases, t.ms), (MAX_CASES, 0));
        // Numbers that cannot be: nothing runs over, nothing goes back.
        let mut t = Tally {
            cases: u32::MAX,
            ms: i64::MAX,
            day: i64::MIN,
            today: u32::MAX,
        };
        assert_eq!(t.count(i64::MAX, i64::MAX), 0);
        let mut t = Tally {
            cases: 0,
            ms: -5,
            day: 1,
            today: 0,
        };
        assert_eq!(t.count(-100, 1), 0);
        assert_eq!(t.ms, 0);
        assert_eq!(t.count(i64::MAX, 1), DAILY_CASES);
    }
}
