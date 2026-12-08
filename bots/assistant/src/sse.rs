//! Server-sent events, read from bytes as they arrive: lines of `field:
//! value`, an event ended by an empty line. Bounded: a line is at most
//! [`MAX_LINE`] bytes and the data of one event at most [`MAX_EVENT`];
//! what breaks either ends the stream with an error. Comments and fields
//! other than `event` and `data` are passed over.

/// The longest line taken.
pub const MAX_LINE: usize = 256 * 1024;
/// The most data one event may carry.
pub const MAX_EVENT: usize = 512 * 1024;

/// One event: its name (`event:`), empty if none was given, and its data
/// lines joined by line breaks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub name: String,
    pub data: String,
}

#[derive(Debug, Default)]
pub struct Reader {
    /// The line being read.
    line: Vec<u8>,
    name: String,
    data: String,
    /// Whether a `data` field was given for the event being read.
    has_data: bool,
    /// Whether the stream started (a byte-order mark is skipped once).
    started: bool,
}

impl Reader {
    pub fn new() -> Self {
        Reader::default()
    }

    /// Takes `bytes` in; returns the events they complete, in order.
    pub fn feed(&mut self, bytes: &[u8]) -> Result<Vec<Event>, &'static str> {
        let mut out = Vec::new();
        let mut bytes = bytes;
        if !self.started && !bytes.is_empty() {
            self.started = true;
            bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        }
        for &b in bytes {
            if b == b'\n' {
                let mut line = std::mem::take(&mut self.line);
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                if let Some(event) = self.line_done(&line)? {
                    out.push(event);
                }
            } else {
                if self.line.len() >= MAX_LINE {
                    return Err("a line of the stream too long");
                }
                self.line.push(b);
            }
        }
        Ok(out)
    }

    fn line_done(&mut self, line: &[u8]) -> Result<Option<Event>, &'static str> {
        if line.is_empty() {
            if !self.has_data {
                self.name.clear();
                return Ok(None);
            }
            self.has_data = false;
            return Ok(Some(Event {
                name: std::mem::take(&mut self.name),
                data: std::mem::take(&mut self.data),
            }));
        }
        if line.first() == Some(&b':') {
            return Ok(None);
        }
        let line =
            std::str::from_utf8(line).map_err(|_| "a line of the stream that is not text")?;
        let (field, value) = match line.split_once(':') {
            Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
            None => (line, ""),
        };
        match field {
            "event" => {
                if value.len() > 64 {
                    return Err("an event name too long");
                }
                self.name = value.to_owned();
            }
            "data" => {
                let more = value.len().saturating_add(usize::from(self.has_data));
                if self.data.len().saturating_add(more) > MAX_EVENT {
                    return Err("an event of the stream too long");
                }
                if self.has_data {
                    self.data.push('\n');
                }
                self.data.push_str(value);
                self.has_data = true;
            }
            _ => {}
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn events_are_read_however_the_bytes_are_cut() {
        let stream = "\u{feff}: a comment\r\nevent: one\r\ndata: {\"a\":1}\r\n\r\nretry: 5\ndata: x\ndata:y\n\ndata\n\n";
        let want = vec![
            Event {
                name: "one".into(),
                data: "{\"a\":1}".into(),
            },
            Event {
                name: String::new(),
                data: "x\ny".into(),
            },
            Event {
                name: String::new(),
                data: String::new(),
            },
        ];
        let mut whole = Reader::new();
        assert_eq!(whole.feed(stream.as_bytes()).unwrap(), want);
        let mut bytewise = Reader::new();
        let mut got = Vec::new();
        for b in stream.as_bytes() {
            got.extend(bytewise.feed(std::slice::from_ref(b)).unwrap());
        }
        assert_eq!(got, want);
    }

    #[test]
    fn an_event_without_data_is_none_and_its_name_is_forgotten() {
        let mut r = Reader::new();
        assert!(
            r.feed(b"event: ping\n\ndata: z\n\n")
                .unwrap()
                .iter()
                .all(|e| e.name.is_empty())
        );
    }

    #[test]
    fn lines_and_events_are_bounded() {
        let mut r = Reader::new();
        assert!(r.feed(&vec![b'a'; MAX_LINE + 1]).is_err());
        let mut r = Reader::new();
        let line = format!("data: {}\n", "b".repeat(MAX_LINE - 10));
        let mut failed = false;
        for _ in 0..4 {
            if r.feed(line.as_bytes()).is_err() {
                failed = true;
                break;
            }
        }
        assert!(failed, "an event past its bound was taken");
        let mut r = Reader::new();
        assert!(r.feed(b"data: \xff\xfe\n").is_err());
        let mut r = Reader::new();
        assert!(
            r.feed(format!("event: {}\n", "n".repeat(100)).as_bytes())
                .is_err()
        );
    }
}
