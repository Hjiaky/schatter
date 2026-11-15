//! SQLite persistence. One file, no external database to run.

use std::path::Path;
use std::sync::Mutex;

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};

use crate::proto::{Channel, ChannelKind, Member, Message, Role};

pub struct Db {
    conn: Mutex<Connection>,
}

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

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub enum InsertMessage {
    Inserted(Message),
    DuplicateId,
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)
            .with_context(|| format!("opening database {}", path.display()))?;
        Self::init(conn)
    }

    #[cfg(test)]
    pub fn in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.execute_batch(SCHEMA)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    // ---- meta ----

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn()
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
            .optional()?)
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn().execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    pub fn delete_meta(&self, key: &str) -> Result<()> {
        self.conn()
            .execute("DELETE FROM meta WHERE key = ?1", [key])?;
        Ok(())
    }

    // ---- users ----

    pub fn user(&self, id: &str) -> Result<Option<Member>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT id, name, role FROM users WHERE id = ?1",
                [id],
                row_to_member,
            )
            .optional()?)
    }

    pub fn users(&self) -> Result<Vec<Member>> {
        let conn = self.conn();
        let mut stmt = conn.prepare("SELECT id, name, role FROM users ORDER BY joined_at")?;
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

    pub fn insert_user(&self, id: &str, name: &str, role: Role) -> Result<()> {
        self.conn().execute(
            "INSERT INTO users (id, name, role, joined_at) VALUES (?1, ?2, ?3, ?4)",
            params![id, name, role.as_str(), now_ms()],
        )?;
        Ok(())
    }

    pub fn set_user_name(&self, id: &str, name: &str) -> Result<()> {
        self.conn()
            .execute("UPDATE users SET name = ?2 WHERE id = ?1", [id, name])?;
        Ok(())
    }

    pub fn set_user_role(&self, id: &str, role: Role) -> Result<()> {
        self.conn().execute(
            "UPDATE users SET role = ?2 WHERE id = ?1",
            [id, role.as_str()],
        )?;
        Ok(())
    }

    // ---- channels ----

    pub fn channels(&self) -> Result<Vec<Channel>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT c.id, c.name, c.kind, c.position,
                    COALESCE((SELECT MAX(seq) FROM messages m WHERE m.channel_id = c.id), 0)
             FROM channels c ORDER BY c.position, c.created_at",
        )?;
        let rows = stmt.query_map([], row_to_channel)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn channel(&self, id: &str) -> Result<Option<Channel>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT c.id, c.name, c.kind, c.position,
                        COALESCE((SELECT MAX(seq) FROM messages m WHERE m.channel_id = c.id), 0)
                 FROM channels c WHERE c.id = ?1",
                [id],
                row_to_channel,
            )
            .optional()?)
    }

    pub fn insert_channel(&self, id: &str, name: &str, kind: ChannelKind) -> Result<Channel> {
        let conn = self.conn();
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
        })
    }

    /// Deletes a channel and its messages. Returns whether it existed.
    pub fn delete_channel(&self, id: &str) -> Result<bool> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM messages WHERE channel_id = ?1", [id])?;
        let n = tx.execute("DELETE FROM channels WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(n > 0)
    }

    // ---- messages ----

    pub fn insert_message(
        &self,
        id: &str,
        channel: &str,
        author: &str,
        content: &str,
        ts: i64,
        sig: &str,
    ) -> Result<InsertMessage> {
        let at = now_ms();
        let conn = self.conn();
        let res = conn.execute(
            "INSERT INTO messages (id, channel_id, author, content, ts, at, sig)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id, channel, author, content, ts, at, sig],
        );
        match res {
            Ok(_) => Ok(InsertMessage::Inserted(Message {
                seq: conn.last_insert_rowid(),
                id: id.to_owned(),
                channel: channel.to_owned(),
                author: author.to_owned(),
                content: content.to_owned(),
                ts,
                at,
                sig: sig.to_owned(),
            })),
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                Ok(InsertMessage::DuplicateId)
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Up to `limit` messages older than `before` (or the newest ones), in
    /// ascending order, plus whether even older messages exist.
    pub fn history(
        &self,
        channel: &str,
        before: Option<i64>,
        limit: u32,
    ) -> Result<(Vec<Message>, bool)> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT seq, id, channel_id, author, content, ts, at, sig FROM messages
             WHERE channel_id = ?1 AND seq < ?2 ORDER BY seq DESC LIMIT ?3",
        )?;
        let rows = stmt.query_map(
            params![channel, before.unwrap_or(i64::MAX), limit as i64 + 1],
            |r| {
                Ok(Message {
                    seq: r.get(0)?,
                    id: r.get(1)?,
                    channel: r.get(2)?,
                    author: r.get(3)?,
                    content: r.get(4)?,
                    ts: r.get(5)?,
                    at: r.get(6)?,
                    sig: r.get(7)?,
                })
            },
        )?;
        let mut messages: Vec<Message> = rows.collect::<rusqlite::Result<_>>()?;
        let more = messages.len() > limit as usize;
        messages.truncate(limit as usize);
        messages.reverse();
        Ok((messages, more))
    }

    // ---- invites ----

    pub fn insert_invite(
        &self,
        code: &str,
        created_by: &str,
        max_uses: Option<u32>,
        expires_at: Option<i64>,
    ) -> Result<()> {
        self.conn().execute(
            "INSERT INTO invites (code, created_by, created_at, max_uses, expires_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![code, created_by, now_ms(), max_uses, expires_at],
        )?;
        Ok(())
    }

    /// Atomically consumes one use of an invite. Returns whether it was valid.
    pub fn redeem_invite(&self, code: &str) -> Result<bool> {
        let n = self.conn().execute(
            "UPDATE invites SET uses = uses + 1
             WHERE code = ?1
               AND (max_uses IS NULL OR uses < max_uses)
               AND (expires_at IS NULL OR expires_at > ?2)",
            params![code, now_ms()],
        )?;
        Ok(n > 0)
    }
}

