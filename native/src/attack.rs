//! Attacks on what reads anyone's bytes: films, sounds, screens, pictures
//! and the desktop app's folder, damaged at random from good samples and
//! fed for a fixed time each, with no fuzzing library.
//!
//! Each target is an ordinary test. It runs for `SCHATTER_ATTACK_SECS`
//! seconds (2 by default, so that `cargo test` stays quick; minutes for a
//! real attack), from `SCHATTER_ATTACK_SEED` (a fixed one by default, so a
//! run can be repeated); with `SCHATTER_ATTACK_SAY` set it says what it
//! made of each sample as it is. While it runs:
//!
//! - a watchdog thread ends the process when one input takes longer than
//!   the target allows (a hang), and
//! - every allocation the target's thread makes is counted
//!   ([`Counting`]): past [`HARD_CAP`] bytes alive the thread is stopped
//!   inside the allocator and the watchdog ends the process, before the
//!   machine runs out; past the target's own cap, the input fails the test
//!   once it returns.
//!
//! What failed is written to `$TMPDIR/schatter-attack/<target>-<why>.bin`
//! and named on the way out; such an input belongs in a test of the
//! reader it broke, beside the fix.
//!
//! An input that ends in an outcome not seen before (each target words
//! its outcome) is kept and damaged further, so that the attack goes past
//! the first check that refuses most of what it makes.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Bytes alive on a watched thread past which it is held and the process
/// ended: well below what the machine has, well above any target's cap.
pub const HARD_CAP: usize = 3 << 30;

thread_local! {
    static WATCHED: Cell<bool> = const { Cell::new(false) };
}
/// Bytes alive that the watched thread allocated since its input began.
static LIVE: AtomicIsize = AtomicIsize::new(0);
/// The most of them at once.
static PEAK: AtomicUsize = AtomicUsize::new(0);
/// An allocation that would have passed [`HARD_CAP`]: its size.
static OVER: AtomicUsize = AtomicUsize::new(0);

fn watched() -> bool {
    WATCHED.try_with(Cell::get).unwrap_or(false)
}

/// The allocator of the test binary: the system's, counting what watched
/// threads take.
pub struct Counting;

impl Counting {
    fn grew(size: usize) {
        let now = LIVE.fetch_add(size as isize, Ordering::Relaxed) + size as isize;
        let now = now.max(0) as usize;
        PEAK.fetch_max(now, Ordering::Relaxed);
        if now > HARD_CAP {
            OVER.store(size.max(1), Ordering::Relaxed);
            // Held here until the watchdog has written the input down and
            // ended the process: the allocation is never made.
            loop {
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    }

    fn shrank(size: usize) {
        LIVE.fetch_sub(size as isize, Ordering::Relaxed);
    }
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if watched() {
            Self::grew(layout.size());
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if watched() {
            Self::grew(layout.size());
        }
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if watched() {
            Self::shrank(layout.size());
        }
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if watched() {
            if new_size >= layout.size() {
                Self::grew(new_size - layout.size());
            } else {
                Self::shrank(layout.size() - new_size);
            }
        }
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Xorshift: the same numbers from the same seed, every run.
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Dice(seed | 1)
    }

    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// A number below `n` (0 for 0).
    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }

    pub fn chance(&mut self, one_in: u64) -> bool {
        self.next().is_multiple_of(one_in.max(1))
    }
}

/// Seconds each target runs.
pub fn seconds() -> f64 {
    std::env::var("SCHATTER_ATTACK_SECS")
        .ok()
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|s| s.is_finite() && *s > 0.0)
        .unwrap_or(2.0)
}

fn seed(name: &str) -> u64 {
    let base = std::env::var("SCHATTER_ATTACK_SEED")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0x5c4a_77e2);
    name.bytes().fold(base, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    })
}

/// Numbers a reader is likely to trip on, as a field of 1, 2, 4 or 8
/// bytes.
const INTERESTING: [u64; 16] = [
    0,
    1,
    2,
    0x7f,
    0x80,
    0xff,
    0x100,
    0x7fff,
    0x8000,
    0xffff,
    0x7fff_ffff,
    0x8000_0000,
    0xffff_ffff,
    0x1_0000_0000,
    0x7fff_ffff_ffff_ffff,
    u64::MAX,
];

