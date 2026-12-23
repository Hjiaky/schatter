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

/// The day of something in a narrow column: today and yesterday by their
/// names, any other with its month cut short: `27 Sep 2026`, `27. Sep. 2026`.
pub fn day_short(ms: i64) -> String {
    let today = now_ms();
    if [today, today - 86_400_000]
        .map(day_key)
        .contains(&day_key(ms))
    {
        return day(ms);
    }
    let Some(d) = local(ms) else {
        return String::new();
    };
    let month = d.month0() as usize % 12;
    let short = |m: &str| m.chars().take(3).collect::<String>();
    if language() == "de" {
        // May is as long as its short form.
        let dot = if month == 4 { "" } else { "." };
        format!("{}. {}{dot} {}", d.day(), short(MONTHS_DE[month]), d.year())
    } else {
        format!("{} {} {}", d.day(), short(MONTHS_EN[month]), d.year())
    }
}

/// Which day a time falls on, to tell days apart.
pub fn day_key(ms: i64) -> Option<(i32, u32)> {
    local(ms).map(|d| (d.year(), d.ordinal()))
}

const DAYS_EN: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
const DAYS_DE: [&str; 7] = [
    "Montag",
    "Dienstag",
    "Mittwoch",
    "Donnerstag",
    "Freitag",
    "Samstag",
    "Sonntag",
];

/// A day with its weekday, as the web client's day separators write it
/// (`formatDay`): `Tuesday, 24 November 2026`, `Dienstag, 24. November 2026`.
pub fn date_with_weekday(ms: i64) -> String {
    let Some(d) = local(ms) else {
        return String::new();
    };
    let at = d.weekday().num_days_from_monday() as usize % 7;
    if language() == "de" {
        format!("{}, {}", DAYS_DE[at], date(ms))
    } else {
        format!("{}, {}", DAYS_EN[at], date(ms))
    }
}

/// `Today`, `Yesterday` or the date with its weekday.
pub fn day(ms: i64) -> String {
    let today = now_ms();
    let key = day_key(ms);
    if key.is_some() && key == day_key(today) {
        t("core.day.today")
    } else if key.is_some() && key == day_key(today - 86_400_000) {
        t("core.day.yesterday")
    } else {
        date_with_weekday(ms)
    }
}

/// A length of time in the two largest units that matter, as the web
/// client's `formatSpan` writes it: `40 s`, `5 min`, `2 h 5 min`, `2 h`,
/// `3 d 4 h`.
pub fn span(ms: i64) -> String {
    let s = (ms / 1000).max(0);
    let (m, h) = (s / 60, s / 3600);
    if s < 60 {
        format!("{s} s")
    } else if m < 60 {
        format!("{m} min")
    } else if h < 48 {
        if m % 60 > 0 {
            format!("{h} h {} min", m % 60)
        } else {
            format!("{h} h")
        }
    } else {
        format!("{} d {} h", h / 24, h % 24)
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
        assert_eq!(day_short(i64::MIN), "");
        // Room for it in a column of a list, whatever the month.
        for month in 0..12 {
            let at = day_short(month * 31 * 86_400_000);
            assert!((10..=13).contains(&at.chars().count()), "{at}");
        }
        assert!(!clock(0).is_empty());
        assert_eq!(span(-5), "0 s");
        assert_eq!(span(90_000), "1 min");
    }

    #[test]
    fn a_span_is_written_as_the_web_writes_it() {
        assert_eq!(span(40_000), "40 s");
        assert_eq!(span(2 * 3_600_000 + 5 * 60_000), "2 h 5 min");
        // No "0 min" after a whole hour.
        assert_eq!(span(3_600_000), "1 h");
        assert_eq!(span(47 * 3_600_000), "47 h");
        // From two days on: days and hours.
        assert_eq!(span(48 * 3_600_000), "2 d 0 h");
        assert_eq!(span(3 * 86_400_000 + 4 * 3_600_000), "3 d 4 h");
    }

    #[test]
    fn a_day_says_its_weekday() {
        // 24 November 2026 is a Tuesday; the time zone moves it by hours,
        // never by a day around noon.
        let noon = chrono::NaiveDate::from_ymd_opt(2026, 11, 24)
            .and_then(|d| d.and_hms_opt(12, 0, 0))
            .and_then(|d| Local.from_local_datetime(&d).single())
            .map(|d| d.timestamp_millis())
            .unwrap_or(0);
        let written = date_with_weekday(noon);
        assert!(
            written == "Tuesday, 24 November 2026" || written == "Dienstag, 24. November 2026",
            "{written}"
        );
        assert_eq!(date_with_weekday(i64::MIN), "");
    }
}
