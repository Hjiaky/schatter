//! Decoding ahead, on a thread of its own, into a queue with an end.
//!
//! A decoder (a file read and resampled, a process that decodes a film)
//! runs ahead of the clock by at most the queue it is given, and blocks
//! when that is full. Whoever sends takes one item when it is due; nothing
//! is ever waited for on the sending side. Dropping the [`Ahead`] tells the
//! decoder to stop: its next `put` fails, and it ends.
//!
//! How many decoders run at once is held by a [`Pool`]: a bot that skips
//! and seeks faster than an old decoder notices it is unwanted gets "busy",
//! not another thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};

/// Decoder threads one bot may have running, the one that plays and those
/// that are winding down.
#[derive(Debug, Clone)]
pub struct Pool {
    live: Arc<AtomicUsize>,
    most: usize,
}

impl Pool {
    pub fn new(most: usize) -> Self {
        Self {
            live: Arc::new(AtomicUsize::new(0)),
            most,
        }
    }

    /// Threads running now.
    pub fn live(&self) -> usize {
        self.live.load(Ordering::Acquire)
    }
}

/// Counts a thread while it runs, whatever way it ends.
struct Live(Arc<AtomicUsize>);

impl Drop for Live {
    fn drop(&mut self) {
        self.live().fetch_sub(1, Ordering::AcqRel);
    }
}

impl Live {
    fn live(&self) -> &AtomicUsize {
        &self.0
    }
}

/// The decoder's side: where it puts what it made.
pub struct Feed<T> {
    tx: SyncSender<T>,
}

impl<T> Feed<T> {
    /// Puts one item, waiting while the queue is full. `false`: nobody
    /// wants more; stop.
    pub fn put(&self, item: T) -> bool {
        self.tx.send(item).is_ok()
    }
}

/// The sender's side.
pub struct Ahead<T> {
    rx: Receiver<T>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Taken<T> {
    Item(T),
    /// Nothing ready yet: the decoder is behind (or just started).
    NotYet,
    /// The decoder ended: the media is over, or it failed.
    Done,
}

/// No more decoders may run now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Busy;

impl std::fmt::Display for Busy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("still busy with what came before")
    }
}

impl<T: Send + 'static> Ahead<T> {
    /// Runs `decode` on a thread named `name`, at most `queue` items ahead.
    pub fn start(
        pool: &Pool,
        name: &str,
        queue: usize,
        decode: impl FnOnce(Feed<T>) + Send + 'static,
    ) -> Result<Self, Busy> {
        // Counted before the thread exists, so two starts cannot both pass.
        let before = pool.live.fetch_add(1, Ordering::AcqRel);
        let live = Live(pool.live.clone());
        if before >= pool.most {
            return Err(Busy);
        }
        let (tx, rx) = sync_channel(queue.max(1));
        let spawned = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                let _live = live;
                decode(Feed { tx });
            });
        // A system out of threads is busy too; `live` was dropped with the
        // closure.
        spawned.map_err(|_| Busy)?;
        Ok(Self { rx })
    }

    /// The next item, if one is ready.
    pub fn take(&self) -> Taken<T> {
        match self.rx.try_recv() {
            Ok(item) => Taken::Item(item),
            Err(TryRecvError::Empty) => Taken::NotYet,
            Err(TryRecvError::Disconnected) => Taken::Done,
        }
    }

    /// The next item, waiting up to `within` for it (for a start, before
    /// the clock runs; never on the sending path).
    pub fn wait(&self, within: std::time::Duration) -> Taken<T> {
        match self.rx.recv_timeout(within) {
            Ok(item) => Taken::Item(item),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Taken::NotYet,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Taken::Done,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn until(what: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(5);
        while !what() {
            assert!(Instant::now() < end, "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_decoder_runs_ahead_by_its_queue_and_stops_when_dropped() {
        let pool = Pool::new(2);
        let made = Arc::new(AtomicUsize::new(0));
        let counted = made.clone();
        let ahead = Ahead::start(&pool, "test", 4, move |feed| {
            for n in 0.. {
                if !feed.put(n) {
                    return;
                }
                counted.fetch_add(1, Ordering::AcqRel);
            }
        })
        .unwrap();
        // Four in the queue and one waiting to go in: no further.
        until(|| made.load(Ordering::Acquire) >= 4);
        std::thread::sleep(Duration::from_millis(50));
        assert!(made.load(Ordering::Acquire) <= 5);
        assert_eq!(ahead.take(), Taken::Item(0));
        drop(ahead);
        until(|| pool.live() == 0);
    }

    #[test]
    fn a_pool_holds_how_many_decoders_run() {
        let pool = Pool::new(1);
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let first = Ahead::<u8>::start(&pool, "a", 1, move |_feed| {
            let _ = wait.recv();
        })
        .unwrap();
        assert!(Ahead::<u8>::start(&pool, "b", 1, |_| {}).is_err());
        assert_eq!(pool.live(), 1);
        go.send(()).unwrap();
        until(|| first.take() == Taken::Done);
        until(|| pool.live() == 0);
        assert!(Ahead::<u8>::start(&pool, "c", 1, |_| {}).is_ok());
    }

    #[test]
    fn the_end_is_told_apart_from_not_yet() {
        let pool = Pool::new(1);
        let ahead = Ahead::start(&pool, "t", 2, |feed| {
            feed.put(1u8);
        })
        .unwrap();
        assert_eq!(ahead.wait(Duration::from_secs(5)), Taken::Item(1));
        assert_eq!(ahead.wait(Duration::from_secs(5)), Taken::Done);
    }
}
