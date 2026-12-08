//! Files of the server a bot plays: which a message names, and fetching
//! one, held to what its author signed.
//!
//! The core trusts no server, and neither does this: a file is fetched
//! only up to the size its author signed, and taken only when it is that
//! size, its SHA-256 is the signed one, and the server says it is of a
//! type the caller plays. What the server lists on its own (a channel's
//! files) is checked the same way, against the size and hash it lists:
//! the server can withhold a file, never swap one for another.

use std::time::Duration;

use schatter_core::http::{self, Limits};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// Files one message may name (the server's own bound is 10).
pub const MAX_FILES: usize = 10;
/// Bytes of a file name taken.
pub const MAX_NAME: usize = 255;

/// A file as its author listed it in a signed message, or as the server
/// lists a channel's files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// SHA-256, 64 lower-case hex digits.
    pub hash: String,
    pub name: String,
    pub size: u64,
    /// What the author says it is; not trusted.
    pub mime: String,
}

/// The files the `meta` of a message lists (`{"files":[{h, n, s, m, …}]}`),
/// those that are well formed, at most [`MAX_FILES`]. Anything else in
/// `meta` is left alone; a file that is not well formed is left out.
pub fn attached(meta: Option<&str>) -> Vec<File> {
    let Some(meta) = meta else {
        return Vec::new();
    };
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(meta) else {
        return Vec::new();
    };
    let Some(Value::Array(list)) = map.get("files") else {
        return Vec::new();
    };
    list.iter()
        .take(MAX_FILES)
        .filter_map(|f| {
            let text = |key: &str| f.get(key).and_then(Value::as_str);
            let hash = text("h").filter(|h| is_hash(h))?;
            let name = text("n").filter(|n| good_name(n))?;
            let size = f.get("s").and_then(Value::as_u64).filter(|s| *s > 0)?;
            let mime = text("m").filter(|m| (1..=100).contains(&m.len()))?;
            Some(File {
                hash: hash.to_owned(),
                name: name.to_owned(),
                size,
                mime: mime.to_owned(),
            })
        })
        .collect()
}

/// A file of a channel's list, if it is well formed.
pub fn listed(entry: &schatter_core::wire::FileEntry) -> Option<File> {
    let size = u64::try_from(entry.size).ok().filter(|s| *s > 0)?;
    (is_hash(&entry.hash) && good_name(&entry.name) && entry.mime.len() <= 100).then(|| File {
        hash: entry.hash.clone(),
        name: entry.name.clone(),
        size,
        mime: entry.mime.clone(),
    })
}

fn is_hash(h: &str) -> bool {
    h.len() == 64 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn good_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= MAX_NAME && !n.chars().any(char::is_control)
}

/// Why a file was not fetched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// Larger than the caller takes.
    TooLarge { size: u64, most: u64 },
    /// The server says it is of a type the caller does not play.
    Type(String),
    /// The server would not give it (gone, or not ours to see).
    NotThere,
    /// What came is not what was signed.
    NotTheFile,
    /// The request failed: the network, a time, a broken answer.
    Failed(String),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::TooLarge { size, most } => write!(
                f,
                "it is {} MB, and this bot takes {} MB at most",
                size.div_ceil(1 << 20),
                most / (1 << 20)
            ),
            Refused::Type(t) => write!(f, "it is no file this bot plays ({t})"),
            Refused::NotThere => f.write_str("the server would not give it"),
            Refused::NotTheFile => f.write_str("what the server gave is not that file"),
            Refused::Failed(why) => write!(f, "fetching it failed: {why}"),
        }
    }
}

/// How a file is fetched.
#[derive(Debug, Clone)]
pub struct Fetch {
    /// The server, as the session was opened (`https://…`).
    pub server: String,
    /// The member's key for files, from `ready` (`State::file_key`).
    pub file_key: String,
    /// The largest file taken.
    pub most: u64,
    /// For all of it.
    pub within: Duration,
    /// Types (`Content-Type` without parameters) taken; the server reads
    /// them from the file's first bytes.
    pub types: &'static [&'static str],
    /// Certificates to trust besides the usual authorities (DER).
    pub extra_roots: Vec<Vec<u8>>,
}

/// Types of sound the server tells by their bytes (`server/src/media.rs`).
pub const SOUND: &[&str] = &[
    "audio/mpeg",
    "audio/ogg",
    "audio/wav",
    "audio/x-wav",
    "audio/flac",
    "audio/mp4",
    "video/mp4",
    "video/webm",
    "audio/webm",
];

