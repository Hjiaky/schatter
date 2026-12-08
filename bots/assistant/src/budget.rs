//! The bot's own budgets, beside the server's: questions per person and in
//! all per hour (the operator pays for every one), how often someone is
//! told no, how fast the bot edits, and how much text it writes in a day.
//! Each holds a bounded amount; all of it is in memory and starts afresh
//! when the bot does.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::time::Instant;

const HOUR: Duration = Duration::from_secs(3600);

/// People whose questions of the last hour are remembered, at most. Past
/// it, someone not yet remembered is refused until room is made: the
/// counts of everyone else stay as they are.
pub const MAX_PEOPLE: usize = 10_000;

/// Questions in the last hour: per person, and of everyone.
#[derive(Debug)]
pub struct Hourly {
    per_person: usize,
    per_hour: usize,
    people: HashMap<String, VecDeque<Instant>>,
    all: VecDeque<Instant>,
}

/// Why a question was not taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// This person asked as many as one may; room again after this long.
    Person(Duration),
    /// Everyone together did.
    Everyone(Duration),
}

impl Hourly {
    pub fn new(per_person: usize, per_hour: usize) -> Self {
        Hourly {
            per_person,
            per_hour,
            people: HashMap::new(),
            all: VecDeque::new(),
        }
    }

    fn forget(list: &mut VecDeque<Instant>, now: Instant) {
        while list.front().is_some_and(|t| now.duration_since(*t) >= HOUR) {
            list.pop_front();
        }
    }

    /// Takes one question of `who`, or says why not.
    pub fn take(&mut self, who: &str, now: Instant) -> Result<(), Refused> {
        Self::forget(&mut self.all, now);
        let room_after = |list: &VecDeque<Instant>| {
            list.front().map_or(Duration::ZERO, |t| {
                HOUR.saturating_sub(now.duration_since(*t))
            })
        };
        if let Some(list) = self.people.get_mut(who) {
            Self::forget(list, now);
            if list.len() >= self.per_person {
                return Err(Refused::Person(room_after(list)));
            }
        }
        if self.all.len() >= self.per_hour {
            return Err(Refused::Everyone(room_after(&self.all)));
        }
        if !self.people.contains_key(who) && self.people.len() >= MAX_PEOPLE {
            self.people.retain(|_, list| {
                Self::forget(list, now);
                !list.is_empty()
            });
            if self.people.len() >= MAX_PEOPLE {
                return Err(Refused::Everyone(Duration::from_secs(60)));
            }
        }
        self.people
            .entry(who.to_owned())
            .or_default()
            .push_back(now);
        self.all.push_back(now);
        Ok(())
    }
}

/// Whom the bot told no, and when: someone is told at most once a minute,
/// and everyone together at most [`TOLD_PER_MINUTE`] times, so that asking
/// again and again does not make the bot write again and again.
#[derive(Debug, Default)]
pub struct Told {
    last: HashMap<String, Instant>,
    minute: VecDeque<Instant>,
}

pub const TOLD_PER_MINUTE: usize = 10;
const MINUTE: Duration = Duration::from_secs(60);

impl Told {
    /// Whether `who` may be told now; if so, it counts.
    pub fn may(&mut self, who: &str, now: Instant) -> bool {
        while self
            .minute
            .front()
            .is_some_and(|t| now.duration_since(*t) >= MINUTE)
        {
            self.minute.pop_front();
        }
        if self.minute.len() >= TOLD_PER_MINUTE {
            return false;
        }
        if self
            .last
            .get(who)
            .is_some_and(|t| now.duration_since(*t) < MINUTE)
        {
            return false;
        }
        if self.last.len() >= MAX_PEOPLE {
            self.last.retain(|_, t| now.duration_since(*t) < MINUTE);
            if self.last.len() >= MAX_PEOPLE {
                return false;
            }
        }
        self.last.insert(who.to_owned(), now);
        self.minute.push_back(now);
        true
    }
}

/// The pace of everything the bot writes, all answers together: one at a
/// time per [`Pacer::every`], so that the server's `messages` budget (8 at
/// once, then 2 a second, edits included) is never what stops it.
#[derive(Debug, Clone)]
pub struct Pacer {
    next: Arc<Mutex<Instant>>,
    every: Duration,
}

impl Pacer {
    pub fn new(every: Duration) -> Self {
        Pacer {
            next: Arc::new(Mutex::new(Instant::now())),
            every,
        }
    }

