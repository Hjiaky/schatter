//! Who reacted to the messages on screen (`watchReactions` of the web's
//! `server.svelte.ts`). The counts on the chips are the server's word until
//! the signed reactions are asked for, one message after the other, and the
//! core passes on those their authors signed; then they count those, as the
//! web client does (`chip_count` in `chat.rs`). Their names stand in a
//! chip's tooltip.
//!
//! Everything here has an end, whatever a server answers: one request at a
//! time and at most two a second, an answer waited for ten seconds, a
//! server that answers nothing asked no more, and what is kept counted by
//! messages and by people.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use schatter_core::wire::{MAX_EMOJI, Reaction};

/// Names in one tooltip; whoever else reacted is counted (`REACT_NAMES`).
pub const NAMES: usize = 12;
/// Different emoji kept for one message (`REACT_EMOJI`: what a server lets
/// a message have).
const EMOJI: usize = 20;
/// Messages on screen that are asked about, the newest first.
pub const WANTED: usize = 50;
/// Messages whose reactions are kept, and people kept in all of them, for
/// one server: beyond either, the answers that came first go.
const KEPT: usize = 500;
const KEPT_PEOPLE: usize = 20_000;
/// Between two requests, how long an answer is waited for, how long
/// nothing is asked after one that did not come, and how many may fail to
/// come in a row before the server is asked no more (it does not know the
/// request, or keeps its answers back) until it is connected to again.
const EVERY: Duration = Duration::from_millis(500);
const WAIT: Duration = Duration::from_secs(10);
const PAUSE: Duration = Duration::from_secs(5);
const SILENT: u8 = 3;
/// How often one message is asked about without an answer, and how many
/// messages that is remembered for.
const TRIES: u8 = 2;
const TRIED: usize = 5000;

/// Who gave each emoji of one message, in the order the server lists them.
type By = Vec<(String, Vec<String>)>;

struct Job {
    id: String,
    at: Instant,
    /// A reaction to this message came by itself meanwhile: the answer
    /// may be from before it, and is not kept.
    stale: bool,
    /// The message was deleted while this was waited for.
    gone: bool,
}

#[derive(Default)]
pub struct Reacted {
    kept: HashMap<String, By>,
    /// The messages kept, the first to come first.
    order: VecDeque<String>,
    people: usize,
    wanted: Vec<String>,
    job: Option<Job>,
    asked: Option<Instant>,
    resting: Option<Instant>,
    tries: HashMap<String, u8>,
    silent: u8,
}

impl Reacted {
    /// The messages on screen that have reactions, the most important
    /// first. What is not on screen is not asked for.
    pub fn want(&mut self, mut ids: Vec<String>) {
        ids.truncate(WANTED);
        self.wanted = ids;
    }

    /// The message to ask about now, if any: nothing while an answer is
    /// waited for, nothing sooner than [`EVERY`] after the last, nothing
    /// twice.
    pub fn next(&mut self, now: Instant) -> Option<String> {
        if let Some(job) = &self.job {
            if now.saturating_duration_since(job.at) < WAIT {
                return None;
            }
            // No answer: a server that does not know the request, or one
            // that keeps the answer back.
            let id = job.id.clone();
            self.job = None;
            self.silent = self.silent.saturating_add(1);
            self.tried(id);
            self.resting = Some(now);
        }
        let since = |at: Option<Instant>| at.map(|at| now.saturating_duration_since(at));
        if self.silent >= SILENT
            || since(self.resting).is_some_and(|d| d < PAUSE)
            || since(self.asked).is_some_and(|d| d < EVERY)
        {
            return None;
        }
        let id = self
            .wanted
            .iter()
            .find(|id| {
                !self.kept.contains_key(*id) && self.tries.get(*id).copied().unwrap_or(0) < TRIES
            })?
            .clone();
        self.asked = Some(now);
        self.job = Some(Job {
            id: id.clone(),
            at: now,
            stale: false,
            gone: false,
        });
        Some(id)
    }

    fn tried(&mut self, id: String) {
        if self.tries.len() >= TRIED && !self.tries.contains_key(&id) {
            // Full: whoever is asked about from here on is asked once more
            // than they would have been, which the pace still bounds.
            self.tries.clear();
        }
        let n = self.tries.entry(id).or_insert(0);
        *n = n.saturating_add(1);
    }

