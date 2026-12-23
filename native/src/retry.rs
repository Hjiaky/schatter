//! How a server connection tries again after an attempt failed: the web
//! client's schedule (`client/src/lib/retry.ts`), the same numbers.

use std::time::Duration;

/// Attempts in a row that do not reach the server before it stops trying by
/// itself (`RETRY_LIMIT`).
pub const LIMIT: u32 = 8;
/// The wait before the first attempt again; it doubles after each one.
const FIRST_MS: u64 = 1000;
/// The longest wait between two attempts.
const MOST_MS: u64 = 30_000;

/// What to do after `failures` attempts in a row did not reach the server
/// (1 after the first): wait this long and try again, or give up (`None`)
/// until the person asks for another try. The wait doubles from a second up
/// to half a minute, a quarter more or less by `unit` (0 to 1, drawn at
/// random), so that the clients of a server that went down do not all come
/// back at the same moment.
pub fn next(failures: u32, unit: f64) -> Option<Duration> {
    if failures >= LIMIT {
        return None;
    }
    let step = failures.saturating_sub(1).min(16);
    let base = MOST_MS.min(FIRST_MS << step) as f64;
    let unit = if unit.is_finite() {
        unit.clamp(0.0, 1.0)
    } else {
        0.5
    };
    Some(Duration::from_millis(
        (base * (0.75 + unit * 0.5)).round() as u64
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_waits_double_from_a_second_to_half_a_minute() {
        let waits: Vec<u64> = (1..LIMIT)
            .map(|n| next(n, 0.5).unwrap().as_millis() as u64)
            .collect();
        assert_eq!(waits, [1000, 2000, 4000, 8000, 16_000, 30_000, 30_000]);
    }

    #[test]
    fn a_quarter_more_or_less() {
        assert_eq!(next(1, 0.0), Some(Duration::from_millis(750)));
        assert_eq!(next(1, 1.0), Some(Duration::from_millis(1250)));
        assert_eq!(next(6, 1.0), Some(Duration::from_millis(37_500)));
        // What is not a number in 0 to 1 is the middle, or the nearest end.
        assert_eq!(next(1, f64::NAN), Some(Duration::from_millis(1000)));
        assert_eq!(next(1, 7.0), next(1, 1.0));
        assert_eq!(next(1, -3.0), next(1, 0.0));
    }

    #[test]
    fn it_gives_up_after_the_eighth() {
        assert_eq!(LIMIT, 8);
        assert!(next(7, 0.5).is_some());
        assert_eq!(next(8, 0.5), None);
        assert_eq!(next(u32::MAX, 0.5), None);
    }

    #[test]
    fn no_count_makes_it_overflow() {
        assert!(next(0, 0.5).is_some());
    }
}
