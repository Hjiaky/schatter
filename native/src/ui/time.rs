//! Times as people read them: in the local time zone, in the language in
//! use. A time from a server is anything it sends; one out of the range a
//! calendar has is shown as nothing.

use chrono::{DateTime, Datelike, Local, TimeZone, Timelike};

use super::i18n::{language, t};

fn local(ms: i64) -> Option<DateTime<Local>> {
    Local.timestamp_millis_opt(ms).single()
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Hours and minutes, the way the language in use writes them, as the
/// web client does (`formatTime`): `02:26 PM` in English, `14:26` in
/// German.
pub fn clock(ms: i64) -> String {
    local(ms).map_or_else(String::new, |d| {
        clock_of(d.hour(), d.minute(), language() == "de")
    })
}

fn clock_of(hour: u32, minute: u32, of_24: bool) -> String {
    if of_24 {
        return format!("{hour:02}:{minute:02}");
    }
    let half = if hour % 24 < 12 { "AM" } else { "PM" };
    let shown = match hour % 12 {
        0 => 12,
        h => h,
    };
    format!("{shown:02}:{minute:02} {half}")
}

const MONTHS_EN: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const MONTHS_DE: [&str; 12] = [
    "Januar",
    "Februar",
    "März",
    "April",
    "Mai",
    "Juni",
    "Juli",
    "August",
    "September",
    "Oktober",
    "November",
    "Dezember",
];

/// A day written out: `24 November 2026`, `24. November 2026`.
pub fn date(ms: i64) -> String {
    let Some(d) = local(ms) else {
        return String::new();
    };
    let month = d.month0() as usize;
    if language() == "de" {
        format!("{}. {} {}", d.day(), MONTHS_DE[month % 12], d.year())
    } else {
        format!("{} {} {}", d.day(), MONTHS_EN[month % 12], d.year())
    }
}

/// When something came, in a list of them (`Inbox.svelte`): the time
/// alone today, else the day, the month short and the time.
pub fn stamp(ms: i64) -> String {
    let Some(d) = local(ms) else {
        return String::new();
    };
    if day_key(ms) == day_key(now_ms()) {
        return clock(ms);
    }
    let month = d.month0() as usize % 12;
    let short = |m: &str| m.chars().take(3).collect::<String>();
    if language() == "de" {
        format!("{}. {}., {}", d.day(), short(MONTHS_DE[month]), clock(ms))
    } else {
        format!("{} {}, {}", short(MONTHS_EN[month]), d.day(), clock(ms))
    }
}

/// Date and time, for a tooltip.
pub fn full(ms: i64) -> String {
    format!("{} {}", date(ms), clock(ms))
}

/// Which day a time falls on, to tell days apart.
pub fn day_key(ms: i64) -> Option<(i32, u32)> {
    local(ms).map(|d| (d.year(), d.ordinal()))
}

/// `Today`, `Yesterday` or the date.
pub fn day(ms: i64) -> String {
    let today = now_ms();
    let key = day_key(ms);
    if key.is_some() && key == day_key(today) {
        t("core.day.today")
    } else if key.is_some() && key == day_key(today - 86_400_000) {
        t("core.day.yesterday")
    } else {
        date(ms)
    }
}

/// A span of time, as long as it is: `3 min`, `2 h`, `5 days`.
pub fn span(ms: i64) -> String {
    let s = (ms / 1000).max(0);
    match s {
        0..60 => format!("{s} s"),
        60..3600 => format!("{} min", s / 60),
        3600..86400 => format!("{} h {} min", s / 3600, s % 3600 / 60),
        _ => {
            let days = s / 86400;
            if language() == "de" {
                format!("{days} {}", if days == 1 { "Tag" } else { "Tage" })
            } else {
                format!("{days} {}", if days == 1 { "day" } else { "days" })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clock_is_written_as_the_language_writes_it() {
        assert_eq!(clock_of(0, 5, false), "12:05 AM");
        assert_eq!(clock_of(2, 26, false), "02:26 AM");
        assert_eq!(clock_of(12, 0, false), "12:00 PM");
        assert_eq!(clock_of(23, 59, false), "11:59 PM");
        assert_eq!(clock_of(14, 26, true), "14:26");
        // Out of a day's range: written, never a panic.
        let _ = clock_of(u32::MAX, u32::MAX, false);
    }

    #[test]
    fn times_out_of_range_are_nothing() {
        assert_eq!(clock(i64::MAX), "");
        assert_eq!(date(i64::MIN), "");
        assert!(!clock(0).is_empty());
        assert_eq!(span(-5), "0 s");
        assert_eq!(span(90_000), "1 min");
    }
}
