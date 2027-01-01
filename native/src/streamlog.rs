//! What was measured of the pictures sent and watched, kept in memory as
//! lines of text, for whoever looks into a stream that runs badly: saved to
//! a file by hand (Settings → About), told to nobody by itself. The web
//! client keeps the same (`client/src/lib/streamlog.ts`).

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

/// About an hour with one picture; the oldest go first.
const MOST_LINES: usize = 10_000;
const MOST_CHARS: usize = 400;

#[derive(Default)]
pub struct StreamLog(Mutex<VecDeque<String>>);

impl StreamLog {
    pub fn note(&self, line: &str) {
        let at = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
        let line: String = line.chars().take(MOST_CHARS).collect();
        let mut lines = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if lines.len() >= MOST_LINES {
            lines.pop_front();
        }
        lines.push_back(format!("{at} {line}"));
    }

    /// All of it under `head`; `None` while there is nothing.
    pub fn text(&self, head: &str) -> Option<String> {
        let lines = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if lines.is_empty() {
            return None;
        }
        let mut text = format!("{head}\n");
        for line in &*lines {
            text.push_str(line);
            text.push('\n');
        }
        Some(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_keeps_the_newest_lines_and_has_an_end() {
        let log = StreamLog::default();
        assert!(log.text("head").is_none());
        for n in 0..MOST_LINES + 5 {
            log.note(&format!("line {n}"));
        }
        log.note(&"ä".repeat(5000));
        let text = log.text("head").unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), MOST_LINES + 1);
        assert_eq!(lines[0], "head");
        assert!(lines[1].ends_with(" line 6"), "{}", lines[1]);
        assert!(lines[MOST_LINES].chars().count() <= MOST_CHARS + 21);
    }
}
