//! Ephemeral messages: handed to whoever is connected and may see the
//! channel at that moment, and kept by nobody. The text travels in one
//! frame. Files follow in pieces, each passed on as it arrives and then
//! forgotten; what the server holds of a transfer is who it goes to and how
//! far each file got. Nothing of it is written to the database or to disk.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::voice::SessionId;

/// Bytes all files of one ephemeral message may have together.
pub const MAX_BYTES: u64 = 8 * 1024 * 1024;
/// Bytes of one piece before base64. Its frame stays well below
/// `MAX_FRAME_LEN`, coming in and going out.
pub const PIECE: usize = 192 * 1024;
/// Seconds an author may ask the message to be shown.
pub const MIN_TTL: u32 = 10;
pub const MAX_TTL: u32 = 86_400;
/// How far the author's clock may be from the server's. An ephemeral
/// message is about now; one signed long ago or far ahead is refused, so a
/// signed one cannot be handed out again much later.
pub const CLOCK_SLACK_MS: i64 = 10 * 60 * 1000;
/// Transfers one member may have going at once, and all members together.
pub const OPEN_PER_MEMBER: usize = 2;
pub const MAX_OPEN: usize = 256;
/// A transfer that has not moved for this long, or is this old, is ended.
const IDLE: Duration = Duration::from_secs(30);
const LIFETIME: Duration = Duration::from_secs(15 * 60);
/// Past its first minute, a transfer that has passed on less than this
/// many bytes a second over its life is ended: a slot is for moving files,
/// not for holding. An honest one waits for slow recipients at most
/// [`WAIT`] a piece, which is still three times as fast.
const GRACE: Duration = Duration::from_secs(60);
const MIN_RATE: u64 = 4 * 1024;
/// What an `eph_piece` frame going out has around its data: the tag, the
/// id, the file and the offset.
pub const PIECE_OVERHEAD: u64 = 128;
/// A recipient with more than this unread is waited for before the sender
/// is told to go on ...
pub const BEHIND: usize = 1024 * 1024;
/// ... for at most this long; then the transfer goes on without them.
pub const WAIT: Duration = Duration::from_secs(15);
/// Unread bytes with which a connection is sent no further piece of any
/// transfer: half of what ends a connection (`app::MAX_BACKLOG_BYTES`), so
/// that pieces alone, from however many senders, never reach that.
pub const FULL: usize = crate::app::MAX_BACKLOG_BYTES / 2;

struct File {
    size: u64,
    got: u64,
    hash: [u8; 32],
    hasher: Sha256,
}

/// One message's files on their way through.
pub struct Transfer {
    /// Who sends it, from which connection.
    pub user: String,
    pub session: SessionId,
    pub channel: String,
    /// The connections it goes to, with whose they are.
    pub to: HashMap<SessionId, String>,
    files: Vec<File>,
    /// What is paid for of what goes out (see [`sent_cost`]), and not
    /// passed on yet.
    paid: u64,
    /// Bytes of the files taken so far, all files together.
    moved: u64,
    touched: Instant,
    started: Instant,
    /// The sender has not been told to go on after its last piece.
    pub waiting: bool,
    /// Tells this transfer from a later one under the same id.
    pub serial: u64,
}

/// What a piece did.
#[derive(Debug, PartialEq, Eq)]
pub enum Took {
    More,
    /// It was the last piece of the last file still open.
    Done,
}

/// Why a piece was not taken.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    NoFile,
    /// The file is elsewhere; this is where.
    WrongOffset(u64),
    /// Shorter than a piece and not the end of its file. Every piece is a
    /// frame to everyone who receives, while what was paid for is the
    /// bytes the files were said to have: in pieces of a byte each, a
    /// small file would be a great many frames.
    Short,
    /// More than the file has, or not the bytes that were signed. The
    /// transfer cannot end well and is over.
    Damaged,
    /// What it would send out is more than the sender may: it is over.
    Unpaid,
}

impl Transfer {
    pub fn new(
        user: &str,
        session: SessionId,
        channel: &str,
        to: HashMap<SessionId, String>,
        files: &[(u64, [u8; 32])],
    ) -> Self {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let now = Instant::now();
        Transfer {
            user: user.to_owned(),
            session,
            channel: channel.to_owned(),
            to,
            files: files
                .iter()
                .map(|&(size, hash)| File {
                    size,
                    got: 0,
                    hash,
                    hasher: Sha256::new(),
                })
                .collect(),
            paid: 0,
            moved: 0,
            touched: now,
            started: now,
            waiting: false,
            serial: SERIAL.fetch_add(1, Ordering::Relaxed),
        }
    }