    /// Takes the next free moment to write at, no earlier than `earliest`.
    pub fn reserve(&self, earliest: Instant) -> Instant {
        let Ok(mut next) = self.next.lock() else {
            // A poisoned lock: another task panicked holding it, which the
            // code does not do; wait one step rather than none.
            return earliest + self.every;
        };
        let at = (*next).max(earliest);
        *next = at + self.every;
        at
    }
}

/// What the bot wrote today, as the server counts it against its daily
/// text budget: text and `meta` of every message and edit, and 250 bytes
/// for each.
#[derive(Debug, Clone)]
pub struct Spent {
    inner: Arc<Mutex<(i64, u64)>>,
    most: u64,
}

pub const ROW_COST: u64 = 250;

impl Spent {
    pub fn new(most: u64) -> Self {
        Spent {
            inner: Arc::new(Mutex::new((0, 0))),
            most,
        }
    }

    fn day(now_ms: i64) -> i64 {
        now_ms.div_euclid(86_400_000)
    }

    /// Counts what one message or edit costs.
    pub fn count(&self, content: &str, meta: &str, now_ms: i64) {
        let cost = u64::try_from(content.len().saturating_add(meta.len()))
            .unwrap_or(u64::MAX)
            .saturating_add(ROW_COST);
        if let Ok(mut inner) = self.inner.lock() {
            let day = Self::day(now_ms);
            if inner.0 != day {
                *inner = (day, 0);
            }
            inner.1 = inner.1.saturating_add(cost);
        }
    }

    /// Whether today's budget of the bot's own is used up: then answers
    /// arrive whole, with no edits on the way.
    pub fn spent(&self, now_ms: i64) -> bool {
        self.inner
            .lock()
            .map(|inner| inner.0 == Self::day(now_ms) && inner.1 >= self.most)
            .unwrap_or(true)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn a_person_gets_so_many_an_hour_and_room_again_as_the_hour_passes() {
        let mut h = Hourly::new(2, 100);
        let t = Instant::now();
        assert!(h.take("mia", t).is_ok());
        assert!(h.take("mia", t + Duration::from_secs(600)).is_ok());
        match h.take("mia", t + Duration::from_secs(1200)) {
            Err(Refused::Person(after)) => assert_eq!(after, Duration::from_secs(2400)),
            other => panic!("{other:?}"),
        }
        // Someone else is not held to Mia's count.
        assert!(h.take("tom", t + Duration::from_secs(1200)).is_ok());
        assert!(h.take("mia", t + HOUR).is_ok());
    }

    #[test]
    fn everyone_together_gets_so_many_an_hour() {
        let mut h = Hourly::new(10, 3);
        let t = Instant::now();
        for who in ["a", "b", "c"] {
            assert!(h.take(who, t).is_ok());
        }
        assert!(matches!(h.take("d", t), Err(Refused::Everyone(_))));
        // Refused questions do not count.
        assert!(h.take("d", t + HOUR).is_ok());
    }

    #[test]
    fn the_people_remembered_are_bounded() {
        let mut h = Hourly::new(1, usize::MAX);
        let t = Instant::now();
        for i in 0..MAX_PEOPLE {
            assert!(h.take(&i.to_string(), t).is_ok());
        }
        assert!(h.take("one more", t).is_err());
        assert!(h.take("one more", t + HOUR).is_ok());
        assert!(h.people.len() <= MAX_PEOPLE);
    }

    #[test]
    fn someone_is_told_no_once_a_minute_and_everyone_ten_times() {
        let mut told = Told::default();
        let t = Instant::now();
        assert!(told.may("mia", t));
        assert!(!told.may("mia", t + Duration::from_secs(30)));
        assert!(told.may("mia", t + MINUTE));
        let mut told = Told::default();
        for i in 0..TOLD_PER_MINUTE {
            assert!(told.may(&i.to_string(), t));
        }
        assert!(!told.may("another", t));
    }

    #[test]
    fn the_pacer_spaces_what_is_written() {
        let pacer = Pacer::new(Duration::from_secs(1));
        let t = Instant::now();
        let a = pacer.reserve(t);
        let b = pacer.reserve(t);
        let c = pacer.reserve(t + Duration::from_secs(10));
        assert!(b >= a + Duration::from_secs(1));
        assert_eq!(c, t + Duration::from_secs(10));
    }

    #[test]
    fn a_day_of_text_is_counted_and_starts_afresh() {
        let spent = Spent::new(1000);
        let day = 86_400_000;
        spent.count(&"x".repeat(600), "", day);
        assert!(!spent.spent(day));
        spent.count("y", "{}", day);
        assert!(spent.spent(day));
        assert!(!spent.spent(day * 2));
        spent.count("z", "", day * 2);
        assert!(!spent.spent(day * 2));
    }
}
