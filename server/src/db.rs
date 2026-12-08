//! SQLite persistence. One file, no external database to run.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::proto::{
    AuditEntry, Ban, CaseCounts, CaseState, Channel, ChannelKind, Dm, Edit, FileEntry, FileRef,
    Group, InviteInfo, Item, Member, MemberInfo, MemberName, Message, Reaction, ReactionCount,
    Role, Skin, Sound,
};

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
    // 17: a member an admin marked as a program. It belongs to the
    // membership, like a role: leaving, being removed and joining again
    // all end it.
    r#"
ALTER TABLE users ADD COLUMN bot INTEGER NOT NULL DEFAULT 0;
"#,
    // 18: who marked a bot and when (`bot_by` is a member's id, or the id
    // of the admin whose invite let the bot in), and invites that mark
    // whoever joins by them. An older binary would take such an invite
    // for a plain one; it knows fewer migrations and refuses this.
    r#"
ALTER TABLE users   ADD COLUMN bot_by TEXT;
ALTER TABLE users   ADD COLUMN bot_at INTEGER;
ALTER TABLE invites ADD COLUMN bot    INTEGER NOT NULL DEFAULT 0;
"#,
    // 19: the panels kept at the top of a channel (feature `kept`), one
    // per bot and channel, at most `proto::panel::MAX_KEPT` a channel.
    // A row ends with its message, its panel, the bot's mark, the bot's
    // membership and the channel (`prune_kept`).
    r#"
CREATE TABLE kept (
    channel_id TEXT NOT NULL,
    bot        TEXT NOT NULL,
    msg_id     TEXT NOT NULL,
    by_user    TEXT NOT NULL,
    ts         INTEGER NOT NULL,
    PRIMARY KEY (channel_id, bot)
) WITHOUT ROWID;
CREATE INDEX kept_by_msg ON kept (msg_id);
CREATE INDEX kept_by_bot ON kept (bot);
"#,
    // 20: the list of commands a bot declared (feature `commands`), as it signed
    // it, one per bot. It goes with the mark: taking the mark away,
    // leaving and being removed delete it.
    r#"
CREATE TABLE bot_commands (
    user     TEXT PRIMARY KEY,
    ts       INTEGER NOT NULL,
    commands TEXT NOT NULL,
    sig      TEXT NOT NULL
) WITHOUT ROWID;
"#,
];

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

