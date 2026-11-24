//! Tables: the relay of `docs/design/games-proposal.md` §4.4.
//!
//! A table is a set of connections, at most one per member, bound to one
//! channel. A member at a table sends opaque bytes and the server passes
//! them to everyone at that table, the sender included, in one order,
//! without storing them. The server knows nothing of what the bytes mean.
//! Tables live in memory only: a restart, or switching tables off, ends
//! all of them.
//!
//! This is the bookkeeping alone; who may sit where, the budgets and
//! telling people are `ws.rs` and `app.rs`. Everything here is called in
//! the server's one turn (`App::turn`).

use std::collections::HashMap;

use crate::voice::SessionId;

/// People at one table.
pub const MAX_SEATS: usize = 16;
/// Tables one member sits at, across all their connections.
pub const MAX_TABLES_PER_MEMBER: usize = 4;
/// Tables on the server. They are cheap, but a number is an end.
pub const MAX_TABLES: usize = 1024;
/// Bytes of one `table_send`, decoded.
pub const MAX_DATA: usize = 4096;
/// The longest base64 that can decode to [`MAX_DATA`] bytes.
pub const MAX_DATA_BASE64: usize = MAX_DATA.div_ceil(3) * 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seat {
    pub user: String,
    pub session: SessionId,
}

#[derive(Debug)]
struct Table {
    channel: String,
    /// In the order people sat down.
    seats: Vec<Seat>,
}

/// What changed at one table, and so who is to be told what: those
/// taken off are told the table is over for them (`users` empty), those
/// still there who sits there now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub id: String,
    pub channel: String,
    /// The connections that are no longer at the table.
    pub off: Vec<SessionId>,
    /// Who sits there now, in order; empty when the table is gone.
    pub seats: Vec<Seat>,
    /// The connections to tell who sits there now: everyone there, or
    /// only the one a seat moved to, when nothing changed for the others.
    pub told: Vec<SessionId>,
}

impl Change {
    pub fn users(&self) -> Vec<String> {
        self.seats.iter().map(|s| s.user.clone()).collect()
    }
}

/// Why a join was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Bound to another channel. Said in the same words as a table or a
    /// channel that is not there.
    NotFound,
    /// A seventeenth person, a fifth table, the thousand and twenty-fifth.
    Full,
}

#[derive(Debug, Default)]
pub struct Tables {
    tables: HashMap<String, Table>,
}

impl Tables {
    pub fn len(&self) -> usize {
        self.tables.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tables.is_empty()
    }

    fn tables_of(&self, user: &str) -> usize {
        self.tables
            .values()
            .filter(|t| t.seats.iter().any(|s| s.user == user))
            .count()
    }

    /// `user` sits down at `id` from `session`, making the table if there
    /// is none. `None`: they sat there from this connection already, and
    /// nothing changed.
    pub fn join(
        &mut self,
        id: &str,
        channel: &str,
        user: &str,
        session: SessionId,
    ) -> Result<Option<Change>, Refused> {
        let mine = self.tables_of(user);
        let count = self.tables.len();
        match self.tables.get(id) {
            Some(table) if table.channel != channel => return Err(Refused::NotFound),
            Some(_) => {}
            None if count >= MAX_TABLES || mine >= MAX_TABLES_PER_MEMBER => {
                return Err(Refused::Full);
            }
            None => {}
        }
        let table = self.tables.entry(id.to_owned()).or_insert_with(|| Table {
            channel: channel.to_owned(),
            seats: Vec::new(),
        });
        let mut off = Vec::new();
        let mut told = None;
        if let Some(seat) = table.seats.iter_mut().find(|s| s.user == user) {
            if seat.session == session {
                return Ok(None);
            }
            // The seat follows the member to the connection they joined
            // from last, as voice does. Who sits there is the same.
            off.push(std::mem::replace(&mut seat.session, session));
            told = Some(vec![session]);
        } else {
            if table.seats.len() >= MAX_SEATS || mine >= MAX_TABLES_PER_MEMBER {
                return Err(Refused::Full);
            }
            table.seats.push(Seat {
                user: user.to_owned(),
                session,
            });
        }
        Ok(Some(Change {
            id: id.to_owned(),
            channel: table.channel.clone(),
            off,
            told: told.unwrap_or_else(|| table.seats.iter().map(|s| s.session).collect()),
            seats: table.seats.clone(),
        }))
    }

    /// The connections at `id` if `user` sits there, and the channel it is
    /// bound to.
    pub fn seated(&self, id: &str, user: &str) -> Option<(String, Vec<SessionId>)> {
        let table = self.tables.get(id)?;
        table.seats.iter().any(|s| s.user == user).then(|| {
            (
                table.channel.clone(),
                table.seats.iter().map(|s| s.session).collect(),
            )
        })
    }

    /// Every seat, as (table, channel, user): for checking who may still
    /// sit where.
    pub fn all_seats(&self) -> Vec<(String, String, String)> {
        self.tables
            .iter()
            .flat_map(|(id, t)| {
                t.seats
                    .iter()
                    .map(|s| (id.clone(), t.channel.clone(), s.user.clone()))
            })
            .collect()
    }

