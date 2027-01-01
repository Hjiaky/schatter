//! What one member may ask of the server in a given time.
//!
//! Anyone can write a client, so nothing here relies on a client behaving.
//! Budgets belong to the member, not to a connection: all their connections
//! draw on the same ones, and closing a connection and opening another
//! brings nothing back.

use std::collections::HashMap;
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

    /// Takes `n` tokens at once, or none. Taking less than nothing, or
    /// what is no number, is refused: it must never be a free pass.
    pub fn take_n(&self, n: f64) -> bool {
        if n.is_nan() || n < 0.0 {
            return false;
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let tokens = self.refilled(&mut state, Instant::now());
        if n <= tokens {
            state.0 -= n;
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
            // A rate so small that the wait is beyond what a `Duration`
            // holds waits for ever, rather than ending the process.
            Err(
                Duration::try_from_secs_f64((1.0 - tokens) / self.per_second)
                    .unwrap_or(Duration::MAX),
            )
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

    /// Waits until `n` tokens are there and takes them. More than the
    /// bucket holds is taken as all of it.
    pub async fn acquire_n(&self, n: f64) {
        let n = if n >= 0.0 { n.min(self.capacity) } else { 0.0 };
        loop {
            let wait = {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                let tokens = self.refilled(&mut state, Instant::now());
                if n <= tokens {
                    state.0 -= n;
                    return;
                }
                if self.per_second > 0.0 {
                    Duration::try_from_secs_f64((n - tokens) / self.per_second)
                        .unwrap_or(Duration::MAX)
                } else {
                    Duration::MAX
                }
            };
            tokio::time::sleep(wait.min(Duration::from_secs(3600))).await;
        }
    }

    /// Whether nothing of it is used up right now.
    fn is_full(&self) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        self.refilled(&mut state, Instant::now()) >= self.capacity
    }
}

/// Commits in encrypted channels that nobody asked for and no keeper made:
/// coming in by oneself above all, and one's own devices taken out or put
/// in. Without an end one member could push a channel's log past what is
/// kept, and cut off who is offline: counted for each channel, over all
/// devices of the member, by number and by bytes. And over all channels,
/// which is room for a new device in every one there can be.
pub struct Joins {
    all: TokenBucket,
    /// Number and bytes, where something is used of them.
    each: Mutex<HashMap<String, (TokenBucket, TokenBucket)>>,
}

/// Ten devices at once, and at the largest a commit can be. After that one
/// every ten minutes of 30 kB, where a settled group of 200 has 20.
const JOINS: f64 = 10.0;
const JOINS_BYTES: f64 = JOINS * schatter_mls::MAX_COMMIT as f64;
const JOIN_RATE: f64 = 1.0 / 600.0;
const JOIN_BYTE_RATE: f64 = 50.0;

impl Joins {
    fn new() -> Self {
        Self {
            all: TokenBucket::new(60.0, 1.0 / 30.0),
            each: Mutex::default(),
        }
    }

    fn with<T>(&self, channel: &str, of: impl FnOnce(&TokenBucket, &TokenBucket) -> T) -> T {
        let mut each = self.each.lock().unwrap_or_else(|e| e.into_inner());
        each.retain(|_, (number, bytes)| !number.is_full() || !bytes.is_full());
        let (number, bytes) = each.entry(channel.to_owned()).or_insert_with(|| {
            (
                TokenBucket::new(JOINS, JOIN_RATE),
                TokenBucket::new(JOINS_BYTES, JOIN_BYTE_RATE),
            )
        });
        of(number, bytes)
    }

    pub fn has_one(&self, channel: &str) -> bool {
        self.all.has_one() && self.with(channel, |number, _| number.has_one())
    }

    /// One commit of `size` bytes, or nothing is taken.
    pub fn take(&self, channel: &str, size: usize) -> bool {
        self.has_one(channel)
            && self.with(channel, |number, bytes| {
                bytes.take_n(size as f64) && number.take()
            })
            && self.all.take()
    }

    fn is_full(&self) -> bool {
        let each = self.each.lock().unwrap_or_else(|e| e.into_inner());
        let full =
            |(number, bytes): &(TokenBucket, TokenBucket)| number.is_full() && bytes.is_full();
        self.all.is_full() && each.values().all(full)
    }
}

/// How often a camera's still may be sent over time, in seconds. Clients
/// send one every half minute.
pub const STILL_EVERY_SECS: u32 = 20;

/// The budgets of one member.
pub struct Budgets {
    /// Every frame a client sends, whatever is in it. When exhausted,
    /// reading simply pauses, so a flood backs up into the sender's own
    /// network buffers.
    pub requests: TokenBucket,
    /// Stricter budgets for things that are stored or fan out to everyone.
    pub messages: TokenBucket,
    pub voice: TokenBucket,
    /// Watching a screen or not: each makes the voice engine go through a
    /// connection's tracks. (Answers to the server's offers have no budget
    /// of their own: only one to an offer the engine made reaches it.)
    pub voice_signal: TokenBucket,
    /// Muting and unmuting: told to the whole voice channel each time.
    pub voice_state: TokenBucket,
    /// Saying what a running screen share shows: told to everyone who
    /// sees the voice channel each time.
    pub screen_title: TokenBucket,
    /// Stills of a camera: each goes to everyone in the call.
    pub stills: TokenBucket,
    pub profile: TokenBucket,
    /// Stating that one can open sealed messages: told to everyone. A
    /// client does it once, by itself and as it joins, so it must not eat
    /// into what the person then does to their name and picture.
    pub dm_key: TokenBucket,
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
    /// Bytes of ephemeral messages handed on, as the frames that carry
    /// them go out, counted once for every connection they go to: nothing
    /// of them is stored, but each costs the server what it sends out.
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
    /// Opening a case, wearing an item, throwing one away, fusing ten: each
    /// is a write, and what is worn is told to everyone.
    pub cases: TokenBucket,
    /// Connections opened. Each one costs a full `ready`, and the first and
    /// the last tell everyone that the member came or went.
    pub logins: TokenBucket,
    /// Downloads of files (`/f/…`) with the member's key: each asks the
    /// database who may see the file and opens it ...
    pub downloads: TokenBucket,
    /// ... and sends its bytes, counted as they are asked for (a range
    /// counts what it covers).
    pub download_bytes: TokenBucket,
    /// Being let in as a member, by a key that is none: new, or one that
    /// left or was removed. Each time is told to everyone and, with the
    /// leaving before it, written into the audit log for good, where
    /// leaving itself is free so that nobody is ever held on a server.
    pub joins: TokenBucket,
    /// Changes of an encrypted channel's group: each is checked by OpenMLS
    /// while everyone else waits (some 40 ms in the largest), goes to
    /// everyone in the channel, and is work for each of their devices.
    pub mls_commits: TokenBucket,
    pub mls_joins: Joins,
    /// Stating a device or its new key package, and taking a device back:
    /// each new one joins groups, each removed one has others commit.
    pub mls_devices: TokenBucket,
    pub mls_devices_gone: TokenBucket,
    /// Saying that one cannot take a commit: the keepers are told.
    pub mls_bad: TokenBucket,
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
            // Five in a row, then one every five seconds: a title is
            // typed once and mended once or twice, not run as a ticker
            // through everyone's member list.
            screen_title: TokenBucket::new(5.0, 0.2),
            // Three in a row: a camera turned off and on again, or turned
            // around, is shown at once.
            stills: TokenBucket::new(3.0, 1.0 / f64::from(STILL_EVERY_SECS)),
            profile: TokenBucket::new(3.0, 0.2),
            dm_key: TokenBucket::new(3.0, 1.0 / 60.0),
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
            // 640 MB at once (8 MB of files, as base64 in frames, to
            // about sixty connections), then 256 kB a second, which is
            // about 900 MB an hour.
            relay: TokenBucket::new(640.0 * 1024.0 * 1024.0, 256.0 * 1024.0),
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
            // a small frame to their own devices, whatever they hold
            // (fusing: ten, and ten items fewer); wearing is told to
            // everyone.
            cases: TokenBucket::new(20.0, 0.5),
            // A browser restoring its tabs, or a bad link: twenty at once,
            // then one every two seconds. The client backs off by itself.
            logins: TokenBucket::new(20.0, 0.5),
            // A few pages of history with a picture in every message, then
            // twenty a second: scrolling, not fetching in a loop.
            downloads: TokenBucket::new(240.0, 20.0),
            // 512 MB at once (twenty of the largest files), then 2 MB a
            // second, about 7 GB an hour.
            download_bytes: TokenBucket::new(512.0 * 1024.0 * 1024.0, 2.0 * 1024.0 * 1024.0),
            // Three at once, then one every twenty minutes: joining,
            // leaving by mistake and coming back, not going in and out.
            joins: TokenBucket::new(3.0, 1.0 / 1200.0),
            // Letting a hundred people in is a handful of commits.
            mls_commits: TokenBucket::new(20.0, 0.1),
            mls_joins: Joins::new(),
            mls_devices: TokenBucket::new(10.0, 10.0 / 86_400.0),
            mls_devices_gone: TokenBucket::new(10.0, 10.0 / 86_400.0),
            mls_bad: TokenBucket::new(5.0, 1.0 / 60.0),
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
            &self.screen_title,
            &self.stills,
            &self.profile,
            &self.dm_key,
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
            &self.downloads,
            &self.download_bytes,
            &self.joins,
            &self.mls_commits,
            &self.mls_devices,
            &self.mls_devices_gone,
            &self.mls_bad,
        ]
        .iter()
        .all(|b| b.is_full())
            && self.mls_joins.is_full()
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

    // fix-01: budgets
    #[test]
    fn nothing_less_than_nothing_is_taken() {
        let bucket = TokenBucket::new(10.0, 0.0);
        assert!(!bucket.take_n(-1.0));
        assert!(!bucket.take_n(f64::NAN));
        assert!(!bucket.take_n(f64::INFINITY));
        assert!(!bucket.take_n(f64::NEG_INFINITY));
        // Nothing was added by any of them.
        assert!(bucket.take_n(10.0));
        assert!(!bucket.take_n(1.0));
    }

    #[test]
    fn a_rate_too_small_to_count_waits_for_ever() {
        let bucket = TokenBucket::new(1.0, 1e-30);
        assert!(bucket.take());
        assert_eq!(bucket.try_take(), Err(Duration::MAX));
    }

    #[tokio::test]
    async fn bytes_are_waited_for() {
        let bucket = TokenBucket::new(100.0, 1000.0);
        let started = std::time::Instant::now();
        bucket.acquire_n(100.0).await;
        // Fifty milliseconds for the next fifty; more than it holds is all
        // of it, and what is no number is nothing.
        bucket.acquire_n(50.0).await;
        assert!(started.elapsed() >= Duration::from_millis(45));
        bucket.acquire_n(f64::NAN).await;
        bucket.acquire_n(1e12).await;
        assert!(started.elapsed() >= Duration::from_millis(140));
    }

    #[test]
    fn joins_are_counted_for_each_channel_and_over_all() {
        let budgets = Budgets::new();
        let joins = &budgets.mls_joins;
        assert_eq!((0..20).filter(|_| joins.take("a", 0)).count(), 10);
        assert!(!budgets.is_full() && !joins.has_one("a"));
        // Another channel is another count, and many are not more of it.
        assert!(joins.has_one("b"));
        let more = (0..100).filter(|n| joins.take(&n.to_string(), 0)).count();
        assert_eq!(more, 50);
        assert!(!joins.has_one("b"));
    }

    /// The log of a channel is 500 commits and 16 MB. One member alone needs
    /// days for either; ten devices of theirs come in at once.
    #[test]
    fn one_member_does_not_empty_a_log() {
        let budgets = Budgets::new();
        let joins = &budgets.mls_joins;
        let size = schatter_mls::MAX_COMMIT;
        assert_eq!((0..20).filter(|_| joins.take("a", size)).count(), 10);
        // What is too large is not taken, and takes nothing of the number.
        assert!(!joins.take("b", 11 * size));
        assert_eq!((0..20).filter(|_| joins.take("b", 20_000)).count(), 10);
        let days = |most: f64, at_once: f64, rate: f64| (most - at_once) / rate / 86_400.0;
        assert!(days(16.0 * 1024.0 * 1024.0, JOINS_BYTES, JOIN_BYTE_RATE) > 3.0);
        assert!(days(500.0, JOINS, JOIN_RATE) > 3.0);
        // The bytes do not hold back a settled group of 200.
        const { assert!(JOIN_BYTE_RATE / JOIN_RATE > 20_000.0) };
    }

    #[test]
    fn fresh_budgets_are_full_and_used_ones_are_not() {
        let budgets = Budgets::new();
        assert!(budgets.is_full());
        assert!(budgets.new_dms.take());
        assert!(!budgets.is_full());
    }
}
