//! SQLite persistence. One file, no external database to run.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::proto::{
    AuditEntry, Ban, CaseCounts, CaseState, Channel, ChannelKind, Dm, DmKey, Edit, FileEntry,
    FileRef, Group, InviteInfo, Item, Member, MemberInfo, MemberName, Message, Reaction,
    ReactionCount, Role, Skin, Sound,
};

#[path = "db_mls.rs"]
pub mod mls;

// ponytail: one connection behind a lock, and every query runs where it is
// called, on the threads that also serve the connections. A query is short,
// but while one runs, every other waits and a thread is held: enough people
// asking for history at once are felt by everyone. The way up is a second
// connection for reading (the journal mode allows it) and
// `spawn_blocking` around what takes long.
pub struct Db {
    conn: Mutex<Connection>,
}

/// Schema version 1: what every database had before migrations existed.
const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS users (
    id        TEXT PRIMARY KEY,
    name      TEXT NOT NULL,
    role      TEXT NOT NULL DEFAULT 'member',
    joined_at INTEGER NOT NULL
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS channels (
    id         TEXT PRIMARY KEY,
    name       TEXT NOT NULL,
    kind       TEXT NOT NULL,
    position   INTEGER NOT NULL,
    created_at INTEGER NOT NULL
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS messages (
    seq        INTEGER PRIMARY KEY AUTOINCREMENT,
    id         TEXT NOT NULL UNIQUE,
    channel_id TEXT NOT NULL,
    author     TEXT NOT NULL,
    content    TEXT NOT NULL,
    ts         INTEGER NOT NULL,
    at         INTEGER NOT NULL,
    sig        TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS messages_by_channel ON messages (channel_id, seq);

CREATE TABLE IF NOT EXISTS invites (
    code       TEXT PRIMARY KEY,
    created_by TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    max_uses   INTEGER,
    uses       INTEGER NOT NULL DEFAULT 0,
    expires_at INTEGER
) WITHOUT ROWID;
"#;

/// Schema migrations, applied in order; `PRAGMA user_version` is the number
/// of the last one applied. Only ever append: a script that has run
/// somewhere is never changed. And only additive changes (new tables, new
/// nullable or defaulted columns), so that what is kept means the same to
/// every version that reads it. There is no way back through them. A binary
/// refuses a database with a higher number than it knows (`migrate`), so
/// going back to an older binary means putting back the copy the server
/// made before it migrated (`backup_before_migration`), and losing what
/// was written since.
const MIGRATIONS: &[&str] = &[
    SCHEMA,
    // 2: former members, invite accountability, signed message metadata,
    // audit log.
    r#"
ALTER TABLE users    ADD COLUMN status TEXT NOT NULL DEFAULT 'member';
ALTER TABLE users    ADD COLUMN invite TEXT;
ALTER TABLE messages ADD COLUMN meta   TEXT;
CREATE TABLE audit_log (
    seq   INTEGER PRIMARY KEY AUTOINCREMENT,
    id    TEXT NOT NULL UNIQUE,
    actor TEXT NOT NULL,
    ts    INTEGER NOT NULL,
    at    INTEGER NOT NULL,
    act   TEXT NOT NULL,
    sig   TEXT
);
"#,
    // 3: moderation.
    r#"
ALTER TABLE users    ADD COLUMN muted_until INTEGER;
ALTER TABLE messages ADD COLUMN del_by  TEXT;
ALTER TABLE messages ADD COLUMN del_ts  INTEGER;
ALTER TABLE messages ADD COLUMN del_sig TEXT;
CREATE TABLE bans (
    user      TEXT PRIMARY KEY,
    banned_by TEXT NOT NULL,
    at        INTEGER NOT NULL,
    until     INTEGER,
    reason    TEXT
) WITHOUT ROWID;
"#,
    // 4: edits, replies, reactions.
    r#"
ALTER TABLE messages ADD COLUMN edit_ts  INTEGER;
ALTER TABLE messages ADD COLUMN edit_sig TEXT;
ALTER TABLE messages ADD COLUMN reply_to TEXT;
CREATE TABLE reactions (
    msg_id TEXT NOT NULL,
    user   TEXT NOT NULL,
    emoji  TEXT NOT NULL,
    ts     INTEGER NOT NULL,
    sig    TEXT NOT NULL,
    PRIMARY KEY (msg_id, user, emoji)
) WITHOUT ROWID;
"#,
    // 5: read state on the server, mentions, notification settings.
    r#"
ALTER TABLE messages ADD COLUMN mention_all INTEGER NOT NULL DEFAULT 0;
CREATE TABLE read_state (
    user    TEXT NOT NULL,
    channel TEXT NOT NULL,
    seq     INTEGER NOT NULL,
    PRIMARY KEY (user, channel)
) WITHOUT ROWID;
CREATE TABLE mentions (
    user    TEXT NOT NULL,
    channel TEXT NOT NULL,
    seq     INTEGER NOT NULL,
    PRIMARY KEY (user, channel, seq)
) WITHOUT ROWID;
CREATE TABLE notify_prefs (
    user  TEXT NOT NULL,
    scope TEXT NOT NULL,
    level TEXT NOT NULL,
    PRIMARY KEY (user, scope)
) WITHOUT ROWID;
"#,
    // 6: channel topics, groups, access lists.
    r#"
ALTER TABLE channels ADD COLUMN topic TEXT NOT NULL DEFAULT '';
CREATE TABLE groups (
    id    TEXT PRIMARY KEY,
    name  TEXT NOT NULL,
    color TEXT
) WITHOUT ROWID;
CREATE TABLE group_members (
    grp  TEXT NOT NULL,
    user TEXT NOT NULL,
    PRIMARY KEY (grp, user)
) WITHOUT ROWID;
CREATE TABLE channel_acl (
    channel TEXT NOT NULL,
    perm    TEXT NOT NULL,
    subject TEXT NOT NULL,
    PRIMARY KEY (channel, perm, subject)
) WITHOUT ROWID;
"#,
    // 7: direct messages. channels.kind gains the value 'dm'.
    r#"
CREATE TABLE dm_members (
    channel TEXT NOT NULL,
    user    TEXT NOT NULL,
    PRIMARY KEY (channel, user)
) WITHOUT ROWID;
CREATE INDEX dm_by_user ON dm_members (user);
CREATE TABLE blocks (
    user    TEXT NOT NULL,
    blocked TEXT NOT NULL,
    PRIMARY KEY (user, blocked)
) WITHOUT ROWID;
ALTER TABLE users ADD COLUMN dm_policy TEXT NOT NULL DEFAULT 'everyone';
"#,
    // 8: pictures of members and of the server (meta 'icon'), stored once
    // per content and named by its SHA-256.
    r#"
CREATE TABLE avatars (
    hash TEXT PRIMARY KEY,
    mime TEXT NOT NULL,
    data BLOB NOT NULL
) WITHOUT ROWID;
ALTER TABLE users ADD COLUMN avatar TEXT;
"#,
    // 9: the server's soundboard. The files lie in `avatars`, which by now
    // holds every uploaded file. How many sounds of their own a role may
    // keep is meta 'sound_slots'.
    r#"
CREATE TABLE sounds (
    id    TEXT PRIMARY KEY,
    name  TEXT NOT NULL,
    color TEXT,
    role  TEXT NOT NULL,
    file  TEXT NOT NULL,
    pos   INTEGER NOT NULL
) WITHOUT ROWID;
"#,
    // 10: file attachments. The bytes lie on disk named by their hash;
    // `blobs` says which are complete, `uploads` which are not yet attached,
    // `files` where each one is. A member's upload count is per UTC day.
    r#"
CREATE TABLE blobs (
    hash TEXT PRIMARY KEY,
    size INTEGER NOT NULL,
    mime TEXT NOT NULL,
    ts   INTEGER NOT NULL
);
CREATE TABLE uploads (
    hash TEXT NOT NULL,
    user TEXT NOT NULL,
    ts   INTEGER NOT NULL,
    PRIMARY KEY (hash, user)
);
CREATE TABLE files (
    id         TEXT PRIMARY KEY,
    channel_id TEXT NOT NULL,
    folder     TEXT NOT NULL,
    name       TEXT NOT NULL,
    hash       TEXT NOT NULL,
    thumb      TEXT,
    size       INTEGER NOT NULL,
    uploader   TEXT NOT NULL,
    ts         INTEGER NOT NULL,
    msg_id     TEXT NOT NULL
);
CREATE INDEX files_channel ON files(channel_id, folder);
CREATE INDEX files_hash    ON files(hash);
CREATE INDEX files_thumb   ON files(thumb);
CREATE INDEX files_msg     ON files(msg_id);
ALTER TABLE users ADD COLUMN upload_day   INTEGER NOT NULL DEFAULT 0;
ALTER TABLE users ADD COLUMN upload_bytes INTEGER NOT NULL DEFAULT 0;
"#,
    // 11: how much text a member wrote on a UTC day.
    r#"
ALTER TABLE users ADD COLUMN text_day   INTEGER NOT NULL DEFAULT 0;
ALTER TABLE users ADD COLUMN text_bytes INTEGER NOT NULL DEFAULT 0;
"#,
    // 12: what a member's request must not have to walk a whole table
    // for: the messages that ping everyone, the pings of one message, and
    // the groups of one member. And the channel an audit log entry is
    // about, which decides who may read it. Whoever left or was removed
    // before this version is taken off the access lists, as everyone is
    // from now on when they go (`set_user_gone`).
    r#"
CREATE INDEX messages_mention_all ON messages (channel_id, seq)
    WHERE mention_all = 1 AND del_ts IS NULL;
CREATE INDEX mentions_by_message ON mentions (channel, seq);
CREATE INDEX group_members_by_user ON group_members (user, grp);
ALTER TABLE audit_log ADD COLUMN scope TEXT;
INSERT OR IGNORE INTO channel_acl (channel, perm, subject)
    SELECT a.channel, a.perm, 'r:admin' FROM channel_acl a
    WHERE a.subject IN (SELECT 'u:' || id FROM users WHERE status != 'member')
      AND NOT EXISTS
          (SELECT 1 FROM channel_acl b
           WHERE b.channel = a.channel AND b.perm = a.perm
             AND b.subject NOT IN (SELECT 'u:' || id FROM users WHERE status != 'member'));
DELETE FROM channel_acl
    WHERE subject IN (SELECT 'u:' || id FROM users WHERE status != 'member');
"#,
    // 13: a conversation one of its two members has put away. The value is
    // the newest message they had of it then; no row is added for it.
    r#"
ALTER TABLE dm_members ADD COLUMN archived INTEGER;
"#,
    // 14: the picture behind a member's card (`card`, a file in `avatars`),
    // and cases (`cases.rs`): how many a member holds unopened, the time
    // counted towards the next, how many a UTC day gave, the items they
    // got out of them (in the order of their rows) and the one they wear.
    r#"
ALTER TABLE users ADD COLUMN card TEXT;
ALTER TABLE users ADD COLUMN worn TEXT;
ALTER TABLE users ADD COLUMN cases      INTEGER NOT NULL DEFAULT 0;
ALTER TABLE users ADD COLUMN case_ms    INTEGER NOT NULL DEFAULT 0;
ALTER TABLE users ADD COLUMN case_day   INTEGER NOT NULL DEFAULT 0;
ALTER TABLE users ADD COLUMN case_today INTEGER NOT NULL DEFAULT 0;
CREATE TABLE items (
    id   TEXT PRIMARY KEY,
    user TEXT NOT NULL,
    tier INTEGER NOT NULL,
    seed INTEGER NOT NULL,
    heat INTEGER NOT NULL,
    at   INTEGER NOT NULL
);
CREATE INDEX items_by_user ON items (user);
"#,
    // 15 (fix-03): a moderator's mute in voice, kept across restarts. It
    // belongs to the person, like a timeout, and outlives leaving.
    r#"
ALTER TABLE users ADD COLUMN voice_muted INTEGER NOT NULL DEFAULT 0;
"#,
    // 16 (fix-05): what a request must not walk past. The messages that
    // are not deleted, so that the newest of a channel and a page of its
    // history do not step over every tombstone behind them; the channels
    // that are listed, without the conversations; and what one member
    // wrote, for a purge. This version also marks that `users.role` and
    // the access lists may hold `regular`, which a binary from before
    // misreads: such a binary knows fewer migrations, and refuses this.
    r#"
CREATE INDEX messages_live ON messages (channel_id, seq) WHERE del_ts IS NULL;
CREATE INDEX messages_by_author ON messages (author, seq);
CREATE INDEX channels_listed ON channels (position, created_at) WHERE kind != 'dm';
"#,
    // 17: guest mode (`meta.guests`). `join_seq` is the newest message
    // there was when someone joined; for those who are here it is found
    // from the times, through an index made for that and dropped again. A
    // binary from before would show guests everything: it knows fewer
    // migrations, and refuses this.
    r#"
ALTER TABLE users ADD COLUMN join_seq INTEGER NOT NULL DEFAULT 0;
CREATE INDEX messages_at ON messages (at, seq);
UPDATE users SET join_seq = COALESCE(
    (SELECT seq FROM messages WHERE at < users.joined_at ORDER BY at DESC, seq DESC LIMIT 1), 0);
DROP INDEX messages_at;
"#,
    // 18: who is a program and not a person. It belongs to the key and
    // outlives leaving: a bot that comes back is still one.
    r#"
ALTER TABLE users ADD COLUMN bot INTEGER NOT NULL DEFAULT 0;
"#,
    // 19: when a file goes by itself (unix ms), if its author said so.
    r#"
ALTER TABLE files ADD COLUMN expires INTEGER;
CREATE INDEX files_expires ON files(expires) WHERE expires IS NOT NULL;
"#,
    // 20: a member's signed statement that they have a client that opens
    // sealed messages (feature `dm_enc`). It outlives leaving: what is
    // written to them is not to fall back into the clear.
    r#"
ALTER TABLE users ADD COLUMN dm_enc INTEGER;
ALTER TABLE users ADD COLUMN dm_ts INTEGER;
ALTER TABLE users ADD COLUMN dm_sig TEXT;
"#,
    // 21: one member can hold many thousand files, or name one thumbnail in
    // as many: what is asked about them on the way must not read each row.
    r#"
CREATE INDEX files_uploader ON files(uploader, hash, thumb);
CREATE INDEX uploads_user ON uploads(user, hash);
DROP INDEX files_hash;
DROP INDEX files_thumb;
CREATE INDEX files_hash  ON files(hash, channel_id, expires);
CREATE INDEX files_thumb ON files(thumb, channel_id, expires);
"#,
    // 22: encrypted channels (`db_mls.rs`; feature `mls`). Devices, and
    // those taken back; each group as its last commit left it, who is in it
    // (`keys`: when that device last renewed its own) and its commits, with
    // the welcome and the tree of its epoch where somebody still waits for
    // them. A row with `next` is the end of a generation and holds how the
    // next began. `mls_people` says from which message on a channel is there
    // for somebody, `mls_out` by which action they were taken out, and
    // `mls_ids` which ids were an encrypted channel once. A binary from
    // before would show such a channel to every admin: it refuses this.
    r#"
CREATE TABLE mls_devices (
    key     TEXT PRIMARY KEY,
    user    TEXT NOT NULL,
    kind    TEXT NOT NULL,
    ts      INTEGER NOT NULL,
    sig     TEXT NOT NULL,
    package TEXT NOT NULL,
    seen    INTEGER NOT NULL
);
CREATE INDEX mls_devices_by_user ON mls_devices (user);
CREATE TABLE mls_devices_gone (
    user TEXT NOT NULL,
    key  TEXT NOT NULL,
    ts   INTEGER NOT NULL,
    PRIMARY KEY (user, key)
) WITHOUT ROWID;
CREATE TABLE mls_groups (
    channel    TEXT PRIMARY KEY,
    generation INTEGER NOT NULL,
    epoch      INTEGER NOT NULL,
    mark       TEXT NOT NULL,
    info       BLOB NOT NULL,
    tree       BLOB NOT NULL,
    since      INTEGER NOT NULL
);
CREATE TABLE mls_leaves (
    channel TEXT NOT NULL,
    device  TEXT NOT NULL,
    user    TEXT NOT NULL,
    keeper  INTEGER NOT NULL,
    keys    INTEGER NOT NULL,
    PRIMARY KEY (channel, device)
) WITHOUT ROWID;
CREATE TABLE mls_log (
    n          INTEGER PRIMARY KEY AUTOINCREMENT,
    channel    TEXT NOT NULL,
    generation INTEGER NOT NULL,
    epoch      INTEGER NOT NULL,
    at         INTEGER NOT NULL,
    data       BLOB NOT NULL,
    welcome    BLOB,
    tree       BLOB,
    next       INTEGER,
    user       TEXT,
    sig        TEXT,
    UNIQUE (channel, generation, epoch)
);
CREATE TABLE mls_waiting (
    device     TEXT NOT NULL,
    channel    TEXT NOT NULL,
    generation INTEGER NOT NULL,
    epoch      INTEGER NOT NULL,
    PRIMARY KEY (device, channel)
) WITHOUT ROWID;
CREATE INDEX mls_waiting_by_channel ON mls_waiting (channel);
CREATE TABLE mls_people (
    channel  TEXT NOT NULL,
    user     TEXT NOT NULL,
    join_seq INTEGER NOT NULL,
    PRIMARY KEY (channel, user)
) WITHOUT ROWID;
CREATE INDEX mls_people_by_user ON mls_people (user);
CREATE TABLE mls_out (
    channel TEXT NOT NULL,
    user    TEXT NOT NULL,
    act     TEXT NOT NULL,
    at      INTEGER NOT NULL,
    PRIMARY KEY (channel, user)
);
CREATE INDEX mls_out_by_user ON mls_out (user);
CREATE TABLE mls_ids (id TEXT PRIMARY KEY) WITHOUT ROWID;
"#,
];

/// What a file counts for at least, against a day, a share and the quota:
/// an empty-looking one takes a block on the disk and rows here as well.
pub const FILE_COUNTS_MIN: i64 = 16 * 1024;

/// Access lists as they stood when they were read ([`Db::lists`]), by
/// channel and permission. For one request, never kept beyond it: what
/// someone may do is what the database says now.
#[derive(Debug, Default)]
pub struct Lists {
    by_channel: HashMap<String, HashMap<String, Vec<String>>>,
    /// Whether guest mode is on, read together with the lists.
    pub guests: bool,
}

impl Lists {
    /// The channel's own list for `perm`, without the server's default.
    pub fn own(&self, channel: &str, perm: &str) -> &[String] {
        self.by_channel
            .get(channel)
            .and_then(|of| of.get(perm))
            .map_or(&[], Vec::as_slice)
    }

    /// The subjects that may do `perm` in `channel`: the channel's own
    /// list, else the server's default list (channel `""`). Empty: neither
    /// is set, the built-in default applies.
    pub fn subjects(&self, channel: &str, perm: &str) -> &[String] {
        [channel, ""]
            .iter()
            .find_map(|scope| self.by_channel.get(*scope)?.get(perm))
            .map_or(&[], Vec::as_slice)
    }
}

/// What became of a `case_drop` that found its row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dropped {
    /// Whether it was an item, one its owner was shown. A row that is no
    /// item goes all the same, and nobody is told.
    pub shown: bool,
    /// Whether they wore it, and wear none now.
    pub worn: bool,
}

/// What became of a `case_open`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opened {
    Item(Item),
    /// The member holds no case.
    NoCase,
    /// The member holds as many items as one can.
    Full,
}

/// What became of a `case_craft`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fused {
    Item(Item),
    /// One of them is not an item of the member's, or not there.
    Missing,
    /// They wear one of them.
    Worn,
    /// They are not all of one tier.
    Mixed,
    /// They are of the rarest tier, above which there is none.
    Top,
}

/// What an audited change was about is not there (any more). Returned from
/// inside the transaction, it undoes the log entry too.
#[derive(Debug)]
pub struct Gone(pub &'static str);

impl std::fmt::Display for Gone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} not found", self.0)
    }
}

impl std::error::Error for Gone {}

/// Entries of the audit log read at most to fill one page of it.
const AUDIT_SCAN: i64 = 5_000;

