//! What one has of cases on a server, as the web client keeps it
//! (`client/src/lib/cases.ts`, `ServerConn` in `server.svelte.ts`): the
//! unopened cases, the time towards the next, the items and the one worn,
//! the news of cases that came, and a case asked to be opened.
//!
//! A server's word is held to what it can be. The core passes on a
//! `cases` frame only if it adds up against what `ready` listed (see
//! `Shelf` in `core/src/session.rs`); here it is taken whole or not at all
//! again, so that nothing held is ever a shelf that cannot be, whatever
//! came between.

use schatter_core::wire::{CaseCounts, CaseState, Item, MAX_ITEMS, MAX_TIER};

/// Unopened cases shown at most; a server holds a member to 200.
pub const MAX_CASES: u32 = 100_000;
/// Items fused into one at most, whatever a server says: the seats there
/// are round the crucible (`MAX_TAKES`).
pub const MAX_TAKES: usize = 20;
/// The most milliseconds towards a case that are believed: a day.
const MAX_MS: u32 = 86_400_000;

/// Where cases that came are from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    Time,
    Gift,
}

/// Cases that came, and a number that goes up each time, so that the same
/// news twice is seen twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gain {
    pub n: u32,
    pub by: By,
    pub serial: u64,
}

/// What we have of cases on one server.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Held {
    pub n: u32,
    pub today: u32,
    /// Time towards the next case as best known here: what the server last
    /// said, plus every second since in which it counts.
    pub ms: u32,
    pub worn: Option<String>,
    /// Oldest first, as the server lists them; at most [`MAX_ITEMS`].
    pub items: Vec<Item>,
    /// The cases that came last.
    pub gain: Option<Gain>,
    /// The serial of the news that was looked at or put away.
    pub seen: u64,
    /// `case_open` sent and not answered.
    pub opening: u32,
    /// What was in the case opened last from here, until the next is asked
    /// for; and why the server refused one, by its code.
    pub opened: Option<Item>,
    pub refused: Option<String>,
    /// `case_craft` sent and not answered: one at a time.
    pub fusing: bool,
}

fn counts(n: u32, today: u32, ms: u32) -> Option<(u32, u32, u32)> {
    (n <= MAX_CASES).then_some((
        n,
        if today <= MAX_CASES { today } else { 0 },
        if ms <= MAX_MS { ms } else { 0 },
    ))
}

impl Held {
    /// What `ready` says, whole, or nothing where it cannot be (`readCases`):
    /// what was asked and the news are kept, the rest is the server's now.
    pub fn ready(&mut self, cases: Option<&CaseState>) {
        let read = cases.and_then(|c| {
            let (n, today, ms) = counts(c.n, c.today, c.ms)?;
            c.sound()
                .then(|| (n, today, ms, c.worn.clone(), c.items.clone()))
        });
        let (n, today, ms, worn, items) = read.unwrap_or_default();
        self.n = n;
        self.today = today;
        self.ms = ms;
        self.worn = worn;
        self.items = items;
        // A new connection answers nothing asked on the old one.
        self.opening = 0;
        self.fusing = false;
    }

    /// A `cases` frame (`applyCases`): whether it was taken. Nothing of one
    /// that cannot be is: an item that is none or held already, one gone
    /// that is not held, more than [`MAX_ITEMS`], wearing what is not held.
    pub fn change(
        &mut self,
        cases: &CaseCounts,
        add: Option<&Item>,
        drop: Option<&str>,
        gained: Option<u32>,
        by: Option<&str>,
    ) -> bool {
        let Some((n, today, ms)) = counts(cases.n, cases.today, cases.ms) else {
            return false;
        };
        let mut items = self.items.clone();
        if let Some(drop) = drop {
            let before = items.len();
            items.retain(|i| i.id != drop);
            if items.len() + 1 != before {
                return false;
            }
        }
        if let Some(add) = add {
            if !add.sound() || items.len() >= MAX_ITEMS || self.items.iter().any(|i| i.id == add.id)
            {
                return false;
            }
            items.push(add.clone());
        }
        if let Some(worn) = &cases.worn
            && !items.iter().any(|i| i.id == *worn)
        {
            return false;
        }
        self.n = n;
        self.today = today;
        self.ms = ms;
        self.worn = cases.worn.clone();
        self.items = items;
        // `readGain`: so many are new, by time or as a gift, and no more
        // than are held now.
        let by = match by {
            Some("time") => Some(By::Time),
            Some("gift") => Some(By::Gift),
            _ => None,
        };
        if let (Some(g), Some(by)) = (gained, by)
            && g > 0
            && g <= n
        {
            let serial = self.gain.map_or(0, |g| g.serial).saturating_add(1);
            self.gain = Some(Gain { n: g, by, serial });
        }
        true
    }