/// `base` damaged a few times over: bits and bytes changed, fields of
/// numbers set to edge values, pieces cut out, doubled, moved or taken
/// from `other`.
pub fn mutate(dice: &mut Dice, base: &[u8], other: &[u8], max_len: usize) -> Vec<u8> {
    let mut out = base.to_vec();
    let rounds = 1 + dice.below(8);
    for _ in 0..rounds {
        let len = out.len();
        match dice.below(11) {
            0 if len > 0 => {
                let at = dice.below(len);
                out[at] ^= 1 << dice.below(8);
            }
            1 if len > 0 => {
                let at = dice.below(len);
                out[at] = match dice.below(5) {
                    0 => 0,
                    1 => 0xff,
                    2 => 0x7f,
                    3 => 0x80,
                    _ => dice.next() as u8,
                };
            }
            2 if len > 0 => {
                // A number field set to an edge value, either order.
                let width = [1, 2, 4, 8][dice.below(4)];
                let at = dice.below(len);
                let mut value = INTERESTING[dice.below(INTERESTING.len())];
                if dice.chance(3) {
                    value = value.wrapping_add(dice.below(5) as u64).wrapping_sub(2);
                }
                let bytes = if dice.chance(2) {
                    value.to_be_bytes()
                } else {
                    value.to_le_bytes()
                };
                let field = if dice.chance(2) {
                    &bytes[8 - width..]
                } else {
                    &bytes[..width]
                };
                for (i, &b) in field.iter().enumerate() {
                    if let Some(slot) = out.get_mut(at + i) {
                        *slot = b;
                    }
                }
            }
            3 if len > 0 => {
                // A small change of a number, as a size off by a little.
                let at = dice.below(len);
                let by = dice.below(17) as u8;
                out[at] = if dice.chance(2) {
                    out[at].wrapping_add(by)
                } else {
                    out[at].wrapping_sub(by)
                };
            }
            4 if len > 0 => {
                let at = dice.below(len);
                let n = 1 + dice.below((len - at).min(256));
                out.drain(at..at + n);
            }
            5 if len > 0 => {
                let at = dice.below(len);
                let n = 1 + dice.below((len - at).min(512));
                let piece = out[at..at + n].to_vec();
                let to = dice.below(out.len() + 1);
                let times = if dice.chance(8) {
                    1 + dice.below(64)
                } else {
                    1
                };
                for _ in 0..times {
                    out.splice(to..to, piece.iter().copied());
                }
            }
            6 if len > 1 => {
                // A piece copied over another place.
                let from = dice.below(len);
                let to = dice.below(len);
                let n = 1 + dice.below((len - from.max(to)).min(256));
                let piece = out[from..from + n].to_vec();
                out[to..to + n].copy_from_slice(&piece);
            }
            7 if !other.is_empty() => {
                let from = dice.below(other.len());
                let n = 1 + dice.below((other.len() - from).min(1024));
                let to = dice.below(out.len() + 1);
                if dice.chance(2) {
                    out.splice(to..to, other[from..from + n].iter().copied());
                } else {
                    let end = (to + n).min(out.len());
                    out.splice(to..end, other[from..from + n].iter().copied());
                }
            }
            8 if len > 0 => out.truncate(dice.below(len)),
            9 => {
                let at = dice.below(len + 1);
                let n = 1 + dice.below(32);
                let fill: Vec<u8> = (0..n).map(|_| dice.next() as u8).collect();
                out.splice(at..at, fill);
            }
            _ if len > 0 => {
                // Every byte of a run set to one value.
                let at = dice.below(len);
                let n = 1 + dice.below((len - at).min(64));
                let v = [0u8, 0xff][dice.below(2)];
                out[at..at + n].fill(v);
            }
            _ => {}
        }
    }
    out.truncate(max_len);
    out
}

/// What a target is held to.
#[derive(Clone, Copy)]
pub struct Bounds {
    /// The longest one input may take.
    pub time: Duration,
    /// The most bytes alive at once while one input is read.
    pub memory: usize,
    /// The longest input made.
    pub max_len: usize,
}

impl Default for Bounds {
    fn default() -> Self {
        Self {
            time: Duration::from_secs(20),
            memory: 1 << 30,
            max_len: 1 << 20,
        }
    }
}

fn found(name: &str, why: &str, input: &[u8]) -> PathBuf {
    let dir = std::env::temp_dir().join("schatter-attack");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!("{name}-{why}.bin"));
    let _ = std::fs::write(&path, input);
    path
}

/// One attack at a time in this process: the counts are the process's.
static ONE: Mutex<()> = Mutex::new(());

/// What a run did, for its report.
#[derive(Debug)]
pub struct Ran {
    pub inputs: u64,
    pub outcomes: usize,
    pub peak: usize,
    pub slowest: Duration,
}