/// A message as its author sent it, checked and ready to be stored.
pub struct NewMessage<'a> {
    pub id: &'a str,
    pub channel: &'a str,
    pub author: &'a str,
    pub content: &'a str,
    pub meta: Option<&'a str>,
    pub reply_to: Option<&'a str>,
    /// Members this message pings.
    pub mentions: &'a [String],
    /// Whether it pings everyone who can see the channel.
    pub mention_all: bool,
    pub ts: i64,
    pub sig: &'a str,
    /// Attachments, written in the same transaction.
    pub files: &'a [FileRow<'a>],
}

/// Which page of a channel's history is asked for.
#[derive(Clone, Copy)]
pub enum Page {
    Newest,
    /// Older than this `seq`.
    Before(i64),
    /// Newer than this `seq`.
    After(i64),
    /// The message with this `seq` in the middle.
    Around(i64),
}

/// What is needed to decide about a message that has not been deleted.
pub struct MessageRef {
    pub seq: i64,
    pub channel: String,
    pub author: String,
    pub edit_ts: Option<i64>,
    pub reply_to: Option<String>,
    pub meta: Option<String>,
}

const MESSAGE_COLUMNS: &str =
    "seq, id, channel_id, author, content, ts, at, sig, meta, edit_ts, edit_sig, mention_all";

fn row_to_message(r: &rusqlite::Row<'_>) -> rusqlite::Result<Message> {
    let edit_ts: Option<i64> = r.get(9)?;
    let edit_sig: Option<String> = r.get(10)?;
    Ok(Message {
        seq: r.get(0)?,
        id: r.get(1)?,
        channel: r.get(2)?,
        author: r.get(3)?,
        content: r.get(4)?,
        ts: r.get(5)?,
        at: r.get(6)?,
        sig: r.get(7)?,
        meta: r.get(8)?,
        edit: edit_ts.zip(edit_sig).map(|(ts, sig)| Edit { ts, sig }),
        reactions: Vec::new(),
        files: Vec::new(),
        // Until `attach_reader_view` has run: whether it pings everyone.
        ping: r.get(11)?,
    })
}

/// The attachments that still exist, per message, oldest first.
fn live_files(conn: &Connection, msg_ids: &[&str]) -> Result<HashMap<String, Vec<FileRef>>> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, hash, name FROM files
         WHERE msg_id = ?1 AND (expires IS NULL OR expires > ?2) ORDER BY rowid",
    )?;
    let now = now_ms();
    let mut out = HashMap::new();
    for msg in msg_ids {
        let rows = stmt.query_map(params![msg, now], |r| {
            Ok(FileRef {
                id: r.get(0)?,
                h: r.get(1)?,
                n: r.get(2)?,
            })
        })?;
        let files: Vec<FileRef> = rows.collect::<rusqlite::Result<_>>()?;
        if !files.is_empty() {
            out.insert((*msg).to_owned(), files);
        }
    }
    Ok(out)
}

/// Fills in what depends on who reads: the reaction summaries and whether
/// the message pings `me`, and the attachments.
fn attach_reader_view(conn: &Connection, messages: &mut [Message], me: &str) -> Result<()> {
    let ids: Vec<&str> = messages.iter().map(|m| m.id.as_str()).collect();
    let mut files = live_files(conn, &ids)?;
    let mut stmt = conn.prepare_cached(
        "SELECT emoji, COUNT(*), MAX(user = ?2) FROM reactions
         WHERE msg_id = ?1 GROUP BY emoji ORDER BY MIN(ts)",
    )?;
    let mut pinged = conn.prepare_cached(
        "SELECT EXISTS (SELECT 1 FROM mentions WHERE user = ?1 AND channel = ?2 AND seq = ?3)",
    )?;
    for m in messages {
        m.ping = (m.ping && m.author != me)
            || pinged.query_row(params![me, m.channel, m.seq], |r| r.get(0))?;
        let rows = stmt.query_map([m.id.as_str(), me], |r| {
            Ok(ReactionCount {
                e: r.get(0)?,
                n: r.get(1)?,
                me: r.get(2)?,
            })
        })?;
        m.reactions = rows.collect::<rusqlite::Result<_>>()?;
        m.files = files.remove(&m.id).unwrap_or_default();
    }
    Ok(())
}

/// One entry of the audit log: who stated what. `sig` is the actor's
/// signature over [`crate::auth::act_payload`]. `None`: the entry was
/// written by the server for something signed another way (a moderator
/// deleting a message, whose signature over the deletion is inside `act`),
/// or by a version that still took unsigned frames.
#[derive(Clone, Copy)]
pub struct Audit<'a> {
    pub id: &'a str,
    pub actor: &'a str,
    pub ts: i64,
    pub act: &'a str,
    pub sig: Option<&'a str>,
    /// The channel the action is about, if it is about one: a moderator
    /// reads the entry only if they may see that channel. Set by the
    /// server; what the actor signed does not always say it.
    pub scope: Option<&'a str>,
    /// Not counted against what the actor may write in a day. Not stored.
    pub free: bool,
}

