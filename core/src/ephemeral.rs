//! Ephemeral messages: the server passes them on to whoever is connected
//! and keeps none of them. A [`crate::Session`] passes on only those whose
//! author signed them and that are of now ([`fresh`]), so a server cannot
//! hand out an old one again. What else a client needs is here: the list
//! of files, read strictly ([`files`]), the files put together from their
//! pieces and checked against the hashes their author signed
//! ([`Incoming`]), and the list made for sending ([`meta`]).
//!
//! Keeping them in memory only, and for no longer than `ttl`, is the
//! client's to do: this crate writes nothing anywhere.

use std::collections::HashMap;

use base64::Engine as _;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::wire::Ephemeral;

/// Seconds an author may ask it to be shown.
pub const MIN_TTL: u32 = 10;
pub const MAX_TTL: u32 = 86_400;
/// How far the author's clock may be from this one.
pub const SLACK_MS: i64 = 10 * 60 * 1000;
/// Files one message carries.
pub const MAX_FILES: usize = 10;
/// Bytes all files of one message may have together, whatever a server
/// says it takes: they are held in memory until they are whole.
pub const MAX_BYTES: u64 = 8 * 1024 * 1024;
/// Bytes of one piece, before base64.
pub const MAX_PIECE: usize = 192 * 1024;

/// A file an ephemeral message carries, as its author listed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub name: String,
    pub size: u64,
    pub hash: [u8; 32],
    /// What the author says it is. Not to be trusted: tell by the bytes.
    pub mime: String,
    pub spoiler: bool,
}

/// Whether an ephemeral message is of now, by `now_ms`: signed no more
/// than [`SLACK_MS`] ago plus the time it is to be shown, and not from
/// further ahead than that; and to be shown for a time there may be.
pub fn fresh(e: &Ephemeral, now_ms: i64) -> bool {
    let shown = i64::from(e.ttl).saturating_mul(1000);
    (MIN_TTL..=MAX_TTL).contains(&e.ttl)
        && e.ts <= now_ms.saturating_add(SLACK_MS)
        && e.ts.saturating_add(shown).saturating_add(SLACK_MS) >= now_ms
}

/// fix-07: until when (unix ms, by `now_ms`'s clock) a message is to be
/// shown: `ttl` from when its author signed it, so that one passed on
/// again late is shown for what is left of its time, not for all of it
/// again; and never for longer than `ttl` from now, whatever the author's
/// clock said.
pub fn until(e: &Ephemeral, now_ms: i64) -> i64 {
    let shown = i64::from(e.ttl.min(MAX_TTL)).saturating_mul(1000);
    e.ts.saturating_add(shown).min(now_ms.saturating_add(shown))
}

/// fix-07: the ephemeral messages already taken, each remembered for as
/// long as [`fresh`] would let a server hand it out again: whether it was
/// shown, ran out or was put away, it is not taken a second time. At most
/// [`Seen::MOST`]; past that the author with the most of them loses the one
/// remembered for the least time, so that nobody's flood costs the others
/// theirs.
#[derive(Debug, Default, Clone)]
pub struct Seen {
    /// (author, id) → when it can no longer be fresh (unix ms).
    ends: HashMap<(String, String), i64>,
}

impl Seen {
    pub const MOST: usize = 4096;
    /// The longest id remembered: an id is a few bytes.
    pub const MAX_ID: usize = 128;

    pub fn new() -> Self {
        Self::default()
    }