fn row_to_member(r: &rusqlite::Row<'_>) -> rusqlite::Result<Member> {
    let role: String = r.get(2)?;
    Ok(Member {
        id: r.get(0)?,
        name: r.get(1)?,
        role: Role::parse(&role).unwrap_or(Role::Member),
        online: false,
    })
}

fn row_to_channel(r: &rusqlite::Row<'_>) -> rusqlite::Result<Channel> {
    let kind: String = r.get(2)?;
    Ok(Channel {
        id: r.get(0)?,
        name: r.get(1)?,
        kind: ChannelKind::parse(&kind).unwrap_or(ChannelKind::Text),
        position: r.get(3)?,
        last_seq: r.get(4)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_pages_backwards_in_ascending_order() {
        let db = Db::in_memory().unwrap();
        db.insert_channel("c", "general", ChannelKind::Text)
            .unwrap();
        for i in 0..7 {
            let r = db
                .insert_message(&format!("id{i}"), "c", "u", &format!("m{i}"), i, "s")
                .unwrap();
            assert!(matches!(r, InsertMessage::Inserted(_)));
        }
        let (page, more) = db.history("c", None, 3).unwrap();
        assert!(more);
        assert_eq!(
            page.iter().map(|m| m.content.as_str()).collect::<Vec<_>>(),
            ["m4", "m5", "m6"]
        );
        let (page, more) = db.history("c", Some(page[0].seq), 10).unwrap();
        assert!(!more);
        assert_eq!(page.len(), 4);
        assert_eq!(page[0].content, "m0");
        assert_eq!(db.channel("c").unwrap().unwrap().last_seq, 7);
    }

    #[test]
    fn duplicate_message_ids_are_rejected() {
        let db = Db::in_memory().unwrap();
        db.insert_message("same", "c", "u", "a", 0, "s").unwrap();
        let r = db.insert_message("same", "c", "u", "b", 0, "s").unwrap();
        assert!(matches!(r, InsertMessage::DuplicateId));
    }

    #[test]
    fn invites_respect_use_limits_and_expiry() {
        let db = Db::in_memory().unwrap();
        db.insert_invite("once", "u", Some(1), None).unwrap();
        assert!(db.redeem_invite("once").unwrap());
        assert!(!db.redeem_invite("once").unwrap());

        db.insert_invite("expired", "u", None, Some(now_ms() - 1))
            .unwrap();
        assert!(!db.redeem_invite("expired").unwrap());

        db.insert_invite("forever", "u", None, None).unwrap();
        assert!(db.redeem_invite("forever").unwrap());
        assert!(db.redeem_invite("forever").unwrap());
        assert!(!db.redeem_invite("nope").unwrap());
    }
}