impl<'a> Audit<'a> {
    pub fn about(self, channel: &'a str) -> Self {
        Audit {
            scope: Some(channel),
            ..self
        }
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// One attachment of a live message, as `files` stores it.
pub struct FileRow<'a> {
    pub id: &'a str,
    pub channel: &'a str,
    pub folder: &'a str,
    pub name: &'a str,
    pub hash: &'a str,
    pub thumb: Option<&'a str>,
    pub size: i64,
    pub uploader: &'a str,
    pub ts: i64,
    pub msg: &'a str,
    /// Seconds after which it goes by itself.
    pub ttl: Option<i64>,
}

pub enum InsertMessage {
    Inserted(Box<Message>),
    DuplicateId,
    /// An upload the message names was taken by another message meanwhile.
    UploadUsed,
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)
            .with_context(|| format!("opening database {}", path.display()))?;
        Self::init(conn, Some(path))
    }

    #[cfg(test)]
    pub fn in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?, None)
    }

    fn init(mut conn: Connection, path: Option<&Path>) -> Result<Self> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        // What was deleted is overwritten, not left in the file to be read.
        conn.pragma_update(None, "secure_delete", "ON")?;
        migrate(&mut conn, path, MIGRATIONS)?;
        // Every statement of a request, a login and a resync at once. The
        // default is 16, and one login alone runs more different ones.
        conn.set_prepared_statement_cache_capacity(128);
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Bytes of all complete files, for the storage quota, each counted
    /// as [`FILE_COUNTS_MIN`] at least.
    pub fn storage_used(&self) -> Result<i64> {
        Ok(self.conn().query_row(
            "SELECT COALESCE(SUM(MAX(size, ?1)), 0) FROM blobs",
            [FILE_COUNTS_MIN],
            |r| r.get(0),
        )?)
    }

    /// Bytes of the complete files that are `user`'s: uploaded and not yet
    /// attached, or attached by them, each file once and as
    /// [`FILE_COUNTS_MIN`] at least. For their share of the room for files.
    pub fn storage_of(&self, user: &str) -> Result<i64> {
        Ok(self.conn().query_row(
            "SELECT COALESCE(SUM(MAX(b.size, ?2)), 0) FROM blobs b
             WHERE b.hash IN (
                 SELECT hash FROM uploads WHERE user = ?1
                 UNION SELECT hash FROM files WHERE uploader = ?1
                 UNION SELECT thumb FROM files WHERE uploader = ?1 AND thumb IS NOT NULL)",
            params![user, FILE_COUNTS_MIN],
            |r| r.get(0),
        )?)
    }

    /// Adds `bytes` to the member's count for `day` (days since the epoch);
    /// false, and nothing changed, if that would pass `max`.
    ///
    /// A day is started afresh only when `day` is later than the one
    /// counted: a clock stepped back keeps the count of the later day it
    /// was on, and a member gets one fresh day per day, not one per step.
    pub fn count_upload(&self, user: &str, day: i64, bytes: i64, max: i64) -> Result<bool> {
        let n = self.conn().execute(
            "UPDATE users SET
               upload_bytes = (CASE WHEN upload_day >= ?2 THEN upload_bytes ELSE 0 END) + ?3,
               upload_day = MAX(upload_day, ?2)
             WHERE id = ?1
               AND (CASE WHEN upload_day >= ?2 THEN upload_bytes ELSE 0 END) + ?3 <= ?4",
            params![user, day, bytes, max],
        )?;
        Ok(n > 0)
    }

    /// The same for the text the member writes: adds `bytes` to their count
    /// for `day`; false, and nothing changed, if that would pass `max`.
    pub fn count_text(&self, user: &str, day: i64, bytes: i64, max: i64) -> Result<bool> {
        count_text(&self.conn(), user, day, bytes, max)
    }

    /// A file is complete on disk: it can be named by its uploader until
    /// they attach it.
    pub fn finish_upload(
        &self,
        hash: &str,
        size: i64,
        mime: &str,
        user: &str,
        ts: i64,
    ) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT OR IGNORE INTO blobs (hash, size, mime, ts) VALUES (?1, ?2, ?3, ?4)",
            params![hash, size, mime, ts],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO uploads (hash, user, ts) VALUES (?1, ?2, ?3)",
            params![hash, user, ts],
        )?;
        Ok(tx.commit()?)
    }

    /// Size and type of a file this member finished uploading and has not
    /// attached yet.
    pub fn uploaded(&self, user: &str, hash: &str) -> Result<Option<(i64, String)>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT b.size, b.mime FROM uploads u JOIN blobs b ON b.hash = u.hash
                 WHERE u.user = ?1 AND u.hash = ?2",
                [user, hash],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    /// Like [`Self::uploaded`], for a thumbnail: also one that a file of
    /// theirs is attached with.
    pub fn thumbnail(&self, user: &str, hash: &str) -> Result<Option<(i64, String)>> {
        if let Some(uploaded) = self.uploaded(user, hash)? {
            return Ok(Some(uploaded));
        }
        if !is_thumbnail_of(&self.conn(), user, hash)? {
            return Ok(None);
        }
        self.blob(hash)
    }

    pub fn live_files(&self, msg_ids: &[&str]) -> Result<HashMap<String, Vec<FileRef>>> {
        live_files(&self.conn(), msg_ids)
    }

    /// The files of a channel, newest first.
    pub fn files_of(&self, channel: &str, limit: usize) -> Result<Vec<FileEntry>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!(
            "{FILE_ENTRY} WHERE f.channel_id = ?1 ORDER BY f.rowid DESC LIMIT ?2"
        ))?;
        let rows = stmt.query_map(params![channel, limit as i64], file_entry)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The newest files of all channels, each saying which it is in, at
    /// most `limit`, and whether there are more. None of a conversation,
    /// and none left over from a channel that is gone.
    pub fn files_of_all(&self, limit: usize) -> Result<(Vec<FileEntry>, bool)> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!(
            "{FILE_ENTRY} CROSS JOIN channels c ON c.id = f.channel_id AND c.kind != 'dm'
             ORDER BY f.rowid DESC LIMIT ?1"
        ))?;
        let rows = stmt.query_map([limit.saturating_add(1) as i64], file_entry)?;
        let mut entries: Vec<FileEntry> = rows.collect::<rusqlite::Result<_>>()?;
        let more = entries.len() > limit;
        entries.truncate(limit);
        for e in &mut entries {
            e.listed_in = Some(e.channel.clone());
        }
        Ok((entries, more))
    }

    pub fn file(&self, id: &str) -> Result<Option<FileEntry>> {
        Ok(self
            .conn()
            .query_row(&format!("{FILE_ENTRY} WHERE f.id = ?1"), [id], file_entry)
            .optional()?)
    }

    pub fn blob(&self, hash: &str) -> Result<Option<(i64, String)>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT size, mime FROM blobs WHERE hash = ?1",
                [hash],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    /// The attachments that name `hash` in a channel that exists, newest
    /// first: their channel, the `seq` of their message, and their name
    /// where `hash` is the file itself (`None` where it is the file's
    /// thumbnail), and when the last of them there goes by itself, if they
    /// all do. None whose time is over. Of each channel only the newest,
    /// once as the file and once as a thumbnail: thousands may name it.
    #[allow(clippy::type_complexity)]
    pub fn attachments_of_blob(
        &self,
        hash: &str,
    ) -> Result<Vec<(String, i64, Option<String>, Option<i64>)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(
            "WITH newest AS (
                 SELECT MAX(rowid) AS row, 1 AS named,
                        MAX(COALESCE(expires, ?3)) AS kept
                 FROM files WHERE hash = ?1 AND (expires IS NULL OR expires > ?2)
                 GROUP BY channel_id
                 UNION ALL
                 SELECT MAX(rowid), 0, MAX(COALESCE(expires, ?3))
                 FROM files WHERE thumb = ?1 AND (expires IS NULL OR expires > ?2)
                 GROUP BY channel_id)
             SELECT f.channel_id,
                    COALESCE((SELECT m.seq FROM messages m WHERE m.id = f.msg_id), 0),
                    CASE WHEN n.named THEN f.name END, NULLIF(n.kept, ?3)
             FROM newest n JOIN files f ON f.rowid = n.row
                  JOIN channels c ON c.id = f.channel_id
             ORDER BY f.ts DESC, f.id",
        )?;
        Ok(stmt
            .query_map(params![hash, now_ms(), i64::MAX], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<Result<_, _>>()?)
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn()
            .prepare_cached("SELECT value FROM meta WHERE key = ?1")?
            .query_row([key], |r| r.get(0))
            .optional()?)
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        set_meta(&self.conn(), key, value)
    }

    pub fn delete_meta(&self, key: &str) -> Result<()> {
        self.conn()
            .execute("DELETE FROM meta WHERE key = ?1", [key])?;
        Ok(())
    }

    /// A current member. People who left are not members;
    /// [`Db::member_info`] says what became of them.
    pub fn user(&self, id: &str) -> Result<Option<Member>> {
        Ok(self
            .conn()
            .prepare_cached(&format!(
                "SELECT {MEMBER_COLUMNS} FROM users WHERE id = ?1 AND status = 'member'"
            ))?
            .query_row([id], row_to_member)
            .optional()?)
    }

    /// Whether a moderator has muted `id` in voice.
    pub fn voice_muted(&self, id: &str) -> Result<bool> {
        Ok(self
            .conn()
            .query_row("SELECT voice_muted FROM users WHERE id = ?1", [id], |r| {
                r.get::<_, bool>(0)
            })
            .optional()?
            .unwrap_or(false))
    }

    /// Names for ids, including people who are gone: their messages stay.
    pub fn user_names(&self, ids: &[String]) -> Result<Vec<MemberName>> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached("SELECT name, status, bot FROM users WHERE id = ?1")?;
        let mut out = Vec::new();
        for id in ids {
            let row = stmt
                .query_row([id], |r| Ok((r.get(0)?, r.get::<_, String>(1)?, r.get(2)?)))
                .optional()?;
            if let Some((name, status, bot)) = row {
                out.push(MemberName {
                    id: id.clone(),
                    name,
                    gone: status != "member",
                    bot,
                });
            }
        }
        Ok(out)
    }

    pub fn users(&self) -> Result<Vec<Member>> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT {MEMBER_COLUMNS} FROM users WHERE status = 'member' ORDER BY joined_at"
        ))?;
        let rows = stmt.query_map([], row_to_member)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The ids of the members who have one of `roles`, are in one of
    /// `groups` or are one of `people`: whom an access list names. One read
    /// of their ids and roles, whatever else is kept about them. Without
    /// `guests`, none who has the role `member`.
    pub fn members_among(
        &self,
        roles: &[&str],
        groups: &[&str],
        people: &[&str],
        guests: bool,
    ) -> Result<HashSet<String>> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(
            "SELECT id FROM users WHERE status = 'member' AND (?4 OR role != 'member') AND (
                 role IN (SELECT value FROM json_each(?1))
                 OR id IN (SELECT user FROM group_members
                           WHERE grp IN (SELECT value FROM json_each(?2)))
                 OR id IN (SELECT value FROM json_each(?3)))",
        )?;
        let list = |of: &[&str]| serde_json::to_string(of);
        let rows = stmt.query_map(
            params![list(roles)?, list(groups)?, list(people)?, guests],
            |r| r.get(0),
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Those with the role `member` who joined when the message `seq` was
    /// there already: in guest mode it does not exist for them.
    pub fn guests_after(&self, seq: i64) -> Result<HashSet<String>> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(
            "SELECT id FROM users WHERE status = 'member' AND role = 'member' AND join_seq >= ?1",
        )?;
        let rows = stmt.query_map([seq], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn has_owner(&self) -> Result<bool> {
        Ok(self.conn().query_row(
            "SELECT EXISTS (SELECT 1 FROM users WHERE role = 'owner')",
            [],
            |r| r.get(0),
        )?)
    }

    /// Admits someone as a member: a new row, or a former member coming
    /// back (who keeps the id their old messages are signed with).
    /// `invite` records which invite let them in.
    /// Makes `id` a member, for the first time or again. Someone who comes
    /// back is a plain member; a timeout that still runs comes back with
    /// them, or leaving would be the way out of one.
    pub fn admit_user(&self, id: &str, name: &str, invite: Option<&str>) -> Result<()> {
        admit_user(&self.conn(), id, name, invite)
    }

    /// Lets `id` in through the invite `code`: one use of it, and the
    /// member, in one transaction, so that a use is never spent on nobody.
    /// False, and nothing changed, if the invite does not let anyone in
    /// (see [`redeem_invite`]).
    pub fn admit_invited(&self, id: &str, name: &str, code: &str) -> Result<bool> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        if !redeem_invite(&tx, code)? {
            return Ok(false);
        }
        admit_user(&tx, id, name, Some(code))?;
        tx.commit()?;
        Ok(true)
    }

    /// False, and nothing written, if it is the name they have already.
    pub fn set_user_name(&self, id: &str, name: &str) -> Result<bool> {
        Ok(self.conn().execute(
            "UPDATE users SET name = ?2 WHERE id = ?1 AND name IS NOT ?2",
            [id, name],
        )? > 0)
    }

    pub fn joined_at(&self, id: &str) -> Result<Option<i64>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT joined_at FROM users WHERE id = ?1 AND status = 'member'",
                [id],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Gives `user` the picture `image` (hash, media type, file), or
    /// takes it away. Pictures nobody uses anymore are deleted. False, and
    /// nothing written, if it is the one they have already.
    pub fn set_avatar(&self, user: &str, image: Option<(&str, &str, &[u8])>) -> Result<bool> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let hash = image.map(|(hash, _, _)| hash);
        let current: Option<String> = tx
            .query_row("SELECT avatar FROM users WHERE id = ?1", [user], |r| {
                r.get(0)
            })
            .optional()?
            .flatten();
        if current.as_deref() == hash {
            return Ok(false);
        }
        if let Some((hash, mime, data)) = image {
            tx.execute(
                "INSERT OR IGNORE INTO avatars (hash, mime, data) VALUES (?1, ?2, ?3)",
                rusqlite::params![hash, mime, data],
            )?;
        }
        // Not for a bot, also where it became one after it asked.
        tx.execute(
            "UPDATE users SET avatar = ?2 WHERE id = ?1 AND (bot = 0 OR ?2 IS NULL)",
            rusqlite::params![user, hash],
        )?;
        drop_unused_files(&tx)?;
        tx.commit()?;
        Ok(true)
    }

    /// Keeps `user`'s statement that they can open sealed messages in the
    /// place of an older one. False, and nothing written, if it is not
    /// newer than the one there is.
    pub fn set_dm_key(&self, user: &str, key: &DmKey) -> Result<bool> {
        let changed = self.conn().execute(
            "UPDATE users SET dm_enc = ?2, dm_ts = ?3, dm_sig = ?4
              WHERE id = ?1 AND (dm_ts IS NULL OR dm_ts < ?3)",
            params![user, key.enc, key.ts, key.sig],
        )?;
        Ok(changed > 0)
    }

    /// Gives `user` the picture behind their card (hash, media type, file),
    /// or takes it away. False, and nothing written, if it is the one they
    /// have already.
    pub fn set_card(&self, user: &str, image: Option<(&str, &str, &[u8])>) -> Result<bool> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let hash = image.map(|(hash, _, _)| hash);
        let current: Option<String> = tx
            .query_row("SELECT card FROM users WHERE id = ?1", [user], |r| r.get(0))
            .optional()?
            .flatten();
        if current.as_deref() == hash {
            return Ok(false);
        }
        if let Some((hash, mime, data)) = image {
            tx.execute(
                "INSERT OR IGNORE INTO avatars (hash, mime, data) VALUES (?1, ?2, ?3)",
                params![hash, mime, data],
            )?;
        }
        tx.execute(
            "UPDATE users SET card = ?2 WHERE id = ?1",
            params![user, hash],
        )?;
        drop_unused_files(&tx)?;
        tx.commit()?;
        Ok(true)
    }

    /// What `user` has of cases, whole, as `ready` tells them; `day` is
    /// today. One read of their rows, at most [`crate::cases::MAX_ITEMS`].
    pub fn case_state(&self, user: &str, day: i64) -> Result<CaseState> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(
            "SELECT id, tier, seed, heat FROM items WHERE user = ?1 ORDER BY rowid LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![user, crate::cases::MAX_ITEMS as i64], item_columns)?;
        let mut items = Vec::new();
        for row in rows {
            // A row that is no item (written by something else) is shown
            // to nobody, rather than passed on as it is or failing the
            // whole list.
            items.extend(row?);
        }
        let counts = case_counts(&conn, user, day)?;
        Ok(CaseState { counts, items })
    }

    /// What `user` has of cases apart from the items: what a `cases` frame
    /// says. It costs the same whatever they hold.
    pub fn case_counts(&self, user: &str, day: i64) -> Result<CaseCounts> {
        case_counts(&self.conn(), user, day)
    }

    /// How many unopened cases `user` holds.
    pub fn case_count(&self, user: &str) -> Result<u32> {
        let n: Option<i64> = self
            .conn()
            .query_row("SELECT cases FROM users WHERE id = ?1", [user], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(u32::try_from(n.unwrap_or(0).max(0)).unwrap_or(u32::MAX))
    }

    /// Counts `add` milliseconds in voice for the member `user` on `day`
    /// (see [`crate::cases::Tally`]). Returns the cases that gave.
    pub fn count_case_time(&self, user: &str, day: i64, add: i64) -> Result<u32> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let row = tx
            .query_row(
                "SELECT cases, case_ms, case_day, case_today FROM users
                 WHERE id = ?1 AND status = 'member'",
                [user],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)?,
                    ))
                },
            )
            .optional()?;
        let Some((cases, ms, case_day, today)) = row else {
            return Ok(0);
        };
        let small = |n: i64| u32::try_from(n.max(0)).unwrap_or(u32::MAX);
        let mut tally = crate::cases::Tally {
            cases: small(cases),
            ms,
            day: case_day,
            today: small(today),
        };
        let gained = tally.count(add, day);
        tx.execute(
            "UPDATE users SET cases = ?2, case_ms = ?3, case_day = ?4, case_today = ?5
             WHERE id = ?1",
            params![user, tally.cases, tally.ms, tally.day, tally.today],
        )?;
        tx.commit()?;
        Ok(gained)
    }

    /// Takes one case of `user` and gives them the item `id` that `roll`
    /// says was in it, or changes nothing.
    pub fn open_case(&self, user: &str, id: &str, roll: crate::cases::Roll) -> Result<Opened> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let cases: i64 = tx
            .query_row(
                "SELECT cases FROM users WHERE id = ?1 AND status = 'member'",
                [user],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0);
        if cases <= 0 {
            return Ok(Opened::NoCase);
        }
        let held: i64 =
            tx.query_row("SELECT COUNT(*) FROM items WHERE user = ?1", [user], |r| {
                r.get(0)
            })?;
        if held >= crate::cases::MAX_ITEMS as i64 {
            return Ok(Opened::Full);
        }
        tx.execute("UPDATE users SET cases = cases - 1 WHERE id = ?1", [user])?;
        tx.execute(
            "INSERT INTO items (id, user, tier, seed, heat, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![id, user, roll.tier, roll.seed, roll.heat, now_ms()],
        )?;
        tx.commit()?;
        Ok(Opened::Item(Item {
            id: id.to_owned(),
            tier: roll.tier,
            seed: roll.seed,
            heat: roll.heat,
        }))
    }

    /// Fuses the items `ids` of `user`, which the caller has checked are
    /// as many as it takes and none twice, into the item `new` that `roll`
    /// throws for the tier above theirs; or changes nothing.
    ///
    /// All of it is one transaction, and the items it takes are gone with
    /// it: asked again, by the same device or by another at the same time,
    /// it finds none of them.
    pub fn fuse_items(
        &self,
        user: &str,
        ids: &[String],
        new: &str,
        roll: impl FnOnce(u32) -> crate::cases::Roll,
    ) -> Result<Fused> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let mut tier = None;
        let mut mixed = false;
        for id in ids {
            // What is not theirs is said before anything else is, so that
            // no other answer tells of an item that is someone else's.
            let Some(item) = item_of(&tx, user, id)? else {
                return Ok(Fused::Missing);
            };
            mixed |= *tier.get_or_insert(item.tier) != item.tier;
        }
        let Some(tier) = tier else {
            return Ok(Fused::Missing);
        };
        if mixed {
            return Ok(Fused::Mixed);
        }
        if tier >= crate::cases::MAX_TIER {
            return Ok(Fused::Top);
        }
        if worn_of(&tx, user)?.is_some_and(|worn| ids.contains(&worn)) {
            return Ok(Fused::Worn);
        }
        for id in ids {
            let gone = tx
                .prepare_cached("DELETE FROM items WHERE id = ?1 AND user = ?2")?
                .execute([id.as_str(), user])?;
            // An id named twice: the transaction is not committed.
            if gone != 1 {
                return Ok(Fused::Missing);
            }
        }
        let roll = roll(tier + 1);
        tx.execute(
            "INSERT INTO items (id, user, tier, seed, heat, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![new, user, roll.tier, roll.seed, roll.heat, now_ms()],
        )?;
        tx.commit()?;
        Ok(Fused::Item(Item {
            id: new.to_owned(),
            tier: roll.tier,
            seed: roll.seed,
            heat: roll.heat,
        }))
    }

    /// `user` wears their item `id`, or none. `None`: they have no such
    /// item. Otherwise whether that changed anything.
    pub fn wear(&self, user: &str, id: Option<&str>) -> Result<Option<bool>> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        // A row that is no item is not there, to wear as to look at.
        if let Some(id) = id
            && item_of(&tx, user, id)?.is_none()
        {
            return Ok(None);
        }
        // What is worn is an item they have: an id left over from an item
        // that is gone counts as none.
        let worn = worn_of(&tx, user)?;
        if worn.as_deref() == id {
            return Ok(Some(false));
        }
        tx.execute(
            "UPDATE users SET worn = ?2 WHERE id = ?1",
            params![user, id],
        )?;
        tx.commit()?;
        Ok(Some(true))
    }

    /// Throws the item `id` of `user` away. `None`: they have no such
    /// row. Otherwise what it was to them.
    pub fn drop_item(&self, user: &str, id: &str) -> Result<Option<Dropped>> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let shown = item_of(&tx, user, id)?.is_some();
        let gone = tx.execute("DELETE FROM items WHERE id = ?1 AND user = ?2", [id, user])?;
        if gone == 0 {
            return Ok(None);
        }
        let worn = tx.execute(
            "UPDATE users SET worn = NULL WHERE id = ?1 AND worn = ?2",
            [user, id],
        )?;
        tx.commit()?;
        Ok(Some(Dropped {
            shown,
            worn: shown && worn > 0,
        }))
    }

    /// The server's soundboard, in the order the sounds were added.
    pub fn sounds(&self) -> Result<Vec<Sound>> {
        let conn = self.conn();
        let mut stmt =
            conn.prepare_cached("SELECT id, name, color, role, file FROM sounds ORDER BY pos")?;
        let rows = stmt.query_map([], |r| {
            let role: String = r.get(3)?;
            Ok(Sound {
                id: r.get(0)?,
                name: r.get(1)?,
                color: r.get(2)?,
                role: Role::parse(&role).unwrap_or(Role::Admin),
                file: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Media type and file of the picture with this hash.
    pub fn avatar(&self, hash: &str) -> Result<Option<(String, Vec<u8>)>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT mime, data FROM avatars WHERE hash = ?1",
                [hash],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    /// Makes `id` the owner with the claim token, which is used up.
    /// Returns false if someone else used it a moment earlier.
    ///
    /// Taking the server from an owner is written to the audit log,
    /// unsigned: a login says no more than who they are.
    pub fn claim_ownership(&self, id: &str, token: &str) -> Result<bool> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let used = tx.execute(
            "DELETE FROM meta WHERE key = 'claim_token' AND value = ?1",
            [token],
        )?;
        if used == 0 {
            return Ok(false);
        }
        let replaces: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM users WHERE role = 'owner' AND id != ?1)",
            [id],
            |r| r.get(0),
        )?;
        set_owner(&tx, id)?;
        if !replaces {
            tx.commit()?;
            return Ok(true);
        }
        let act = serde_json::json!({"k": "role", "user": id, "role": "owner"}).to_string();
        insert_audit(
            &tx,
            &Audit {
                id: &crate::auth::random_hex::<16>(),
                actor: id,
                ts: now_ms(),
                act: &act,
                sig: None,
                scope: None,
                free: true,
            },
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// What moderators may know about how someone got here.
    pub fn member_info(&self, id: &str) -> Result<Option<MemberInfo>> {
        Ok(self
            .conn()
            .query_row(
                // A ban that ran out is one no longer: the person is where
                // lifting it would have left them.
                "SELECT u.id, u.name,
                        CASE WHEN u.status = 'banned' AND NOT EXISTS
                                 (SELECT 1 FROM bans b WHERE b.user = u.id
                                  AND (b.until IS NULL OR b.until > ?2))
                             THEN 'kicked' ELSE u.status END,
                        u.joined_at, u.invite, i.created_by
                 FROM users u LEFT JOIN invites i ON i.code = u.invite WHERE u.id = ?1",
                params![id, now_ms()],
                |r| {
                    Ok(MemberInfo {
                        user: r.get(0)?,
                        name: r.get(1)?,
                        status: r.get(2)?,
                        joined_at: r.get(3)?,
                        invite: r.get(4)?,
                        invited_by: r.get(5)?,
                    })
                },
            )
            .optional()?)
    }

    /// The ban on `id` that is in force. One that has run out is removed.
    pub fn active_ban(&self, id: &str) -> Result<Option<Ban>> {
        let conn = self.conn();
        conn.execute(
            "DELETE FROM bans WHERE user = ?1 AND until IS NOT NULL AND until <= ?2",
            params![id, now_ms()],
        )?;
        Ok(conn
            .query_row(
                "SELECT b.user, u.name, b.banned_by, b.at, b.until, b.reason
                 FROM bans b LEFT JOIN users u ON u.id = b.user WHERE b.user = ?1",
                [id],
                row_to_ban,
            )
            .optional()?)
    }

    /// How many bans are in force.
    pub fn bans_in_force(&self) -> Result<usize> {
        let n: i64 = self.conn().query_row(
            "SELECT COUNT(*) FROM bans WHERE until IS NULL OR until > ?1",
            [now_ms()],
            |r| r.get(0),
        )?;
        Ok(usize::try_from(n).unwrap_or(0))
    }

    /// The bans in force, newest first; at most [`crate::proto::MAX_LIST`].
    pub fn bans(&self) -> Result<Vec<Ban>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT b.user, u.name, b.banned_by, b.at, b.until, b.reason
             FROM bans b LEFT JOIN users u ON u.id = b.user
             WHERE b.until IS NULL OR b.until > ?1 ORDER BY b.at DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![now_ms(), crate::proto::MAX_LIST as i64], row_to_ban)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Up to `limit` entries older than `before`, newest first, and where to
    /// go on from if older ones may exist.
    ///
    /// Only entries `shown` lets through are returned: not every reader may
    /// know of everything that was done. To find them at most
    /// [`AUDIT_SCAN`] entries are read, so that a reader who is shown
    /// little cannot make the server walk the whole log. Where to go on
    /// from is then the last entry read, shown or not: else a run of
    /// entries the reader is not shown would hide everything before it.
    pub fn audit_log(
        &self,
        before: Option<i64>,
        limit: u32,
        shown: impl Fn(&AuditEntry) -> bool,
    ) -> Result<(Vec<AuditEntry>, Option<i64>)> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT seq, id, actor, ts, at, act, sig, scope FROM audit_log
             WHERE seq < ?1 ORDER BY seq DESC LIMIT ?2",
        )?;
        let mut rows = stmt.query(params![before.unwrap_or(i64::MAX), AUDIT_SCAN])?;
        let mut entries = Vec::new();
        let mut read = 0;
        let mut last = None;
        while let Some(r) = rows.next()? {
            read += 1;
            let entry = AuditEntry {
                seq: r.get(0)?,
                id: r.get(1)?,
                actor: r.get(2)?,
                ts: r.get(3)?,
                at: r.get(4)?,
                act: r.get(5)?,
                sig: r.get(6)?,
                scope: r.get(7)?,
            };
            if !shown(&entry) {
                last = Some(entry.seq);
                continue;
            }
            if entries.len() == limit as usize {
                return Ok((entries, last));
            }
            last = Some(entry.seq);
            entries.push(entry);
        }
        // Stopped by the limit on reading, not by the end of the log: there
        // may be more.
        let next = if read == AUDIT_SCAN { last } else { None };
        Ok((entries, next))
    }

    /// Appends `entry` to the audit log and runs `apply` in the same
    /// transaction, so the log never names something that did not happen.
    /// `None`: an entry with this id exists already, nothing was done.
    pub fn audited<T>(
        &self,
        entry: &Audit<'_>,
        apply: impl FnOnce(&Transaction<'_>) -> Result<T>,
    ) -> Result<Option<T>> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        if !insert_audit(&tx, entry)? {
            return Ok(None);
        }
        let out = apply(&tx)?;
        tx.commit()?;
        Ok(Some(out))
    }

    /// Who made the audit log entry `id`, and what it states.
    pub fn audit_entry(&self, id: &str) -> Result<Option<(String, String)>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT actor, act FROM audit_log WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    /// The channels as `user` sees them: with how far they have read and
    /// how many unread messages ping them. `floor`: what is not after this
    /// `seq` does not exist for them (0 for all but guests).
    pub fn channels(&self, user: &str, floor: i64) -> Result<Vec<Channel>> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT {CHANNEL_COLUMNS} FROM channels c
             LEFT JOIN read_state rs ON rs.user = ?1 AND rs.channel = c.id
             WHERE c.kind != 'dm' ORDER BY c.position, c.created_at"
        ))?;
        let rows = stmt.query_map(params![user, floor], row_to_channel)?;
        let mut channels: Vec<Channel> = rows.collect::<rusqlite::Result<_>>()?;
        for c in channels.iter_mut().filter(|c| c.last_seq <= floor) {
            c.last_seq = 0;
        }
        Ok(channels)
    }

    /// Whether a channel other than `id`, not a conversation, stands at
    /// `position`: moving `id` there would put it ahead of that one.
    pub fn position_shared(&self, id: &str, position: i64) -> Result<bool> {
        Ok(self.conn().query_row(
            "SELECT EXISTS (SELECT 1 FROM channels
                            WHERE position = ?2 AND id != ?1 AND kind != 'dm')",
            params![id, position],
            |r| r.get(0),
        )?)
    }

    /// The place of the last channel in the list.
    pub fn last_position(&self) -> Result<i64> {
        Ok(self.conn().query_row(
            "SELECT COALESCE(MAX(position), 0) FROM channels WHERE kind != 'dm'",
            [],
            |r| r.get(0),
        )?)
    }

    /// A channel as such, without anyone's read state or pings. Nearly
    /// every request asks for one, so it counts nothing.
    pub fn channel(&self, id: &str) -> Result<Option<Channel>> {
        Ok(self
            .conn()
            .prepare_cached(CHANNEL_ONE)?
            .query_row([id], row_to_channel)
            .optional()?)
    }

    /// The two members of a direct-message channel; empty for any other.
    pub fn dm_members(&self, channel: &str) -> Result<Vec<String>> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached("SELECT user FROM dm_members WHERE channel = ?1")?;
        let rows = stmt.query_map([channel], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Makes sure the conversation of `a` and `b` exists.
    /// Opens the conversation `channel` of `a` with `b`. If `a` is then
    /// part of more than `max_empty` conversations nothing was ever written
    /// in, the oldest of those go: nobody but the one who opened it was
    /// told of one, and it is opened again as it was.
    pub fn open_dm(&self, channel: &str, a: &str, b: &str, max_empty: usize) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let empty: Vec<String> = {
            let mut stmt = tx.prepare(
                "SELECT c.id FROM dm_members d JOIN channels c ON c.id = d.channel
                 WHERE d.user = ?1 AND c.kind = 'dm' AND c.id != ?2
                   AND NOT EXISTS (SELECT 1 FROM messages m WHERE m.channel_id = c.id)
                 ORDER BY c.created_at, c.id",
            )?;
            let rows = stmt.query_map([a, channel], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let over = (empty.len() + 1).saturating_sub(max_empty);
        for old in empty.iter().take(over) {
            tx.execute("DELETE FROM dm_members WHERE channel = ?1", [old])?;
            tx.execute("DELETE FROM read_state WHERE channel = ?1", [old])?;
            tx.execute("DELETE FROM notify_prefs WHERE scope = ?1", [old])?;
            tx.execute("DELETE FROM channels WHERE id = ?1", [old])?;
        }
        tx.execute(
            "INSERT OR IGNORE INTO channels (id, name, kind, position, created_at)
             VALUES (?1, '', 'dm', 0, ?2)",
            params![channel, now_ms()],
        )?;
        for user in [a, b] {
            tx.execute(
                "INSERT OR IGNORE INTO dm_members (channel, user) VALUES (?1, ?2)",
                [channel, user],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// One conversation as `user` sees it, if they are part of it.
    pub fn dm(&self, channel: &str, user: &str) -> Result<Option<Dm>> {
        Ok(self.dms_where(user, Some(channel))?.pop())
    }

    /// Whether anything was ever written in `channel`, deleted or not.
    pub fn written_in(&self, channel: &str) -> Result<bool> {
        Ok(self
            .conn()
            .prepare_cached("SELECT 1 FROM messages WHERE channel_id = ?1 LIMIT 1")?
            .exists([channel])?)
    }

    /// The conversations of `user` that have messages.
    pub fn dms(&self, user: &str) -> Result<Vec<Dm>> {
        let mut dms = self.dms_where(user, None)?;
        dms.retain(|dm| dm.last_seq > 0);
        Ok(dms)
    }

    fn dms_where(&self, user: &str, channel: Option<&str>) -> Result<Vec<Dm>> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(
            "SELECT mine.channel, theirs.user,
                    COALESCE((SELECT MAX(seq) FROM messages m
                              WHERE m.channel_id = mine.channel AND m.del_ts IS NULL), 0),
                    rs.seq, mine.archived
             FROM dm_members mine
             JOIN dm_members theirs ON theirs.channel = mine.channel AND theirs.user != mine.user
             LEFT JOIN read_state rs ON rs.user = mine.user AND rs.channel = mine.channel
             WHERE mine.user = ?1 AND (?2 IS NULL OR mine.channel = ?2)",
        )?;
        let rows = stmt.query_map(params![user, channel], |r| {
            Ok(Dm {
                channel: r.get(0)?,
                peer: r.get(1)?,
                last_seq: r.get(2)?,
                read_seq: r.get(3)?,
                archived: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Puts a conversation away for `user` (`upto`: the newest message they
    /// have of it), or takes it out again (`None`). The mark is never past
    /// the newest message there is in the conversation, deleted ones
    /// included: those a client may have seen, and the newest message of
    /// the whole server is nothing a member is told. Returns whether
    /// anything changed: not if it already stood so, and not if `user` is
    /// not part of the conversation.
    pub fn set_dm_archived(&self, channel: &str, user: &str, upto: Option<i64>) -> Result<bool> {
        let conn = self.conn();
        let changed = match upto {
            Some(seq) => conn.execute(
                "UPDATE dm_members SET archived = MIN(?3, newest.seq)
                 FROM (SELECT COALESCE(MAX(seq), 0) AS seq FROM messages
                       WHERE channel_id = ?1) AS newest
                 WHERE channel = ?1 AND user = ?2 AND archived IS NOT MIN(?3, newest.seq)",
                params![channel, user, seq.max(0)],
            )?,
            None => conn.execute(
                "UPDATE dm_members SET archived = NULL
                 WHERE channel = ?1 AND user = ?2 AND archived IS NOT NULL",
                [channel, user],
            )?,
        };
        Ok(changed > 0)
    }

    /// Returns whether anything changed.
    pub fn set_block(&self, user: &str, blocked: &str, on: bool) -> Result<bool> {
        let conn = self.conn();
        let changed = if on {
            conn.execute(
                "INSERT OR IGNORE INTO blocks (user, blocked) VALUES (?1, ?2)",
                [user, blocked],
            )?
        } else {
            conn.execute(
                "DELETE FROM blocks WHERE user = ?1 AND blocked = ?2",
                [user, blocked],
            )?
        };
        Ok(changed > 0)
    }

    /// Everyone `user` has blocked.
    pub fn blocked_by(&self, user: &str) -> Result<Vec<String>> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached("SELECT blocked FROM blocks WHERE user = ?1")?;
        let rows = stmt.query_map([user], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Whether `user` has blocked `other`.
    pub fn blocks(&self, user: &str, other: &str) -> Result<bool> {
        let conn = self.conn();
        let mut stmt =
            conn.prepare_cached("SELECT 1 FROM blocks WHERE user = ?1 AND blocked = ?2")?;
        Ok(stmt.exists([user, other])?)
    }

    /// Whether anyone may start a conversation with `user`.
    pub fn dm_open(&self, user: &str) -> Result<bool> {
        let policy: Option<String> = self
            .conn()
            .prepare_cached("SELECT dm_policy FROM users WHERE id = ?1")?
            .query_row([user], |r| r.get(0))
            .optional()?;
        Ok(policy.as_deref() != Some("nobody"))
    }

    /// Returns whether anything changed: no policy at all is everyone.
    pub fn set_dm_open(&self, user: &str, open: bool) -> Result<bool> {
        if self.dm_open(user)? == open {
            return Ok(false);
        }
        Ok(self.conn().execute(
            "UPDATE users SET dm_policy = ?2 WHERE id = ?1",
            [user, if open { "everyone" } else { "nobody" }],
        )? > 0)
    }

    /// The subjects that may do `perm` in `channel`: the channel's own
    /// list, else the server's default list (channel `""`). Empty: neither
    /// is set, the built-in default applies.
    pub fn acl_subjects(&self, channel: &str, perm: &str) -> Result<Vec<String>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare_cached("SELECT subject FROM channel_acl WHERE channel = ?1 AND perm = ?2")?;
        for scope in [channel, ""] {
            let rows = stmt.query_map([scope, perm], |r| r.get(0))?;
            let list: Vec<String> = rows.collect::<rusqlite::Result<_>>()?;
            if !list.is_empty() {
                return Ok(list);
            }
        }
        Ok(Vec::new())
    }

    /// The list `channel` has itself for `perm`, whatever the default is.
    pub fn acl_own(&self, channel: &str, perm: &str) -> Result<Vec<String>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare_cached("SELECT subject FROM channel_acl WHERE channel = ?1 AND perm = ?2")?;
        let rows = stmt.query_map([channel, perm], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every access list, in one read: `channel`'s own and the defaults, or
    /// with `None` those of all channels.
    pub fn lists(&self, channel: Option<&str>) -> Result<Lists> {
        let conn = self.conn();
        let guests: Option<String> = conn
            .prepare_cached("SELECT value FROM meta WHERE key = ?1")?
            .query_row([crate::app::GUESTS_SETTING], |r| r.get(0))
            .optional()?;
        let mut stmt = conn.prepare_cached(match channel {
            Some(_) => "SELECT channel, perm, subject FROM channel_acl WHERE channel IN (?1, '')",
            None => "SELECT channel, perm, subject FROM channel_acl WHERE ?1 IS NULL",
        })?;
        let mut rows = stmt.query([channel])?;
        let mut lists = Lists {
            guests: guests.as_deref() == Some("on"),
            ..Lists::default()
        };
        while let Some(r) = rows.next()? {
            let of = lists.by_channel.entry(r.get(0)?).or_default();
            of.entry(r.get(1)?).or_default().push(r.get(2)?);
        }
        Ok(lists)
    }

    /// The lists that are set for a channel (`""`: the defaults), by
    /// permission.
    pub fn acl(&self, channel: &str) -> Result<std::collections::BTreeMap<String, Vec<String>>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT perm, subject FROM channel_acl WHERE channel = ?1 ORDER BY perm, subject",
        )?;
        let rows = stmt.query_map([channel], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)))?;
        let mut lists = std::collections::BTreeMap::<String, Vec<String>>::new();
        for row in rows {
            let (perm, subject) = row?;
            lists.entry(perm).or_default().push(subject);
        }
        Ok(lists)
    }

    /// Whether an access list names the group. Deleting it then would
    /// shorten that list, and an emptied list opens the channel to everyone.
    pub fn group_in_use(&self, id: &str) -> Result<bool> {
        Ok(self.conn().query_row(
            "SELECT EXISTS (SELECT 1 FROM channel_acl WHERE subject = ?1)",
            [format!("g:{id}")],
            |r| r.get(0),
        )?)
    }

    pub fn channel_exists(&self, id: &str) -> Result<bool> {
        Ok(self
            .conn()
            .prepare_cached("SELECT 1 FROM channels WHERE id = ?1")?
            .query_row([id], |_| Ok(()))
            .optional()?
            .is_some())
    }

    /// How many channels there are, conversations aside.
    pub fn channel_count(&self) -> Result<usize> {
        let n: i64 = self.conn().query_row(
            "SELECT COUNT(*) FROM channels WHERE kind != 'dm'",
            [],
            |r| r.get(0),
        )?;
        Ok(usize::try_from(n).unwrap_or(0))
    }

    pub fn groups(&self) -> Result<Vec<Group>> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached("SELECT id, name, color FROM groups ORDER BY name")?;
        let rows = stmt.query_map([], |r| {
            Ok(Group {
                id: r.get(0)?,
                name: r.get(1)?,
                color: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Up to where `user` has read `channel`, if that was ever said.
    pub fn read_seq(&self, user: &str, channel: &str) -> Result<Option<i64>> {
        Ok(self
            .conn()
            .prepare_cached("SELECT seq FROM read_state WHERE user = ?1 AND channel = ?2")?
            .query_row([user, channel], |r| r.get(0))
            .optional()?)
    }

    /// Remembers how far `user` has read `channel`. It only moves forward,
    /// and not past what exists in that channel: the newest message of the
    /// whole server is nothing a member is told. Returns where it stands,
    /// and whether it moved (or was set for the first time).
    pub fn set_read(&self, user: &str, channel: &str, seq: i64) -> Result<(i64, bool)> {
        let conn = self.conn();
        // Nothing is written where the mark would not move.
        let changed = conn
            .prepare_cached(
                "INSERT INTO read_state (user, channel, seq)
             VALUES (?1, ?2, MIN(?3, (SELECT COALESCE(MAX(seq), 0) FROM messages
                                      WHERE channel_id = ?2)))
             ON CONFLICT (user, channel) DO UPDATE SET seq = excluded.seq
                 WHERE excluded.seq > seq",
            )?
            .execute(params![user, channel, seq.max(0)])?;
        let now = conn
            .prepare_cached("SELECT seq FROM read_state WHERE user = ?1 AND channel = ?2")?
            .query_row([user, channel], |r| r.get(0))?;
        Ok((now, changed > 0))
    }

    /// `level: None` goes back to the default for that scope. Returns
    /// whether anything changed.
    pub fn set_notify_pref(&self, user: &str, scope: &str, level: Option<&str>) -> Result<bool> {
        let conn = self.conn();
        let changed = match level {
            Some(level) => conn.execute(
                "INSERT INTO notify_prefs (user, scope, level) VALUES (?1, ?2, ?3)
                 ON CONFLICT (user, scope) DO UPDATE SET level = excluded.level
                     WHERE level IS NOT excluded.level",
                [user, scope, level],
            )?,
            None => conn.execute(
                "DELETE FROM notify_prefs WHERE user = ?1 AND scope = ?2",
                [user, scope],
            )?,
        };
        Ok(changed > 0)
    }

    pub fn notify_prefs(&self, user: &str) -> Result<std::collections::BTreeMap<String, String>> {
        let conn = self.conn();
        let mut stmt =
            conn.prepare_cached("SELECT scope, level FROM notify_prefs WHERE user = ?1")?;
        let rows = stmt.query_map([user], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn insert_channel(&self, id: &str, name: &str, kind: ChannelKind) -> Result<Channel> {
        insert_channel(&self.conn(), id, name, kind)
    }

    /// Makes a new server of an empty database, all of it or nothing: its
    /// key, whether it is in guest mode, and its first channels.
    pub fn found_server(&self, key: &str, guests: bool) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let id = crate::auth::random_hex::<12>;
        set_meta(&tx, "server_key", key)?;
        let mode = if guests { "on" } else { "off" };
        set_meta(&tx, crate::app::GUESTS_SETTING, mode)?;
        insert_channel(&tx, &id(), "general", ChannelKind::Text)?;
        insert_channel(&tx, &id(), "Lounge", ChannelKind::Voice)?;
        if guests {
            insert_lobby(&tx, &id(), "Lobby")?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn insert_message(&self, new: &NewMessage<'_>) -> Result<InsertMessage> {
        let at = now_ms();
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let res = tx
            .prepare_cached(
                "INSERT INTO messages
                 (id, channel_id, author, content, ts, at, sig, meta, reply_to, mention_all)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?
            .execute(params![
                new.id,
                new.channel,
                new.author,
                new.content,
                new.ts,
                at,
                new.sig,
                new.meta,
                new.reply_to,
                new.mention_all
            ]);
        match res {
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                return Ok(InsertMessage::DuplicateId);
            }
            Err(e) => return Err(e.into()),
        }
        let seq = tx.last_insert_rowid();
        for user in new.mentions {
            // Whoever blocked the author is not pinged by them.
            tx.prepare_cached(
                "INSERT OR IGNORE INTO mentions (user, channel, seq) SELECT ?1, ?2, ?3
                 WHERE NOT EXISTS (SELECT 1 FROM blocks WHERE user = ?1 AND blocked = ?4)",
            )?
            .execute(params![user, new.channel, seq, new.author])?;
        }
        if !add_files(&tx, new.files, new.author, at)? {
            return Ok(InsertMessage::UploadUsed);
        }
        tx.commit()?;
        Ok(InsertMessage::Inserted(Box::new(Message {
            seq,
            id: new.id.to_owned(),
            channel: new.channel.to_owned(),
            author: new.author.to_owned(),
            content: new.content.to_owned(),
            meta: new.meta.map(str::to_owned),
            ts: new.ts,
            at,
            sig: new.sig.to_owned(),
            edit: None,
            reactions: Vec::new(),
            files: new
                .files
                .iter()
                .map(|f| FileRef {
                    id: f.id.to_owned(),
                    h: f.hash.to_owned(),
                    n: f.name.to_owned(),
                })
                .collect(),
            ping: false,
        })))
    }

    /// Up to `limit` messages of a channel in ascending order, with their
    /// reactions as `me` sees them, plus whether older and whether newer
    /// messages exist beyond the page. Nothing up to `floor` exists for
    /// whoever asks (0 for all but guests).
    pub fn history(
        &self,
        channel: &str,
        page: Page,
        limit: u32,
        me: &str,
        floor: i64,
    ) -> Result<(Vec<Message>, bool, bool)> {
        let conn = self.conn();
        // `newest`: whether the rows come back newest first.
        let fetch = |cmp: &str, newest: bool, seq: i64, limit: u32| -> Result<Vec<Message>> {
            let order = if newest { "DESC" } else { "ASC" };
            let mut stmt = conn.prepare_cached(&format!(
                "SELECT {MESSAGE_COLUMNS} FROM messages
                 WHERE channel_id = ?1 AND seq {cmp} ?2 AND seq > ?4 AND del_ts IS NULL
                 ORDER BY seq {order} LIMIT ?3"
            ))?;
            let rows = stmt.query_map(params![channel, seq, limit, floor], row_to_message)?;
            let mut out: Vec<Message> = rows.collect::<rusqlite::Result<_>>()?;
            if newest {
                out.reverse();
            }
            Ok(out)
        };
        let mut messages = match page {
            Page::Newest => fetch("<", true, i64::MAX, limit)?,
            Page::Before(seq) => fetch("<", true, seq, limit)?,
            // From the later of the two: of two lower bounds the index
            // takes the first, and every message up to the second would be
            // walked past, for one small frame of a guest.
            Page::After(seq) => fetch(">", false, seq.max(floor), limit)?,
            Page::Around(seq) => {
                let mut out = fetch("<=", true, seq, limit / 2 + 1)?;
                out.extend(fetch(">", false, seq, limit / 2)?);
                out
            }
        };
        let exists = |cmp: &str, seq: i64| -> Result<bool> {
            Ok(conn.query_row(
                &format!(
                    "SELECT EXISTS (SELECT 1 FROM messages
                     WHERE channel_id = ?1 AND seq {cmp} ?2 AND seq > ?3 AND del_ts IS NULL)"
                ),
                params![channel, seq, floor],
                |r| r.get(0),
            )?)
        };
        let (more_before, more_after) = match (messages.first(), messages.last()) {
            (Some(first), Some(last)) => (exists("<", first.seq)?, exists(">", last.seq)?),
            _ => (false, false),
        };
        attach_reader_view(&conn, &mut messages, me)?;
        Ok((messages, more_before, more_after))
    }

    /// The messages with these ids in `channel`, and which of the ids name
    /// nothing there (deleted, never existed, or not after `floor`).
    pub fn messages_by_ids(
        &self,
        channel: &str,
        ids: &[String],
        me: &str,
        floor: i64,
    ) -> Result<(Vec<Message>, Vec<String>)> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT {MESSAGE_COLUMNS} FROM messages
             WHERE id = ?1 AND channel_id = ?2 AND seq > ?3 AND del_ts IS NULL"
        ))?;
        let mut found = Vec::new();
        let mut gone = Vec::new();
        for id in ids {
            match stmt
                .query_row(params![id, channel, floor], row_to_message)
                .optional()?
            {
                Some(m) => found.push(m),
                None => gone.push(id.clone()),
            }
        }
        attach_reader_view(&conn, &mut found, me)?;
        Ok((found, gone))
    }

    /// A message that has not been deleted.
    pub fn message_ref(&self, id: &str) -> Result<Option<MessageRef>> {
        Ok(self
            .conn()
            .prepare_cached(
                "SELECT seq, channel_id, author, edit_ts, reply_to, meta FROM messages
                 WHERE id = ?1 AND del_ts IS NULL",
            )?
            .query_row([id], |r| {
                Ok(MessageRef {
                    seq: r.get(0)?,
                    channel: r.get(1)?,
                    author: r.get(2)?,
                    edit_ts: r.get(3)?,
                    reply_to: r.get(4)?,
                    meta: r.get(5)?,
                })
            })
            .optional()?)
    }

    /// Replaces text and metadata with an edit. The earlier text is not kept:
    /// people edit to take back what they wrote.
    /// `keep`: the hashes of the files the edited message still lists; the
    /// rest are dropped. Returns the hashes of the blobs to unlink.
    pub fn edit_message(
        &self,
        id: &str,
        content: &str,
        meta: Option<&str>,
        ts: i64,
        sig: &str,
        keep: &[&str],
    ) -> Result<Vec<String>> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE messages SET content = ?2, meta = ?3, edit_ts = ?4, edit_sig = ?5
             WHERE id = ?1 AND del_ts IS NULL",
            params![id, content, meta, ts, sig],
        )?;
        let gone = drop_files_of_message(&tx, id, keep)?;
        tx.commit()?;
        Ok(gone)
    }

    /// Forgets uploads that were never attached to a message. Returns the
    /// hashes of the blobs to unlink.
    pub fn drop_stale_uploads(&self, before: i64) -> Result<Vec<String>> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let stale: Vec<String> = tx
            .prepare("DELETE FROM uploads WHERE ts < ?1 RETURNING hash")?
            .query_map([before], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let gone = unused_blobs(&tx, &stale)?;
        tx.commit()?;
        Ok(gone)
    }

    /// Ends the time of the files of a message; for tests, which do not
    /// wait for it.
    #[doc(hidden)]
    pub fn end_files_of(&self, msg: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE files SET expires = ?2 WHERE msg_id = ?1",
            params![msg, now_ms()],
        )?;
        Ok(())
    }

    /// Removes the files whose time is over at `now`, the first `most` of
    /// them. Returns the messages they were in, each with its channel, and
    /// the hashes of the blobs to unlink.
    #[allow(clippy::type_complexity)]
    pub fn drop_expired_files(
        &self,
        now: i64,
        most: usize,
    ) -> Result<(Vec<(String, String)>, Vec<String>)> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let (mut of, mut hashes) = (Vec::new(), Vec::new());
        {
            let mut stmt = tx.prepare_cached(
                "DELETE FROM files WHERE id IN
                   (SELECT id FROM files WHERE expires <= ?1 ORDER BY expires LIMIT ?2)
                 RETURNING channel_id, msg_id, hash, thumb",
            )?;
            let mut rows = stmt.query(params![now, most as i64])?;
            while let Some(r) = rows.next()? {
                of.push((r.get(0)?, r.get(1)?));
                hashes.push(r.get(2)?);
                hashes.extend(r.get::<_, Option<String>>(3)?);
            }
        }
        // Mostly there is none, and then no blob lost its last use.
        if of.is_empty() {
            return Ok((of, Vec::new()));
        }
        of.sort();
        of.dedup();
        let gone = unused_blobs(&tx, &hashes)?;
        tx.commit()?;
        Ok((of, gone))
    }

    /// Adds or removes a reaction. `Ok(None)`: the message already has as
    /// many different emoji as it may. Otherwise whether anything changed.
    #[allow(clippy::too_many_arguments)]
    pub fn set_reaction(
        &self,
        msg_id: &str,
        user: &str,
        emoji: &str,
        on: bool,
        ts: i64,
        sig: &str,
        max_distinct: usize,
    ) -> Result<Option<bool>> {
        let conn = self.conn();
        if !on {
            let n = conn.execute(
                "DELETE FROM reactions WHERE msg_id = ?1 AND user = ?2 AND emoji = ?3",
                [msg_id, user, emoji],
            )?;
            return Ok(Some(n > 0));
        }
        let (distinct, present): (u32, bool) = conn.query_row(
            "SELECT COUNT(DISTINCT emoji), COALESCE(MAX(emoji = ?2), 0)
             FROM reactions WHERE msg_id = ?1",
            [msg_id, emoji],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if !present && distinct as usize >= max_distinct {
            return Ok(None);
        }
        let n = conn.execute(
            "INSERT OR IGNORE INTO reactions (msg_id, user, emoji, ts, sig)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![msg_id, user, emoji, ts, sig],
        )?;
        Ok(Some(n > 0))
    }

    /// Who reacted to a message, oldest first, at most `limit`.
    pub fn reactions(&self, msg_id: &str, limit: usize) -> Result<Vec<Reaction>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT user, emoji, ts, sig FROM reactions WHERE msg_id = ?1 ORDER BY ts LIMIT ?2",
        )?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = stmt.query_map(params![msg_id, limit], |r| {
            Ok(Reaction {
                user: r.get(0)?,
                emoji: r.get(1)?,
                ts: r.get(2)?,
                sig: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Returns the hashes of the blobs to unlink once this is committed.
    pub fn delete_message(&self, id: &str, by: &str, ts: i64, sig: &str) -> Result<Vec<String>> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let gone = delete_message(&tx, id, by, ts, sig)?;
        tx.commit()?;
        Ok(gone)
    }

    /// The next batch of a purge that did not fit into one
    /// ([`purge_messages`]), in a transaction of its own.
    pub fn purge_more(&self, user: &str, by: &str, cutoff: i64, upto: i64) -> Result<Purge> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let purge = purge_messages(&tx, user, by, cutoff, upto)?;
        tx.commit()?;
        Ok(purge)
    }

    /// Who made the invite with this code, used up or not; `None` if there
    /// is none.
    pub fn invite_maker(&self, code: &str) -> Result<Option<String>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT created_by FROM invites WHERE code = ?1",
                [code],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// The invites: those that still work first, then newest first; at most
    /// [`crate::proto::MAX_LIST`]. `by`: only those this member made. One
    /// that was revoked (see [`revoke_invite`]) is not listed.
    pub fn invites(&self, by: Option<&str>) -> Result<Vec<InviteInfo>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT code, created_by, created_at, max_uses, uses, expires_at
             FROM invites
             WHERE (?3 IS NULL OR created_by = ?3)
               AND expires_at IS NOT 0
             ORDER BY ((max_uses IS NULL OR uses < max_uses)
                       AND (expires_at IS NULL OR expires_at > ?2)) DESC,
                      created_at DESC
             LIMIT ?1",
        )?;
        let most = crate::proto::MAX_LIST as i64;
        let rows = stmt.query_map(params![most, now_ms(), by], |r| {
            Ok(InviteInfo {
                code: r.get(0)?,
                created_by: r.get(1)?,
                created_at: r.get(2)?,
                max_uses: r.get(3)?,
                uses: r.get(4)?,
                expires_at: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// How many invites `user` made that someone could still join with.
    pub fn live_invites_by(&self, user: &str) -> Result<usize> {
        let n: i64 = self.conn().query_row(
            "SELECT COUNT(*) FROM invites
             WHERE created_by = ?1
               AND (max_uses IS NULL OR uses < max_uses)
               AND (expires_at IS NULL OR expires_at > ?2)",
            params![user, now_ms()],
            |r| r.get(0),
        )?;
        Ok(usize::try_from(n).unwrap_or(0))
    }
}

/// Adds `bytes` to the text `user` wrote on `day` (see
/// [`Db::count_upload`] for how days are counted); false, and nothing
/// changed, if that would pass `max`. Takes the connection, so that it can
/// be counted inside the transaction of what it is counted for.
pub fn count_text(conn: &Connection, user: &str, day: i64, bytes: i64, max: i64) -> Result<bool> {
    let n = conn
        .prepare_cached(
            "UPDATE users SET
           text_bytes = (CASE WHEN text_day >= ?2 THEN text_bytes ELSE 0 END) + ?3,
           text_day = MAX(text_day, ?2)
         WHERE id = ?1
           AND (CASE WHEN text_day >= ?2 THEN text_bytes ELSE 0 END) + ?3 <= ?4",
        )?
        .execute(params![user, day, bytes, max])?;
    Ok(n > 0)
}

/// Makes `id` a member, for the first time or again; see [`Db::admit_user`].
fn admit_user(conn: &Connection, id: &str, name: &str, invite: Option<&str>) -> Result<()> {
    conn.execute(
        "INSERT INTO users (id, name, role, joined_at, invite, join_seq)
         VALUES (?1, ?2, 'member', ?3, ?4, (SELECT COALESCE(MAX(seq), 0) FROM messages))
         ON CONFLICT (id) DO UPDATE SET
             name = excluded.name, role = 'member', status = 'member',
             muted_until = CASE WHEN muted_until > ?3 THEN muted_until END,
             joined_at = excluded.joined_at, invite = excluded.invite,
             join_seq = excluded.join_seq",
        params![id, name, now_ms(), invite],
    )?;
    Ok(())
}

/// Consumes one use of an invite. Returns whether it was valid: not used
/// up, not expired, and made by someone who may make invites now. An
/// invite stands for its maker, so it lets in only while they could make
/// it again: a member and not timed out, and a moderator or above unless
/// the server lets members invite; a guest, in guest mode, may not even
/// then. Taking that right away shuts the
/// doors they opened; giving it back opens them again.
fn redeem_invite(conn: &Connection, code: &str) -> Result<bool> {
    let n = conn.execute(
        "UPDATE invites SET uses = uses + 1
         WHERE code = ?1
           AND (max_uses IS NULL OR uses < max_uses)
           AND (expires_at IS NULL OR expires_at > ?2)
           AND EXISTS (
               SELECT 1 FROM users u
               WHERE u.id = invites.created_by
                 AND u.status = 'member'
                 AND (u.muted_until IS NULL OR u.muted_until <= ?2)
                 AND (u.role IN ('mod', 'admin', 'owner')
                      OR ((SELECT value FROM meta WHERE key = 'invites_by') = 'member'
                          AND (u.role != 'member'
                               OR (SELECT value FROM meta WHERE key = ?3) IS NOT 'on'))))",
        params![code, now_ms(), crate::app::GUESTS_SETTING],
    )?;
    Ok(n > 0)
}

// What an audited action may change. These take the connection so they can
// run inside [`Db::audited`]'s transaction.

/// Deletes uploaded files that no member, no sound and not the server uses.
fn drop_unused_files(conn: &Connection) -> Result<()> {
    conn.execute(
        "DELETE FROM avatars WHERE hash NOT IN (SELECT avatar FROM users WHERE avatar IS NOT NULL)
         AND hash NOT IN (SELECT card FROM users WHERE card IS NOT NULL)
         AND hash NOT IN (SELECT value FROM meta WHERE key = 'icon')
         AND hash NOT IN (SELECT file FROM sounds)",
        [],
    )?;
    Ok(())
}

/// Whether `user` has a file attached that has this thumbnail.
fn is_thumbnail_of(conn: &Connection, user: &str, hash: &str) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM files WHERE thumb = ?2 AND uploader = ?1)",
        [user, hash],
        |r| r.get(0),
    )?)
}

/// Stores the attachments of a message and drops the uploads they came from.
/// `false`: an upload was used by another message first; nothing is stored
/// for good until the caller commits, so it must not. `at` is when the
/// message came, from which the time of a file that goes again is counted.
pub fn add_files(tx: &Connection, rows: &[FileRow], user: &str, at: i64) -> Result<bool> {
    for f in rows {
        // The row that proves the member holds the upload backs one
        // attachment; losing a race for it undoes the whole message.
        for hash in std::iter::once(f.hash).chain(f.thumb) {
            let n = tx.execute(
                "DELETE FROM uploads WHERE user = ?1 AND hash = ?2",
                [user, hash],
            )?;
            // Two pictures can have the same thumbnail (two blank pages):
            // one they attached before is theirs to show again.
            if n != 1 && !(f.thumb == Some(hash) && is_thumbnail_of(tx, user, hash)?) {
                return Ok(false);
            }
        }
        tx.execute(
            "INSERT INTO files
                 (id, channel_id, folder, name, hash, thumb, size, uploader, ts, msg_id, expires)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                f.id,
                f.channel,
                f.folder,
                f.name,
                f.hash,
                f.thumb,
                f.size,
                f.uploader,
                f.ts,
                f.msg,
                f.ttl.map(|s| at.saturating_add(s.saturating_mul(1000)))
            ],
        )?;
    }
    Ok(true)
}

/// Removes the attachments of `msg` whose hash is not in `keep`. Returns
/// the hashes of the blobs no one names any more, to unlink after the commit.
pub fn drop_files_of_message(tx: &Connection, msg: &str, keep: &[&str]) -> Result<Vec<String>> {
    let mut stmt = tx.prepare("SELECT id, hash FROM files WHERE msg_id = ?1")?;
    let rows: Vec<(String, String)> = stmt
        .query_map([msg], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut gone = Vec::new();
    for (id, hash) in rows {
        if !keep.contains(&hash.as_str()) {
            gone.extend(delete_file(tx, &id)?);
        }
    }
    Ok(gone)
}

/// Deletes the attachments `which` picks; returns the hashes to unlink
/// after the commit.
fn drop_files(tx: &Connection, which: &str, params: impl rusqlite::Params) -> Result<Vec<String>> {
    let mut hashes = Vec::new();
    let mut stmt = tx.prepare_cached(&format!(
        "DELETE FROM files WHERE {which} RETURNING hash, thumb"
    ))?;
    let mut rows = stmt.query(params)?;
    while let Some(r) = rows.next()? {
        hashes.push(r.get(0)?);
        hashes.extend(r.get::<_, Option<String>>(1)?);
    }
    unused_blobs(tx, &hashes)
}

const FILE_ENTRY: &str = "SELECT f.id, f.channel_id, f.folder, f.name, f.hash, f.thumb, f.size,
        b.mime, f.uploader, f.ts, f.msg_id
    FROM files f JOIN blobs b ON b.hash = f.hash";

fn file_entry(r: &rusqlite::Row<'_>) -> rusqlite::Result<FileEntry> {
    Ok(FileEntry {
        id: r.get(0)?,
        channel: r.get(1)?,
        listed_in: None,
        folder: r.get(2)?,
        name: r.get(3)?,
        hash: r.get(4)?,
        thumb: r.get(5)?,
        size: r.get(6)?,
        mime: r.get(7)?,
        uploader: r.get(8)?,
        ts: r.get(9)?,
        msg: r.get(10)?,
    })
}

pub fn move_file(tx: &Connection, id: &str, folder: &str, name: &str) -> Result<()> {
    tx.execute(
        "UPDATE files SET folder = ?2, name = ?3 WHERE id = ?1",
        params![id, folder, name],
    )?;
    Ok(())
}

/// Removes one attachment; returns the hashes to unlink after the commit.
pub fn delete_file(tx: &Connection, id: &str) -> Result<Vec<String>> {
    drop_files(tx, "id = ?1", [id])
}

/// Removes every attachment of a channel; like [`drop_files_of_message`].
pub fn drop_files_of_channel(tx: &Connection, channel: &str) -> Result<Vec<String>> {
    drop_files(tx, "channel_id = ?1", [channel])
}

/// Deletes those `blobs` rows of `hashes`, which something just stopped
/// naming, that nothing names any more. Returns their hashes, for the
/// caller to unlink after the commit.
fn unused_blobs(tx: &Connection, hashes: &[String]) -> Result<Vec<String>> {
    let mut stmt = tx.prepare_cached(
        "DELETE FROM blobs
         WHERE hash = ?1
           AND NOT EXISTS (SELECT 1 FROM files WHERE hash = ?1)
           AND NOT EXISTS (SELECT 1 FROM files WHERE thumb = ?1)
           AND NOT EXISTS (SELECT 1 FROM uploads WHERE hash = ?1)",
    )?;
    let mut gone = Vec::new();
    for hash in hashes {
        if stmt.execute([hash])? > 0 {
            gone.push(hash.clone());
        }
    }
    Ok(gone)
}

pub fn set_meta(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        [key, value],
    )?;
    Ok(())
}

pub fn set_user_role(conn: &Connection, id: &str, role: Role) -> Result<()> {
    conn.execute(
        "UPDATE users SET role = ?2 WHERE id = ?1",
        [id, role.as_str()],
    )?;
    Ok(())
}

/// Marks `id` as a program, or as a person again. A bot has no picture of
/// its own: the one they had goes, so that none passes for a person's.
pub fn set_bot(conn: &Connection, id: &str, on: bool) -> Result<()> {
    conn.execute("UPDATE users SET bot = ?2 WHERE id = ?1", params![id, on])?;
    if on {
        conn.execute("UPDATE users SET avatar = NULL WHERE id = ?1", [id])?;
        drop_unused_files(conn)?;
    }
    Ok(())
}

/// Makes everyone who is here as a `member` a regular.
pub fn promote_members(conn: &Connection) -> Result<()> {
    conn.execute(
        "UPDATE users SET role = 'regular' WHERE role = 'member' AND status = 'member'",
        [],
    )?;
    Ok(())
}

/// A voice channel (which is written in like any other) that everyone
/// sees, guests included.
pub fn insert_lobby(conn: &Connection, id: &str, name: &str) -> Result<()> {
    insert_channel(conn, id, name, ChannelKind::Voice)?;
    let everyone = [format!("r:{}", Role::Member.as_str())];
    set_acl(conn, id, crate::app::Perm::View.as_str(), Some(&everyone))
}

/// Marks a member as gone (`left`, later `kicked` or `banned`). The row
/// stays, old messages need its name; any role is given up. `act`: the
/// action it is by, which those in the same encrypted channels are shown.
pub fn set_user_gone(conn: &Connection, id: &str, status: &str, act: &str) -> Result<()> {
    mls::drop_person(conn, id, act)?;
    conn.execute(
        "UPDATE users SET status = ?2, role = 'member' WHERE id = ?1",
        [id, status],
    )?;
    conn.execute("DELETE FROM group_members WHERE user = ?1", [id])?;
    // They are taken off every access list, or coming back would put them
    // into the private channels again. A list that names nobody else is
    // left to the admins: with no entry it would be no list, and the
    // channel open to everyone. Not that of an encrypted channel, which
    // then is nobody's.
    let subject = format!("u:{id}");
    conn.execute(
        "INSERT OR IGNORE INTO channel_acl (channel, perm, subject)
         SELECT a.channel, a.perm, 'r:admin' FROM channel_acl a
         WHERE a.subject = ?1 AND NOT EXISTS
             (SELECT 1 FROM channel_acl b
              WHERE b.channel = a.channel AND b.perm = a.perm AND b.subject != ?1)
           AND NOT (a.perm = 'view' AND a.channel IN (SELECT channel FROM mls_groups))",
        [&subject],
    )?;
    conn.execute("DELETE FROM channel_acl WHERE subject = ?1", [&subject])?;
    // The invites they made let nobody in anymore: someone who was removed
    // must not have left the door open for their next key, and leaving a
    // moment before being removed must not be the way to keep it open.
    // They are kept, because they say how others got here.
    conn.execute(
        "UPDATE invites SET expires_at = ?2
         WHERE created_by = ?1 AND (expires_at IS NULL OR expires_at > ?2)",
        params![id, now_ms()],
    )?;
    // Their pictures are theirs, and nobody is shown them anymore. What
    // they hold of cases and items stays with the key, should it come back.
    conn.execute(
        "UPDATE users SET avatar = NULL, card = NULL WHERE id = ?1",
        [id],
    )?;
    drop_unused_files(conn)?;
    Ok(())
}

/// Sets who may do `perm` in `channel`; `None` or an empty list removes the
/// list, so the default applies again.
pub fn set_acl(
    conn: &Connection,
    channel: &str,
    perm: &str,
    subjects: Option<&[String]>,
) -> Result<()> {
    conn.execute(
        "DELETE FROM channel_acl WHERE channel = ?1 AND perm = ?2",
        [channel, perm],
    )?;
    for subject in subjects.unwrap_or_default() {
        conn.execute(
            "INSERT OR IGNORE INTO channel_acl (channel, perm, subject) VALUES (?1, ?2, ?3)",
            [channel, perm, subject],
        )?;
    }
    Ok(())
}

/// Adds `sound` with its file (media type, content), unless the board
/// already holds `max`. Returns whether it was added.
pub fn add_sound(
    conn: &Connection,
    sound: &Sound,
    mime: &str,
    data: &[u8],
    max: usize,
) -> Result<bool> {
    let count: u32 = conn.query_row("SELECT count(*) FROM sounds", [], |r| r.get(0))?;
    if count as usize >= max {
        return Ok(false);
    }
    conn.execute(
        "INSERT OR IGNORE INTO avatars (hash, mime, data) VALUES (?1, ?2, ?3)",
        params![sound.file, mime, data],
    )?;
    conn.execute(
        "INSERT INTO sounds (id, name, color, role, file, pos)
         VALUES (?1, ?2, ?3, ?4, ?5, (SELECT coalesce(max(pos), 0) + 1 FROM sounds))",
        params![
            sound.id,
            sound.name,
            sound.color,
            sound.role.as_str(),
            sound.file
        ],
    )?;
    Ok(true)
}

/// Fails with [`Gone`] if there is no such sound.
pub fn update_sound(
    conn: &Connection,
    id: &str,
    name: &str,
    color: Option<&str>,
    role: Role,
) -> Result<()> {
    let found = conn.execute(
        "UPDATE sounds SET name = ?2, color = ?3, role = ?4 WHERE id = ?1",
        params![id, name, color, role.as_str()],
    )?;
    if found == 0 {
        return Err(Gone("Sound").into());
    }
    Ok(())
}

/// Fails with [`Gone`] if there is no such sound.
pub fn delete_sound(conn: &Connection, id: &str) -> Result<()> {
    if conn.execute("DELETE FROM sounds WHERE id = ?1", [id])? == 0 {
        return Err(Gone("Sound").into());
    }
    drop_unused_files(conn)
}

/// Gives the server the picture `image` (hash, media type, file), or takes
/// it away. Pictures nobody uses anymore are deleted.
pub fn set_icon(conn: &Connection, image: Option<(&str, &str, &[u8])>) -> Result<()> {
    match image {
        Some((hash, mime, data)) => {
            conn.execute(
                "INSERT OR IGNORE INTO avatars (hash, mime, data) VALUES (?1, ?2, ?3)",
                params![hash, mime, data],
            )?;
            set_meta(conn, "icon", hash)?;
        }
        None => {
            conn.execute("DELETE FROM meta WHERE key = 'icon'", [])?;
        }
    }
    drop_unused_files(conn)
}

pub fn insert_group(conn: &Connection, id: &str, name: &str, color: Option<&str>) -> Result<()> {
    conn.execute(
        "INSERT INTO groups (id, name, color) VALUES (?1, ?2, ?3)",
        params![id, name, color],
    )?;
    Ok(())
}

pub fn update_group(
    conn: &Connection,
    id: &str,
    name: Option<&str>,
    color: Option<&str>,
) -> Result<()> {
    conn.execute(
        "UPDATE groups SET name = COALESCE(?2, name), color = COALESCE(?3, color) WHERE id = ?1",
        params![id, name, color],
    )?;
    Ok(())
}

/// Deletes a group and its memberships. Only for a group no access list
/// names, see [`Db::group_in_use`].
pub fn delete_group(conn: &Connection, id: &str) -> Result<()> {
    // A group that is gone earns nobody anything.
    conn.execute(
        "DELETE FROM meta WHERE key = ?1 AND value = ?2",
        [crate::cases::GROUP_SETTING, id],
    )?;
    conn.execute("DELETE FROM groups WHERE id = ?1", [id])?;
    conn.execute("DELETE FROM group_members WHERE grp = ?1", [id])?;
    Ok(())
}

pub fn set_group_member(conn: &Connection, group: &str, user: &str, on: bool) -> Result<()> {
    if on {
        conn.execute(
            "INSERT OR IGNORE INTO group_members (grp, user) VALUES (?1, ?2)",
            [group, user],
        )?;
    } else {
        conn.execute(
            "DELETE FROM group_members WHERE grp = ?1 AND user = ?2",
            [group, user],
        )?;
    }
    Ok(())
}

/// Changes what is given; moving a channel puts it before the one that is
/// at `position` now.
pub fn update_channel(
    conn: &Connection,
    id: &str,
    name: Option<&str>,
    topic: Option<&str>,
    position: Option<i64>,
) -> Result<()> {
    conn.execute(
        "UPDATE channels SET name = COALESCE(?2, name), topic = COALESCE(?3, topic) WHERE id = ?1",
        params![id, name, topic],
    )?;
    if let Some(position) = position {
        conn.execute(
            "UPDATE channels SET position = position + 1 WHERE position >= ?1 AND kind != 'dm'",
            [position],
        )?;
        conn.execute(
            "UPDATE channels SET position = ?2 WHERE id = ?1",
            params![id, position],
        )?;
        // Counted anew from 0: places would otherwise only ever grow, past
        // what a request may name.
        conn.execute(
            "UPDATE channels SET position = n.place FROM
                 (SELECT id, ROW_NUMBER() OVER (ORDER BY position, created_at) - 1 AS place
                  FROM channels WHERE kind != 'dm') AS n
             WHERE channels.id = n.id AND channels.position != n.place",
            [],
        )?;
    }
    Ok(())
}

/// Writes an entry of the audit log; `false` if there is one with this id.
pub fn insert_audit(conn: &Connection, entry: &Audit<'_>) -> Result<bool> {
    let n = conn.execute(
        "INSERT OR IGNORE INTO audit_log (id, actor, ts, at, act, sig, scope)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            entry.id,
            entry.actor,
            entry.ts,
            now_ms(),
            entry.act,
            entry.sig,
            entry.scope
        ],
    )?;
    Ok(n > 0)
}

/// A new owner; whoever was owner before becomes an admin. A timeout or a
/// mute in voice of the new owner ends: nobody is above them to lift it.
pub fn set_owner(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("UPDATE users SET role = 'admin' WHERE role = 'owner'", [])?;
    set_muted_until(conn, id, None)?;
    set_voice_muted(conn, id, false)?;
    set_user_role(conn, id, Role::Owner)
}

/// Until `until` (unix ms) the member may read but not take part.
/// `None` ends a timeout.
pub fn set_muted_until(conn: &Connection, id: &str, until: Option<i64>) -> Result<()> {
    conn.execute(
        "UPDATE users SET muted_until = ?2 WHERE id = ?1",
        params![id, until],
    )?;
    Ok(())
}

/// A moderator mutes `id` in voice (`on`), or lifts it. Returns whether
/// that changed anything.
pub fn set_voice_muted(conn: &Connection, id: &str, on: bool) -> Result<bool> {
    let changed = conn.execute(
        "UPDATE users SET voice_muted = ?2 WHERE id = ?1 AND voice_muted != ?2",
        params![id, on],
    )?;
    Ok(changed > 0)
}

pub fn insert_ban(
    conn: &Connection,
    user: &str,
    by: &str,
    until: Option<i64>,
    reason: Option<&str>,
    act: &str,
) -> Result<()> {
    conn.execute(
        "INSERT INTO bans (user, banned_by, at, until, reason) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (user) DO UPDATE SET banned_by = excluded.banned_by, at = excluded.at,
             until = excluded.until, reason = excluded.reason",
        params![user, by, now_ms(), until, reason],
    )?;
    set_user_gone(conn, user, "banned", act)
}

/// Forgets the bans that have run out, so the table holds those in force.
pub fn drop_expired_bans(conn: &Connection) -> Result<()> {
    conn.execute(
        "DELETE FROM bans WHERE until IS NOT NULL AND until <= ?1",
        [now_ms()],
    )?;
    Ok(())
}

/// Lifts a ban. Returns whether there was one. The person is not a member
/// again: they come back the way a stranger gets in.
pub fn delete_ban(conn: &Connection, user: &str) -> Result<bool> {
    let n = conn.execute("DELETE FROM bans WHERE user = ?1", [user])?;
    conn.execute(
        "UPDATE users SET status = 'kicked' WHERE id = ?1 AND status = 'banned'",
        [user],
    )?;
    Ok(n > 0)
}

/// Empties a message and leaves a tombstone, so that its id stays taken and
/// the signed original cannot be replayed into the channel.
pub fn delete_message(
    conn: &Connection,
    id: &str,
    by: &str,
    ts: i64,
    sig: &str,
) -> Result<Vec<String>> {
    conn.execute(
        "UPDATE messages SET content = '', meta = NULL, sig = '', edit_sig = NULL,
             del_by = ?2, del_ts = ?3, del_sig = ?4
         WHERE id = ?1 AND del_ts IS NULL",
        params![id, by, ts, sig],
    )?;
    conn.execute("DELETE FROM reactions WHERE msg_id = ?1", [id])?;
    conn.execute(
        "DELETE FROM mentions WHERE (channel, seq) IN
             (SELECT channel_id, seq FROM messages WHERE id = ?1)",
        [id],
    )?;
    drop_files_of_message(conn, id, &[])
}

/// The most of one member's messages a purge walks in one transaction
/// (fix-05, R03-4). A purge of more goes on in further turns
/// (`Purge::more`), so that no ban holds the server for long.
pub const PURGE_BATCH: usize = 1000;

/// What one batch of a purge did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Purge {
    /// Everything `user` wrote in channels after this `seq` (up to the
    /// batch's `upto`) is gone now. It is the `seq` of one of their
    /// own messages, or 0: never one of someone else's.
    pub since_seq: i64,
    /// Whether older messages of theirs are left inside the window: the
    /// next batch goes up to `since_seq`, which is not gone yet.
    pub more: bool,
    /// How many messages this batch blanked. A purge that blanks none
    /// tells nobody (fix-02): there is nothing to take away.
    pub purged: usize,
    /// The hashes of the blobs to unlink.
    pub gone: Vec<String>,
}

/// Deletes what `user` wrote in channels at or after `cutoff` (ms), up to
/// and with `seq` `upto`, on the authority of the moderator `by`: at most
/// [`PURGE_BATCH`] of their messages, newest first. Conversations are not
/// a moderator's to reach into. Walks only `user`'s own rows
/// (`messages_by_author`), never the whole table.
pub fn purge_messages(
    conn: &Connection,
    user: &str,
    by: &str,
    cutoff: i64,
    upto: i64,
) -> Result<Purge> {
    let mut stmt = conn.prepare_cached(
        "SELECT seq, at FROM messages WHERE author = ?1 AND seq <= ?2
         ORDER BY seq DESC LIMIT ?3",
    )?;
    let walk = i64::try_from(PURGE_BATCH)
        .unwrap_or(i64::MAX)
        .saturating_add(1);
    let rows: Vec<(i64, i64)> = stmt
        .query_map(params![user, upto, walk], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut since_seq = 0;
    let mut more = false;
    for (n, (seq, at)) in rows.iter().enumerate() {
        if *at < cutoff {
            since_seq = *seq;
            break;
        }
        if n >= PURGE_BATCH {
            since_seq = *seq;
            more = true;
            break;
        }
    }
    const THEIRS: &str = "SELECT {cols} FROM messages m
         WHERE m.author = ?1 AND m.seq > ?2 AND m.seq <= ?3
           AND NOT EXISTS (SELECT 1 FROM channels c WHERE c.id = m.channel_id AND c.kind = 'dm')";
    let theirs = |cols: &str| THEIRS.replace("{cols}", cols);
    conn.execute(
        &format!("DELETE FROM reactions WHERE msg_id IN ({})", theirs("m.id")),
        params![user, since_seq, upto],
    )?;
    conn.execute(
        &format!(
            "DELETE FROM mentions WHERE (channel, seq) IN ({})",
            theirs("m.channel_id, m.seq")
        ),
        params![user, since_seq, upto],
    )?;
    let gone = drop_files(
        conn,
        &format!("msg_id IN ({})", theirs("m.id")),
        params![user, since_seq, upto],
    )?;
    let purged = conn.execute(
        &format!(
            "UPDATE messages SET content = '', meta = NULL, sig = '', edit_sig = NULL,
                 del_by = ?4, del_ts = ?5
             WHERE del_ts IS NULL AND seq IN ({})",
            theirs("m.seq")
        ),
        params![user, since_seq, upto, by, now_ms()],
    )?;
    Ok(Purge {
        since_seq,
        more,
        purged,
        gone,
    })
}

/// Forgets the invites of `user` that ran out before anyone used them.
/// One that brought someone in stays: it says how they got here.
pub fn drop_dead_invites(conn: &Connection, user: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM invites
         WHERE created_by = ?1 AND uses = 0 AND expires_at IS NOT NULL AND expires_at <= ?2",
        params![user, now_ms()],
    )?;
    Ok(())
}

/// Ends an invite. One that brought someone in is kept, because it says how
/// they got here, as run out at time 0, which no other is. Fails with
/// [`Gone`] if there is none (any more): two who revoke the same invite at
/// once must not both log having done it.
pub fn revoke_invite(conn: &Connection, code: &str) -> Result<()> {
    let deleted = conn.execute("DELETE FROM invites WHERE code = ?1 AND uses = 0", [code])?;
    let ended = conn.execute(
        "UPDATE invites SET expires_at = 0 WHERE code = ?1 AND expires_at IS NOT 0",
        [code],
    )?;
    if deleted + ended == 0 {
        return Err(Gone("Invite").into());
    }
    Ok(())
}

pub fn insert_channel(
    conn: &Connection,
    id: &str,
    name: &str,
    kind: ChannelKind,
) -> Result<Channel> {
    let position: i64 = conn.query_row(
        "SELECT COALESCE(MAX(position), -1) + 1 FROM channels",
        [],
        |r| r.get(0),
    )?;
    conn.execute(
        "INSERT INTO channels (id, name, kind, position, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, name, kind.as_str(), position, now_ms()],
    )?;
    Ok(Channel {
        id: id.to_owned(),
        name: name.to_owned(),
        kind,
        position,
        last_seq: 0,
        read_seq: None,
        mentions: 0,
        topic: String::new(),
        can: Vec::new(),
        restricted: false,
        guests: false,
    })
}

/// Deletes a channel and its messages. Returns whether it existed, and the
/// hashes of the blobs to unlink.
pub fn delete_channel(conn: &Connection, id: &str) -> Result<(bool, Vec<String>)> {
    conn.execute(
        "DELETE FROM reactions WHERE msg_id IN (SELECT id FROM messages WHERE channel_id = ?1)",
        [id],
    )?;
    for table in ["mentions", "read_state", "channel_acl"] {
        conn.execute(&format!("DELETE FROM {table} WHERE channel = ?1"), [id])?;
    }
    conn.execute("DELETE FROM notify_prefs WHERE scope = ?1", [id])?;
    conn.execute("DELETE FROM messages WHERE channel_id = ?1", [id])?;
    let existed = conn.execute("DELETE FROM channels WHERE id = ?1", [id])? > 0;
    Ok((existed, drop_files_of_channel(conn, id)?))
}

pub fn insert_invite(
    conn: &Connection,
    code: &str,
    created_by: &str,
    max_uses: Option<u32>,
    expires_at: Option<i64>,
) -> Result<()> {
    conn.execute(
        "INSERT INTO invites (code, created_by, created_at, max_uses, expires_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![code, created_by, now_ms(), max_uses, expires_at],
    )?;
    Ok(())
}

/// Brings the schema up to the newest version this binary knows.
fn migrate(conn: &mut Connection, path: Option<&Path>, migrations: &[&str]) -> Result<()> {
    let version = conn.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))? as usize;
    let latest = migrations.len();
    // The trial servers of 1 January 2027 called another schema 21 than the
    // one that was released under that number, and those of the day after
    // knew no mark of a group.
    let trial = "SELECT 1 FROM sqlite_master WHERE name = 'mls_groups'
                 AND (?1 = 21 OR sql NOT LIKE '%mark%')";
    if conn.prepare(trial)?.exists([version as i64])? {
        anyhow::bail!(
            "this database was made by an early trial of encrypted channels, and no released \
             Schatter reads it. Restore the copy from before (schatter.db.pre-v{version}), or start \
             with a new data directory."
        );
    }
    if version > latest {
        anyhow::bail!(
            "the database has schema version {version}, this binary knows up to {latest}: \
             it was written by a newer Schatter. Start that version, or restore a backup."
        );
    }
    // Databases from before migrations existed say 0 and already have the
    // version 1 tables; that script is idempotent, so they simply run it.
    if version == latest {
        return Ok(());
    }
    let has_data: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE name = 'users')",
        [],
        |r| r.get(0),
    )?;
    if let (true, Some(path)) = (has_data, path) {
        backup_before_migration(conn, path, latest)?;
    }
    for (i, sql) in migrations.iter().enumerate().skip(version) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)
            .with_context(|| format!("migrating the database to schema version {}", i + 1))?;
        tx.pragma_update(None, "user_version", (i + 1) as u32)?;
        tx.commit()?;
    }
    if has_data {
        tracing::info!("database migrated from schema version {version} to {latest}");
    }
    Ok(())
}