/// What an audited change was about is not there (any more). Returned from
/// inside the transaction, it undoes the log entry too.
#[derive(Debug)]
pub struct Gone(pub &'static str);

/// What became of someone who came with an invite.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admitted {
    /// The invite let nobody in; nothing changed.
    No,
    Member,
    /// In, and marked a bot, by an invite for one.
    Bot,
}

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
    let mut stmt =
        conn.prepare_cached("SELECT id, hash, name FROM files WHERE msg_id = ?1 ORDER BY rowid")?;
    let mut out = HashMap::new();
    for msg in msg_ids {
        let rows = stmt.query_map([msg], |r| {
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
        migrate(&mut conn, path, MIGRATIONS)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Bytes of all complete files, for the storage quota.
    pub fn storage_used(&self) -> Result<i64> {
        Ok(self
            .conn()
            .query_row("SELECT COALESCE(SUM(size), 0) FROM blobs", [], |r| r.get(0))?)
    }

    /// Bytes of the complete files that are `user`'s: uploaded and not yet
    /// attached, or attached by them, each file once. For their share of
    /// the room for files.
    pub fn storage_of(&self, user: &str) -> Result<i64> {
        Ok(self.conn().query_row(
            "SELECT COALESCE(SUM(b.size), 0) FROM blobs b
             WHERE b.hash IN (
                 SELECT hash FROM uploads WHERE user = ?1
                 UNION SELECT hash FROM files WHERE uploader = ?1
                 UNION SELECT thumb FROM files WHERE uploader = ?1 AND thumb IS NOT NULL)",
            [user],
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

    /// Existing channels with a file whose content or thumbnail this is. A
    /// row of a deleted channel must never authorise anything.
    pub fn channels_of_blob(&self, hash: &str) -> Result<Vec<String>> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(
            "SELECT DISTINCT f.channel_id FROM files f JOIN channels c ON c.id = f.channel_id
             WHERE f.hash = ?1 OR f.thumb = ?1",
        )?;
        Ok(stmt
            .query_map([hash], |r| r.get(0))?
            .collect::<Result<_, _>>()?)
    }

    /// The attachments that name `hash` in a channel that exists, newest
    /// first: their channel, and their name where `hash` is the file
    /// itself (`None` where it is the file's thumbnail).
    pub fn attachments_of_blob(&self, hash: &str) -> Result<Vec<(String, Option<String>)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(
            "SELECT f.channel_id, CASE WHEN f.hash = ?1 THEN f.name END
             FROM files f JOIN channels c ON c.id = f.channel_id
             WHERE f.hash = ?1 OR f.thumb = ?1
             ORDER BY f.ts DESC, f.id",
        )?;
        Ok(stmt
            .query_map([hash], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?)
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn()
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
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
            .query_row(
                &format!("SELECT {MEMBER_COLUMNS} FROM users WHERE id = ?1 AND status = 'member'"),
                [id],
                row_to_member,
            )
            .optional()?)
    }

    /// The list of commands `bot` declared, if it is a member marked a bot
    /// now and declared one.
    pub fn commands_of(&self, bot: &str) -> Result<Option<Declared>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT c.user, c.ts, c.commands, c.sig FROM bot_commands c
                 JOIN users u ON u.id = c.user
                 WHERE c.user = ?1 AND u.status = 'member' AND u.bot = 1",
                [bot],
                row_to_declared,
            )
            .optional()?)
    }

    /// The lists of every member marked a bot now, by id, from `after`
    /// on (exclusive), at most `limit`.
    pub fn declared_after(&self, after: &str, limit: usize) -> Result<Vec<Declared>> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(
            "SELECT c.user, c.ts, c.commands, c.sig FROM bot_commands c
             JOIN users u ON u.id = c.user
             WHERE c.user > ?1 AND u.status = 'member' AND u.bot = 1
             ORDER BY c.user LIMIT ?2",
        )?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = stmt.query_map(params![after, limit], row_to_declared)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Stores `bot`'s list, or with `None` takes it away; only while it is
    /// a member marked a bot.
    pub fn set_commands(&self, bot: &str, list: Option<(i64, &str, &str)>) -> Result<()> {
        let conn = self.conn();
        match list {
            None => {
                conn.execute("DELETE FROM bot_commands WHERE user = ?1", [bot])?;
            }
            Some((ts, commands, sig)) => {
                let stored = conn.execute(
                    "INSERT INTO bot_commands (user, ts, commands, sig)
                     SELECT id, ?2, ?3, ?4 FROM users
                     WHERE id = ?1 AND status = 'member' AND bot = 1
                     ON CONFLICT (user) DO UPDATE SET
                         ts = excluded.ts, commands = excluded.commands, sig = excluded.sig",
                    params![bot, ts, commands, sig],
                )?;
                if stored == 0 {
                    return Err(Gone("Member").into());
                }
            }
        }
        Ok(())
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
        let mut stmt = conn.prepare("SELECT name, status FROM users WHERE id = ?1")?;
        let mut out = Vec::new();
        for id in ids {
            let row = stmt
                .query_row([id], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))
                .optional()?;
            if let Some((name, status)) = row {
                out.push(MemberName {
                    id: id.clone(),
                    name,
                    gone: status != "member",
                });
            }
        }
        Ok(out)
    }

    pub fn users(&self) -> Result<Vec<Member>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!(
            "SELECT {MEMBER_COLUMNS} FROM users WHERE status = 'member' ORDER BY joined_at"
        ))?;
        let rows = stmt.query_map([], row_to_member)?;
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
    ///
    /// An invite for a bot also marks whoever it lets in as one, stated by
    /// the admin who made it, and writes that to the audit log, unsigned
    /// and under the newcomer's id, in the same transaction: nobody is in
    /// by such an invite without the mark, or marked without the entry.
    /// `only_bot`: an invite that is not for a bot lets nobody in (an open
    /// server, which needs no invite, honours only those).
    pub fn admit_invited(
        &self,
        id: &str,
        name: &str,
        code: &str,
        only_bot: bool,
    ) -> Result<Admitted> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let Some((maker, bot)) = redeem_invite(&tx, code, only_bot)? else {
            return Ok(Admitted::No);
        };
        admit_user(&tx, id, name, Some(code))?;
        if bot {
            let at = now_ms();
            tx.execute(
                "UPDATE users SET bot = 1, bot_by = ?2, bot_at = ?3 WHERE id = ?1",
                params![id, maker, at],
            )?;
            let act = serde_json::json!({
                "k": "bot_join", "user": id, "by": maker, "invite": code,
            })
            .to_string();
            tx.execute(
                "INSERT INTO audit_log (id, actor, ts, at, act, sig, scope)
                 VALUES (?1, ?2, ?3, ?3, ?4, NULL, NULL)",
                params![crate::auth::random_hex::<16>(), id, at, act],
            )?;
        }
        tx.commit()?;
        Ok(if bot { Admitted::Bot } else { Admitted::Member })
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
        tx.execute(
            "UPDATE users SET avatar = ?2 WHERE id = ?1",
            rusqlite::params![user, hash],
        )?;
        drop_unused_files(&tx)?;
        tx.commit()?;
        Ok(true)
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
        let mut stmt = conn.prepare(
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
            conn.prepare("SELECT id, name, color, role, file FROM sounds ORDER BY pos")?;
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
        set_owner(&tx, id)?;
        tx.commit()?;
        Ok(true)
    }

    /// What moderators may know about how someone got here.
    pub fn member_info(&self, id: &str) -> Result<Option<MemberInfo>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT u.id, u.name, u.status, u.joined_at, u.invite, i.created_by
                 FROM users u LEFT JOIN invites i ON i.code = u.invite WHERE u.id = ?1",
                [id],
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
        let inserted = tx.execute(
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
        if inserted == 0 {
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
    /// how many unread messages ping them.
    pub fn channels(&self, user: &str) -> Result<Vec<Channel>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!(
            "SELECT {CHANNEL_COLUMNS} FROM channels c
             LEFT JOIN read_state rs ON rs.user = ?1 AND rs.channel = c.id
             WHERE c.kind != 'dm' ORDER BY c.position, c.created_at"
        ))?;
        let rows = stmt.query_map([user], row_to_channel)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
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
            .query_row("SELECT dm_policy FROM users WHERE id = ?1", [user], |r| {
                r.get(0)
            })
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
        let mut stmt = conn.prepare("SELECT id, name, color FROM groups ORDER BY name")?;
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
            .query_row(
                "SELECT seq FROM read_state WHERE user = ?1 AND channel = ?2",
                [user, channel],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Remembers how far `user` has read `channel`. It only moves forward,
    /// and not past what exists in that channel: the newest message of the
    /// whole server is nothing a member is told. Returns where it stands,
    /// and whether it moved (or was set for the first time).
    pub fn set_read(&self, user: &str, channel: &str, seq: i64) -> Result<(i64, bool)> {
        let conn = self.conn();
        // Nothing is written where the mark would not move.
        let changed = conn.execute(
            "INSERT INTO read_state (user, channel, seq)
             VALUES (?1, ?2, MIN(?3, (SELECT COALESCE(MAX(seq), 0) FROM messages
                                      WHERE channel_id = ?2)))
             ON CONFLICT (user, channel) DO UPDATE SET seq = excluded.seq
                 WHERE excluded.seq > seq",
            params![user, channel, seq.max(0)],
        )?;
        let now = conn.query_row(
            "SELECT seq FROM read_state WHERE user = ?1 AND channel = ?2",
            [user, channel],
            |r| r.get(0),
        )?;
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
        let mut stmt = conn.prepare("SELECT scope, level FROM notify_prefs WHERE user = ?1")?;
        let rows = stmt.query_map([user], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn insert_channel(&self, id: &str, name: &str, kind: ChannelKind) -> Result<Channel> {
        insert_channel(&self.conn(), id, name, kind)
    }

    pub fn insert_message(&self, new: &NewMessage<'_>) -> Result<InsertMessage> {
        let at = now_ms();
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let res = tx.execute(
            "INSERT INTO messages
                 (id, channel_id, author, content, ts, at, sig, meta, reply_to, mention_all)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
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
            ],
        );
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
            tx.execute(
                "INSERT OR IGNORE INTO mentions (user, channel, seq) VALUES (?1, ?2, ?3)",
                params![user, new.channel, seq],
            )?;
        }
        if !add_files(&tx, new.files, new.author)? {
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
    /// messages exist beyond the page.
    pub fn history(
        &self,
        channel: &str,
        page: Page,
        limit: u32,
        me: &str,
    ) -> Result<(Vec<Message>, bool, bool)> {
        let conn = self.conn();
        // `newest`: whether the rows come back newest first.
        let fetch = |cmp: &str, newest: bool, seq: i64, limit: u32| -> Result<Vec<Message>> {
            let order = if newest { "DESC" } else { "ASC" };
            let mut stmt = conn.prepare_cached(&format!(
                "SELECT {MESSAGE_COLUMNS} FROM messages
                 WHERE channel_id = ?1 AND seq {cmp} ?2 AND del_ts IS NULL
                 ORDER BY seq {order} LIMIT ?3"
            ))?;
            let rows = stmt.query_map(params![channel, seq, limit], row_to_message)?;
            let mut out: Vec<Message> = rows.collect::<rusqlite::Result<_>>()?;
            if newest {
                out.reverse();
            }
            Ok(out)
        };
        let mut messages = match page {
            Page::Newest => fetch("<", true, i64::MAX, limit)?,
            Page::Before(seq) => fetch("<", true, seq, limit)?,
            Page::After(seq) => fetch(">", false, seq, limit)?,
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
                     WHERE channel_id = ?1 AND seq {cmp} ?2 AND del_ts IS NULL)"
                ),
                params![channel, seq],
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
    /// nothing there (deleted, or never existed).
    pub fn messages_by_ids(
        &self,
        channel: &str,
        ids: &[String],
        me: &str,
    ) -> Result<(Vec<Message>, Vec<String>)> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT {MESSAGE_COLUMNS} FROM messages
             WHERE id = ?1 AND channel_id = ?2 AND del_ts IS NULL"
        ))?;
        let mut found = Vec::new();
        let mut gone = Vec::new();
        for id in ids {
            match stmt
                .query_row([id.as_str(), channel], row_to_message)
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
            .query_row(
                "SELECT seq, channel_id, author, edit_ts, reply_to, meta FROM messages
                 WHERE id = ?1 AND del_ts IS NULL",
                [id],
                |r| {
                    Ok(MessageRef {
                        seq: r.get(0)?,
                        channel: r.get(1)?,
                        author: r.get(2)?,
                        edit_ts: r.get(3)?,
                        reply_to: r.get(4)?,
                        meta: r.get(5)?,
                    })
                },
            )
            .optional()?)
    }

    /// The messages whose panels are kept at the top of `channel`, the one
    /// kept first first, as `me` reads them. Only rows that still hold: a
    /// message not deleted, in that channel, by a member marked a bot now.
    pub fn kept_messages(&self, channel: &str, me: &str) -> Result<Vec<Message>> {
        let conn = self.conn();
        let cols = MESSAGE_COLUMNS
            .split(", ")
            .map(|c| format!("m.{c}"))
            .collect::<Vec<_>>()
            .join(", ");
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT {cols} FROM kept k
             JOIN messages m ON m.id = k.msg_id AND m.channel_id = k.channel_id
                 AND m.author = k.bot AND m.del_ts IS NULL
             JOIN users u ON u.id = k.bot AND u.bot = 1 AND u.status = 'member'
             WHERE k.channel_id = ?1
             ORDER BY k.ts, k.bot LIMIT ?2"
        ))?;
        let most = i64::try_from(schatter_proto::panel::MAX_KEPT).unwrap_or(i64::MAX);
        let mut messages = stmt
            .query_map(params![channel, most], row_to_message)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        attach_reader_view(&conn, &mut messages, me)?;
        Ok(messages)
    }

    /// What is kept at the top of `channel`, as `(bot, msg)`, the one kept
    /// first first; rows that no longer hold are let go on the way.
    pub fn kept_rows(&self, channel: &str) -> Result<Vec<(String, String)>> {
        kept_rows(&self.conn(), channel)
    }

    /// Lets go of whatever keeps `msg`: an edit took its panel away.
    /// Whether anything was kept.
    pub fn unkeep_message(&self, msg: &str) -> Result<bool> {
        Ok(self
            .conn()
            .execute("DELETE FROM kept WHERE msg_id = ?1", [msg])?
            > 0)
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
        tx.execute("DELETE FROM uploads WHERE ts < ?1", [before])?;
        let gone = unused_blobs(&tx)?;
        tx.commit()?;
        Ok(gone)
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

    /// Whether there is an invite with this code, used up or not.
    pub fn invite_exists(&self, code: &str) -> Result<bool> {
        Ok(self
            .conn()
            .query_row("SELECT 1 FROM invites WHERE code = ?1", [code], |_| Ok(()))
            .optional()?
            .is_some())
    }

    /// The invites: those that still work first, then newest first; at most
    /// [`crate::proto::MAX_LIST`].
    pub fn invites(&self) -> Result<Vec<InviteInfo>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT code, created_by, created_at, max_uses, uses, expires_at, bot = 1
             FROM invites
             ORDER BY ((max_uses IS NULL OR uses < max_uses)
                       AND (expires_at IS NULL OR expires_at > ?2)) DESC,
                      created_at DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![crate::proto::MAX_LIST as i64, now_ms()], |r| {
            Ok(InviteInfo {
                code: r.get(0)?,
                created_by: r.get(1)?,
                created_at: r.get(2)?,
                max_uses: r.get(3)?,
                uses: r.get(4)?,
                expires_at: r.get(5)?,
                bot: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// How many invites `user` made that someone could still join with.
    pub fn live_invites_by(&self, user: &str) -> Result<usize> {
        self.count_live_invites(user, false)
    }

    /// How many of those are for bots.
    pub fn live_bot_invites_by(&self, user: &str) -> Result<usize> {
        self.count_live_invites(user, true)
    }

    fn count_live_invites(&self, user: &str, only_bot: bool) -> Result<usize> {
        let n: i64 = self.conn().query_row(
            "SELECT COUNT(*) FROM invites
             WHERE created_by = ?1
               AND (max_uses IS NULL OR uses < max_uses)
               AND (expires_at IS NULL OR expires_at > ?2)
               AND (bot = 1 OR NOT ?3)",
            params![user, now_ms(), only_bot],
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
    let n = conn.execute(
        "UPDATE users SET
           text_bytes = (CASE WHEN text_day >= ?2 THEN text_bytes ELSE 0 END) + ?3,
           text_day = MAX(text_day, ?2)
         WHERE id = ?1
           AND (CASE WHEN text_day >= ?2 THEN text_bytes ELSE 0 END) + ?3 <= ?4",
        params![user, day, bytes, max],
    )?;
    Ok(n > 0)
}

fn row_to_declared(r: &rusqlite::Row<'_>) -> rusqlite::Result<Declared> {
    Ok(Declared {
        bot: r.get(0)?,
        ts: r.get(1)?,
        commands: r.get(2)?,
        sig: r.get(3)?,
    })
}

/// Makes `id` a member, for the first time or again; see [`Db::admit_user`].
fn admit_user(conn: &Connection, id: &str, name: &str, invite: Option<&str>) -> Result<()> {
    conn.execute(
        "INSERT INTO users (id, name, role, joined_at, invite)
         VALUES (?1, ?2, 'member', ?3, ?4)
         ON CONFLICT (id) DO UPDATE SET
             name = excluded.name, role = 'member', status = 'member',
             bot = 0, bot_by = NULL, bot_at = NULL,
             muted_until = CASE WHEN muted_until > ?3 THEN muted_until END,
             joined_at = excluded.joined_at, invite = excluded.invite",
        params![id, name, now_ms(), invite],
    )?;
    Ok(())
}

/// Consumes one use of an invite. Returns who made it and whether it is
/// for a bot, if it was valid: not used up, not expired, and made by
/// someone who may make it now. An invite stands for its maker, so it
/// lets in only while they could make it again: a member and not timed
/// out, and a moderator or above unless the server lets members invite;
/// an admin or the owner, for an invite for a bot. Taking that right away
/// shuts the doors they opened; giving it back opens them again.
fn redeem_invite(conn: &Connection, code: &str, only_bot: bool) -> Result<Option<(String, bool)>> {
    let n = conn.execute(
        "UPDATE invites SET uses = uses + 1
         WHERE code = ?1
           AND (max_uses IS NULL OR uses < max_uses)
           AND (expires_at IS NULL OR expires_at > ?2)
           AND (bot = 1 OR NOT ?3)
           AND EXISTS (
               SELECT 1 FROM users u
               WHERE u.id = invites.created_by
                 AND u.status = 'member'
                 AND (u.muted_until IS NULL OR u.muted_until <= ?2)
                 AND (CASE WHEN invites.bot = 1 THEN u.role IN ('admin', 'owner')
                      ELSE (u.role IN ('mod', 'admin', 'owner')
                            OR (SELECT value FROM meta WHERE key = 'invites_by') = 'member')
                      END))",
        params![code, now_ms(), only_bot],
    )?;
    if n == 0 {
        return Ok(None);
    }
    Ok(Some(conn.query_row(
        "SELECT created_by, bot = 1 FROM invites WHERE code = ?1",
        [code],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?))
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

/// Stores the attachments of a message and drops the uploads they came from.
/// `false`: an upload was used by another message first; nothing is stored
/// for good until the caller commits, so it must not.
pub fn add_files(tx: &Connection, rows: &[FileRow], user: &str) -> Result<bool> {
    for f in rows {
        // The row that proves the member holds the upload backs one
        // attachment; losing a race for it undoes the whole message.
        for hash in std::iter::once(f.hash).chain(f.thumb) {
            let n = tx.execute(
                "DELETE FROM uploads WHERE user = ?1 AND hash = ?2",
                [user, hash],
            )?;
            if n != 1 {
                return Ok(false);
            }
        }
        tx.execute(
            "INSERT INTO files (id, channel_id, folder, name, hash, thumb, size, uploader, ts, msg_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![f.id, f.channel, f.folder, f.name, f.hash, f.thumb, f.size, f.uploader, f.ts, f.msg],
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
    // Most messages carry no file, and then no blob lost its last use.
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    for (id, hash) in rows {
        if !keep.contains(&hash.as_str()) {
            tx.execute("DELETE FROM files WHERE id = ?1", [id])?;
        }
    }
    unused_blobs(tx)
}

const FILE_ENTRY: &str = "SELECT f.id, f.channel_id, f.folder, f.name, f.hash, f.thumb, f.size,
        b.mime, f.uploader, f.ts, f.msg_id
    FROM files f JOIN blobs b ON b.hash = f.hash";

fn file_entry(r: &rusqlite::Row<'_>) -> rusqlite::Result<FileEntry> {
    Ok(FileEntry {
        id: r.get(0)?,
        channel: r.get(1)?,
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
    tx.execute("DELETE FROM files WHERE id = ?1", [id])?;
    unused_blobs(tx)
}

/// Removes every attachment of a channel; like [`drop_files_of_message`].
pub fn drop_files_of_channel(tx: &Connection, channel: &str) -> Result<Vec<String>> {
    tx.execute("DELETE FROM files WHERE channel_id = ?1", [channel])?;
    unused_blobs(tx)
}

/// Deletes the `blobs` rows nothing names any more and returns their
/// hashes, for the caller to unlink after the commit.
pub fn unused_blobs(tx: &Connection) -> Result<Vec<String>> {
    let mut stmt = tx.prepare(
        "DELETE FROM blobs
         WHERE hash NOT IN (SELECT hash FROM files)
           AND hash NOT IN (SELECT thumb FROM files WHERE thumb IS NOT NULL)
           AND hash NOT IN (SELECT hash FROM uploads)
         RETURNING hash",
    )?;
    let hashes = stmt.query_map([], |r| r.get(0))?;
    Ok(hashes.collect::<rusqlite::Result<_>>()?)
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
    // A bot holds no role: one marked since the caller looked is not
    // given one.
    let given = conn.execute(
        "UPDATE users SET role = ?2 WHERE id = ?1 AND bot = 0",
        [id, role.as_str()],
    )?;
    if given == 0 {
        return Err(Gone("Member").into());
    }
    Ok(())
}

/// Marks the member `id` as a program, stated by `by`, or as one no
/// longer (`by` is then not kept). Only a member who holds no role is
/// marked; one who got a role in the meantime, or left, is not there to
/// mark, and the audit entry goes with them.
pub fn set_user_bot(conn: &Connection, id: &str, on: bool, by: &str) -> Result<()> {
    let marked = conn.execute(
        "UPDATE users SET bot = ?2,
             bot_by = CASE WHEN ?2 THEN ?3 END, bot_at = CASE WHEN ?2 THEN ?4 END
         WHERE id = ?1 AND status = 'member' AND role = 'member'",
        params![id, on, by, now_ms()],
    )?;
    if marked == 0 {
        return Err(Gone("Member").into());
    }
    // A bot's commands go with the mark.
    if !on {
        conn.execute("DELETE FROM bot_commands WHERE user = ?1", [id])?;
    }
    // A panel is kept only while its author is a bot.
    conn.execute("DELETE FROM kept WHERE bot = ?1", [id])?;
    Ok(())
}

/// A bot's list of commands as it signed it: when, what, the signature.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Declared {
    pub bot: String,
    pub ts: i64,
    pub commands: String,
    pub sig: String,
}

/// Marks a member as gone (`left`, later `kicked` or `banned`). The row
/// stays, old messages need its name; any role is given up, and so is the
/// mark of a bot.
pub fn set_user_gone(conn: &Connection, id: &str, status: &str) -> Result<()> {
    conn.execute(
        "UPDATE users SET status = ?2, role = 'member', bot = 0, bot_by = NULL, bot_at = NULL
         WHERE id = ?1",
        [id, status],
    )?;
    conn.execute("DELETE FROM bot_commands WHERE user = ?1", [id])?;
    conn.execute("DELETE FROM group_members WHERE user = ?1", [id])?;
    conn.execute("DELETE FROM kept WHERE bot = ?1", [id])?;
    // They are taken off every access list, or coming back would put them
    // into the private channels again. A list that names nobody else is
    // left to the admins: with no entry it would be no list, and the
    // channel open to everyone.
    let subject = format!("u:{id}");
    conn.execute(
        "INSERT OR IGNORE INTO channel_acl (channel, perm, subject)
         SELECT a.channel, a.perm, 'r:admin' FROM channel_acl a
         WHERE a.subject = ?1 AND NOT EXISTS
             (SELECT 1 FROM channel_acl b
              WHERE b.channel = a.channel AND b.perm = a.perm AND b.subject != ?1)",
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
    }
    Ok(())
}

/// A new owner; whoever was owner before becomes an admin.
pub fn set_owner(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("UPDATE users SET role = 'admin' WHERE role = 'owner'", [])?;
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
) -> Result<()> {
    conn.execute(
        "INSERT INTO bans (user, banned_by, at, until, reason) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (user) DO UPDATE SET banned_by = excluded.banned_by, at = excluded.at,
             until = excluded.until, reason = excluded.reason",
        params![user, by, now_ms(), until, reason],
    )?;
    set_user_gone(conn, user, "banned")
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
    conn.execute("DELETE FROM kept WHERE msg_id = ?1", [id])?;
    conn.execute(
        "DELETE FROM mentions WHERE (channel, seq) IN
             (SELECT channel_id, seq FROM messages WHERE id = ?1)",
        [id],
    )?;
    drop_files_of_message(conn, id, &[])
}

/// What is kept at the top of `channel`, as `(bot, msg)`, once rows that no
/// longer hold are let go (`prune_kept`).
pub fn kept_rows(conn: &Connection, channel: &str) -> Result<Vec<(String, String)>> {
    prune_kept(conn, channel)?;
    let mut stmt =
        conn.prepare_cached("SELECT bot, msg_id FROM kept WHERE channel_id = ?1 ORDER BY ts, bot")?;
    let rows = stmt
        .query_map([channel], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Lets go of the rows of `channel` that no longer hold: their message is
/// deleted or elsewhere, or its author is no longer a bot or a member.
/// Every way that ends one also deletes its row; this is the net under
/// them.
fn prune_kept(conn: &Connection, channel: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM kept WHERE channel_id = ?1 AND NOT EXISTS (
             SELECT 1 FROM messages m JOIN users u ON u.id = m.author
             WHERE m.id = kept.msg_id AND m.channel_id = kept.channel_id
               AND m.author = kept.bot AND m.del_ts IS NULL
               AND u.bot = 1 AND u.status = 'member')",
        [channel],
    )?;
    Ok(())
}

/// Keeps `msg` of `bot` at the top of `channel`, in the place of what that
/// bot had kept there.
pub fn keep(
    conn: &Connection,
    channel: &str,
    bot: &str,
    msg: &str,
    by: &str,
    ts: i64,
) -> Result<()> {
    conn.execute(
        "INSERT INTO kept (channel_id, bot, msg_id, by_user, ts) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (channel_id, bot) DO UPDATE SET
             msg_id = excluded.msg_id, by_user = excluded.by_user, ts = excluded.ts",
        params![channel, bot, msg, by, ts],
    )?;
    Ok(())
}

/// Lets go of `msg` at the top of `channel`. Fails with [`Gone`] if it is
/// not kept there (any more): two who let go at once must not both log it.
pub fn unkeep(conn: &Connection, channel: &str, msg: &str) -> Result<()> {
    if conn.execute(
        "DELETE FROM kept WHERE channel_id = ?1 AND msg_id = ?2",
        [channel, msg],
    )? == 0
    {
        return Err(Gone("Kept panel").into());
    }
    Ok(())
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
    conn.execute(
        &format!("DELETE FROM files WHERE msg_id IN ({})", theirs("m.id")),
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
    conn.execute(
        "DELETE FROM kept WHERE bot = ?1
             AND msg_id IN (SELECT id FROM messages WHERE author = ?1 AND del_ts IS NOT NULL)",
        [user],
    )?;
    Ok(Purge {
        since_seq,
        more,
        purged,
        gone: unused_blobs(conn)?,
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

/// Fails with [`Gone`] if there is none (any more): two who revoke the same
/// invite at once must not both log having done it.
pub fn delete_invite(conn: &Connection, code: &str) -> Result<()> {
    if conn.execute("DELETE FROM invites WHERE code = ?1", [code])? == 0 {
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
    conn.execute("DELETE FROM kept WHERE channel_id = ?1", [id])?;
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

/// An invite for a bot: one use, until `expires_at`; whoever is let in by
/// it is marked a bot (see [`Db::admit_invited`]).
pub fn insert_bot_invite(
    conn: &Connection,
    code: &str,
    created_by: &str,
    expires_at: i64,
) -> Result<()> {
    conn.execute(
        "INSERT INTO invites (code, created_by, created_at, max_uses, expires_at, bot)
         VALUES (?1, ?2, ?3, 1, ?4, 1)",
        params![code, created_by, now_ms(), expires_at],
    )?;
    Ok(())
}

/// Brings the schema up to the newest version this binary knows.
fn migrate(conn: &mut Connection, path: Option<&Path>, migrations: &[&str]) -> Result<()> {
    let version = conn.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))? as usize;
    let latest = migrations.len();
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
      WHERE items.id = users.worn AND items.user = users.id), bot, bot_by, bot_at";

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
        .query_row(
            "SELECT id, tier, seed, heat FROM items WHERE id = ?1 AND user = ?2",
            [id, user],
            item_columns,
        )
        .optional()?
        .flatten())
}

/// The id of the item `user` wears, if it is an item of theirs: what
/// `users.worn` names may be gone, or no item.
// The server never writes more rows for a member than `ready` lists
// (`open_case`), so what is worn is always among the items they were told.
fn worn_of(conn: &Connection, user: &str) -> Result<Option<String>> {
    let worn: Option<String> = conn
        .query_row("SELECT worn FROM users WHERE id = ?1", [user], |r| r.get(0))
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
        .query_row(
            "SELECT cases, case_ms, case_day, case_today FROM users WHERE id = ?1",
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
        bot: r.get(8)?,
        bot_by: r.get(9)?,
        bot_at: r.get(10)?,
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
/// reader `?1`.
const CHANNEL_COLUMNS: &str = "c.id, c.name, c.kind, c.position,
    COALESCE((SELECT MAX(seq) FROM messages m
              WHERE m.channel_id = c.id AND m.del_ts IS NULL), 0),
    rs.seq,
    (SELECT COUNT(*) FROM mentions mn
      WHERE mn.user = ?1 AND mn.channel = c.id AND mn.seq > COALESCE(rs.seq, 0))
    + (SELECT COUNT(*) FROM messages m
        WHERE m.channel_id = c.id AND m.mention_all = 1 AND m.del_ts IS NULL
          AND m.author != ?1 AND m.seq > COALESCE(rs.seq, 0)),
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
            let c = db.channels(user).unwrap().remove(0);
            (c.read_seq, c.mentions)
        };
        // Never read: no position yet. The author is not pinged by their own @all.
        assert_eq!(of("v"), (None, 2));
        assert_eq!(of("u"), (None, 0));
        assert_eq!(of("w"), (None, 1));
        let (page, _, _) = db.history("c", Page::Newest, 10, "v").unwrap();
        assert_eq!(
            page.iter().map(|m| m.ping).collect::<Vec<_>>(),
            [false, true, true]
        );
        let (page, _, _) = db.history("c", Page::Newest, 10, "u").unwrap();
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
        let (page, more, newer) = db.history("c", Page::Newest, 3, "u").unwrap();
        assert!(more && !newer);
        assert_eq!(
            page.iter().map(|m| m.content.as_str()).collect::<Vec<_>>(),
            ["m4", "m5", "m6"]
        );
        let (page, more, newer) = db.history("c", Page::Before(page[0].seq), 10, "u").unwrap();
        assert!(!more && newer);
        assert_eq!(page.len(), 4);
        assert_eq!(page[0].content, "m0");
        // Around the fourth message, and on from there.
        let (page, more, newer) = db.history("c", Page::Around(4), 4, "u").unwrap();
        let texts = |page: &[Message]| page.iter().map(|m| m.content.clone()).collect::<Vec<_>>();
        assert_eq!(texts(&page), ["m1", "m2", "m3", "m4", "m5"]);
        assert!(more && newer);
        let (page, _, newer) = db.history("c", Page::After(page[4].seq), 10, "u").unwrap();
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
        let (page, _, _) = db.history("c", Page::Newest, 1, "u").unwrap();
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
        assert_eq!(unused_blobs(&tx).unwrap(), ["D"]);
        let left: i64 = tx
            .query_row("SELECT COUNT(*) FROM blobs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 3);
    }

    #[test]
    fn channels_of_blob_names_only_channels_that_exist() {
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
        assert_eq!(db.channels_of_blob("H").unwrap(), ["live"]);
        assert_eq!(db.channels_of_blob("T").unwrap(), ["live"]);
        conn_delete(&db);
        assert!(db.channels_of_blob("H").unwrap().is_empty());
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
        let first = db.audited(&audit_entry("r1"), |tx| delete_invite(tx, "code"));
        assert!(first.unwrap().is_some());
        let second = db.audited(&audit_entry("r2"), |tx| delete_invite(tx, "code"));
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
        set_user_gone(&db.conn(), "u", "left").unwrap();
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
        assert_ne!(
            db.admit_invited("a", "A", "once", false).unwrap(),
            Admitted::No
        );
        assert_eq!(
            db.admit_invited("b", "B", "once", false).unwrap(),
            Admitted::No
        );

        insert_invite(&db.conn(), "expired", "u", None, Some(now_ms() - 1)).unwrap();
        assert_eq!(
            db.admit_invited("b", "B", "expired", false).unwrap(),
            Admitted::No
        );

        insert_invite(&db.conn(), "forever", "u", None, None).unwrap();
        assert_ne!(
            db.admit_invited("b", "B", "forever", false).unwrap(),
            Admitted::No
        );
        assert_ne!(
            db.admit_invited("c", "C", "forever", false).unwrap(),
            Admitted::No
        );
        assert_eq!(
            db.admit_invited("d", "D", "nope", false).unwrap(),
            Admitted::No
        );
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
        assert_eq!(
            db.admit_invited("a", "A", "mias", false).unwrap(),
            Admitted::No
        );
        db.set_meta("invites_by", "member").unwrap();
        assert_ne!(
            db.admit_invited("a", "A", "mias", false).unwrap(),
            Admitted::No
        );
        // Timed out: the invite waits ...
        set_muted_until(&db.conn(), "m", Some(now_ms() + 60_000)).unwrap();
        assert_eq!(
            db.admit_invited("b", "B", "mias", false).unwrap(),
            Admitted::No
        );
        assert!(db.user("b").unwrap().is_none());
        assert_eq!(uses("mias"), 1);
        // ... until the timeout is over.
        set_muted_until(&db.conn(), "m", Some(now_ms() - 1)).unwrap();
        assert_ne!(
            db.admit_invited("b", "B", "mias", false).unwrap(),
            Admitted::No
        );
        // A maker who is gone opens nothing.
        set_user_gone(&db.conn(), "m", "left").unwrap();
        insert_invite(&db.conn(), "after", "m", None, None).unwrap();
        assert_eq!(
            db.admit_invited("c", "C", "after", false).unwrap(),
            Admitted::No
        );
        assert_eq!(uses("after"), 0);
    }

    #[test]
    fn an_invite_for_a_bot_marks_once_and_only_while_an_admin_made_it() {
        let db = Db::in_memory().unwrap();
        db.admit_user("a", "Ada", None).unwrap();
        set_user_role(&db.conn(), "a", Role::Admin).unwrap();
        let soon = now_ms() + 60_000;
        insert_bot_invite(&db.conn(), "bot1", "a", soon).unwrap();
        insert_invite(&db.conn(), "plain", "a", None, None).unwrap();
        // An open server takes only invites for bots.
        assert_eq!(
            db.admit_invited("p", "P", "plain", true).unwrap(),
            Admitted::No
        );
        assert_eq!(
            db.admit_invited("b", "B", "bot1", true).unwrap(),
            Admitted::Bot
        );
        let bot = db.user("b").unwrap().unwrap();
        assert!(bot.bot);
        assert_eq!(bot.role, Role::Member);
        assert_eq!(bot.bot_by.as_deref(), Some("a"));
        let (actor, act) = db
            .conn()
            .query_row(
                "SELECT actor, act FROM audit_log WHERE act LIKE '%bot_join%'",
                [],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .unwrap();
        assert_eq!(actor, "b");
        assert!(act.contains("\"by\":\"a\""));
        // One use.
        assert_eq!(
            db.admit_invited("c", "C", "bot1", false).unwrap(),
            Admitted::No
        );
        // A maker who is no longer an admin lets no bot in, though a
        // moderator could make a plain invite.
        insert_bot_invite(&db.conn(), "bot2", "a", soon).unwrap();
        set_user_role(&db.conn(), "a", Role::Mod).unwrap();
        assert_eq!(
            db.admit_invited("d", "D", "bot2", false).unwrap(),
            Admitted::No
        );
        assert!(db.user("d").unwrap().is_none());
        // Leaving ends the mark and forgets who stated it.
        set_user_gone(&db.conn(), "b", "left").unwrap();
        db.admit_user("b", "B", None).unwrap();
        let back = db.user("b").unwrap().unwrap();
        assert!(!back.bot && back.bot_by.is_none() && back.bot_at.is_none());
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
        let page = db.history("c", Page::Newest, 50, "a").unwrap();
        assert_eq!((page.0.len(), page.1, page.2), (1, false, false));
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
