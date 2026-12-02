//! Shared parts of the fuzz targets: frame generation (`frames`), a server
//! run in-process with its owner and a member (`harness`), and a clock
//! that the harness moves forward between inputs (`clock`).

pub mod frames;
pub mod harness;

pub use libc;

pub mod clock {
    //! The server's budgets are token buckets on `std::time::Instant`. A
    //! fuzzer sends thousands of frames a second from one member and would
    //! spend nearly all its time waiting for them to refill. Each target
    //! that runs the server therefore defines `clock_gettime` itself (with
    //! [`fake_monotonic_clock!`]): the monotonic clocks read the real time
    //! plus an offset, and the harness adds an hour to the offset before
    //! every input, so every budget is full again and nothing else about
    //! time changes while an input runs. `CLOCK_REALTIME` (dates, bans,
    //! days for the daily limits, libFuzzer's own timeout) is untouched.
    //!
    //! This works because the target's own definition is what Rust's std
    //! (linked statically into the binary) resolves `clock_gettime` to.
    //! `glibc`'s internal callers keep the real one.

    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    pub static OFFSET_NS: AtomicU64 = AtomicU64::new(0);

    pub fn advance(d: Duration) {
        OFFSET_NS.fetch_add(d.as_nanos() as u64, Ordering::SeqCst);
    }

    /// Adds the offset to a monotonic reading.
    ///
    /// # Safety
    /// `tp` must be valid for writes, as for `clock_gettime`.
    pub unsafe fn shift(clk: libc::clockid_t, tp: *mut libc::timespec) {
        if tp.is_null()
            || !matches!(
                clk,
                libc::CLOCK_MONOTONIC
                    | libc::CLOCK_MONOTONIC_RAW
                    | libc::CLOCK_MONOTONIC_COARSE
                    | libc::CLOCK_BOOTTIME
            )
        {
            return;
        }
        let off = OFFSET_NS.load(Ordering::Relaxed);
        if off == 0 {
            return;
        }
        // SAFETY: the caller's promise.
        let ts = unsafe { &mut *tp };
        let mut ns = ts.tv_nsec as u64 + off % 1_000_000_000;
        let mut s = ts.tv_sec as u64 + off / 1_000_000_000;
        if ns >= 1_000_000_000 {
            ns -= 1_000_000_000;
            s += 1;
        }
        ts.tv_sec = s as libc::time_t;
        ts.tv_nsec = ns as libc::c_long;
    }

    /// Defines `clock_gettime` in the target binary; see the module docs.
    #[macro_export]
    macro_rules! fake_monotonic_clock {
        () => {
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn clock_gettime(
                clk: $crate::libc::clockid_t,
                tp: *mut $crate::libc::timespec,
            ) -> $crate::libc::c_int {
                // SAFETY: as for the libc function this stands in for.
                let r = unsafe { $crate::libc::syscall($crate::libc::SYS_clock_gettime, clk, tp) }
                    as $crate::libc::c_int;
                if r == 0 {
                    // SAFETY: the kernel just wrote there.
                    unsafe { $crate::clock::shift(clk, tp) };
                }
                r
            }
        };
    }
}