/// One copy of the database as it was, next to it, kept until the operator
/// removes it: the database's name with `.pre-v{latest}` added, where
/// `latest` is the schema version being migrated to (`schatter.db.pre-v9`,
/// say, in the data directory). An existing copy is left alone: it is the
/// older state. This copy is what a rollback restores.
fn backup_before_migration(conn: &Connection, path: &Path, latest: usize) -> Result<()> {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".pre-v{latest}"));
    let copy = PathBuf::from(name);
    if copy.exists() {
        return Ok(());
    }
    // Written under another name and given its own only when complete: a
    // copy cut short (the disk full, the process killed) must not pass for
    // the backup at the next start, which would then migrate without one.
    let mut partial = copy.clone().into_os_string();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    let _ = std::fs::remove_file(&partial);
    // Created empty and private first: the copy holds the server's key.
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
        .open(&partial)
        .with_context(|| format!("creating {}", partial.display()))?;
    let target = partial
        .to_str()
        .context("the data directory path is not valid UTF-8")?;
    conn.execute("VACUUM INTO ?1", [target])
        .with_context(|| format!("copying the database to {}", partial.display()))?;
    std::fs::rename(&partial, &copy)
        .with_context(|| format!("naming the copy {}", copy.display()))?;
    tracing::info!("database copied to {} before migrating", copy.display());
    Ok(())
}

