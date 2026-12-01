//! What one member may ask of the server in a given time.
//!
//! Anyone can write a client, so nothing here relies on a client behaving.
//! Budgets belong to the member, not to a connection: all their connections
//! draw on the same ones, and closing a connection and opening another
//! brings nothing back.

use std::sync::Mutex;
use std::time::{Duration, Instant};

pub struct TokenBucket {
    capacity: f64,
    per_second: f64,
    state: Mutex<(f64, Instant)>,
}

impl TokenBucket {
    pub fn new(capacity: f64, per_second: f64) -> Self {
        Self {
            capacity,
            per_second,
            state: Mutex::new((capacity, Instant::now())),
        }
    }

    pub fn take(&self) -> bool {
        self.take_n(1.0)
    }

    /// Takes `n` tokens at once, or none.
    pub fn take_n(&self, n: f64) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let tokens = self.refilled(&mut state, Instant::now());
        if n <= tokens {
            state.0 -= n.max(0.0);
            true
        } else {
            false
        }
    }

    /// Whether a token could be taken now, without taking it.
    pub fn has_one(&self) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        self.refilled(&mut state, Instant::now()) >= 1.0
    }

    /// Brings the bucket up to `now` and returns what is in it.
    fn refilled(&self, state: &mut (f64, Instant), now: Instant) -> f64 {
        let refill = now.duration_since(state.1).as_secs_f64() * self.per_second;
        state.0 = (state.0 + refill).min(self.capacity);
        state.1 = now;
        state.0
    }

    /// Takes a token, or says how long until one is available.
    pub fn try_take(&self) -> Result<(), Duration> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let tokens = self.refilled(&mut state, Instant::now());
        if tokens >= 1.0 {
            state.0 -= 1.0;
            Ok(())
        } else if self.per_second > 0.0 {
            Err(Duration::from_secs_f64((1.0 - tokens) / self.per_second))
        } else {
            Err(Duration::MAX)
        }
    }

    /// Waits until a token is available.
    pub async fn acquire(&self) {
        while let Err(wait) = self.try_take() {
            tokio::time::sleep(wait).await;
        }
    }

    /// Whether nothing of it is used up right now.
    fn is_full(&self) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        self.refilled(&mut state, Instant::now()) >= self.capacity
    }
}

/// The budgets of one member.
pub struct Budgets {
    /// Every frame a client sends, whatever is in it. When exhausted,
    /// reading simply pauses, so a flood backs up into the sender's own
    /// network buffers.
    pub requests: TokenBucket,
    /// Stricter budgets for things that are stored or fan out to everyone.
    pub messages: TokenBucket,
    pub voice: TokenBucket,
    /// Answers to the server's offers, and watching a screen or not: each
    /// makes the voice engine go through a connection's tracks.
    pub voice_signal: TokenBucket,
    /// Muting and unmuting: told to the whole voice channel each time.
    pub voice_state: TokenBucket,
    pub profile: TokenBucket,
    /// Settings that are told to nobody else: notifications, blocks, who
    /// may start a conversation, which conversations are put away. Changing
    /// a handful in a row is ordinary.
    pub prefs: TokenBucket,
    /// Asking to upload a file. A picture is two (itself and its small
    /// version); how much may be uploaded is counted elsewhere, per day.
    pub uploads: TokenBucket,
    pub actions: TokenBucket,
    pub reactions: TokenBucket,
    pub new_dms: TokenBucket,
    /// Pokes: each one rings on someone else's devices.
    pub pokes: TokenBucket,
    /// Bytes of ephemeral messages handed on, counted once for every
    /// connection they go to: nothing of them is stored, but each costs
    /// the server what it sends out.
    pub relay: TokenBucket,
    /// Asking for what is large to put together and to send: a page of
    /// history, the files of a channel, the audit log, who reacted.
    pub reads: TokenBucket,
    /// Frames about tables (`table_join`, `table_leave`, `table_send`):
    /// each goes out to everyone at the table, up to sixteen people.
    pub tables: TokenBucket,
    /// Bytes passed on at tables, decoded, before they are multiplied by
    /// the people there.
    pub table_bytes: TokenBucket,
    /// Opening a case, wearing an item, throwing one away: each is a write,
    /// and what is worn is told to everyone.
    pub cases: TokenBucket,
    /// Connections opened. Each one costs a full `ready`, and the first and
    /// the last tell everyone that the member came or went.
    pub logins: TokenBucket,
    /// Being let in as a member, by a key that is none: new, or one that
    /// left or was removed. Each time is told to everyone and, with the
    /// leaving before it, written into the audit log for good, where
    /// leaving itself is free so that nobody is ever held on a server.
    pub joins: TokenBucket,
    /// Held by whichever of the member's connections is waiting for its
    /// turn or having it: a member stands in the line once, however many
    /// connections they send from. Everyone else then waits behind as many
    /// requests as there are people ahead, not as there are connections.
    pub line: tokio::sync::Mutex<()>,
}