    /// Whether `e` is taken for the first time; it is remembered either
    /// way. An id longer than [`Seen::MAX_ID`] is never taken.
    pub fn first(&mut self, e: &Ephemeral, now_ms: i64) -> bool {
        if e.id.len() > Self::MAX_ID || e.author.len() > Self::MAX_ID {
            return false;
        }
        self.ends.retain(|_, end| *end >= now_ms);
        let key = (e.author.clone(), e.id.clone());
        if self.ends.contains_key(&key) {
            return false;
        }
        if self.ends.len() >= Self::MOST {
            let mut of: HashMap<&str, usize> = HashMap::new();
            for (author, _) in self.ends.keys() {
                *of.entry(author).or_default() += 1;
            }
            let soonest = self
                .ends
                .iter()
                .min_by_key(|((author, _), end)| {
                    (std::cmp::Reverse(of.get(author.as_str())), **end)
                })
                .map(|(k, _)| k.clone());
            if let Some(soonest) = soonest {
                self.ends.remove(&soonest);
            }
        }
        let shown = i64::from(e.ttl).saturating_mul(1000);
        let end = e.ts.saturating_add(shown).saturating_add(SLACK_MS);
        self.ends.insert(key, end.max(now_ms));
        true
    }

    pub fn len(&self) -> usize {
        self.ends.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ends.is_empty()
    }
}

/// The files `meta` lists: `None` for none, `{"files":[…]}` of 1 to
/// [`MAX_FILES`] valid files of at most [`MAX_BYTES`] together, each once.
/// Anything else is not read at all (`None` from the outer `Option`).
pub fn files(meta: Option<&str>) -> Option<Vec<File>> {
    let Some(meta) = meta else {
        return Some(Vec::new());
    };
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(meta) else {
        return None;
    };
    if map.len() != 1 {
        return None;
    }
    let Some(Value::Array(list)) = map.get("files") else {
        return None;
    };
    if list.is_empty() || list.len() > MAX_FILES {
        return None;
    }
    let mut out: Vec<File> = Vec::with_capacity(list.len());
    let mut total: u64 = 0;
    for f in list {
        let f = file(f)?;
        total = total.checked_add(f.size)?;
        if total > MAX_BYTES || out.iter().any(|o| o.hash == f.hash) {
            return None;
        }
        out.push(f);
    }
    Some(out)
}

fn file(v: &Value) -> Option<File> {
    let Value::Object(f) = v else { return None };
    if f.keys()
        .any(|k| !matches!(k.as_str(), "n" | "s" | "h" | "m" | "sp"))
    {
        return None;
    }
    let text = |key: &str| f.get(key).and_then(Value::as_str);
    let name = text("n").filter(|n| valid_name(n))?;
    let size = f.get("s").and_then(crate::dm::whole).filter(|s| *s > 0)?;
    let mut hash = [0u8; 32];
    let h = text("h").filter(|h| schatter_proto::is_hex(h, 64))?;
    hex::decode_to_slice(h, &mut hash).ok()?;
    let mime = text("m").filter(|m| (1..=100).contains(&m.len()))?;
    let spoiler = match f.get("sp") {
        None => false,
        Some(Value::Bool(true)) => true,
        Some(_) => return None,
    };
    Some(File {
        name: name.to_owned(),
        size,
        hash,
        mime: mime.to_owned(),
        spoiler,
    })
}

/// What a server takes as a file's name: 1 to 255 bytes, no path, nothing
/// invisible that turns the text around.
fn valid_name(n: &str) -> bool {
    (1..=255).contains(&n.len())
        && n != "."
        && n != ".."
        && !n
            .chars()
            .any(|c| matches!(c, '/' | '\\') || c.is_control() || turns(c))
}

fn turns(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{2028}' | '\u{2029}')
}

/// A name for a file to be sent that a server takes, made from any name.
pub fn file_name(raw: &str) -> String {
    let name: String = raw
        .trim()
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\') || c.is_control() || turns(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut out = String::new();
    for c in name.chars() {
        if out.len() + c.len_utf8() > 255 {
            break;
        }
        out.push(c);
    }
    if valid_name(&out) { out } else { "file".into() }
}

/// The `meta` that lists these files, for sending.
pub fn meta(files: &[File]) -> String {
    let list: Vec<Value> = files
        .iter()
        .map(|f| {
            let mut m = Map::new();
            m.insert("n".into(), json!(f.name));
            m.insert("s".into(), json!(f.size));
            m.insert("h".into(), json!(hex::encode(f.hash)));
            m.insert("m".into(), json!(f.mime));
            if f.spoiler {
                m.insert("sp".into(), json!(true));
            }
            Value::Object(m)
        })
        .collect();
    json!({ "files": list }).to_string()
}