fn row_to_ban(r: &rusqlite::Row<'_>) -> rusqlite::Result<Ban> {
    Ok(Ban {
        user: r.get(0)?,
        name: r.get(1)?,
        by: r.get(2)?,
        at: r.get(3)?,
        until: r.get(4)?,
        reason: r.get(5)?,
    })
}

const MEMBER_COLUMNS: &str = "id, name, role, muted_until,
    (SELECT group_concat(grp) FROM group_members WHERE user = users.id), avatar, card,
    (SELECT tier || ',' || seed || ',' || heat FROM items
      WHERE items.id = users.worn AND items.user = users.id), join_seq, bot, dm_enc, dm_ts, dm_sig";

/// An item's tier, seed and heat as the database holds them, if they are
/// what an item can be. Anything else is no item: nobody is sent it.
fn skin_of(tier: i64, seed: i64, heat: i64) -> Option<Skin> {
    Some(Skin {
        tier: u32::try_from(tier)
            .ok()
            .filter(|t| *t <= crate::cases::MAX_TIER)?,
        seed: u32::try_from(seed).ok()?,
        heat: u32::try_from(heat)
            .ok()
            .filter(|h| *h <= crate::cases::MAX_HEAT)?,
    })
}

/// One row of `items` as `id, tier, seed, heat`, if it is an item. Read
/// as whatever lies there, so that a row that is none is no error.
fn item_columns(r: &rusqlite::Row) -> rusqlite::Result<Option<Item>> {
    use rusqlite::types::Value;
    let id: String = r.get(0)?;
    let whole = |at: usize| match r.get::<_, Value>(at) {
        Ok(Value::Integer(n)) => Some(n),
        _ => None,
    };
    let skin = match (whole(1), whole(2), whole(3)) {
        (Some(tier), Some(seed), Some(heat)) => skin_of(tier, seed, heat),
        _ => None,
    };
    Ok(skin.map(|skin| Item {
        id,
        tier: skin.tier,
        seed: skin.seed,
        heat: skin.heat,
    }))
}