/// Feeds `target` damaged copies of `samples` for [`seconds`]. `target`
/// words what it made of each input: a new wording keeps the input to be
/// damaged further. Ends the process on a hang or on memory past
/// [`HARD_CAP`]; panics (failing the test) when `target` panicked or held
/// more than `bounds.memory` at once.
pub fn attack(
    name: &str,
    samples: &[Vec<u8>],
    bounds: Bounds,
    mut target: impl FnMut(&[u8]) -> String,
) -> Ran {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    assert!(!samples.is_empty(), "{name}: no samples");
    let mut dice = Dice::new(seed(name));
    let started_at = Arc::new(AtomicU64::new(0));
    let current: Arc<Mutex<Vec<u8>>> = Arc::default();
    let done = Arc::new(AtomicBool::new(false));
    let base = Instant::now();
    let watchdog = {
        let (started_at, current, done) = (started_at.clone(), current.clone(), done.clone());
        let name = name.to_owned();
        std::thread::spawn(move || {
            while !done.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(20));
                let since = started_at.load(Ordering::Relaxed);
                let over = OVER.load(Ordering::Relaxed);
                let hung = since != 0
                    && base.elapsed().as_millis() as u64 > since + bounds.time.as_millis() as u64;
                if over != 0 || hung {
                    let input = current.lock().map(|c| c.clone()).unwrap_or_default();
                    let why = if over != 0 { "memory" } else { "hang" };
                    let path = found(&name, why, &input);
                    eprintln!(
                        "ATTACK {name}: {why} ({} bytes asked) on the input in {}",
                        over,
                        path.display()
                    );
                    std::process::abort();
                }
            }
        })
    };
    let mut pool: Vec<Vec<u8>> = samples.to_vec();
    let mut seen = HashSet::new();
    let deadline = Instant::now() + Duration::from_secs_f64(seconds());
    let mut ran = Ran {
        inputs: 0,
        outcomes: 0,
        peak: 0,
        slowest: Duration::ZERO,
    };
    // The samples as they are come first: they have to read.
    let mut queue: Vec<Vec<u8>> = samples.to_vec();
    while !queue.is_empty() || Instant::now() < deadline {
        let input = queue.pop().unwrap_or_else(|| {
            let from = if dice.chance(2) {
                &samples[dice.below(samples.len())]
            } else {
                &pool[dice.below(pool.len())]
            };
            let other = &pool[dice.below(pool.len())];
            mutate(&mut dice, from, other, bounds.max_len)
        });
        if let Ok(mut c) = current.lock() {
            c.clone_from(&input);
        }
        LIVE.store(0, Ordering::Relaxed);
        PEAK.store(0, Ordering::Relaxed);
        let began = Instant::now();
        started_at.store(
            (base.elapsed().as_millis() as u64).max(1),
            Ordering::Relaxed,
        );
        WATCHED.with(|w| w.set(true));
        let outcome = catch_unwind(AssertUnwindSafe(|| target(&input)));
        WATCHED.with(|w| w.set(false));
        started_at.store(0, Ordering::Relaxed);
        let took = began.elapsed();
        let peak = PEAK.load(Ordering::Relaxed);
        ran.inputs += 1;
        ran.peak = ran.peak.max(peak);
        ran.slowest = ran.slowest.max(took);
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(e) => {
                let what = e
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| e.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                    .unwrap_or_default();
                let path = found(name, "panic", &input);
                done.store(true, Ordering::Relaxed);
                panic!(
                    "{name}: panicked ({what}) on the input in {}",
                    path.display()
                );
            }
        };
        if ran.inputs <= samples.len() as u64 && std::env::var_os("SCHATTER_ATTACK_SAY").is_some() {
            eprintln!("ATTACK {name}: a sample: {outcome} (peak {peak})");
        }
        if peak > bounds.memory {
            let path = found(name, "grew", &input);
            done.store(true, Ordering::Relaxed);
            panic!(
                "{name}: held {peak} bytes at once on the input in {}",
                path.display()
            );
        }
        if seen.len() < 4096 && seen.insert(outcome) && pool.len() < 1024 {
            pool.push(input);
        }
    }
    done.store(true, Ordering::Relaxed);
    let _ = watchdog.join();
    ran.outcomes = seen.len();
    eprintln!(
        "ATTACK {name}: {} inputs in {:.0} s, {} outcomes, peak {} KiB, slowest {} ms",
        ran.inputs,
        seconds(),
        ran.outcomes,
        ran.peak / 1024,
        ran.slowest.as_millis()
    );
    ran
}

/// The most bytes alive at once while `work` runs on this thread, and what
/// it gave: for a test that asks what one input costs.
#[cfg(test)]
pub fn peak_of<R>(work: impl FnOnce() -> R) -> (R, usize) {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    LIVE.store(0, Ordering::Relaxed);
    PEAK.store(0, Ordering::Relaxed);
    WATCHED.with(|w| w.set(true));
    let out = catch_unwind(AssertUnwindSafe(work));
    WATCHED.with(|w| w.set(false));
    let peak = PEAK.load(Ordering::Relaxed);
    match out {
        Ok(out) => (out, peak),
        Err(e) => std::panic::resume_unwind(e),
    }
}

/// A folder of the tests, copied to a scratch place of its own.
pub fn scratch_copy(from: &std::path::Path, name: &str) -> PathBuf {
    let to = std::env::temp_dir().join(format!("schatter-attack-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&to);
    copy_tree(from, &to);
    to
}

fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[cfg(test)]
mod tests;