    /// News of cases that came and was not looked at.
    pub fn news(&self) -> Option<Gain> {
        self.gain.filter(|g| g.serial != self.seen)
    }

    /// The news was looked at, or put away.
    pub fn saw(&mut self) {
        self.seen = self.gain.map_or(0, |g| g.serial);
    }

    /// A case was asked to be opened.
    pub fn asked(&mut self) {
        self.opened = None;
        self.refused = None;
        self.opening = self.opening.saturating_add(1).min(16);
    }

    /// `case_opened`: taken only as the answer to a case asked for.
    pub fn answered(&mut self, item: &Item) -> bool {
        if self.opening == 0 || !item.sound() {
            return false;
        }
        self.opening -= 1;
        self.opened = Some(item.clone());
        true
    }

    /// An error that names `case_open`: the case was not opened.
    pub fn refused_with(&mut self, code: &str) {
        self.opening = self.opening.saturating_sub(1);
        self.refused = Some(code.chars().take(32).collect());
    }

    /// No answer came: one that comes later is nobody's.
    pub fn given_up(&mut self) {
        self.opening = 0;
    }

    /// Items were asked to be fused.
    pub fn fuse_asked(&mut self) {
        self.fusing = true;
    }

    /// `case_crafted`: taken only as the answer to what was asked for.
    pub fn fused(&mut self, item: &Item) -> bool {
        item.sound() && std::mem::take(&mut self.fusing)
    }

    /// The items of `tier` that can be fused, the oldest first: all but the
    /// one worn, and none of the rarest tier (`fusable`).
    pub fn fusable(&self, tier: u32) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(move |i| {
            tier < MAX_TIER && i.tier == tier && self.worn.as_deref() != Some(i.id.as_str())
        })
    }

    /// One more second in which the server counts our time.
    pub fn tick(&mut self, step_ms: u32) {
        self.ms = self.ms.saturating_add(1000).min(step_ms);
    }

    pub fn item(&self, id: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }
}

/// The key of the refusal the web client says for a server's code.
pub fn refusal(code: &str) -> &'static str {
    match code {
        "no_case" => "cases.refused.none",
        "full" => "cases.refused.full",
        "cases_off" => "cases.refused.off",
        _ => "cases.refused.other",
    }
}

/// The same for `case_craft`.
pub fn not_fused(code: &str) -> &'static str {
    match code {
        "not_found" => "cases.fuse.refused.gone",
        "worn" => "cases.fuse.refused.worn",
        "cases_off" => "cases.refused.off",
        _ => "cases.fuse.refused.other",
    }
}

/// How many items are fused into one, as a server says it; none where that
/// cannot be laid out (`readTakes`).
pub fn takes(told: usize) -> usize {
    if (2..=MAX_TAKES).contains(&told) {
        told
    } else {
        0
    }
}