/// The item `id` of `user`, if they have it and it is one: one row by its
/// key, however many they hold.
fn item_of(conn: &Connection, user: &str, id: &str) -> Result<Option<Item>> {
    Ok(conn
        .prepare_cached("SELECT id, tier, seed, heat FROM items WHERE id = ?1 AND user = ?2")?
        .query_row([id, user], item_columns)
        .optional()?
        .flatten())
}

/// The id of the item `user` wears, if it is an item of theirs: what
/// `users.worn` names may be gone, or no item.
// The server never writes more rows for a member than `ready` lists
// (`open_case`), so what is worn is always among the items they were told.
fn worn_of(conn: &Connection, user: &str) -> Result<Option<String>> {
    let worn: Option<String> = conn
        .prepare_cached("SELECT worn FROM users WHERE id = ?1")?
        .query_row([user], |r| r.get(0))
        .optional()?
        .flatten();
    Ok(match worn {
        Some(id) => item_of(conn, user, &id)?.map(|item| item.id),
        None => None,
    })
}

/// See [`Db::case_counts`].
fn case_counts(conn: &Connection, user: &str, day: i64) -> Result<CaseCounts> {
    let row = conn
        .prepare_cached("SELECT cases, case_ms, case_day, case_today FROM users WHERE id = ?1")?
        .query_row([user], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })
        .optional()?;
    let (cases, ms, case_day, today) = row.unwrap_or((0, 0, 0, 0));
    let small = |n: i64| u32::try_from(n.max(0)).unwrap_or(u32::MAX);
    Ok(CaseCounts {
        n: small(cases),
        today: if case_day == day { small(today) } else { 0 },
        ms: small(ms.min(crate::cases::CASE_MS)),
        worn: worn_of(conn, user)?,
    })
}

/// The same from the one string `MEMBER_COLUMNS` reads them as.
fn skin_from(worn: &str) -> Option<Skin> {
    let mut parts = worn.split(',');
    let (tier, seed, heat) = (parts.next()?, parts.next()?, parts.next()?);
    skin_of(tier.parse().ok()?, seed.parse().ok()?, heat.parse().ok()?)
}

/// The cases the owner gives `user`; the caller has checked that they fit.
pub fn give_cases(conn: &Connection, user: &str, n: u32) -> Result<()> {
    let given = conn.execute(
        "UPDATE users SET cases = cases + ?2 WHERE id = ?1 AND status = 'member'",
        params![user, n],
    )?;
    if given == 0 {
        return Err(Gone("Member").into());
    }
    Ok(())
}

/// Names the group whose members earn cases, or none.
pub fn set_cases_group(conn: &Connection, group: Option<&str>) -> Result<()> {
    match group {
        Some(group) => set_meta(conn, crate::cases::GROUP_SETTING, group),
        None => {
            conn.execute(
                "DELETE FROM meta WHERE key = ?1",
                [crate::cases::GROUP_SETTING],
            )?;
            Ok(())
        }
    }
}

fn row_to_member(r: &rusqlite::Row<'_>) -> rusqlite::Result<Member> {
    let role: String = r.get(2)?;
    let muted_until: Option<i64> = r.get(3)?;
    let groups: Option<String> = r.get(4)?;
    Ok(Member {
        id: r.get(0)?,
        name: r.get(1)?,
        role: Role::parse(&role).unwrap_or(Role::Member),
        online: false,
        gone: false,
        muted_until: muted_until.filter(|until| *until > now_ms()),
        groups: groups
            .map(|g| g.split(',').map(str::to_owned).collect())
            .unwrap_or_default(),
        avatar: r.get(5)?,
        card: r.get(6)?,
        skin: r
            .get::<_, Option<String>>(7)?
            .as_deref()
            .and_then(skin_from),
        join_seq: r.get(8)?,
        bot: r.get(9)?,
        dm_key: match (r.get(10)?, r.get(11)?, r.get(12)?) {
            (Some(enc), Some(ts), Some(sig)) => Some(DmKey { enc, ts, sig }),
            _ => None,
        },
    })
}

/// One channel as such (`Db::channel`). The newest message is found
/// through `messages_live`, past no tombstone (fix-05, R03-1).
const CHANNEL_ONE: &str = "SELECT c.id, c.name, c.kind, c.position,
    COALESCE((SELECT MAX(seq) FROM messages m
              WHERE m.channel_id = c.id AND m.del_ts IS NULL), 0),
    NULL, 0, c.topic
 FROM channels c WHERE c.id = ?1";

/// For a query over `channels c` left-joined with `read_state rs` of the
/// reader `?1`, for whom nothing up to `?2` exists. The count of unread `@everyone` names its index: without
/// statistics the planner takes `messages_live` for it as readily, and
/// then walks every unread message of every channel (R2-04-1).
const CHANNEL_COLUMNS: &str = "c.id, c.name, c.kind, c.position,
    COALESCE((SELECT MAX(seq) FROM messages m
              WHERE m.channel_id = c.id AND m.del_ts IS NULL), 0),
    rs.seq,
    (SELECT COUNT(*) FROM mentions mn
      WHERE mn.user = ?1 AND mn.channel = c.id AND mn.seq > MAX(COALESCE(rs.seq, 0), ?2)
        AND NOT EXISTS (SELECT 1 FROM messages m JOIN blocks b ON b.blocked = m.author
                        WHERE m.seq = mn.seq AND b.user = ?1))
    + (SELECT COUNT(*) FROM messages m INDEXED BY messages_mention_all
        WHERE m.channel_id = c.id AND m.mention_all = 1 AND m.del_ts IS NULL
          AND m.author != ?1 AND m.seq > MAX(COALESCE(rs.seq, 0), ?2)
          AND NOT EXISTS (SELECT 1 FROM blocks b WHERE b.user = ?1 AND b.blocked = m.author)),
    c.topic";

