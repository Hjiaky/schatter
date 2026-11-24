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

/// Hours and minutes.
pub fn clock(ms: i64) -> String {
    local(ms).map_or_else(String::new, |d| {
        format!("{:02}:{:02}", d.hour(), d.minute())
    })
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
    fn times_out_of_range_are_nothing() {
        assert_eq!(clock(i64::MAX), "");
        assert_eq!(date(i64::MIN), "");
        assert!(!clock(0).is_empty());
        assert_eq!(span(-5), "0 s");
        assert_eq!(span(90_000), "1 min");
    }
}