/// `m:ss` of what is left.
pub fn clock(ms: u32) -> String {
    let s = ms.div_ceil(1000);
    format!("{}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, tier: u32) -> Item {
        Item {
            id: id.into(),
            tier,
            seed: 7,
            heat: 500,
        }
    }

    fn counts_of(n: u32, worn: Option<&str>) -> CaseCounts {
        CaseCounts {
            n,
            today: 1,
            ms: 5,
            worn: worn.map(Into::into),
        }
    }

    #[test]
    fn ready_is_taken_whole_or_not_at_all() {
        let mut held = Held::default();
        let state = CaseState {
            n: 2,
            today: 1,
            ms: 1000,
            worn: Some("a".into()),
            items: vec![item("a", 0), item("b", 4)],
        };
        held.ready(Some(&state));
        assert_eq!(
            (held.n, held.items.len(), held.worn.as_deref()),
            (2, 2, Some("a"))
        );
        // Wearing what is not there: nothing of it.
        let bad = CaseState {
            worn: Some("zz".into()),
            ..state.clone()
        };
        held.ready(Some(&bad));
        assert_eq!((held.n, held.items.len()), (0, 0));
        // More cases than shown, more time than a day: no cases, or no time.
        held.ready(Some(&CaseState {
            n: MAX_CASES + 1,
            ..state.clone()
        }));
        assert_eq!(held.n, 0);
        held.ready(Some(&CaseState {
            ms: u32::MAX,
            ..state
        }));
        assert_eq!((held.n, held.ms), (2, 0));
        held.ready(None);
        assert_eq!(held, Held::default());
    }

    #[test]
    fn a_change_that_cannot_be_changes_nothing() {
        let mut held = Held::default();
        held.ready(Some(&CaseState {
            n: 1,
            items: vec![item("a", 0)],
            ..Default::default()
        }));
        let before = held.clone();
        // Held already, not held, worn and not there, no item.
        assert!(!held.change(&counts_of(1, None), Some(&item("a", 1)), None, None, None));
        assert!(!held.change(&counts_of(1, None), None, Some("x"), None, None));
        assert!(!held.change(&counts_of(1, Some("x")), None, None, None, None));
        assert!(!held.change(&counts_of(1, Some("a")), None, Some("a"), None, None));
        assert!(!held.change(&counts_of(1, None), Some(&item("b", 5)), None, None, None));
        assert!(!held.change(&counts_of(MAX_CASES + 1, None), None, None, None, None));
        assert_eq!(held, before);
        // What can be is taken: one out, one in, worn.
        assert!(held.change(
            &counts_of(0, Some("b")),
            Some(&item("b", 2)),
            Some("a"),
            None,
            None
        ));
        assert_eq!(held.items, vec![item("b", 2)]);
        assert_eq!(held.worn.as_deref(), Some("b"));
    }

    #[test]
    fn no_more_items_than_kept() {
        let mut held = Held::default();
        for i in 0..MAX_ITEMS + 10 {
            held.change(
                &counts_of(0, None),
                Some(&item(&format!("i{i}"), 0)),
                None,
                None,
                None,
            );
        }
        assert_eq!(held.items.len(), MAX_ITEMS);
    }

    #[test]
    fn news_is_said_once_and_only_as_it_can_be() {
        let mut held = Held::default();
        assert!(held.change(&counts_of(2, None), None, None, Some(2), Some("gift")));
        let news = held.news().unwrap();
        assert_eq!((news.n, news.by), (2, By::Gift));
        held.saw();
        assert!(held.news().is_none());
        // More new than held, a reason nobody gives, none: no news.
        held.change(&counts_of(1, None), None, None, Some(2), Some("time"));
        held.change(&counts_of(3, None), None, None, Some(1), Some("found"));
        held.change(&counts_of(3, None), None, None, Some(0), Some("time"));
        assert!(held.news().is_none());
        held.change(&counts_of(3, None), None, None, Some(1), Some("time"));
        assert_eq!(held.news().map(|g| g.by), Some(By::Time));
    }

    #[test]
    fn an_answer_is_taken_only_when_asked() {
        let mut held = Held::default();
        assert!(!held.answered(&item("a", 1)));
        held.asked();
        assert!(!held.answered(&item("a", 9)));
        assert!(held.answered(&item("a", 1)));
        assert!(!held.answered(&item("b", 1)));
        held.asked();
        held.refused_with(&"x".repeat(1000));
        assert_eq!(held.refused.as_deref().map(str::len), Some(32));
        assert_eq!(held.opening, 0);
        assert_eq!(refusal("no_case"), "cases.refused.none");
        assert_eq!(refusal("<b>"), "cases.refused.other");
    }

    /// Ten `cases` frames, as a server sends them for ten items fused,
    /// leave the shelf without the ten and with the one; and what can be
    /// given up is a tier's own, never what is worn, never the rarest.
    #[test]
    fn what_is_fused_goes_one_by_one_and_the_new_one_comes_with_the_last() {
        let mut held = Held::default();
        let mut items: Vec<Item> = (0..12).map(|i| item(&format!("g{i}"), 0)).collect();
        items.push(item("gold", 4));
        held.ready(Some(&CaseState {
            worn: Some("g0".into()),
            items,
            ..Default::default()
        }));
        let can: Vec<String> = held.fusable(0).map(|i| i.id.clone()).collect();
        assert_eq!(can.len(), 11);
        assert_eq!(can[0], "g1");
        assert_eq!(held.fusable(4).count() + held.fusable(u32::MAX).count(), 0);
        for (i, id) in can[..10].iter().enumerate() {
            let new = item("new", 1);
            let add = (i == 9).then_some(&new);
            assert!(held.change(&counts_of(0, Some("g0")), add, Some(id), None, None));
        }
        let left: Vec<&str> = held.items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(left, ["g0", "g11", "gold", "new"]);

        // An answer is one only to what was asked for, and only once.
        assert!(!held.fused(&item("new", 1)));
        held.fuse_asked();
        assert!(!held.fused(&item("new", 9)));
        assert!(held.fused(&item("new", 1)));
        assert!(!held.fused(&item("new", 1)));
        for (told, read) in [
            (0, 0),
            (1, 0),
            (2, 2),
            (10, 10),
            (20, 20),
            (21, 0),
            (usize::MAX, 0),
        ] {
            assert_eq!(takes(told), read);
        }
        assert_eq!(not_fused("worn"), "cases.fuse.refused.worn");
        assert_eq!(not_fused("<b>"), "cases.fuse.refused.other");
    }

    #[test]
    fn the_clock_runs_to_the_step_and_no_further() {
        let mut held = Held::default();
        for _ in 0..5 {
            held.tick(3000);
        }
        assert_eq!(held.ms, 3000);
        assert_eq!(clock(30 * 60_000 - 1), "30:00");
        assert_eq!(clock(61_000), "1:01");
        assert_eq!(clock(0), "0:00");
    }
}