impl Fetch {
    /// Fetches `file` into memory and checks it against what was signed.
    pub async fn get(&self, file: &File) -> Result<Vec<u8>, Refused> {
        if file.size > self.most {
            return Err(Refused::TooLarge {
                size: file.size,
                most: self.most,
            });
        }
        let size = usize::try_from(file.size).map_err(|_| Refused::TooLarge {
            size: file.size,
            most: self.most,
        })?;
        let path = format!(
            "/f/{}/{}?k={}",
            file.hash,
            http::encode(&file.name),
            http::encode(&self.file_key)
        );
        let mut limits = Limits::new(size, self.within);
        limits.extra_roots = self.extra_roots.clone();
        let answer = http::get(&self.server, &path, &limits)
            .await
            // A body larger than signed is refused there too.
            .map_err(|e| Refused::Failed(e.to_string()))?;
        if !answer.ok() {
            return Err(Refused::NotThere);
        }
        let kind = answer.content_type.clone().unwrap_or_default();
        if !self.types.contains(&kind.as_str()) {
            return Err(Refused::Type(kind.chars().take(40).collect()));
        }
        if answer.body.len() != size || !same_hash(&answer.body, &file.hash) {
            return Err(Refused::NotTheFile);
        }
        Ok(answer.body)
    }
}

/// Types of film the server tells by their bytes.
pub const FILM: &[&str] = &["video/mp4", "video/webm"];

impl Fetch {
    /// Fetches `file` in pieces of `piece` bytes into a new file at `to`
    /// (which must not exist), hashing as it comes, and tells `done` how
    /// many bytes are in after each piece. Taken only when every piece is
    /// the one asked for, the server's total is the signed size, the type
    /// is one the caller plays and the whole hashes to the signed hash;
    /// otherwise the file at `to` is removed again.
    pub async fn save(
        &self,
        file: &File,
        to: &std::path::Path,
        piece: usize,
        mut done: impl FnMut(u64),
    ) -> Result<(), Refused> {
        if file.size > self.most {
            return Err(Refused::TooLarge {
                size: file.size,
                most: self.most,
            });
        }
        let result = self.save_inner(file, to, piece.max(1), &mut done).await;
        if result.is_err() {
            let _ = tokio::fs::remove_file(to).await;
        }
        result
    }

    async fn save_inner(
        &self,
        file: &File,
        to: &std::path::Path,
        piece: usize,
        done: &mut impl FnMut(u64),
    ) -> Result<(), Refused> {
        use tokio::io::AsyncWriteExt;
        let failed = |e: std::io::Error| Refused::Failed(e.to_string());
        let mut out = tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(to)
            .await
            .map_err(failed)?;
        let path = format!(
            "/f/{}/{}?k={}",
            file.hash,
            http::encode(&file.name),
            http::encode(&self.file_key)
        );
        let mut limits = Limits::new(piece, self.within);
        limits.extra_roots = self.extra_roots.clone();
        let mut hasher = Sha256::new();
        let mut at: u64 = 0;
        let deadline = tokio::time::Instant::now() + self.within;
        while at < file.size {
            if tokio::time::Instant::now() > deadline {
                return Err(Refused::Failed("it took too long".into()));
            }
            let len = usize::try_from((file.size - at).min(piece as u64)).unwrap_or(piece);
            let answer = http::get_range(&self.server, &path, at, len, &limits)
                .await
                .map_err(|e| Refused::Failed(e.to_string()))?;
            let got = match answer {
                Ok(got) => got,
                Err(_) => return Err(Refused::NotThere),
            };
            if got.total != file.size || got.data.len() != len {
                return Err(Refused::NotTheFile);
            }
            // The type, told by the server from the file's first bytes.
            let kind = got.content_type.unwrap_or_default();
            if !self.types.contains(&kind.as_str()) {
                return Err(Refused::Type(kind.chars().take(40).collect()));
            }
            hasher.update(&got.data);
            out.write_all(&got.data).await.map_err(failed)?;
            at += len as u64;
            done(at);
        }
        out.flush().await.map_err(failed)?;
        if hex::encode(hasher.finalize()) != file.hash {
            return Err(Refused::NotTheFile);
        }
        Ok(())
    }
}

/// Whether `data` hashes to the hex `hash`.
pub fn same_hash(data: &[u8], hash: &str) -> bool {
    hex::encode(Sha256::digest(data)) == hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_well_formed_files_are_read() {
        let h = "a".repeat(64);
        let meta = format!(
            r#"{{"files":[{{"h":"{h}","n":"song.ogg","s":10,"m":"audio/ogg"}},
                {{"h":"nothex","n":"x","s":1,"m":"a"}},
                {{"h":"{h}","n":"","s":1,"m":"a"}},
                {{"h":"{h}","n":"x","s":0,"m":"a"}},
                {{"h":"{h}","n":"a\nb","s":1,"m":"a"}},
                {{"h":"{h}","n":"x","s":1}}],"at":["x"]}}"#
        );
        let files = attached(Some(&meta));
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "song.ogg");
        assert!(attached(Some("[1]")).is_empty());
        assert!(attached(Some("{\"files\":3}")).is_empty());
        assert!(attached(None).is_empty());
        let many: Vec<String> = (0..50)
            .map(|i| format!(r#"{{"h":"{h}","n":"{i}","s":1,"m":"a"}}"#))
            .collect();
        let meta = format!(r#"{{"files":[{}]}}"#, many.join(","));
        assert_eq!(attached(Some(&meta)).len(), MAX_FILES);
    }

    #[test]
    fn a_hash_is_checked() {
        let h = hex::encode(Sha256::digest(b"abc"));
        assert!(same_hash(b"abc", &h));
        assert!(!same_hash(b"abd", &h));
    }
}