    /// What was paid for, as [`sent_cost`] counts it, when it was sent.
    pub fn prepaid(mut self, bytes: u64) -> Self {
        self.paid = bytes;
        self
    }

    /// Pays for a frame of `bytes` going out: from what was paid when the
    /// message was sent, and what that does not cover from `more`. False,
    /// and nothing paid, if `more` refuses.
    pub fn pay(&mut self, bytes: u64, more: impl FnOnce(u64) -> bool) -> bool {
        let short = bytes.saturating_sub(self.paid);
        if short > 0 && !more(short) {
            return false;
        }
        self.paid = self.paid.saturating_sub(bytes);
        true
    }

    /// Takes the piece `data` of file `file` at `at`. `data` is not empty
    /// and at most [`PIECE`] long; the caller checked.
    pub fn take(&mut self, file: usize, at: u64, data: &[u8]) -> Result<Took, Refused> {
        let f = self.files.get_mut(file).ok_or(Refused::NoFile)?;
        if at != f.got || f.got == f.size {
            return Err(Refused::WrongOffset(f.got));
        }
        let len = u64::try_from(data.len()).map_err(|_| Refused::Damaged)?;
        let got = f.got.checked_add(len).ok_or(Refused::Damaged)?;
        if got > f.size {
            return Err(Refused::Damaged);
        }
        if data.len() < PIECE && got < f.size {
            return Err(Refused::Short);
        }
        f.hasher.update(data);
        f.got = got;
        self.moved = self.moved.saturating_add(len);
        if got == f.size && f.hasher.clone().finalize().as_slice() != f.hash {
            return Err(Refused::Damaged);
        }
        self.touched = Instant::now();
        Ok(if self.files.iter().all(|f| f.got == f.size) {
            Took::Done
        } else {
            Took::More
        })
    }

    /// The sender was told to go on.
    pub fn go_on(&mut self) {
        self.waiting = false;
        self.touched = Instant::now();
    }

    fn stale(&self, now: Instant) -> bool {
        let age = now.saturating_duration_since(self.started);
        let owed = age.saturating_sub(GRACE).as_secs().saturating_mul(MIN_RATE);
        (!self.waiting && now.saturating_duration_since(self.touched) >= IDLE)
            || age >= LIFETIME
            || self.moved < owed
    }
}

/// What passing on files of these sizes costs for each connection they go
/// to: the frames as they go out, base64 and all, in pieces of [`PIECE`].
/// Smaller pieces cost more, and are paid for as they come.
pub fn sent_cost(sizes: impl IntoIterator<Item = u64>) -> u64 {
    let piece = PIECE as u64;
    let encoded = |n: u64| n.div_ceil(3).saturating_mul(4);
    sizes.into_iter().fold(0u64, |sum, size| {
        let full = size / piece;
        let rest = size % piece;
        let mut cost = full.saturating_mul(encoded(piece).saturating_add(PIECE_OVERHEAD));
        if rest > 0 {
            cost = cost.saturating_add(encoded(rest).saturating_add(PIECE_OVERHEAD));
        }
        sum.saturating_add(cost)
    })
}

/// What one piece costs going out, for each connection it goes to: its
/// data as it came (base64) and its frame.
pub fn piece_cost(encoded_len: usize) -> u64 {
    u64::try_from(encoded_len)
        .unwrap_or(u64::MAX)
        .saturating_add(PIECE_OVERHEAD)
}

/// The transfers going on, by message id.
#[derive(Default)]
pub struct Relays {
    map: Mutex<HashMap<String, Transfer>>,
}