/// The SHA-256 of `data`.
pub fn hash(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

/// A piece of a file as it goes out: base64.
pub fn encode(piece: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(piece)
}

/// What a piece did.
#[derive(Debug, PartialEq, Eq)]
pub enum Piece {
    More,
    /// File `file` is whole, and is what its author signed.
    Whole {
        file: usize,
        data: Vec<u8>,
    },
}

/// Why a file will not arrive whole. Its pieces are let go of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Broken {
    /// Not the piece that comes next: another file, another place, too
    /// much, or not base64.
    OutOfOrder,
    /// Whole, but not the bytes that were signed.
    NotSigned,
}

struct Part {
    /// Of what comes in: of a sealed file, not the file itself.
    size: u64,
    hash: [u8; 32],
    /// The file as its author listed it.
    own: (u64, [u8; 32]),
    data: Vec<u8>,
    /// Over, whole or broken.
    done: bool,
}

/// The files of one ephemeral message on their way in. Holds at most what
/// the files' signed sizes add up to, which [`files`] keeps within
/// [`MAX_BYTES`].
pub struct Incoming {
    parts: Vec<Part>,
    /// What opens them, where they come sealed.
    sealed: Option<crate::dm::Parts>,
}

impl Incoming {
    pub fn new(files: &[File]) -> Self {
        Self::with(files, None)
    }

    /// The files of `e`, as [`files`] read them from its `meta`: where they
    /// come sealed, they are opened once they are whole.
    pub fn of(e: &Ephemeral, files: &[File]) -> Self {
        Self::with(files, e.parts.clone())
    }

    fn with(files: &[File], sealed: Option<crate::dm::Parts>) -> Self {
        let part = |(at, f): (usize, &File)| {
            let own = (f.size, f.hash);
            let (size, hash) = sealed.as_ref().map_or(Some(own), |s| s.file(at))?;
            Some(Part {
                size,
                hash,
                own,
                data: Vec::new(),
                done: false,
            })
        };
        Self {
            parts: files.iter().enumerate().map_while(part).collect(),
            sealed,
        }
    }

    /// Bytes of file `file` that arrived, never more than it has.
    pub fn got(&self, file: usize) -> u64 {
        self.parts
            .get(file)
            .map_or(0, |p| (p.data.len() as u64).min(p.own.0))
    }

    /// Whether every file is whole or broken.
    pub fn over(&self) -> bool {
        self.parts.iter().all(|p| p.done)
    }

