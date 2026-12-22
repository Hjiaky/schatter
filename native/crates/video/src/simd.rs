//! The loops every picture goes through, compiled twice: once as they are
//! and once for AVX2, which is chosen when the processor has it. All of
//! them are whole-number arithmetic, so both give the same bytes.

/// Runs `$plain` compiled for AVX2 (`$avx2`, a function with that target
/// feature that calls it) if the processor has it, and as it is otherwise.
/// What `$plain` calls has to be `#[inline(always)]`, or it is not compiled
/// again.
macro_rules! fastest {
    ($plain:ident, $avx2:ident, ($($arg:expr),* $(,)?)) => {{
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: the processor was just asked.
            unsafe { $avx2($($arg),*) };
        } else {
            $plain($($arg),*);
        }
        #[cfg(not(target_arch = "x86_64"))]
        $plain($($arg),*);
    }};
}
pub(crate) use fastest;