impl Relays {
    fn map(&self) -> MutexGuard<'_, HashMap<String, Transfer>> {
        self.map.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether `user` may start the transfer `id` now; the reason if not.
    pub fn can_open(&self, user: &str, id: &str) -> Result<(), &'static str> {
        let map = self.map();
        if map.contains_key(id) {
            return Err("Duplicate message id.");
        }
        if map.values().filter(|t| t.user == user).count() >= OPEN_PER_MEMBER {
            return Err("Wait until your other files have arrived.");
        }
        if map.len() >= MAX_OPEN {
            return Err("The server is passing on too many files right now. Try again soon.");
        }
        Ok(())
    }

    /// Call after [`Relays::can_open`] within the same turn.
    pub fn open(&self, id: &str, transfer: Transfer) {
        self.map().insert(id.to_owned(), transfer);
    }

    /// Runs `f` on the transfer `id`, if there is one.
    pub fn with<R>(&self, id: &str, f: impl FnOnce(&mut Transfer) -> R) -> Option<R> {
        self.map().get_mut(id).map(f)
    }

    /// Runs `f` on the transfer `id` if it is still the one numbered
    /// `serial`, not a later one that took over the id.
    pub fn with_serial<R>(
        &self,
        id: &str,
        serial: u64,
        f: impl FnOnce(&mut Transfer) -> R,
    ) -> Option<R> {
        self.map().get_mut(id).filter(|t| t.serial == serial).map(f)
    }

    pub fn remove(&self, id: &str) -> Option<Transfer> {
        self.map().remove(id)
    }

    /// Ends the transfer `id` if it is still the one numbered `serial`.
    pub fn remove_serial(&self, id: &str, serial: u64) -> Option<Transfer> {
        let mut map = self.map();
        if map.get(id)?.serial != serial {
            return None;
        }
        map.remove(id)
    }

    /// Ends what `session` was sending.
    pub fn sent_by(&self, session: SessionId) -> Vec<(String, Transfer)> {
        let mut map = self.map();
        let ids: Vec<String> = map
            .iter()
            .filter(|(_, t)| t.session == session)
            .map(|(id, _)| id.clone())
            .collect();
        ids.into_iter()
            .filter_map(|id| map.remove(&id).map(|t| (id, t)))
            .collect()
    }

    /// `session` is gone and receives nothing more. Returns, ended, the
    /// transfers that were left with nobody to go to.
    pub fn forget_recipient(&self, session: SessionId) -> Vec<(String, Transfer)> {
        let mut map = self.map();
        let mut empty = Vec::new();
        for (id, t) in map.iter_mut() {
            if t.to.remove(&session).is_some() && t.to.is_empty() {
                empty.push(id.clone());
            }
        }
        empty
            .into_iter()
            .filter_map(|id| map.remove(&id).map(|t| (id, t)))
            .collect()
    }

    /// Ends and returns the transfers that stopped moving or took too long.
    pub fn stale(&self) -> Vec<(String, Transfer)> {
        let now = Instant::now();
        let mut map = self.map();
        let ids: Vec<String> = map
            .iter()
            .filter(|(_, t)| t.stale(now))
            .map(|(id, _)| id.clone())
            .collect();
        ids.into_iter()
            .filter_map(|id| map.remove(&id).map(|t| (id, t)))
            .collect()
    }

    pub fn len(&self) -> usize {
        self.map().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transfer(files: &[&[u8]]) -> Transfer {
        let files: Vec<(u64, [u8; 32])> = files
            .iter()
            .map(|f| (f.len() as u64, Sha256::digest(f).into()))
            .collect();
        Transfer::new("u", 1, "c", HashMap::from([(2, "v".to_owned())]), &files)
    }

    #[test]
    fn pieces_in_order_complete_the_files() {
        let long = vec![7u8; PIECE + 5];
        let mut t = transfer(&[&long, b"x"]);
        assert_eq!(t.take(0, 0, &long[..PIECE]), Ok(Took::More));
        assert_eq!(
            t.take(0, 0, &long[..PIECE]),
            Err(Refused::WrongOffset(PIECE as u64))
        );
        assert_eq!(t.take(0, PIECE as u64, &long[PIECE..]), Ok(Took::More));
        assert_eq!(
            t.take(0, long.len() as u64, b"!"),
            Err(Refused::WrongOffset(long.len() as u64))
        );
        assert_eq!(t.take(2, 0, b"x"), Err(Refused::NoFile));
        assert_eq!(t.take(1, 0, b"x"), Ok(Took::Done));
    }

    #[test]
    fn a_piece_is_whole_unless_it_ends_its_file() {
        let long = vec![7u8; 2 * PIECE + 5];
        let mut t = transfer(&[&long]);
        for short in [1, PIECE - 1] {
            assert_eq!(t.take(0, 0, &long[..short]), Err(Refused::Short));
        }
        assert_eq!(t.take(0, 0, &long[..PIECE]), Ok(Took::More));
        let at = PIECE as u64;
        assert_eq!(t.take(0, at, &long[PIECE..PIECE + 4]), Err(Refused::Short));
        assert_eq!(t.take(0, at, &long[PIECE..2 * PIECE]), Ok(Took::More));
        // The end may be as short as it is.
        assert_eq!(t.take(0, 2 * at, &long[2 * PIECE..]), Ok(Took::Done));
    }

    #[test]
    fn too_much_or_other_bytes_are_damage() {
        let mut t = transfer(&[b"abc"]);
        assert_eq!(t.take(0, 0, b"abcd"), Err(Refused::Damaged));
        let mut t = transfer(&[b"abc"]);
        assert_eq!(t.take(0, 0, b"abd"), Err(Refused::Damaged));
    }

    #[test]
    fn a_member_has_two_transfers_at_most() {
        let relays = Relays::default();
        relays.open("a", transfer(&[b"1"]));
        assert_eq!(relays.can_open("u", "a"), Err("Duplicate message id."));
        relays.open("b", transfer(&[b"1"]));
        assert!(relays.can_open("u", "c").is_err());
        assert!(relays.can_open("w", "c").is_ok());
        assert_eq!(relays.sent_by(1).len(), 2);
        assert!(relays.is_empty());
    }

    #[test]
    fn a_transfer_without_recipients_ends() {
        let relays = Relays::default();
        relays.open("a", transfer(&[b"1"]));
        let ended = relays.forget_recipient(2);
        assert_eq!(ended.len(), 1);
        assert!(relays.is_empty());
    }

    // fix-01: relay
    #[test]
    fn a_transfer_that_trickles_ends() {
        let now = Instant::now();
        let mut t = transfer(&[&[7u8; 1024 * 1024]]);
        let Some(started) = now.checked_sub(Duration::from_secs(120)) else {
            return;
        };
        t.started = started;
        // One piece now and then keeps it from being idle, not alive:
        // pieces are whole (`Refused::Short`), and one in two minutes is
        // still less than a transfer owes by then.
        assert_eq!(t.take(0, 0, &[7u8; PIECE]), Ok(Took::More));
        assert!(t.stale(now), "a minute past the grace with one piece moved");
        // What an honest transfer moves in that time is plenty.
        assert_eq!(t.take(0, PIECE as u64, &[7u8; PIECE]), Ok(Took::More));
        assert!(!t.stale(now));
        // Still young: nothing is owed yet.
        let mut young = transfer(&[&[7u8; 2 * PIECE]]);
        assert_eq!(young.take(0, 0, &[7u8; PIECE]), Ok(Took::More));
        assert!(!young.stale(Instant::now()));
    }

    #[test]
    fn what_goes_out_is_paid_for_as_it_is_sent() {
        // One full piece and one of a byte: both as base64, both framed.
        let piece = PIECE as u64;
        assert_eq!(
            sent_cost([piece + 1]),
            piece / 3 * 4 + 4 + 2 * PIECE_OVERHEAD
        );
        assert_eq!(sent_cost([]), 0);
        assert_eq!(sent_cost([u64::MAX, u64::MAX]), u64::MAX);
        // An honest transfer is covered by what it paid ...
        let mut t = transfer(&[b"x"]).prepaid(sent_cost([1]));
        assert!(t.pay(piece_cost(4), |_| false));
        // ... one in small pieces pays for each one past that.
        let mut t = transfer(&[b"xx"]).prepaid(sent_cost([2]));
        assert!(t.pay(piece_cost(4), |_| false));
        assert!(!t.pay(piece_cost(4), |_| false));
        let mut asked = 0;
        assert!(t.pay(piece_cost(4), |n| {
            asked = n;
            true
        }));
        assert_eq!(asked, piece_cost(4));
    }

    #[test]
    fn a_later_transfer_under_the_same_id_is_not_the_earlier_one() {
        let relays = Relays::default();
        let first = transfer(&[b"1"]);
        let old = first.serial;
        relays.open("a", first);
        assert_eq!(relays.with_serial("a", old, |_| ()), Some(()));
        relays.remove("a");
        relays.open("a", transfer(&[b"1"]));
        assert_eq!(relays.with_serial("a", old, |_| ()), None);
        assert!(relays.remove_serial("a", old).is_none());
        assert_eq!(relays.len(), 1);
    }
}
