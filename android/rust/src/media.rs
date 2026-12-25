//! Pictures and files: fetched into the app's cache, sent from the phone.
//!
//! NOT BUILT YET, but for the shape (packages "pictures" and "files"). What
//! arrives is a server's: it is checked against its hash where there is
//! one, has an end, and is only ever named by a hash of what was asked for.

use serde::{Deserialize, Serialize};

use crate::engine::{Out, Worker};

#[derive(Debug, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Cmd {
    /// A picture of the server's: `kind` is `avatar`, `card` or `icon`,
    /// `hash` what the server names it by.
    Picture {
        server: String,
        kind: String,
        hash: String,
    },
    /// A file of a message, checked against `hash`, which its sender signed.
    File {
        server: String,
        id: String,
        hash: String,
        name: String,
    },
    /// Sends the file at `path` (a copy of the app's own) for a message.
    Upload {
        server: String,
        channel: String,
        /// The app's own name for it, which every word about it carries.
        id: String,
        path: String,
    },
    Cancel {
        id: String,
    },
}

#[derive(Debug, Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Update {
    /// `path` is there to read now; without one, `why` it is not.
    Picture {
        server: String,
        kind: String,
        hash: String,
        path: Option<String>,
    },
    File {
        server: String,
        id: String,
        path: Option<String>,
        why: Option<&'static str>,
    },
    Progress {
        id: String,
        done: u64,
        size: u64,
    },
    Uploaded {
        id: String,
        hash: String,
    },
    UploadFailed {
        id: String,
        why: &'static str,
    },
}

pub(crate) struct Media {
    _out: Out,
    _cache: String,
}

impl Media {
    pub(crate) fn new(out: Out, cache: String) -> Self {
        Self {
            _out: out,
            _cache: cache,
        }
    }
}

impl Worker {
    pub(crate) async fn media_command(&mut self, _cmd: Cmd) {}
}