    /// The reactions to a message came, each signed by who gave it (the
    /// core left out the others). Only the answer to what was asked is
    /// taken, and only once. Says whether anything is kept of it.
    pub fn answer(&mut self, id: &str, items: &[Reaction]) -> bool {
        let Some(job) = self.job.take_if(|job| job.id == id) else {
            return false;
        };
        self.silent = 0;
        if job.stale {
            return false;
        }
        let mut by: By = Vec::new();
        for r in items {
            if r.emoji.is_empty() || r.emoji.len() > MAX_EMOJI {
                continue;
            }
            let at = match by.iter().position(|(e, _)| *e == r.emoji) {
                Some(at) => at,
                None if by.len() < EMOJI => {
                    by.push((r.emoji.clone(), Vec::new()));
                    by.len() - 1
                }
                None => continue,
            };
            // The same reaction twice counts once.
            if !by[at].1.contains(&r.user) {
                by[at].1.push(r.user.clone());
            }
        }
        self.keep(id, by);
        true
    }

    fn keep(&mut self, id: &str, by: By) {
        self.forget(id);
        self.people += by.iter().map(|(_, users)| users.len()).sum::<usize>();
        self.kept.insert(id.to_owned(), by);
        self.order.push_back(id.to_owned());
        // The oldest answers give way; the one that just came stays.
        while (self.kept.len() > KEPT || self.people > KEPT_PEOPLE) && self.order.len() > 1 {
            if let Some(oldest) = self.order.front().cloned() {
                self.forget(&oldest);
            }
        }
    }

    /// A message was deleted: what is kept of it goes, and a fetch for it
    /// that is waited for is told so, for the error it will be answered
    /// with (`reactJob.gone`).
    pub fn deleted(&mut self, id: &str) {
        if let Some(job) = &mut self.job
            && job.id == id
        {
            job.gone = true;
        }
        self.forget(id);
    }

    /// The server refused something and named nothing (`error` without a
    /// reference), while a fetch is waited for. As the web client does:
    /// "not found" after the message went away is that fetch, and nobody
    /// needs telling (`true`); "slow down" may be meant for it, so the fetch
    /// is given up for now, counted, and the next waits a while; it is
    /// still said (`false`), as every refusal is.
    pub fn refused(&mut self, code: &str, now: Instant) -> bool {
        let Some(job) = &self.job else {
            return false;
        };
        match code {
            "not_found" if job.gone => {
                self.job = None;
                true
            }
            "rate_limited" => {
                let id = job.id.clone();
                self.job = None;
                self.tried(id);
                self.resting = Some(now);
                false
            }
            _ => false,
        }
    }

    /// A message is gone, or what is kept of it no longer holds.
    pub fn forget(&mut self, id: &str) {
        if let Some(by) = self.kept.remove(id) {
            let people = by.iter().map(|(_, users)| users.len()).sum::<usize>();
            self.people = self.people.saturating_sub(people);
            self.order.retain(|kept| kept != id);
        }
    }

    /// A reaction given or taken back, signed (the core passes on no
    /// other), as it arrives by itself.
    pub fn live(&mut self, id: &str, user: &str, emoji: &str, on: bool) {
        if let Some(job) = &mut self.job
            && job.id == id
        {
            job.stale = true;
        }
        let Some(by) = self.kept.get_mut(id) else {
            return;
        };
        let at = by.iter().position(|(e, _)| e == emoji);
        match (on, at) {
            (true, Some(at)) => {
                if !by[at].1.iter().any(|u| u == user) {
                    by[at].1.push(user.to_owned());
                    self.people += 1;
                }
            }
            (true, None) => {
                if by.len() < EMOJI && !emoji.is_empty() && emoji.len() <= MAX_EMOJI {
                    by.push((emoji.to_owned(), vec![user.to_owned()]));
                    self.people += 1;
                }
            }
            (false, Some(at)) => {
                let before = by[at].1.len();
                by[at].1.retain(|u| u != user);
                self.people = self.people.saturating_sub(before - by[at].1.len());
                if by[at].1.is_empty() {
                    by.remove(at);
                }
            }
            (false, None) => {}
        }
        // One message cannot outgrow what all of them may hold.
        if self.people > KEPT_PEOPLE {
            self.forget(id);
        }
    }

    /// Whether the reactions to a message were checked (asked for and
    /// answered): until then the counts on its chips are the server's word
    /// alone (`reactionsChecked`).
    pub fn checked(&self, id: &str) -> bool {
        self.kept.contains_key(id)
    }

