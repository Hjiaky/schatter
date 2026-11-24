//! Eight-ball for two, simplified (the rules in and out are listed in
//! `games/pool/README.md`).

use crate::physics::{Events, FOOT_SPOT, HEAD_SPOT, Table};

/// No game goes on for ever: after this many shots it is a draw.
pub const MAX_SHOTS: u16 = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Solids,
    Stripes,
}

impl Group {
    pub fn has(self, ball: u8) -> bool {
        match self {
            Group::Solids => (1..=7).contains(&ball),
            Group::Stripes => (9..=15).contains(&ball),
        }
    }

    pub fn other(self) -> Group {
        match self {
            Group::Solids => Group::Stripes,
            Group::Stripes => Group::Solids,
        }
    }

    pub fn of(ball: u8) -> Option<Group> {
        [Group::Solids, Group::Stripes]
            .into_iter()
            .find(|g| g.has(ball))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Playing,
    Won(u8),
    Draw,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    /// Whose shot it is: seat 0 or 1. Seat 0 breaks.
    pub turn: u8,
    /// Each seat's group, once the table is no longer open.
    pub groups: [Option<Group>; 2],
    /// Shots played; the next is the break while this is 0.
    pub shots: u16,
    pub outcome: Outcome,
    /// What the last shot did, for the panel; none before the break.
    pub last: Option<Last>,
    /// How the game ended, once it has.
    pub end: Option<End>,
}

/// What a shot did. Not in the state hash: it follows from the shots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Last {
    /// Who shot.
    pub seat: u8,
    pub what: What,
    /// The group the shooter took with this shot.
    pub took: Option<Group>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// A ball of one's own went down (any group's while the table was
    /// open): the shooter goes on.
    Potted,
    /// Nothing of one's own went down: the turn passes.
    Missed,
    Foul(Foul),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Foul {
    /// The cue ball went into a pocket.
    Scratch,
    /// The cue ball touched no ball.
    NoHit,
    /// The cue ball touched this ball first, and it was not one to hit.
    First(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The winner potted the eight after their group.
    Eight,
    /// The loser potted the eight before their group was cleared.
    EightEarly,
    /// The loser potted the eight on a foul.
    EightOnFoul,
    /// The game ran out of shots.
    Shots,
}

impl Rules {
    pub const START: Rules = Rules {
        turn: 0,
        groups: [None, None],
        shots: 0,
        outcome: Outcome::Playing,
        last: None,
        end: None,
    };

    /// Whether every ball of `seat`'s group is off the table, counting
    /// only balls that were already gone before this shot.
    fn cleared_before(&self, seat: u8, table: &Table, events: &Events) -> bool {
        let Some(group) = self.groups[usize::from(seat & 1)] else {
            return false;
        };
        (1..16u8)
            .filter(|b| group.has(*b))
            .all(|b| !table.balls[usize::from(b)].on && !events.was_potted(b))
    }

    /// The shot has settled: who won, who shoots next, and the table put
    /// right (a cue ball or an eight back on).
    pub fn settle(&mut self, table: &mut Table) {
        if self.outcome != Outcome::Playing {
            return;
        }
        let events = table.events;
        let shooter = self.turn & 1;
        let other = shooter ^ 1;
        let is_break = self.shots == 0;
        self.shots = self.shots.saturating_add(1);

        let scratch = events.was_potted(0);
        let mut foul = match events.first_hit {
            _ if scratch => Some(Foul::Scratch),
            None => Some(Foul::NoHit),
            Some(_) => None,
        };
        match (self.groups[usize::from(shooter)], events.first_hit) {
            _ if is_break => {}
            (Some(group), Some(first)) => {
                let on_eight = self.cleared_before(shooter, table, &events);
                let legal = if on_eight {
                    first == 8
                } else {
                    group.has(first)
                };
                if !legal {
                    foul.get_or_insert(Foul::First(first));
                }
            }
            (None, Some(8)) => {
                foul.get_or_insert(Foul::First(8));
            }
            _ => {}
        }

        if events.was_potted(8) {
            if is_break {
                table.respot(8, FOOT_SPOT, 1);
            } else if foul.is_some() {
                self.outcome = Outcome::Won(other);
                self.end = Some(End::EightOnFoul);
            } else if self.cleared_before(shooter, table, &events) {
                self.outcome = Outcome::Won(shooter);
                self.end = Some(End::Eight);
            } else {
                self.outcome = Outcome::Won(other);
                self.end = Some(End::EightEarly);
            }
        }

        let mut took = None;
        if !is_break && foul.is_none() && self.groups[usize::from(shooter)].is_none() {
            let first_group = events.potted().iter().find_map(|b| Group::of(*b));
            if let Some(group) = first_group {
                self.groups[usize::from(shooter)] = Some(group);
                self.groups[usize::from(other)] = Some(group.other());
                took = Some(group);
            }
        }

        let potted_own = events
            .potted()
            .iter()
            .any(|b| match self.groups[usize::from(shooter)] {
                Some(group) => group.has(*b),
                None => Group::of(*b).is_some(),
            });
        let what = match foul {
            Some(foul) => What::Foul(foul),
            None if potted_own => What::Potted,
            None => What::Missed,
        };
        self.last = Some(Last {
            seat: shooter,
            what,
            took,
        });
        if what != What::Potted {
            self.turn = other;
        }
        if scratch && self.outcome == Outcome::Playing {
            table.respot(0, HEAD_SPOT, -1);
        }
        if self.outcome == Outcome::Playing && self.shots >= MAX_SHOTS {
            self.outcome = Outcome::Draw;
            self.end = Some(End::Shots);
        }
    }

    /// The balls of `seat`'s group still on the table, and whether the
    /// eight is the one to play: what the panel shows of each player.
    pub fn left(&self, seat: u8, table: &Table) -> (Option<Group>, u8, bool) {
        let group = self.groups[usize::from(seat & 1)];
        let left = group.map_or(0, |g| {
            (1..16u8)
                .filter(|b| g.has(*b) && table.balls[usize::from(*b)].on)
                .count() as u8
        });
        (group, left, group.is_some() && left == 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::{Ball, H, MM, W};

    fn table_with(balls: &[(usize, i64, i64)]) -> Table {
        let mut t = Table::EMPTY;
        for &(i, x, y) in balls {
            t.balls[i] = Ball {
                x,
                y,
                vx: 0,
                vy: 0,
                on: true,
            };
        }
        t
    }

    fn after(rules: &mut Rules, table: &mut Table, first_hit: Option<u8>, potted: &[u8]) {
        for &b in potted {
            table.balls[usize::from(b)].on = false;
        }
        table.events = Events::NONE;
        table.events.first_hit = first_hit;
        for (k, &b) in potted.iter().enumerate() {
            table.events.potted[k] = b;
        }
        table.events.n_potted = potted.len() as u8;
        rules.settle(table);
    }

    fn full() -> Table {
        let mut v = vec![(0, W / 4, H / 2)];
        for b in 1..16 {
            v.push((
                b,
                W / 2 + (b as i64) * 70 * MM % (W / 3),
                100 * MM + (b as i64) * 60 * MM,
            ));
        }
        table_with(&v)
    }

    #[test]
    fn groups_go_to_whoever_pots_first_after_the_break() {
        let mut rules = Rules::START;
        let mut table = full();
        after(&mut rules, &mut table, Some(1), &[3]); // break: potted, keeps the table open
        assert_eq!(rules.turn, 0);
        assert_eq!(rules.groups, [None, None]);
        after(&mut rules, &mut table, Some(12), &[12, 4]);
        assert_eq!(rules.groups, [Some(Group::Stripes), Some(Group::Solids)]);
        assert_eq!(rules.turn, 0);
        assert_eq!(rules.last.unwrap().took, Some(Group::Stripes));
        assert_eq!(rules.last.unwrap().what, What::Potted);
        after(&mut rules, &mut table, Some(5), &[]); // a solid first: foul
        assert_eq!(
            rules.last,
            Some(Last {
                seat: 0,
                what: What::Foul(Foul::First(5)),
                took: None
            })
        );
        assert_eq!(rules.turn, 1);
    }

    #[test]
    fn a_scratch_passes_the_turn_and_brings_the_cue_ball_back() {
        let mut rules = Rules::START;
        let mut table = full();
        after(&mut rules, &mut table, Some(1), &[2, 0]);
        assert_eq!(rules.turn, 1);
        assert!(table.balls[0].on);
    }

    #[test]
    fn the_eight_wins_only_at_the_end_and_loses_before() {
        let mut rules = Rules::START;
        rules.shots = 5;
        rules.groups = [Some(Group::Solids), Some(Group::Stripes)];
        let mut table = full();
        after(&mut rules, &mut table, Some(1), &[8]);
        assert_eq!(rules.outcome, Outcome::Won(1));
        assert_eq!(rules.end, Some(End::EightEarly));

        let mut rules = Rules::START;
        rules.shots = 5;
        rules.groups = [Some(Group::Solids), Some(Group::Stripes)];
        let mut table = full();
        for b in 1..=7 {
            table.balls[b].on = false;
        }
        after(&mut rules, &mut table, Some(8), &[8]);
        assert_eq!(rules.outcome, Outcome::Won(0));
        assert_eq!(rules.end, Some(End::Eight));

        // Cleared, but the cue ball follows the eight: lost.
        let mut rules = Rules::START;
        rules.shots = 5;
        rules.groups = [Some(Group::Solids), Some(Group::Stripes)];
        let mut table = full();
        for b in 1..=7 {
            table.balls[b].on = false;
        }
        after(&mut rules, &mut table, Some(8), &[8, 0]);
        assert_eq!(rules.outcome, Outcome::Won(1));
        assert_eq!(rules.end, Some(End::EightOnFoul));
        assert_eq!(rules.last.unwrap().what, What::Foul(Foul::Scratch));
    }

    #[test]
    fn a_foul_says_what_it_was() {
        let mut rules = Rules::START;
        rules.shots = 5;
        rules.groups = [Some(Group::Solids), Some(Group::Stripes)];
        let mut table = full();
        let what = |rules: &Rules| rules.last.map(|l| (l.seat, l.what));
        after(&mut rules, &mut table, None, &[]);
        assert_eq!(what(&rules), Some((0, What::Foul(Foul::NoHit))));
        // A stripe first for the solids' player: the ball is named.
        rules.turn = 0;
        after(&mut rules, &mut table, Some(11), &[2]);
        assert_eq!(what(&rules), Some((0, What::Foul(Foul::First(11)))));
        assert_eq!(rules.turn, 1);
        // The cue ball in is said before what it hit first.
        after(&mut rules, &mut table, Some(3), &[0]);
        assert_eq!(what(&rules), Some((1, What::Foul(Foul::Scratch))));
        // Nothing of one's own down is a miss, and passes the turn.
        after(&mut rules, &mut table, Some(4), &[]);
        assert_eq!(what(&rules), Some((0, What::Missed)));
        assert_eq!(rules.turn, 1);
        // Who has what left, and who plays the eight.
        assert_eq!(rules.left(0, &table), (Some(Group::Solids), 6, false));
        for b in 9..=15 {
            table.balls[b].on = false;
        }
        assert_eq!(rules.left(1, &table), (Some(Group::Stripes), 0, true));
        // On the eight, anything else first is a foul.
        after(&mut rules, &mut table, Some(5), &[]);
        assert_eq!(what(&rules), Some((1, What::Foul(Foul::First(5)))));
    }

    #[test]
    fn the_eight_on_the_break_comes_back() {
        let mut rules = Rules::START;
        let mut table = full();
        after(&mut rules, &mut table, Some(1), &[8]);
        assert_eq!(rules.outcome, Outcome::Playing);
        assert!(table.balls[8].on);
    }

    #[test]
    fn a_game_ends_after_so_many_shots() {
        let mut rules = Rules::START;
        let mut table = full();
        for _ in 0..MAX_SHOTS {
            after(&mut rules, &mut table, Some(1), &[]);
        }
        assert_eq!(rules.outcome, Outcome::Draw);
        assert_eq!(rules.end, Some(End::Shots));
    }
}