    /// Takes the piece of file `file` at `at`. A piece that does not fit
    /// breaks that file, and `Err` names it.
    pub fn take(
        &mut self,
        file: u32,
        at: u64,
        data: &str,
    ) -> std::result::Result<Piece, (usize, Broken)> {
        let index = usize::try_from(file).unwrap_or(usize::MAX);
        let Some(part) = self.parts.get_mut(index) else {
            return Err((index, Broken::OutOfOrder));
        };
        if part.done {
            return Err((index, Broken::OutOfOrder));
        }
        let fits = data.len() <= MAX_PIECE.div_ceil(3) * 4;
        let bytes = fits
            .then(|| base64::engine::general_purpose::STANDARD.decode(data).ok())
            .flatten()
            .filter(|b| !b.is_empty())
            .filter(|_| at == part.data.len() as u64)
            .filter(|b| (part.data.len() as u64).saturating_add(b.len() as u64) <= part.size);
        let Some(bytes) = bytes else {
            part.done = true;
            part.data = Vec::new();
            return Err((index, Broken::OutOfOrder));
        };
        if part.data.is_empty() {
            // The signed size is within MAX_BYTES; reserving it at once
            // keeps the file in one piece of memory.
            part.data
                .reserve_exact(usize::try_from(part.size).unwrap_or(0));
        }
        part.data.extend_from_slice(&bytes);
        if part.data.len() as u64 != part.size {
            return Ok(Piece::More);
        }
        part.done = true;
        let data = std::mem::take(&mut part.data);
        if hash(&data) != part.hash {
            return Err((index, Broken::NotSigned));
        }
        let data = match &self.sealed {
            None => data,
            Some(sealed) => sealed
                .open(index, part.own.0, &data)
                .filter(|data| hash(data) == part.own.1)
                .ok_or((index, Broken::NotSigned))?,
        };
        Ok(Piece::Whole { file: index, data })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(data: &[u8]) -> File {
        File {
            name: "a.bin".into(),
            size: data.len() as u64,
            hash: hash(data),
            mime: "application/octet-stream".into(),
            spoiler: false,
        }
    }

    #[test]
    fn a_list_made_here_is_read_back() {
        let list = vec![
            one(b"abc"),
            File {
                spoiler: true,
                ..one(b"xyz")
            },
        ];
        assert_eq!(files(Some(&meta(&list))), Some(list));
        assert_eq!(files(None), Some(Vec::new()));
    }

    #[test]
    fn anything_but_a_list_of_valid_files_is_not_read() {
        let h = "ab".repeat(32);
        for meta in [
            "".to_owned(),
            "[]".to_owned(),
            r#"{"files":[]}"#.to_owned(),
            format!(r#"{{"files":[{{"n":"a","s":1,"h":"{h}","m":"x"}}],"re":"x"}}"#),
            format!(r#"{{"files":[{{"n":"a","s":1,"h":"{h}","m":"x","t":"y"}}]}}"#),
            format!(r#"{{"files":[{{"n":"a","s":0,"h":"{h}","m":"x"}}]}}"#),
            format!(r#"{{"files":[{{"n":"../a","s":1,"h":"{h}","m":"x"}}]}}"#),
            format!(r#"{{"files":[{{"n":"a\u202egpj.exe","s":1,"h":"{h}","m":"x"}}]}}"#),
            format!(r#"{{"files":[{{"n":"a","s":1,"h":"{h}"}}]}}"#),
            format!(r#"{{"files":[{{"n":"a","s":1,"h":"{h}","m":"x","sp":false}}]}}"#),
            format!(
                r#"{{"files":[{{"n":"a","s":1,"h":"{h}","m":"x"}},{{"n":"b","s":2,"h":"{h}","m":"x"}}]}}"#
            ),
            format!(r#"{{"files":[{{"n":"a","s":9000000,"h":"{h}","m":"x"}}]}}"#),
            format!(
                r#"{{"files":[{{"n":"a","s":18446744073709551615,"h":"{h}","m":"x"}},{{"n":"b","s":18446744073709551615,"h":"{}","m":"x"}}]}}"#,
                "cd".repeat(32)
            ),
        ] {
            assert_eq!(files(Some(&meta)), None, "{meta}");
        }
    }

    #[test]
    fn pieces_in_order_make_the_signed_file() {
        let data: Vec<u8> = (0..1000u32).map(|i| i as u8).collect();
        let mut incoming = Incoming::new(&[one(&data)]);
        assert_eq!(incoming.take(0, 0, &encode(&data[..600])), Ok(Piece::More));
        assert_eq!(incoming.got(0), 600);
        assert_eq!(
            incoming.take(0, 600, &encode(&data[600..])),
            Ok(Piece::Whole {
                file: 0,
                data: data.clone()
            })
        );
        assert!(incoming.over());
        assert_eq!(
            incoming.take(0, 0, &encode(b"x")),
            Err((0, Broken::OutOfOrder))
        );
    }

    #[test]
    fn a_piece_that_does_not_fit_breaks_its_file() {
        let data = b"hello world".to_vec();
        for (file, at, piece) in [
            (1, 0, encode(b"hello")),
            (0, 3, encode(b"hello")),
            (0, 0, encode(b"hello world!")),
            (0, 0, "*not base64*".to_owned()),
            (0, 0, String::new()),
            (u32::MAX, 0, encode(b"h")),
        ] {
            let mut incoming = Incoming::new(&[one(&data)]);
            assert!(
                matches!(
                    incoming.take(file, at, &piece),
                    Err((_, Broken::OutOfOrder))
                ),
                "{file} {at} {piece}"
            );
        }
        let mut incoming = Incoming::new(&[one(&data)]);
        assert_eq!(
            incoming.take(0, 0, &encode(b"hello wurld")),
            Err((0, Broken::NotSigned))
        );
        assert!(incoming.over());
    }

    #[test]
    fn names_are_made_into_ones_a_server_takes() {
        assert_eq!(file_name("a/b\\c\u{202e}d.txt"), "a_b_c_d.txt");
        assert_eq!(file_name(".."), "file");
        assert_eq!(file_name(""), "file");
        assert!(file_name(&"é".repeat(300)).len() <= 255);
    }

    // fix-07: R10-7
    #[test]
    fn it_is_shown_until_its_signed_time_is_up_and_taken_once() {
        let at = |id: &str, ts: i64, ttl: u32| Ephemeral {
            id: id.into(),
            channel: "c".into(),
            author: "a".into(),
            ts,
            ttl,
            content: String::new(),
            meta: None,
            sig: String::new(),
            at: 0,
            seal: Default::default(),
            parts: None,
        };
        let now = 1_800_000_000_000;
        assert_eq!(until(&at("x", now, 60), now), now + 60_000);
        // Passed on late: what is left of its time, and nothing once up.
        assert_eq!(until(&at("x", now - 50_000, 60), now), now + 10_000);
        assert!(until(&at("x", now - 15_000, 10), now) < now);
        // From an author's clock ahead: no longer than ttl from now.
        assert_eq!(until(&at("x", now + SLACK_MS, 60), now), now + 60_000);
        assert_eq!(until(&at("x", i64::MAX, MAX_TTL), now), now + 86_400_000);
        assert!(until(&at("x", i64::MIN, MAX_TTL), now) < now);

        let mut seen = Seen::new();
        let e = at("x", now, 10);
        assert!(seen.first(&e, now));
        // Again while a server could still hand it out: not taken.
        assert!(!seen.first(&e, now + 10_000 + SLACK_MS));
        // Another author's message of the same id is another message.
        let mut other = e.clone();
        other.author = "b".into();
        assert!(seen.first(&other, now));
        // Once it can no longer be fresh, it is forgotten.
        assert!(seen.first(&e, now + 10_001 + SLACK_MS));
        assert!(!seen.first(&at(&"i".repeat(Seen::MAX_ID + 1), now, 10), now));
        // It has an end.
        for n in 0..Seen::MOST + 100 {
            seen.first(&at(&format!("m{n}"), now, 10), now);
        }
        assert_eq!(seen.len(), Seen::MOST);
        // Someone's flood pushes out their own and nobody else's.
        let mut friend = at("y", now, 10);
        friend.author = "b".into();
        assert!(seen.first(&friend, now));
        for n in 0..Seen::MOST {
            seen.first(&at(&format!("n{n}"), now, MAX_TTL), now);
        }
        assert_eq!(seen.len(), Seen::MOST);
        assert!(!seen.first(&friend, now));
    }

    #[test]
    fn only_what_is_of_now_is_fresh() {
        let at = |ts: i64, ttl: u32| Ephemeral {
            id: "x".into(),
            channel: "c".into(),
            author: "a".into(),
            ts,
            ttl,
            content: String::new(),
            meta: None,
            sig: String::new(),
            at: 0,
            seal: Default::default(),
            parts: None,
        };
        let now = 1_800_000_000_000;
        assert!(fresh(&at(now, 60), now));
        assert!(fresh(&at(now - 60_000 - SLACK_MS, 60), now));
        assert!(!fresh(&at(now - 61_000 - SLACK_MS, 60), now));
        assert!(!fresh(&at(now + SLACK_MS + 1, 60), now));
        assert!(!fresh(&at(now, 9), now));
        assert!(!fresh(&at(now, 86_401), now));
        assert!(!fresh(&at(i64::MIN, MAX_TTL), now));
        assert!(!fresh(&at(i64::MAX, MAX_TTL), now));
    }
}