fn row_to_channel(r: &rusqlite::Row<'_>) -> rusqlite::Result<Channel> {
    let kind: String = r.get(2)?;
    Ok(Channel {
        id: r.get(0)?,
        name: r.get(1)?,
        kind: ChannelKind::parse(&kind).unwrap_or(ChannelKind::Text),
        position: r.get(3)?,
        last_seq: r.get(4)?,
        read_seq: r.get(5)?,
        mentions: r.get(6)?,
        topic: r.get(7)?,
        can: Vec::new(),
        restricted: false,
        guests: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new_message<'a>(id: &'a str, content: &'a str) -> NewMessage<'a> {
        NewMessage {
            id,
            channel: "c",
            author: "u",
            content,
            meta: None,
            reply_to: None,
            mentions: &[],
            mention_all: false,
            ts: 0,
            sig: "s",
            files: &[],
        }
    }

    #[test]
    fn unread_mentions_are_counted_per_reader() {
        let db = Db::in_memory().unwrap();
        db.insert_channel("c", "general", ChannelKind::Text)
            .unwrap();
        let at_v = ["v".to_owned()];
        db.insert_message(&new_message("m1", "plain")).unwrap();
        db.insert_message(&NewMessage {
            mentions: &at_v,
            ..new_message("m2", "hey v")
        })
        .unwrap();
        db.insert_message(&NewMessage {
            mention_all: true,
            ..new_message("m3", "everyone")
        })
        .unwrap();
        let of = |user: &str| {
            let c = db.channels(user, 0).unwrap().remove(0);
            (c.read_seq, c.mentions)
        };
        // Never read: no position yet. The author is not pinged by their own @all.
        assert_eq!(of("v"), (None, 2));
        assert_eq!(of("u"), (None, 0));
        assert_eq!(of("w"), (None, 1));
        let (page, _, _) = db.history("c", Page::Newest, 10, "v", 0).unwrap();
        assert_eq!(
            page.iter().map(|m| m.ping).collect::<Vec<_>>(),
            [false, true, true]
        );
        let (page, _, _) = db.history("c", Page::Newest, 10, "u", 0).unwrap();
        assert!(page.iter().all(|m| !m.ping));

        // Reading moves forward only, and not past what exists.
        assert_eq!(db.set_read("v", "c", 2).unwrap(), (2, true));
        assert_eq!(db.set_read("v", "c", 1).unwrap(), (2, false));
        assert_eq!(db.set_read("v", "c", 2).unwrap(), (2, false));
        assert_eq!(of("v"), (Some(2), 1));
        assert_eq!(db.set_read("v", "c", 999).unwrap(), (3, true));
        assert_eq!(of("v"), (Some(3), 0));
        // A deleted ping no longer counts.
        delete_message(&db.conn(), "m3", "u", 1, "s").unwrap();
        assert_eq!(of("w"), (None, 0));

        db.set_notify_pref("v", "c", Some("all")).unwrap();
        db.set_notify_pref("v", "server", Some("none")).unwrap();
        db.set_notify_pref("v", "c", None).unwrap();
        let prefs = db.notify_prefs("v").unwrap();
        assert_eq!(prefs.len(), 1);
        assert_eq!(prefs["server"], "none");
    }

    #[test]
    fn history_pages_backwards_in_ascending_order() {
        let db = Db::in_memory().unwrap();
        db.insert_channel("c", "general", ChannelKind::Text)
            .unwrap();
        for i in 0..7 {
            let (id, content) = (format!("id{i}"), format!("m{i}"));
            let r = db.insert_message(&new_message(&id, &content)).unwrap();
            assert!(matches!(r, InsertMessage::Inserted(_)));
        }
        let (page, more, newer) = db.history("c", Page::Newest, 3, "u", 0).unwrap();
        assert!(more && !newer);
        assert_eq!(
            page.iter().map(|m| m.content.as_str()).collect::<Vec<_>>(),
            ["m4", "m5", "m6"]
        );
        let (page, more, newer) = db
            .history("c", Page::Before(page[0].seq), 10, "u", 0)
            .unwrap();
        assert!(!more && newer);
        assert_eq!(page.len(), 4);
        assert_eq!(page[0].content, "m0");
        // Around the fourth message, and on from there.
        let (page, more, newer) = db.history("c", Page::Around(4), 4, "u", 0).unwrap();
        let texts = |page: &[Message]| page.iter().map(|m| m.content.clone()).collect::<Vec<_>>();
        assert_eq!(texts(&page), ["m1", "m2", "m3", "m4", "m5"]);
        assert!(more && newer);
        let (page, _, newer) = db
            .history("c", Page::After(page[4].seq), 10, "u", 0)
            .unwrap();
        assert_eq!(texts(&page), ["m6"]);
        assert!(!newer);

        // Reactions are counted per emoji, and each reader sees their own.
        assert_eq!(
            db.set_reaction("id6", "u", "👍", true, 1, "s", 2).unwrap(),
            Some(true)
        );
        assert_eq!(
            db.set_reaction("id6", "u", "👍", true, 1, "s", 2).unwrap(),
            Some(false)
        );
        assert_eq!(
            db.set_reaction("id6", "v", "👍", true, 2, "s", 2).unwrap(),
            Some(true)
        );
        assert_eq!(
            db.set_reaction("id6", "v", "🎉", true, 3, "s", 2).unwrap(),
            Some(true)
        );
        assert_eq!(
            db.set_reaction("id6", "v", "🔥", true, 4, "s", 2).unwrap(),
            None
        );
        let (page, _, _) = db.history("c", Page::Newest, 1, "u", 0).unwrap();
        let seen: Vec<_> = page[0]
            .reactions
            .iter()
            .map(|r| (r.e.as_str(), r.n, r.me))
            .collect();
        assert_eq!(seen, [("👍", 2, true), ("🎉", 1, false)]);
        assert_eq!(
            db.set_reaction("id6", "u", "👍", false, 5, "s", 2).unwrap(),
            Some(true)
        );
        assert_eq!(db.reactions("id6", 10).unwrap().len(), 2);
        assert_eq!(db.reactions("id6", 1).unwrap().len(), 1);
        assert_eq!(db.channel("c").unwrap().unwrap().last_seq, 7);
    }

    #[test]
    fn migrations_10_and_11_add_files_and_the_text_count() {
        let dir =
            std::env::temp_dir().join(format!("schatter-db-{}", crate::auth::random_hex::<8>()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("schatter.db");
        {
            let mut conn = Connection::open(&path).unwrap();
            migrate(&mut conn, None, &MIGRATIONS[..9]).unwrap();
            assert_eq!(
                conn.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))
                    .unwrap(),
                9
            );
        }
        let db = Db::open(&path).unwrap();
        let conn = db.conn();
        let version: u32 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version as usize, MIGRATIONS.len());
        for t in ["blobs", "uploads", "files"] {
            conn.prepare(&format!("SELECT * FROM {t}")).unwrap();
        }
        conn.prepare("SELECT text_day, text_bytes FROM users")
            .unwrap();
        drop(conn);
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn migration_17_finds_what_was_there_when_someone_joined() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn, None, &MIGRATIONS[..16]).unwrap();
        conn.execute_batch(
            "INSERT INTO messages (seq, id, channel_id, author, content, ts, at, sig) VALUES
                 (3, 'a', 'c', 'first', 'x', 1, 100, 's'),
                 (7, 'b', 'c', 'first', 'x', 1, 200, 's'),
                 (8, 'd', 'c', 'first', 'x', 1, 300, 's');
             INSERT INTO users (id, name, role, joined_at) VALUES
                 ('first', 'Ada', 'owner', 50), ('between', 'Mo', 'member', 250),
                 ('same', 'Mia', 'member', 200), ('last', 'Lu', 'member', 900);",
        )
        .unwrap();
        migrate(&mut conn, None, MIGRATIONS).unwrap();
        let of = |id: &str| -> i64 {
            conn.query_row("SELECT join_seq FROM users WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .unwrap()
        };
        assert_eq!(
            [of("first"), of("between"), of("same"), of("last")],
            [0, 7, 3, 8]
        );
        // The index was only for this, and guest mode is off.
        let left: i64 = conn
            .query_row(
                "SELECT (SELECT COUNT(*) FROM sqlite_master WHERE name = 'messages_at')
                      + (SELECT COUNT(*) FROM meta WHERE key = 'guests')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(left, 0);
        // Coming back is joining anew.
        admit_user(&conn, "between", "Mo", None).unwrap();
        let back: i64 = conn
            .query_row("SELECT join_seq FROM users WHERE id = 'between'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(back, 8);
    }

    #[test]
    fn migration_12_takes_who_is_gone_off_the_access_lists() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn, None, &MIGRATIONS[..11]).unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, name, role, joined_at, status) VALUES
                 ('here', 'Ada', 'member', 1, 'member'),
                 ('gone', 'Mo', 'member', 1, 'kicked'),
                 ('left', 'Mia', 'member', 1, 'left');
             INSERT INTO channel_acl (channel, perm, subject) VALUES
                 ('alone', 'view', 'u:gone'),
                 ('both', 'view', 'u:gone'), ('both', 'view', 'u:left'),
                 ('mixed', 'view', 'u:gone'), ('mixed', 'view', 'u:here'),
                 ('mixed', 'send', 'u:left'),
                 ('other', 'view', 'g:crew');",
        )
        .unwrap();
        migrate(&mut conn, None, MIGRATIONS).unwrap();
        let list = |channel: &str, perm: &str| -> Vec<String> {
            let mut stmt = conn
                .prepare("SELECT subject FROM channel_acl WHERE channel = ?1 AND perm = ?2 ORDER BY subject")
                .unwrap();
            let rows = stmt.query_map([channel, perm], |r| r.get(0)).unwrap();
            rows.collect::<rusqlite::Result<_>>().unwrap()
        };
        // A list that named only people who are gone is left to the admins:
        // never empty, which would open the channel to everyone.
        assert_eq!(list("alone", "view"), ["r:admin"]);
        assert_eq!(list("both", "view"), ["r:admin"]);
        assert_eq!(list("mixed", "view"), ["u:here"]);
        assert_eq!(list("mixed", "send"), ["r:admin"]);
        assert_eq!(list("other", "view"), ["g:crew"]);
    }

    #[test]
    fn stale_uploads_go_after_a_day() {
        let db = Db::in_memory().unwrap();
        let hour = 3_600_000;
        let now = now_ms();
        db.finish_upload("old", 1, "x/y", "u", now - 25 * hour)
            .unwrap();
        db.finish_upload("new", 1, "x/y", "u", now - 23 * hour)
            .unwrap();
        assert_eq!(db.drop_stale_uploads(now - 24 * hour).unwrap(), ["old"]);
        assert!(db.uploaded("u", "old").unwrap().is_none());
        assert!(db.uploaded("u", "new").unwrap().is_some());
    }

    #[test]
    fn unused_blobs_keeps_what_a_file_or_upload_names() {
        let db = Db::in_memory().unwrap();
        for h in ["A", "B", "C", "D"] {
            db.finish_upload(h, 1, "image/png", "u", 1).unwrap();
        }
        let mut conn = db.conn();
        let tx = conn.transaction().unwrap();
        tx.execute("DELETE FROM uploads WHERE hash != 'C'", [])
            .unwrap();
        tx.execute(
            "INSERT INTO files (id, channel_id, folder, name, hash, thumb, size, uploader, ts, msg_id)
             VALUES ('f', 'c', '/', 'n', 'A', 'B', 1, 'u', 1, 'm')",
            [],
        )
        .unwrap();
        let all = ["A", "B", "C", "D"].map(String::from);
        assert_eq!(unused_blobs(&tx, &all).unwrap(), ["D"]);
        let left: i64 = tx
            .query_row("SELECT COUNT(*) FROM blobs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 3);
    }

    #[test]
    fn the_list_of_all_files_has_an_end_and_no_strays() {
        let db = Db::in_memory().unwrap();
        {
            let conn = db.conn();
            conn.execute_batch(
                "INSERT INTO channels (id, name, kind, position, created_at) VALUES
                     ('a', 'a', 'text', 0, 1), ('b', 'b', 'voice', 1, 1), ('d', '', 'dm', 0, 1);
                 INSERT INTO blobs (hash, size, mime, ts) VALUES ('H', 1, 'text/plain', 1);",
            )
            .unwrap();
            for (n, channel) in ["a", "gone", "b", "d", "a"].iter().enumerate() {
                conn.execute(
                    "INSERT INTO files (id, channel_id, folder, name, hash, size, uploader, ts, msg_id)
                     VALUES (?1, ?2, '/', 'n', 'H', 1, 'u', 1, 'm')",
                    params![format!("f{n}"), channel],
                )
                .unwrap();
            }
        }
        let ids = |limit| {
            let (files, more) = db.files_of_all(limit).unwrap();
            let ids: Vec<String> = files.into_iter().map(|f| f.id).collect();
            (ids.join(" "), more)
        };
        assert_eq!(ids(4), ("f4 f2 f0".into(), false));
        assert_eq!(ids(3), ("f4 f2 f0".into(), false));
        assert_eq!(ids(2), ("f4 f2".into(), true));
        let (files, _) = db.files_of_all(1).unwrap();
        assert_eq!(files[0].listed_in.as_deref(), Some("a"));
        assert_eq!(db.files_of("a", 9).unwrap()[0].listed_in, None);
    }

    #[test]
    fn attachments_of_blob_names_only_channels_that_exist() {
        let db = Db::in_memory().unwrap();
        let conn = db.conn();
        conn.execute(
            "INSERT INTO channels (id, name, kind, position, created_at) VALUES ('live', 'x', 'text', 0, 1)",
            [],
        )
        .unwrap();
        for (id, channel) in [("f1", "live"), ("f2", "gone")] {
            conn.execute(
                "INSERT INTO files (id, channel_id, folder, name, hash, thumb, size, uploader, ts, msg_id)
                 VALUES (?1, ?2, '/', 'n', 'H', 'T', 1, 'u', 1, 'm')",
                [id, channel],
            )
            .unwrap();
        }
        drop(conn);
        assert_eq!(
            db.attachments_of_blob("H").unwrap(),
            [("live".into(), 0, Some("n".into()), None)]
        );
        assert_eq!(
            db.attachments_of_blob("T").unwrap(),
            [("live".into(), 0, None, None)]
        );
        conn_delete(&db);
        assert!(db.attachments_of_blob("H").unwrap().is_empty());
    }

    #[test]
    fn thousands_of_files_with_one_thumbnail_are_one_row_a_channel() {
        let db = Db::in_memory().unwrap();
        let soon = now_ms() + 60_000;
        {
            let conn = db.conn();
            conn.execute_batch(
                "INSERT INTO channels (id, name, kind, position, created_at) VALUES
                     ('a', 'a', 'text', 0, 1), ('b', 'b', 'text', 1, 1);",
            )
            .unwrap();
            for n in 0..500i64 {
                conn.execute(
                    "INSERT INTO files (id, channel_id, folder, name, hash, thumb, size, uploader, ts, msg_id, expires)
                     VALUES (?1, ?2, '/', ?1, ?1, 'T', 1, 'u', ?3, 'm', ?4)",
                    // In `b` all go by themselves, the first of them last.
                    params![
                        format!("f{n}"),
                        if n % 2 == 0 { "a" } else { "b" },
                        n,
                        (n % 2 == 1).then_some(soon - n)
                    ],
                )
                .unwrap();
            }
        }
        assert_eq!(
            db.attachments_of_blob("T").unwrap(),
            [
                ("b".into(), 0, None, Some(soon - 1)),
                ("a".into(), 0, None, None)
            ]
        );
    }

    #[test]
    fn deleted_text_is_not_left_in_the_file() {
        let dir = std::env::temp_dir().join(format!("schatter-db-{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("schatter.db");
        let db = Db::open(&path).unwrap();
        let id = |n: i64| format!("message{n:09}");
        for n in 0..40 {
            db.insert_message(&NewMessage {
                id: &id(n),
                channel: "c",
                author: "u",
                content: &format!("{} takeback", "x".repeat(n as usize * 20)),
                meta: None,
                reply_to: None,
                mentions: &[],
                mention_all: false,
                ts: n,
                sig: "s",
                files: &[],
            })
            .unwrap();
        }
        for n in 0..40 {
            db.delete_message(&id(n), "u", n, "s").unwrap();
        }
        // Closing writes the journal into the file and removes it.
        drop(db);
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(!bytes.windows(8).any(|w| w == b"takeback"));
    }

    #[test]
    fn a_file_of_one_byte_does_not_count_as_one() {
        let db = Db::in_memory().unwrap();
        db.finish_upload("A", 1, "x/y", "u", 1).unwrap();
        db.finish_upload("B", 100_000, "x/y", "u", 1).unwrap();
        assert_eq!(db.storage_of("u").unwrap(), FILE_COUNTS_MIN + 100_000);
        assert_eq!(db.storage_used().unwrap(), FILE_COUNTS_MIN + 100_000);
    }

    fn conn_delete(db: &Db) {
        db.conn().execute("DELETE FROM channels", []).unwrap();
    }

    #[test]
    fn count_upload_resets_on_a_new_day() {
        let db = Db::in_memory().unwrap();
        db.conn()
            .execute(
                "INSERT INTO users (id, name, role, joined_at) VALUES ('u', 'Ada', 'owner', 1)",
                [],
            )
            .unwrap();
        const MB: i64 = 1_000_000;
        assert!(db.count_upload("u", 1, 400 * MB, 500 * MB).unwrap());
        assert!(!db.count_upload("u", 1, 200 * MB, 500 * MB).unwrap());
        assert!(db.count_upload("u", 2, 200 * MB, 500 * MB).unwrap());
        // Text is counted the same way, by itself.
        assert!(db.count_text("u", 2, 900, 1000).unwrap());
        assert!(!db.count_text("u", 2, 101, 1000).unwrap());
        assert!(db.count_text("u", 2, 100, 1000).unwrap());
        assert!(db.count_text("u", 3, 1000, 1000).unwrap());
    }

    #[test]
    fn duplicate_message_ids_are_rejected() {
        let db = Db::in_memory().unwrap();
        db.insert_message(&new_message("same", "a")).unwrap();
        let r = db.insert_message(&new_message("same", "b")).unwrap();
        assert!(matches!(r, InsertMessage::DuplicateId));
    }

    #[test]
    fn an_old_database_is_copied_then_migrated_and_a_newer_one_refused() {
        let dir =
            std::env::temp_dir().join(format!("schatter-db-{}", crate::auth::random_hex::<8>()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("schatter.db");

        // A database as written before migrations existed.
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(SCHEMA).unwrap();
            conn.execute(
                "INSERT INTO users (id, name, role, joined_at) VALUES ('u', 'Ada', 'owner', 1)",
                [],
            )
            .unwrap();
        }
        let db = Db::open(&path).unwrap();
        assert_eq!(db.user("u").unwrap().unwrap().name, "Ada");
        assert_eq!(db.member_info("u").unwrap().unwrap().status, "member");
        let version: u32 = db
            .conn()
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version as usize, MIGRATIONS.len());
        drop(db);

        // The copy is the old schema: no status column yet.
        let copy = dir.join(format!("schatter.db.pre-v{}", MIGRATIONS.len()));
        let old = Connection::open(&copy).unwrap();
        assert!(old.prepare("SELECT status FROM users").is_err());
        assert_eq!(
            old.query_row("SELECT name FROM users", [], |r| r.get::<_, String>(0))
                .unwrap(),
            "Ada"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&copy).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "the copy holds the server key");
        }

        // Opening again changes nothing; a database from the future stops us.
        Db::open(&path).unwrap();
        Connection::open(&path)
            .unwrap()
            .pragma_update(None, "user_version", 999)
            .unwrap();
        let refused = Db::open(&path).err().unwrap().to_string();
        assert!(refused.contains("newer Schatter"), "{refused}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A database as the released version 21 left it comes up with all that
    /// is in it; one that an early trial called 21 as well is refused, and
    /// left as it is.
    #[test]
    fn two_schemas_were_called_21() {
        let dir =
            std::env::temp_dir().join(format!("schatter-db-{}", crate::auth::random_hex::<8>()));
        std::fs::create_dir_all(&dir).unwrap();
        let (released, trial) = (dir.join("released.db"), dir.join("trial.db"));
        let mut conn = Connection::open(&released).unwrap();
        migrate(&mut conn, None, &MIGRATIONS[..21]).unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, name, role, joined_at) VALUES ('u', 'Ada', 'owner', 1);
             INSERT INTO channels (id, name, kind, position, created_at)
                 VALUES ('c', 'general', 'text', 0, 1);
             INSERT INTO channel_acl VALUES ('c', 'view', 'u:u');
             INSERT INTO files (id, channel_id, folder, name, hash, size, uploader, ts, msg_id)
                 VALUES ('f', 'c', '/', 'a.txt', 'H', 1, 'u', 1, 'm');",
        )
        .unwrap();
        drop(conn);
        let db = Db::open(&released).unwrap();
        let version = "SELECT user_version FROM pragma_user_version";
        let now: i64 = db.conn().query_row(version, [], |r| r.get(0)).unwrap();
        assert_eq!(now, MIGRATIONS.len() as i64);
        assert_eq!(db.user("u").unwrap().unwrap().name, "Ada");
        assert_eq!(db.channel("c").unwrap().unwrap().name, "general");
        assert_eq!(db.acl_own("c", "view").unwrap(), ["u:u"]);
        assert_eq!(db.attachments_of_blob("H").unwrap().len(), 1);
        assert!(db.mls_channels().unwrap().is_empty());

        // The trial's: what came after 20, and no 21 of main's.
        let mut conn = Connection::open(&trial).unwrap();
        let mut early = MIGRATIONS[..20].to_vec();
        early.push(MIGRATIONS[21]);
        migrate(&mut conn, None, &early).unwrap();
        drop(conn);
        let refused = Db::open(&trial).err().unwrap().to_string();
        assert!(refused.contains("early trial"), "{refused}");
        // And its 22, before a group had a mark.
        let day_after = dir.join("day-after.db");
        let mut conn = Connection::open(&day_after).unwrap();
        let unmarked = MIGRATIONS[21].replace("mark       TEXT NOT NULL,", "");
        let mut early = MIGRATIONS[..21].to_vec();
        early.push(&unmarked);
        migrate(&mut conn, None, &early).unwrap();
        drop(conn);
        let refused = Db::open(&day_after).err().unwrap().to_string();
        assert!(refused.contains("early trial"), "{refused}");
        let conn = Connection::open(&trial).unwrap();
        assert_eq!(
            conn.query_row(version, [], |r| r.get::<_, i64>(0)).unwrap(),
            21
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// What a rollback is: the binary from before does not take the
    /// migrated database, and does take the copy made before migrating.
    #[test]
    fn the_previous_binary_starts_on_the_copy_not_on_the_migrated_database() {
        let dir =
            std::env::temp_dir().join(format!("schatter-db-{}", crate::auth::random_hex::<8>()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("schatter.db");

        // A binary that knew one migration less wrote this.
        let previous = &MIGRATIONS[..MIGRATIONS.len() - 1];
        {
            let mut conn = Connection::open(&path).unwrap();
            migrate(&mut conn, Some(&path), previous).unwrap();
            conn.execute(
                "INSERT INTO users (id, name, role, joined_at) VALUES ('u', 'Ada', 'owner', 1)",
                [],
            )
            .unwrap();
        }
        drop(Db::open(&path).unwrap());

        let mut migrated = Connection::open(&path).unwrap();
        let refused = migrate(&mut migrated, Some(&path), previous)
            .unwrap_err()
            .to_string();
        assert!(refused.contains("newer Schatter"), "{refused}");

        let copy = dir.join(format!("schatter.db.pre-v{}", MIGRATIONS.len()));
        let mut restored = Connection::open(&copy).unwrap();
        migrate(&mut restored, Some(&copy), previous).unwrap();
        let name: String = restored
            .query_row("SELECT name FROM users", [], |r| r.get(0))
            .unwrap();
        assert_eq!(name, "Ada");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hidden_audit_entries_hide_nothing_before_them() {
        let db = Db::in_memory().unwrap();
        for i in 0..2 {
            let id = format!("shown{i}");
            db.audited(&audit_entry(&id), |_| Ok(())).unwrap();
        }
        // More entries the reader is not shown than are read for one page.
        db.conn()
            .execute(
                "WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
                 INSERT INTO audit_log (id, actor, ts, at, act) SELECT 'h' || i, 'u', 1, 1, 'hidden' FROM n",
                [AUDIT_SCAN],
            )
            .unwrap();
        let shown = |e: &AuditEntry| e.act != "hidden";
        let (entries, next) = db.audit_log(None, 10, shown).unwrap();
        assert!(entries.is_empty());
        let (entries, next) = db.audit_log(next, 10, shown).unwrap();
        let ids: Vec<_> = entries.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["shown1", "shown0"]);
        assert_eq!(next, None);
        // A page that fills up goes on after its last entry.
        let (entries, next) = db.audit_log(None, 1, |_| true).unwrap();
        assert_eq!(next, Some(entries[0].seq));
        let (entries, _) = db.audit_log(next, 1, |_| true).unwrap();
        assert_eq!(entries[0].id, format!("h{}", AUDIT_SCAN - 1));
    }

    fn audit_entry(id: &str) -> Audit<'_> {
        Audit {
            id,
            actor: "u",
            ts: 1,
            act: "{}",
            sig: None,
            scope: None,
            free: true,
        }
    }

    #[test]
    fn an_invite_revoked_twice_is_logged_once() {
        let db = Db::in_memory().unwrap();
        db.audited(&audit_entry("made"), |tx| {
            insert_invite(tx, "code", "u", None, None)
        })
        .unwrap();
        // Both looked before either deleted: the second finds nothing.
        let first = db.audited(&audit_entry("r1"), |tx| revoke_invite(tx, "code"));
        assert!(first.unwrap().is_some());
        let second = db.audited(&audit_entry("r2"), |tx| revoke_invite(tx, "code"));
        assert!(second.unwrap_err().is::<Gone>());
        assert_eq!(db.audit_entry("r2").unwrap(), None);
    }

    #[test]
    fn an_action_and_its_log_entry_are_one_transaction() {
        let db = Db::in_memory().unwrap();
        let entry = Audit {
            id: "a1",
            actor: "u",
            ts: 1,
            act: "{}",
            sig: None,
            scope: None,
            free: true,
        };
        // A failing action leaves no log entry behind.
        let failed = db.audited(&entry, |_| -> Result<()> { anyhow::bail!("no") });
        assert!(failed.is_err());
        assert_eq!(db.audit_entry("a1").unwrap(), None);

        let done = db.audited(&entry, |tx| set_meta(tx, "k", "v")).unwrap();
        assert!(done.is_some());
        assert_eq!(db.meta("k").unwrap().as_deref(), Some("v"));
        // The same id again does nothing.
        let again = db.audited(&entry, |tx| set_meta(tx, "k", "other")).unwrap();
        assert!(again.is_none());
        assert_eq!(db.meta("k").unwrap().as_deref(), Some("v"));
        assert_eq!(
            db.audit_entry("a1")
                .unwrap()
                .map(|(actor, _)| actor)
                .as_deref(),
            Some("u")
        );
    }

    #[test]
    fn people_who_left_keep_their_name_and_can_come_back() {
        let db = Db::in_memory().unwrap();
        db.admit_user("u", "Ada", Some("code")).unwrap();
        set_user_role(&db.conn(), "u", Role::Admin).unwrap();
        set_user_gone(&db.conn(), "u", "left", "act").unwrap();
        assert!(db.user("u").unwrap().is_none());
        assert!(db.users().unwrap().is_empty());
        let names = db.user_names(&["u".into(), "nobody".into()]).unwrap();
        assert_eq!(names.len(), 1);
        assert!(names[0].gone && names[0].name == "Ada");

        db.admit_user("u", "Ada L.", None).unwrap();
        let back = db.user("u").unwrap().unwrap();
        assert_eq!((back.name.as_str(), back.role), ("Ada L.", Role::Member));
    }

    #[test]
    fn invites_respect_use_limits_and_expiry() {
        let db = Db::in_memory().unwrap();
        db.admit_user("u", "Ada", None).unwrap();
        set_user_role(&db.conn(), "u", Role::Mod).unwrap();
        insert_invite(&db.conn(), "once", "u", Some(1), None).unwrap();
        assert!(db.admit_invited("a", "A", "once").unwrap());
        assert!(!db.admit_invited("b", "B", "once").unwrap());

        insert_invite(&db.conn(), "expired", "u", None, Some(now_ms() - 1)).unwrap();
        assert!(!db.admit_invited("b", "B", "expired").unwrap());

        insert_invite(&db.conn(), "forever", "u", None, None).unwrap();
        assert!(db.admit_invited("b", "B", "forever").unwrap());
        assert!(db.admit_invited("c", "C", "forever").unwrap());
        assert!(!db.admit_invited("d", "D", "nope").unwrap());
        assert!(db.user("d").unwrap().is_none());
    }

    // fix-01: admission and days
    #[test]
    fn an_invite_lets_in_only_while_its_maker_may_invite() {
        let db = Db::in_memory().unwrap();
        let uses = |code: &str| -> i64 {
            db.conn()
                .query_row("SELECT uses FROM invites WHERE code = ?1", [code], |r| {
                    r.get(0)
                })
                .unwrap()
        };
        db.admit_user("m", "Mia", None).unwrap();
        insert_invite(&db.conn(), "mias", "m", None, None).unwrap();
        // Members make invites only where the server lets them.
        assert!(!db.admit_invited("a", "A", "mias").unwrap());
        db.set_meta("invites_by", "member").unwrap();
        assert!(db.admit_invited("a", "A", "mias").unwrap());
        // Timed out: the invite waits ...
        set_muted_until(&db.conn(), "m", Some(now_ms() + 60_000)).unwrap();
        assert!(!db.admit_invited("b", "B", "mias").unwrap());
        assert!(db.user("b").unwrap().is_none());
        assert_eq!(uses("mias"), 1);
        // ... until the timeout is over.
        set_muted_until(&db.conn(), "m", Some(now_ms() - 1)).unwrap();
        assert!(db.admit_invited("b", "B", "mias").unwrap());
        // A maker who is gone opens nothing.
        set_user_gone(&db.conn(), "m", "left", "act").unwrap();
        insert_invite(&db.conn(), "after", "m", None, None).unwrap();
        assert!(!db.admit_invited("c", "C", "after").unwrap());
        assert_eq!(uses("after"), 0);
    }

    #[test]
    fn a_clock_set_back_starts_no_new_day() {
        let db = Db::in_memory().unwrap();
        db.admit_user("u", "Ada", None).unwrap();
        assert!(db.count_text("u", 10, 600, 1000).unwrap());
        assert!(db.count_upload("u", 10, 600, 1000).unwrap());
        // The clock goes back across midnight: still day 10's count.
        assert!(!db.count_text("u", 9, 600, 1000).unwrap());
        assert!(!db.count_upload("u", 9, 600, 1000).unwrap());
        assert!(db.count_text("u", 9, 400, 1000).unwrap());
        // Back on day 10, nothing new either; day 11 starts afresh.
        assert!(!db.count_text("u", 10, 1, 1000).unwrap());
        assert!(db.count_text("u", 11, 1000, 1000).unwrap());
        assert!(db.count_upload("u", 11, 1000, 1000).unwrap());
    }

    // fix-05: database costs

    /// The details of the plan SQLite makes for `sql`.
    fn plan(conn: &Connection, sql: &str) -> String {
        let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        // Unbound parameters are NULL, which is all a plan needs.
        let mut rows = stmt.raw_query();
        let mut out = Vec::new();
        while let Some(row) = rows.next().unwrap() {
            out.push(row.get::<_, String>(3).unwrap());
        }
        out.join("\n")
    }

    /// `n` messages of `author` in `channel`, `at` from `at` on, deleted
    /// or not.
    fn many(conn: &Connection, channel: &str, author: &str, n: usize, at: i64, deleted: bool) {
        let tx = conn.unchecked_transaction().unwrap();
        for i in 0..n {
            tx.execute(
                "INSERT INTO messages (id, channel_id, author, content, ts, at, sig, del_ts)
                 VALUES (?1, ?2, ?3, 'x', 1, ?4, 's', ?5)",
                params![
                    crate::auth::random_hex::<16>(),
                    channel,
                    author,
                    at + i as i64,
                    deleted.then_some(1i64)
                ],
            )
            .unwrap();
        }
        tx.commit().unwrap();
    }

    /// R03-1: the newest message of a channel, and a page of its history,
    /// are found without walking the tombstones behind them.
    #[test]
    fn tombstones_are_not_walked_for_the_newest_message() {
        let db = Db::in_memory().unwrap();
        db.insert_channel("c", "c", ChannelKind::Text).unwrap();
        let conn = db.conn();
        many(&conn, "c", "a", 1, 1, false);
        many(&conn, "c", "a", 5000, 2, true);
        let one = plan(&conn, CHANNEL_ONE);
        assert!(one.contains("messages_live"), "{one}");
        let list = plan(
            &conn,
            &format!(
                "SELECT {CHANNEL_COLUMNS} FROM channels c LEFT JOIN read_state rs ON rs.user = ?1 AND rs.channel = c.id WHERE c.kind != 'dm'"
            ),
        );
        assert!(list.contains("messages_live"), "{list}");
        // What it costs, in steps of SQLite's machine: about the same with
        // 5000 tombstones as with none.
        let mut stmt = conn.prepare(CHANNEL_ONE).unwrap();
        let last: i64 = stmt.query_row(["c"], |r| r.get(4)).unwrap();
        assert_eq!(last, 1);
        let steps = stmt.get_status(rusqlite::StatementStatus::VmStep);
        assert!(steps < 200, "{steps} steps for one channel");
        drop(stmt);
        drop(conn);
        let page = db.history("c", Page::Newest, 50, "a", 0).unwrap();
        assert_eq!((page.0.len(), page.1, page.2), (1, false, false));
    }

    /// R2-04-1: `messages_live` (migration 16) fits the count of unread
    /// `@everyone` as well as `messages_mention_all` does in the planner's
    /// eyes, and walks every unread message that is not deleted. The count
    /// names its index, and listing channels costs the same with 5000
    /// unread messages as with none.
    #[test]
    fn unread_messages_are_not_walked_to_count_who_pinged_everyone() {
        let db = Db::in_memory().unwrap();
        db.insert_channel("c", "c", ChannelKind::Text).unwrap();
        let conn = db.conn();
        let sql = format!(
            "SELECT {CHANNEL_COLUMNS} FROM channels c LEFT JOIN read_state rs ON rs.user = ?1 AND rs.channel = c.id WHERE c.kind != 'dm'"
        );
        let cost = |conn: &Connection| {
            let mut stmt = conn.prepare(&sql).unwrap();
            let mentions: Vec<i64> = stmt
                .query_map(params!["reader", 0], |r| r.get(6))
                .unwrap()
                .map(Result::unwrap)
                .collect();
            (mentions, stmt.get_status(rusqlite::StatementStatus::VmStep))
        };
        many(&conn, "c", "a", 1, 1, false);
        conn.execute("UPDATE messages SET mention_all = 1", [])
            .unwrap();
        let (mentions, few) = cost(&conn);
        assert_eq!(mentions, [1]);
        many(&conn, "c", "a", 5000, 2, false);
        let (mentions, many_steps) = cost(&conn);
        assert_eq!(mentions, [1]);
        assert!(
            many_steps < few + 200,
            "{many_steps} steps with 5000 unread messages, {few} with one"
        );
        let list = plan(&conn, &sql);
        assert!(list.contains("messages_mention_all"), "{list}");
        assert!(list.contains("messages_live"), "{list}");
    }

    /// A guest who asks for what is after 0 is not made to walk past what
    /// was there before they came.
    #[test]
    fn what_a_guest_does_not_see_is_not_walked_past() {
        let db = Db::in_memory().unwrap();
        db.insert_channel("c", "c", ChannelKind::Text).unwrap();
        many(&db.conn(), "c", "a", 200_000, 1, false);
        let floor = 199_990;
        let quick = |page| {
            let at = std::time::Instant::now();
            for _ in 0..200 {
                let (messages, more, after) = db.history("c", page, 5, "g", floor).unwrap();
                assert_eq!(messages.len(), 5);
                assert!(messages.iter().all(|m| m.seq > floor));
                assert!(more || after);
            }
            at.elapsed()
        };
        let newest = quick(Page::Newest);
        let after = quick(Page::After(0));
        assert!(
            after < newest * 10 + std::time::Duration::from_millis(200),
            "{after:?} after 0, {newest:?} for the newest"
        );
    }

    /// R03-11: listing and moving channels walk the channels, not every
    /// conversation, and moving one leaves the conversations where they are.
    #[test]
    fn channels_are_listed_and_moved_without_the_conversations() {
        let db = Db::in_memory().unwrap();
        let conn = db.conn();
        let list = plan(
            &conn,
            &format!(
                "SELECT {CHANNEL_COLUMNS} FROM channels c LEFT JOIN read_state rs ON rs.user = ?1 AND rs.channel = c.id WHERE c.kind != 'dm' ORDER BY c.position, c.created_at"
            ),
        );
        assert!(list.contains("channels_listed"), "{list}");
        let shift = plan(
            &conn,
            "UPDATE channels SET position = position + 1 WHERE position >= ?1 AND kind != 'dm'",
        );
        assert!(shift.contains("channels_listed"), "{shift}");
        conn.execute(
            "INSERT INTO channels (id, name, kind, position, created_at) VALUES ('dm', '', 'dm', 0, 1)",
            [],
        )
        .unwrap();
        drop(conn);
        db.insert_channel("t", "t", ChannelKind::Text).unwrap();
        update_channel(&db.conn(), "t", None, None, Some(0)).unwrap();
        let dm: i64 = db
            .conn()
            .query_row("SELECT position FROM channels WHERE id = 'dm'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(dm, 0);
    }

    /// R03-10: the role `regular` came after schema version 14. A binary
    /// that knows only up to 14 reads such members as plain members, so it
    /// must refuse a database that may hold them.
    #[test]
    fn a_binary_from_before_regular_refuses_the_database() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn, None, MIGRATIONS).unwrap();
        let refused = migrate(&mut conn, None, &MIGRATIONS[..14])
            .unwrap_err()
            .to_string();
        assert!(refused.contains("newer Schatter"), "{refused}");
    }

    /// R03-4: one batch of a purge walks at most `PURGE_BATCH` of the
    /// member's messages; the next batches take the rest, and the window
    /// and conversations are kept to.
    #[test]
    fn a_purge_goes_in_batches() {
        let db = Db::in_memory().unwrap();
        db.insert_channel("c", "c", ChannelKind::Text).unwrap();
        let conn = db.conn();
        conn.execute(
            "INSERT INTO channels (id, name, kind, position, created_at) VALUES ('dm', '', 'dm', 0, 1)",
            [],
        )
        .unwrap();
        // Old, then in the window: in the channel, in a conversation, and
        // someone else's.
        many(&conn, "c", "bad", 3, 100, false);
        many(&conn, "c", "bad", PURGE_BATCH + 10, 1000, false);
        many(&conn, "dm", "bad", 2, 5000, false);
        many(&conn, "c", "good", 5, 5000, false);
        let live = |author: &str, channel: &str| -> i64 {
            conn.query_row(
                "SELECT COUNT(*) FROM messages WHERE author = ?1 AND channel_id = ?2 AND del_ts IS NULL",
                [author, channel],
                |r| r.get(0),
            )
            .unwrap()
        };
        let first = purge_messages(&conn, "bad", "mod", 1000, i64::MAX).unwrap();
        assert!(first.more);
        // The walk counts the conversation's two as well.
        assert_eq!(live("bad", "c"), 3 + 10 + 2);
        let second = purge_messages(&conn, "bad", "mod", 1000, first.since_seq).unwrap();
        assert!(!second.more);
        assert_eq!(live("bad", "c"), 3);
        assert_eq!(live("bad", "dm"), 2);
        assert_eq!(live("good", "c"), 5);
        // Everything of theirs after `since_seq` is gone, and it is one of
        // their own messages, the newest before the window.
        let newest_old: i64 = conn
            .query_row(
                "SELECT MAX(seq) FROM messages WHERE author = 'bad' AND at < 1000",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(second.since_seq, newest_old);
        let plan = plan(
            &conn,
            "SELECT seq, at FROM messages WHERE author = ?1 AND seq <= ?2 ORDER BY seq DESC LIMIT ?3",
        );
        assert!(plan.contains("messages_by_author"), "{plan}");
    }
}