impl Budgets {
    pub fn new() -> Self {
        Self {
            requests: TokenBucket::new(60.0, 30.0),
            messages: TokenBucket::new(8.0, 2.0),
            // Joining and starting a share. Each costs everyone in the
            // channel a track that is never given back, so it is plenty at
            // once and little over time: moving around and coming back
            // after a bad link, not going in and out all day.
            voice: TokenBucket::new(10.0, 0.1),
            voice_signal: TokenBucket::new(30.0, 5.0),
            voice_state: TokenBucket::new(10.0, 2.0),
            profile: TokenBucket::new(3.0, 0.2),
            prefs: TokenBucket::new(30.0, 1.0),
            uploads: TokenBucket::new(60.0, 2.0),
            actions: TokenBucket::new(30.0, 1.0),
            reactions: TokenBucket::new(20.0, 2.0),
            // Five new conversations, then one more every two minutes.
            new_dms: TokenBucket::new(5.0, 1.0 / 120.0),
            // Three in a row, then one every twenty seconds: enough to
            // reach someone who did not hear the first, too little to make
            // a noise of it. Whoever is poked by someone they do not want
            // to hear from blocks them.
            pokes: TokenBucket::new(3.0, 1.0 / 20.0),
            // 512 MB at once (8 MB of files to 64 connections), then
            // 256 kB a second, which is about 900 MB an hour.
            relay: TokenBucket::new(512.0 * 1024.0 * 1024.0, 256.0 * 1024.0),
            // Opening a few channels in a row and scrolling back in one.
            reads: TokenBucket::new(20.0, 8.0),
            // A turn of a game is a few small frames; ten a second is far
            // above what pool or werewolf send. So is 8 kB a second, which
            // at a full table is about 130 kB a second going out.
            tables: TokenBucket::new(20.0, 10.0),
            table_bytes: TokenBucket::new(32.0 * 1024.0, 8.0 * 1024.0),
            // Twenty in a row, then one every two seconds: a case is
            // looked at for longer than that, and whoever holds two
            // hundred opens them over a few minutes. Each is a write and
            // a small frame to their own devices, whatever they hold;
            // wearing is told to everyone.
            cases: TokenBucket::new(20.0, 0.5),
            // A browser restoring its tabs, or a bad link: twenty at once,
            // then one every two seconds. The client backs off by itself.
            logins: TokenBucket::new(20.0, 0.5),
            // Three at once, then one every twenty minutes: joining,
            // leaving by mistake and coming back, not going in and out.
            joins: TokenBucket::new(3.0, 1.0 / 1200.0),
            line: tokio::sync::Mutex::new(()),
        }
    }

    /// Whether forgetting these budgets would change nothing.
    pub fn is_full(&self) -> bool {
        [
            &self.requests,
            &self.messages,
            &self.voice,
            &self.voice_signal,
            &self.voice_state,
            &self.profile,
            &self.prefs,
            &self.uploads,
            &self.actions,
            &self.reactions,
            &self.new_dms,
            &self.pokes,
            &self.relay,
            &self.reads,
            &self.tables,
            &self.table_bytes,
            &self.cases,
            &self.logins,
            &self.joins,
        ]
        .iter()
        .all(|b| b.is_full())
    }
}

impl Default for Budgets {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bucket_allows_bursts_then_limits() {
        let bucket = TokenBucket::new(3.0, 0.0);
        assert!(bucket.is_full());
        assert!(bucket.take());
        assert!(!bucket.is_full());
        assert!(bucket.take());
        assert!(bucket.take());
        assert!(!bucket.take());
    }

    #[test]
    fn bytes_are_taken_all_or_nothing() {
        let bucket = TokenBucket::new(100.0, 0.0);
        assert!(bucket.take_n(60.0));
        assert!(!bucket.take_n(60.0));
        assert!(bucket.take_n(40.0));
        assert!(!bucket.take());
    }

    #[test]
    fn taking_many_takes_all_or_none() {
        let bucket = TokenBucket::new(10.0, 0.0);
        assert!(!bucket.take_n(11.0));
        assert!(bucket.take_n(10.0));
        assert!(!bucket.take_n(1.0));
        assert!(bucket.take_n(0.0));
    }

    #[test]
    fn fresh_budgets_are_full_and_used_ones_are_not() {
        let budgets = Budgets::new();
        assert!(budgets.is_full());
        assert!(budgets.new_dms.take());
        assert!(!budgets.is_full());
    }
}