    /// Takes off every seat for which `off(table, channel, seat)` holds. A
    /// table left empty is gone. One change per table that changed.
    pub fn take_off(&mut self, off: impl Fn(&str, &str, &Seat) -> bool) -> Vec<Change> {
        let mut changes = Vec::new();
        for (id, table) in &mut self.tables {
            let (gone, kept): (Vec<Seat>, Vec<Seat>) = std::mem::take(&mut table.seats)
                .into_iter()
                .partition(|s| off(id, &table.channel, s));
            table.seats = kept;
            if !gone.is_empty() {
                changes.push(Change {
                    id: id.clone(),
                    channel: table.channel.clone(),
                    off: gone.into_iter().map(|s| s.session).collect(),
                    told: table.seats.iter().map(|s| s.session).collect(),
                    seats: table.seats.clone(),
                });
            }
        }
        self.tables.retain(|_, t| !t.seats.is_empty());
        // In a fixed order, so that what everyone is told does not depend
        // on how a map happens to lie.
        changes.sort_by(|a, b| a.id.cmp(&b.id));
        changes
    }

    /// `user` gets up from `id`. `None` if they did not sit there.
    pub fn leave(&mut self, id: &str, user: &str) -> Option<Change> {
        if !self
            .tables
            .get(id)
            .is_some_and(|t| t.seats.iter().any(|s| s.user == user))
        {
            return None;
        }
        self.take_off(|table, _, seat| table == id && seat.user == user)
            .pop()
    }

    /// Ends every table.
    pub fn clear(&mut self) -> Vec<Change> {
        self.take_off(|_, _, _| true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn users(change: &Change) -> Vec<&str> {
        change.seats.iter().map(|s| s.user.as_str()).collect()
    }

    #[test]
    fn a_table_is_made_joined_moved_and_left() {
        let mut t = Tables::default();
        let made = t.join("t1", "c", "a", 1).unwrap().unwrap();
        assert_eq!((users(&made), made.off.clone()), (vec!["a"], vec![]));
        // Joining again from the same connection changes nothing.
        assert_eq!(t.join("t1", "c", "a", 1), Ok(None));
        // Another channel is refused like a table that is not there.
        assert_eq!(t.join("t1", "d", "b", 2), Err(Refused::NotFound));
        let b = t.join("t1", "c", "b", 2).unwrap().unwrap();
        assert_eq!(users(&b), vec!["a", "b"]);
        // From another connection of the same member: the seat moves.
        let moved = t.join("t1", "c", "a", 3).unwrap().unwrap();
        assert_eq!(moved.off, vec![1]);
        assert_eq!(moved.seats[0].session, 3);
        // Only the connection the seat moved to is told who sits there.
        assert_eq!(moved.told, vec![3]);
        assert_eq!(b.told, vec![1, 2]);
        assert_eq!(t.seated("t1", "a"), Some(("c".into(), vec![3, 2])));
        assert_eq!(t.seated("t1", "z"), None);
        // Leaving a table one is not at changes nothing.
        assert_eq!(t.leave("t1", "z"), None);
        assert_eq!(t.leave("nope", "a"), None);
        let left = t.leave("t1", "a").unwrap();
        assert_eq!((left.off.clone(), users(&left)), (vec![3], vec!["b"]));
        // The last one out ends the table.
        let last = t.leave("t1", "b").unwrap();
        assert!(last.seats.is_empty());
        assert!(t.is_empty());
    }

    #[test]
    fn everything_has_an_end() {
        let mut t = Tables::default();
        for n in 0..MAX_SEATS {
            t.join("t", "c", &format!("u{n}"), n as u64).unwrap();
        }
        assert_eq!(t.join("t", "c", "late", 99), Err(Refused::Full));
        for n in 0..MAX_TABLES_PER_MEMBER {
            t.join(&format!("m{n}"), "c", "busy", 100).unwrap();
        }
        assert_eq!(t.join("m9", "c", "busy", 100), Err(Refused::Full));
        // Nor at a table that exists.
        t.join("open", "c", "x", 7).unwrap();
        assert_eq!(t.join("open", "c", "busy", 100), Err(Refused::Full));
        let mut n = t.len();
        while n < MAX_TABLES {
            t.join(&format!("f{n}"), "c", &format!("o{n}"), 0).unwrap();
            n += 1;
        }
        assert_eq!(t.join("one-more", "c", "new", 1), Err(Refused::Full));
    }

    #[test]
    fn taking_off_tells_who_is_off_and_who_stays() {
        let mut t = Tables::default();
        t.join("t1", "c", "a", 1).unwrap();
        t.join("t1", "c", "b", 2).unwrap();
        t.join("t2", "d", "a", 1).unwrap();
        let changes = t.take_off(|_, channel, _| channel == "d");
        assert_eq!(changes.len(), 1);
        assert_eq!(
            (changes[0].id.as_str(), changes[0].off.clone()),
            ("t2", vec![1])
        );
        assert!(changes[0].seats.is_empty());
        assert_eq!(t.len(), 1);
        let all = t.clear();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].off, vec![1, 2]);
        assert!(t.is_empty());
        assert!(t.clear().is_empty());
    }
}