    /// Who gave `emoji` to a message, if its reactions were checked.
    /// `Some(&[])`: checked, and nobody signed such a reaction.
    pub fn of(&self, id: &str, emoji: &str) -> Option<&[String]> {
        let by = self.kept.get(id)?;
        Some(
            by.iter()
                .find(|(e, _)| e == emoji)
                .map_or(&[][..], |(_, users)| users.as_slice()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(user: &str, emoji: &str) -> Reaction {
        Reaction {
            user: user.into(),
            emoji: emoji.into(),
            ts: 1,
            sig: String::new(),
        }
    }

    fn ids(n: std::ops::Range<usize>) -> Vec<String> {
        n.map(|i| format!("m{i}")).collect()
    }

    /// What an error that names nothing means for a fetch that waits
    /// (`server.svelte.ts`): quiet once the message is gone, a rest after
    /// "slow down", and nothing for what is no answer to it.
    #[test]
    fn an_error_for_a_fetch_is_taken_as_the_web_takes_it() {
        let mut w = Reacted::default();
        let start = Instant::now();
        // With nothing waited for, nothing is meant.
        assert!(!w.refused("not_found", start));
        w.want(ids(0..3));
        assert_eq!(w.next(start).as_deref(), Some("m0"));
        // "Not found" for a message still there is said.
        assert!(!w.refused("not_found", start));
        assert!(w.job.is_some());
        // The message went away: it is that fetch, and nobody is told.
        w.deleted("m0");
        assert!(w.refused("not_found", start));
        assert!(w.job.is_none());
        // The window no longer shows it.
        w.want(ids(1..3));
        let later = start + Duration::from_secs(1);
        assert_eq!(w.next(later).as_deref(), Some("m1"));
        // "Slow down": the fetch comes to nothing, counted, and the next
        // waits; the error is still said.
        assert!(!w.refused("rate_limited", later));
        assert!(w.job.is_none());
        assert_eq!(w.tries.get("m1"), Some(&1));
        assert_eq!(w.next(later + Duration::from_secs(1)), None);
        assert_eq!(w.next(later + PAUSE).as_deref(), Some("m1"));
        // Anything else changes nothing.
        assert!(!w.refused("forbidden", later));
        assert!(w.job.is_some());
    }

    /// A chip is dashed until who reacted is checked: when the answer
    /// came, and not after the message is gone.
    #[test]
    fn a_message_is_checked_once_its_answer_came() {
        let mut w = Reacted::default();
        let start = Instant::now();
        w.want(ids(0..2));
        assert!(!w.checked("m0"));
        assert_eq!(w.next(start).as_deref(), Some("m0"));
        assert!(!w.checked("m0"), "asked, not answered");
        assert!(w.answer("m0", &[r("a", "👍")]));
        assert!(w.checked("m0"));
        // Checked with nobody who signed: still checked.
        assert_eq!(
            w.next(start + Duration::from_secs(1)).as_deref(),
            Some("m1")
        );
        assert!(w.answer("m1", &[]));
        assert!(w.checked("m1"));
        w.deleted("m0");
        assert!(!w.checked("m0"));
    }

    #[test]
    fn one_message_is_asked_about_at_a_time_and_at_most_two_a_second() {
        let mut w = Reacted::default();
        let start = Instant::now();
        w.want(ids(0..200));
        assert_eq!(w.wanted.len(), WANTED);
        assert_eq!(w.next(start).as_deref(), Some("m0"));
        // Not while the answer is waited for.
        assert_eq!(w.next(start + Duration::from_secs(1)), None);
        assert!(w.answer("m0", &[r("a", "👍")]));
        // Not at once after it either.
        assert_eq!(w.next(start + Duration::from_millis(100)), None);
        assert_eq!(
            w.next(start + Duration::from_millis(500)).as_deref(),
            Some("m1")
        );
        // What was answered is not asked for again.
        assert!(w.answer("m1", &[]));
        w.want(ids(0..2));
        assert_eq!(w.next(start + Duration::from_secs(60)), None);
    }

    #[test]
    fn a_server_that_does_not_answer_is_asked_ever_less_and_then_no_more() {
        let mut w = Reacted::default();
        let mut now = Instant::now();
        w.want(ids(0..50));
        let mut asked = Vec::new();
        // An hour of looking, a second at a time.
        for _ in 0..3600 {
            if let Some(id) = w.next(now) {
                asked.push(id);
            }
            now += Duration::from_secs(1);
        }
        // Three that got no answer, each waited for and rested after.
        assert_eq!(asked, ["m0", "m0", "m1"]);
        assert!(w.job.is_none());
        // An answer nobody waits for is not taken.
        assert!(!w.answer("m0", &[r("a", "👍")]));
        assert!(w.of("m0", "👍").is_none());
    }

    #[test]
    fn only_the_answer_to_what_was_asked_is_taken_and_only_once() {
        let mut w = Reacted::default();
        let now = Instant::now();
        w.want(ids(0..3));
        assert_eq!(w.next(now).as_deref(), Some("m0"));
        assert!(!w.answer("m2", &[r("a", "👍")]));
        assert!(w.of("m2", "👍").is_none());
        assert!(w.answer("m0", &[r("a", "👍"), r("a", "👍"), r("b", "👍")]));
        assert_eq!(
            w.of("m0", "👍"),
            Some(&["a".to_owned(), "b".to_owned()][..])
        );
        // Checked, and nobody signed this one.
        assert_eq!(w.of("m0", "🎉"), Some(&[][..]));
        assert!(!w.answer("m0", &[r("z", "👍")]));
        assert_eq!(w.of("m0", "👍").map(<[String]>::len), Some(2));
    }

    #[test]
    fn what_is_kept_has_an_end_whatever_a_server_answers() {
        let mut w = Reacted::default();
        let mut now = Instant::now();
        // Fifty people on each of thirty emoji, one of them far too
        // long, for each of six hundred messages.
        let crowd: Vec<Reaction> = (0..30)
            .flat_map(|e| {
                (0..50).map(move |u| {
                    r(
                        &format!("{u:064x}"),
                        &if e == 29 {
                            "x".repeat(MAX_EMOJI + 1)
                        } else {
                            format!("e{e}")
                        },
                    )
                })
            })
            .collect();
        for i in 0..600 {
            w.want(vec![format!("m{i}")]);
            assert_eq!(w.next(now), Some(format!("m{i}")));
            assert!(w.answer(&format!("m{i}"), &crowd));
            now += EVERY;
            assert_eq!(w.kept.len(), w.order.len());
            assert_eq!(
                w.people,
                w.kept
                    .values()
                    .flat_map(|by| by.iter().map(|(_, users)| users.len()))
                    .sum::<usize>()
            );
            assert!(w.people <= KEPT_PEOPLE);
            // The newest stays, held to the emoji a message can have.
            let newest = &w.kept[&format!("m{i}")];
            assert_eq!(newest.len(), EMOJI);
            assert!(
                newest
                    .iter()
                    .all(|(e, users)| e.len() <= MAX_EMOJI && users.len() == 50)
            );
        }
        assert_eq!(w.kept.len(), KEPT_PEOPLE / (EMOJI * 50));
        assert!(w.of("m0", "e0").is_none());
        // Small answers: the first to come go.
        let mut w = Reacted::default();
        for i in 0..KEPT + 10 {
            w.want(vec![format!("m{i}")]);
            w.next(now);
            w.answer(&format!("m{i}"), &[r("a", "👍")]);
            now += EVERY;
        }
        assert_eq!(w.kept.len(), KEPT);
        assert!(w.of("m0", "👍").is_none());
        assert!(w.of(&format!("m{}", KEPT + 9), "👍").is_some());
        // Those asked about without an answer are remembered up to an end.
        for i in 0..2 * TRIED {
            w.tried(format!("t{i}"));
            assert!(w.tries.len() <= TRIED);
        }
    }

    #[test]
    fn a_reaction_that_arrives_by_itself_is_counted_once() {
        let mut w = Reacted::default();
        let now = Instant::now();
        w.want(ids(0..2));
        w.next(now);
        w.answer("m0", &[r("a", "👍")]);
        w.live("m0", "b", "👍", true);
        w.live("m0", "b", "👍", true);
        w.live("m0", "c", "🎉", true);
        assert_eq!(w.of("m0", "👍").map(<[String]>::len), Some(2));
        assert_eq!(w.of("m0", "🎉").map(<[String]>::len), Some(1));
        assert_eq!(w.people, 3);
        w.live("m0", "a", "👍", false);
        w.live("m0", "a", "👍", false);
        w.live("m0", "c", "🎉", false);
        w.live("m0", "nobody", "❓", false);
        assert_eq!(w.of("m0", "👍"), Some(&["b".to_owned()][..]));
        assert_eq!(w.of("m0", "🎉"), Some(&[][..]));
        assert_eq!(w.people, 1);
        // No more emoji than a message can have, none too long.
        for e in 0..100 {
            w.live("m0", "d", &format!("e{e}"), true);
        }
        w.live("m0", "d", &"x".repeat(MAX_EMOJI + 1), true);
        assert_eq!(w.kept["m0"].len(), EMOJI);
        // Of a message nothing is kept of, nothing is made up.
        w.live("m9", "a", "👍", true);
        assert!(w.of("m9", "👍").is_none());
        // An answer that may be older than what came by itself is not
        // kept, and the message is asked about again.
        assert_eq!(w.next(now + EVERY).as_deref(), Some("m1"));
        w.live("m1", "a", "👍", true);
        assert!(!w.answer("m1", &[]));
        assert!(w.of("m1", "👍").is_none());
        assert_eq!(w.next(now + EVERY + EVERY).as_deref(), Some("m1"));
        // A message that is gone takes its people with it.
        w.forget("m0");
        assert_eq!((w.people, w.order.len()), (0, 0));
    }
}
