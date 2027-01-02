//! What is kept of encrypted channels (docs/design/channel-encryption.md):
//! devices, each group as its last commit left it, and the log of commits.
//! Who is in a group and who keeps it stands beside the group in rows, so
//! that each request asks the database and none has to open the group.
//!
//! What changes takes the connection, to run inside one transaction with
//! the action it belongs to.

use std::collections::{BTreeMap, BTreeSet};

use schatter_mls::wire::{Act, Own, Package, Restart, State};
use schatter_mls::{At, Roster, Statement};

use super::*;

const DAY_MS: i64 = 86_400_000;
/// How long commits, welcomes and the word that somebody was taken out are
/// kept, and a device that does not connect.
pub const KEPT_MS: i64 = 90 * DAY_MS;
/// Commits kept of a channel, and the bytes of them with the welcomes that
/// wait.
const MAX_LOG: i64 = 500;
const MAX_LOG_BYTES: i64 = 16 * 1024 * 1024;
/// Devices that were taken back, remembered of one person: the newest.
const MAX_DEVICES_GONE: i64 = 100;
/// Words kept for people who were taken out: the newest.
const MAX_OUT: i64 = 20_000;

/// A group as its last commit left it.
pub struct Group {
    pub at: At,
    /// See [`Db::mls_at`].
    pub mark: String,
    pub info: Vec<u8>,
    pub tree: Vec<u8>,
    /// Since when the epoch is there.
    pub since: i64,
}

/// A device in a group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leaf {
    pub device: String,
    pub user: String,
    /// Whether its person keeps the group.
    pub keeper: bool,
    /// When it last renewed its keys there, or came.
    pub keys: i64,
}

/// A device that is to be taken out of a group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Due {
    pub device: String,
    pub user: String,
    /// Its person is off the list; else the device alone is gone.
    pub person: bool,
    /// The id of the signed action that took them off.
    pub act: Option<String>,
}

/// A commit as it was taken, and what the group is after it.
pub struct Step<'a> {
    pub channel: &'a str,
    /// What it was made out of.
    pub from: At,
    pub commit: &'a [u8],
    pub info: &'a [u8],
    pub tree: &'a [u8],
    pub mark: &'a str,
    pub roster: &'a Roster,
    /// The devices it added, and the welcome for them.
    pub added: Vec<&'a str>,
    pub welcome: Option<&'a [u8]>,
    /// The device that made it, if it renewed its keys with it.
    pub renewed: Option<&'a str>,
}

/// A page of the log.
pub struct Page {
    pub commits: Vec<Vec<u8>>,
    pub cut: bool,
    pub restart: Option<Restart>,
}

/// SQLite's numbers end at half of what a client can name.
fn num(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn epoch(n: i64) -> u64 {
    u64::try_from(n).unwrap_or(0)
}

fn at(r: &rusqlite::Row<'_>, from: usize) -> rusqlite::Result<At> {
    Ok(At {
        generation: r.get(from)?,
        epoch: epoch(r.get(from + 1)?),
    })
}

fn device(r: &rusqlite::Row<'_>) -> rusqlite::Result<(Statement, String, i64)> {
    let statement = Statement {
        key: r.get(0)?,
        user: r.get(1)?,
        kind: r.get(2)?,
        ts: r.get(3)?,
        sig: r.get(4)?,
    };
    Ok((statement, r.get(5)?, r.get(6)?))
}

const DEVICE: &str = "SELECT key, user, kind, ts, sig, package, seen FROM mls_devices";

/// Whether the device of the row `l` of `mls_leaves` is to go: its person
/// is off the list (`1`), or the device is no longer one of theirs (`2`).
const IS_DUE: &str = "CASE
    WHEN NOT EXISTS (SELECT 1 FROM channel_acl a WHERE a.channel = l.channel
                     AND a.perm = 'view' AND a.subject = 'u:' || l.user) THEN 1
    WHEN NOT EXISTS (SELECT 1 FROM mls_devices d
                     WHERE d.key = l.device AND d.user = l.user) THEN 2
    ELSE 0 END";

impl Db {
    /// Runs `apply` in one transaction.
    pub fn write<T>(&self, apply: impl FnOnce(&Transaction<'_>) -> Result<T>) -> Result<T> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let out = apply(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    /// While `on`, what is committed is on the disk before it is answered,
    /// also if the power goes. What a server forgets of messages it can be
    /// told again; a group whose members are ahead of the server stands
    /// still until a keeper begins it anew.
    pub fn firm(&self, on: bool) -> Result<()> {
        let how = if on { "FULL" } else { "NORMAL" };
        Ok(self.conn().pragma_update(None, "synchronous", how)?)
    }

    // ------------------------------------------------------------- devices

    /// A device, its key package (base64), and when it was last here.
    pub fn mls_device(&self, key: &str) -> Result<Option<(Statement, String)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(&format!("{DEVICE} WHERE key = ?1"))?;
        let found = stmt.query_row([key], device).optional()?;
        Ok(found.map(|(statement, package, _)| (statement, package)))
    }

    /// The devices of `user`, each with the hash of its key package and when
    /// it was last here.
    pub fn mls_devices(&self, user: &str) -> Result<Vec<(Own, i64)>> {
        let conn = self.conn();
        let mut stmt =
            conn.prepare_cached(&format!("{DEVICE} WHERE user = ?1 ORDER BY ts, key"))?;
        let rows = stmt.query_map([user], device)?;
        rows.map(|row| {
            let (device, package, seen) = row?;
            let package = package_hash(&package);
            Ok((Own { device, package }, seen))
        })
        .collect()
    }

    /// When the device `key` was taken back, if it was.
    pub fn mls_device_gone(&self, user: &str, key: &str) -> Result<Option<i64>> {
        Ok(self
            .conn()
            .prepare_cached("SELECT ts FROM mls_devices_gone WHERE user = ?1 AND key = ?2")?
            .query_row([user, key], |r| r.get(0))
            .optional()?)
    }

    pub fn mls_set_device(&self, of: &Statement, package: &str) -> Result<()> {
        self.conn().execute(
            "INSERT INTO mls_devices (key, user, kind, ts, sig, package, seen)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (key) DO UPDATE SET package = excluded.package, seen = excluded.seen",
            params![of.key, of.user, of.kind, of.ts, of.sig, package, now_ms()],
        )?;
        Ok(())
    }

    pub fn mls_drop_device(&self, user: &str, key: &str, ts: i64) -> Result<()> {
        self.write(|tx| {
            tx.execute("DELETE FROM mls_devices WHERE key = ?1", [key])?;
            tx.execute("DELETE FROM mls_waiting WHERE device = ?1", [key])?;
            tx.execute(
                "INSERT INTO mls_devices_gone (user, key, ts) VALUES (?1, ?2, ?3)
                 ON CONFLICT (user, key) DO UPDATE SET ts = excluded.ts",
                params![user, key, ts],
            )?;
            tx.execute(
                "DELETE FROM mls_devices_gone WHERE user = ?1 AND key NOT IN
                     (SELECT key FROM mls_devices_gone WHERE user = ?1
                      ORDER BY ts DESC LIMIT ?2)",
                params![user, MAX_DEVICES_GONE],
            )?;
            Ok(())
        })
    }

    /// These devices are here now.
    pub fn mls_seen(&self, keys: &[String]) -> Result<()> {
        self.conn().execute(
            "UPDATE mls_devices SET seen = ?2 WHERE key IN (SELECT value FROM json_each(?1))",
            params![serde_json::to_string(keys)?, now_ms()],
        )?;
        Ok(())
    }

    /// The key packages of `users` for `channel`, of those of their devices
    /// that are not in its group: at most `limit`.
    pub fn mls_packages(
        &self,
        channel: &str,
        users: &BTreeSet<String>,
        limit: usize,
    ) -> Result<Vec<Package>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT user, package FROM mls_devices d
             WHERE user IN (SELECT value FROM json_each(?1)) AND NOT EXISTS
                 (SELECT 1 FROM mls_leaves l WHERE l.channel = ?2 AND l.device = d.key)
             ORDER BY user, key LIMIT ?3",
        )?;
        let users = serde_json::to_string(users)?;
        let rows = stmt.query_map(params![users, channel, limit as i64], |r| {
            Ok(Package {
                user: r.get(0)?,
                package: schatter_mls::wire::Bytes64(r.get(1)?),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // -------------------------------------------------------------- groups

    pub fn mls_group(&self, channel: &str) -> Result<Option<Group>> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(
            "SELECT generation, epoch, info, tree, since, mark FROM mls_groups WHERE channel = ?1",
        )?;
        let found = stmt.query_row([channel], |r| {
            Ok(Group {
                at: at(r, 0)?,
                info: r.get(2)?,
                tree: r.get(3)?,
                since: r.get(4)?,
                mark: r.get(5)?,
            })
        });
        Ok(found.optional()?)
    }

    /// Where the group of `channel` stands, and which group it is that
    /// stands there ([`schatter_mls::Outside::mark`]): numbers come twice
    /// where a server was set back.
    pub fn mls_at(&self, channel: &str) -> Result<Option<(At, String)>> {
        Ok(self
            .conn()
            .prepare_cached("SELECT generation, epoch, mark FROM mls_groups WHERE channel = ?1")?
            .query_row([channel], |r| Ok((at(r, 0)?, r.get(2)?)))
            .optional()?)
    }

    /// Every encrypted channel.
    pub fn mls_channels(&self) -> Result<Vec<String>> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached("SELECT channel FROM mls_groups")?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn mls_leaves(&self, channel: &str) -> Result<Vec<Leaf>> {
        leaves(&self.conn(), channel)
    }

    /// The ids of deleted channels that are not taken again.
    pub fn mls_ids_gone(&self) -> Result<usize> {
        let n: i64 = self
            .conn()
            .query_row("SELECT COUNT(*) FROM mls_ids", [], |r| r.get(0))?;
        Ok(usize::try_from(n).unwrap_or(0))
    }

    pub fn mls_id_gone(&self, id: &str) -> Result<bool> {
        Ok(self
            .conn()
            .prepare_cached("SELECT 1 FROM mls_ids WHERE id = ?1")?
            .exists([id])?)
    }

    /// Who is still in the group and is not to be: worked out from the list
    /// and the devices each time, so that nothing is forgotten over a
    /// restart.
    pub fn mls_due(&self, channel: &str) -> Result<Vec<Due>> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT device, user, why, act FROM (
                 SELECT l.device, l.user, {IS_DUE} AS why, o.act FROM mls_leaves l
                 LEFT JOIN mls_out o ON o.channel = l.channel AND o.user = l.user
                 WHERE l.channel = ?1)
             WHERE why > 0"
        ))?;
        let rows = stmt.query_map([channel], |r| {
            let person = r.get::<_, i64>(2)? == 1;
            let act: Option<String> = r.get(3)?;
            Ok(Due {
                device: r.get(0)?,
                user: r.get(1)?,
                person,
                act: act.filter(|_| person),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ----------------------------------------------------------- the list

    /// Who may read the encrypted channel `channel`.
    pub fn mls_list(&self, channel: &str) -> Result<BTreeSet<String>> {
        list(&self.conn(), channel)
    }

    /// The newest message there was when `user` came into `channel`: what is
    /// not after it is not there for them. Of who is not in it, all.
    pub fn mls_floor(&self, channel: &str, user: &str) -> Result<i64> {
        Ok(self
            .conn()
            .prepare_cached("SELECT join_seq FROM mls_people WHERE channel = ?1 AND user = ?2")?
            .query_row([channel, user], |r| r.get(0))
            .optional()?
            .unwrap_or(i64::MAX))
    }

    /// Who came into `channel` when the message `seq` was there already.
    pub fn mls_after(&self, channel: &str, seq: i64) -> Result<HashSet<String>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare_cached("SELECT user FROM mls_people WHERE channel = ?1 AND join_seq >= ?2")?;
        let rows = stmt.query_map(params![channel, seq], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The channels `user` is no longer in, the last hundred of them, each
    /// with the action behind it.
    pub fn mls_out_of(&self, user: &str) -> Result<Vec<(String, Option<Act>)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(
            "SELECT channel, act FROM mls_out WHERE user = ?1 ORDER BY rowid DESC LIMIT 100",
        )?;
        let rows = stmt.query_map([user], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let rows: Vec<(String, Option<String>)> = rows.collect::<rusqlite::Result<_>>()?;
        rows.into_iter()
            .map(|(channel, act)| {
                Ok((
                    channel,
                    act.map(|a| signed(&conn, &a)).transpose()?.flatten(),
                ))
            })
            .collect()
    }

    /// The signed action `id` out of the audit log.
    pub fn mls_act(&self, id: &str) -> Result<Option<Act>> {
        signed(&self.conn(), id)
    }

    // ---------------------------------------------------------- welcomes

    /// The epoch the welcome that waits for `device` begins at.
    pub fn mls_waits(&self, channel: &str, device: &str) -> Result<Option<At>> {
        Ok(self
            .conn()
            .prepare_cached(
                "SELECT generation, epoch FROM mls_waiting WHERE device = ?1 AND channel = ?2",
            )?
            .query_row([device, channel], |r| at(r, 0))
            .optional()?)
    }

    /// That welcome, with the tree that goes with it.
    #[allow(clippy::type_complexity)]
    pub fn mls_welcome(
        &self,
        channel: &str,
        device: &str,
    ) -> Result<Option<(At, Vec<u8>, Vec<u8>)>> {
        Ok(self
            .conn()
            .prepare_cached(
                "SELECT w.generation, w.epoch, l.welcome, l.tree FROM mls_waiting w
                 JOIN mls_log l ON l.channel = w.channel AND l.generation = w.generation
                     AND l.epoch = w.epoch - 1
                 WHERE w.device = ?1 AND w.channel = ?2
                   AND l.welcome IS NOT NULL AND l.tree IS NOT NULL",
            )?
            .query_row([device, channel], |r| Ok((at(r, 0)?, r.get(2)?, r.get(3)?)))
            .optional()?)
    }

    /// The welcome has arrived. Its bytes go if nobody else waits for them.
    pub fn mls_welcomed(&self, channel: &str, device: &str) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "DELETE FROM mls_waiting WHERE device = ?1 AND channel = ?2",
                [device, channel],
            )?;
            drop_welcomes(tx, channel)
        })
    }

    // --------------------------------------------------------------- log

    /// The commits of `channel` from `from` on, `most` bytes of them or the
    /// first alone.
    pub fn mls_log(&self, channel: &str, from: At, most: usize) -> Result<Page> {
        let mut page = Page {
            commits: Vec::new(),
            cut: false,
            restart: None,
        };
        let Some((here, _)) = self.mls_at(channel)? else {
            return Ok(page);
        };
        let conn = self.conn();
        let over = |r: &rusqlite::Row<'_>| {
            let restart = Restart {
                generation: r.get(1)?,
                user: r.get(2)?,
                state: State {
                    info: r.get::<_, Vec<u8>>(3)?.as_slice().into(),
                    tree: r.get::<_, Vec<u8>>(4)?.as_slice().into(),
                },
                sig: r.get(5)?,
            };
            Ok((epoch(r.get(0)?), restart))
        };
        let end = match from.generation == here.generation {
            true => here.epoch,
            false => {
                let ended = conn
                    .prepare_cached(
                        "SELECT epoch, next, user, data, tree, sig FROM mls_log
                         WHERE channel = ?1 AND generation = ?2 AND next IS NOT NULL",
                    )?
                    .query_row(params![channel, from.generation], over)
                    .optional()?;
                let Some((end, restart)) = ended else {
                    // Too long ago, or still to come.
                    page.cut = from.generation < here.generation;
                    return Ok(page);
                };
                page.restart = Some(restart);
                end
            }
        };
        if from.epoch >= end {
            return Ok(page);
        }
        let mut stmt = conn.prepare_cached(
            "SELECT epoch, data FROM mls_log
             WHERE channel = ?1 AND generation = ?2 AND epoch >= ?3 AND next IS NULL
             ORDER BY epoch LIMIT 32",
        )?;
        let mut rows = stmt.query(params![channel, from.generation, num(from.epoch)])?;
        let (mut next, mut bytes) = (from.epoch, 0usize);
        while let Some(r) = rows.next()? {
            let data: Vec<u8> = r.get(1)?;
            bytes = bytes.saturating_add(data.len());
            if epoch(r.get(0)?) != next || (bytes > most && !page.commits.is_empty()) {
                break;
            }
            next = next.saturating_add(1);
            page.commits.push(data);
        }
        page.cut = page.commits.is_empty();
        Ok(page)
    }

    /// The commit that was made out of `of`.
    pub fn mls_commit_at(&self, channel: &str, of: At) -> Result<Option<Vec<u8>>> {
        Ok(self
            .conn()
            .prepare_cached(
                "SELECT data FROM mls_log
                 WHERE channel = ?1 AND generation = ?2 AND epoch = ?3 AND next IS NULL",
            )?
            .query_row(params![channel, of.generation, num(of.epoch)], |r| r.get(0))
            .optional()?)
    }

    /// What has had its time goes: devices that were not here, old commits,
    /// and who was told long ago that they are out.
    pub fn mls_sweep(&self, now: i64) -> Result<()> {
        let before = now.saturating_sub(KEPT_MS);
        for channel in self.mls_channels()? {
            self.write(|tx| trim(tx, &channel, now))?;
        }
        self.write(|tx| {
            tx.execute("DELETE FROM mls_devices WHERE seen < ?1", [before])?;
            tx.execute(
                "DELETE FROM mls_waiting WHERE device NOT IN (SELECT key FROM mls_devices)",
                [],
            )?;
            tx.execute("DELETE FROM mls_out WHERE at < ?1", [before])?;
            Ok(())
        })
    }
}

/// SHA-256 of a key package that is kept as base64.
pub fn package_hash(package: &str) -> String {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD.decode(package);
    schatter_mls::wire::hash(&bytes.unwrap_or_default())
}

fn signed(conn: &Connection, id: &str) -> Result<Option<Act>> {
    Ok(conn
        .prepare_cached(
            "SELECT actor, id, ts, act, sig FROM audit_log WHERE id = ?1 AND sig IS NOT NULL",
        )?
        .query_row([id], |r| {
            Ok(Act {
                user: r.get(0)?,
                id: r.get(1)?,
                ts: r.get(2)?,
                act: r.get(3)?,
                sig: r.get(4)?,
            })
        })
        .optional()?)
}

fn leaves(conn: &Connection, channel: &str) -> Result<Vec<Leaf>> {
    let mut stmt = conn.prepare_cached(
        "SELECT device, user, keeper, keys FROM mls_leaves WHERE channel = ?1 ORDER BY device",
    )?;
    let rows = stmt.query_map([channel], |r| {
        Ok(Leaf {
            device: r.get(0)?,
            user: r.get(1)?,
            keeper: r.get(2)?,
            keys: r.get(3)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn list(conn: &Connection, channel: &str) -> Result<BTreeSet<String>> {
    let mut stmt = conn.prepare_cached(
        "SELECT substr(subject, 3) FROM channel_acl
         WHERE channel = ?1 AND perm = 'view' AND subject LIKE 'u:%'",
    )?;
    let rows = stmt.query_map([channel], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The group as it is from now on, without a step that led there.
fn set_group(
    tx: &Connection,
    channel: &str,
    (here, mark): (At, &str),
    (info, tree): (&[u8], &[u8]),
    roster: &Roster,
    renewed: Option<&str>,
    now: i64,
) -> Result<()> {
    tx.execute(
        "INSERT INTO mls_groups (channel, generation, epoch, info, tree, since, mark)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (channel) DO UPDATE SET generation = excluded.generation,
             epoch = excluded.epoch, info = excluded.info, tree = excluded.tree,
             since = excluded.since, mark = excluded.mark",
        params![
            channel,
            here.generation,
            num(here.epoch),
            info,
            tree,
            now,
            mark
        ],
    )?;
    let before: BTreeMap<String, i64> = leaves(tx, channel)?
        .into_iter()
        .map(|l| (l.device, l.keys))
        .collect();
    tx.execute("DELETE FROM mls_leaves WHERE channel = ?1", [channel])?;
    let mut put = tx.prepare_cached(
        "INSERT INTO mls_leaves (channel, device, user, keeper, keys) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for device in roster.devices.values() {
        let keys = before.get(&device.key).copied();
        let keys = keys.filter(|_| renewed != Some(&device.key)).unwrap_or(now);
        let keeper = roster.keepers.contains(&device.user);
        put.execute(params![channel, device.key, device.user, keeper, keys])?;
    }
    Ok(())
}

/// The group a channel begins with.
pub fn found(
    tx: &Connection,
    channel: &str,
    here: (At, &str),
    state: (&[u8], &[u8]),
    roster: &Roster,
) -> Result<()> {
    set_group(tx, channel, here, state, roster, None, now_ms())
}

/// The group is one commit further.
pub fn step(tx: &Connection, step: &Step<'_>) -> Result<()> {
    let now = now_ms();
    let (channel, from) = (step.channel, step.from);
    let here = At {
        epoch: from.epoch.saturating_add(1),
        ..from
    };
    let tree = step.welcome.map(|_| step.tree);
    tx.execute(
        "INSERT INTO mls_log (channel, generation, epoch, at, data, welcome, tree)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            channel,
            from.generation,
            num(from.epoch),
            now,
            step.commit,
            step.welcome,
            tree
        ],
    )?;
    let state = (step.info, step.tree);
    set_group(
        tx,
        channel,
        (here, step.mark),
        state,
        step.roster,
        step.renewed,
        now,
    )?;
    for device in &step.added {
        tx.execute(
            "INSERT OR REPLACE INTO mls_waiting (device, channel, generation, epoch)
             VALUES (?1, ?2, ?3, ?4)",
            params![device, channel, here.generation, num(here.epoch)],
        )?;
    }
    // Whoever is out, or came by itself, waits for nothing.
    tx.execute(
        "DELETE FROM mls_waiting WHERE channel = ?1 AND (device = ?2 OR device NOT IN
             (SELECT device FROM mls_leaves WHERE channel = ?1))",
        params![channel, step.renewed],
    )?;
    trim(tx, channel, now)
}

/// The group was at `over` and is begun anew with `restart`.
pub fn restart(
    tx: &Connection,
    channel: &str,
    over: At,
    (info, tree): (&[u8], &[u8]),
    restart: &Restart,
    roster: &Roster,
    mark: &str,
) -> Result<()> {
    let now = now_ms();
    tx.execute(
        "INSERT INTO mls_log (channel, generation, epoch, at, data, tree, next, user, sig)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            channel,
            over.generation,
            num(over.epoch),
            now,
            info,
            tree,
            restart.generation,
            restart.user,
            restart.sig
        ],
    )?;
    tx.execute("DELETE FROM mls_waiting WHERE channel = ?1", [channel])?;
    tx.execute("DELETE FROM mls_leaves WHERE channel = ?1", [channel])?;
    let here = At {
        generation: restart.generation,
        epoch: 0,
    };
    set_group(tx, channel, (here, mark), (info, tree), roster, None, now)?;
    trim(tx, channel, now)
}

/// Welcomes nobody waits for.
fn drop_welcomes(tx: &Connection, channel: &str) -> Result<()> {
    tx.execute(
        "UPDATE mls_log SET welcome = NULL, tree = NULL
         WHERE channel = ?1 AND welcome IS NOT NULL AND NOT EXISTS
             (SELECT 1 FROM mls_waiting w WHERE w.channel = mls_log.channel
              AND w.generation = mls_log.generation AND w.epoch = mls_log.epoch + 1)",
        [channel],
    )?;
    Ok(())
}

/// Holds the log of a channel to its bounds: what is too old goes, then the
/// oldest welcomes, and the oldest commits last.
fn trim(tx: &Connection, channel: &str, now: i64) -> Result<()> {
    tx.execute(
        "DELETE FROM mls_log WHERE channel = ?1 AND at < ?2",
        params![channel, now.saturating_sub(KEPT_MS)],
    )?;
    drop_welcomes(tx, channel)?;
    // Counted from the newest back.
    let past = "SELECT n FROM (SELECT n, ROW_NUMBER() OVER (ORDER BY n DESC) AS place,
                    SUM(length(data) + COALESCE(length(welcome), 0) + COALESCE(length(tree), 0))
                        OVER (ORDER BY n DESC) AS bytes
                FROM mls_log WHERE channel = ?1)";
    tx.execute(
        &format!(
            "UPDATE mls_log SET welcome = NULL, tree = NULL
             WHERE welcome IS NOT NULL AND n IN ({past} WHERE bytes > ?2)"
        ),
        params![channel, MAX_LOG_BYTES],
    )?;
    tx.execute(
        &format!("DELETE FROM mls_log WHERE n IN ({past} WHERE bytes > ?2 OR place > ?3)"),
        params![channel, MAX_LOG_BYTES, MAX_LOG],
    )?;
    tx.execute(
        "DELETE FROM mls_waiting WHERE channel = ?1 AND NOT EXISTS
             (SELECT 1 FROM mls_log l WHERE l.channel = mls_waiting.channel
              AND l.generation = mls_waiting.generation AND l.epoch = mls_waiting.epoch - 1
              AND l.welcome IS NOT NULL)",
        [channel],
    )?;
    Ok(())
}

/// Who may read `channel` from now on, by the action `act`. Whoever is new
/// begins at the newest message there is; whoever goes is out at once,
/// whatever the group says.
pub fn set_list(
    tx: &Connection,
    channel: &str,
    people: &BTreeSet<String>,
    act: &str,
) -> Result<()> {
    let before = list(tx, channel)?;
    let subjects: Vec<String> = people.iter().map(|user| format!("u:{user}")).collect();
    set_acl(tx, channel, "view", Some(&subjects))?;
    for user in before.difference(people) {
        drop_from(tx, channel, user, act)?;
    }
    for user in people.difference(&before) {
        tx.execute(
            "INSERT OR REPLACE INTO mls_people (channel, user, join_seq)
             VALUES (?1, ?2, (SELECT COALESCE(MAX(seq), 0) FROM messages))",
            [channel, user],
        )?;
        tx.execute(
            "DELETE FROM mls_out WHERE channel = ?1 AND user = ?2",
            [channel, user],
        )?;
    }
    Ok(())
}

/// `user` is off the list of `channel` by the action `act`.
fn drop_from(tx: &Connection, channel: &str, user: &str, act: &str) -> Result<()> {
    tx.execute(
        "INSERT OR REPLACE INTO mls_out (channel, user, act, at) VALUES (?1, ?2, ?3, ?4)",
        params![channel, user, act, now_ms()],
    )?;
    tx.execute(
        "DELETE FROM mls_out WHERE rowid IN
             (SELECT rowid FROM mls_out ORDER BY rowid DESC LIMIT -1 OFFSET ?1)",
        [MAX_OUT],
    )?;
    tx.execute(
        "DELETE FROM mls_people WHERE channel = ?1 AND user = ?2",
        [channel, user],
    )?;
    tx.execute(
        "DELETE FROM mls_waiting WHERE channel = ?1
         AND device IN (SELECT key FROM mls_devices WHERE user = ?2)",
        [channel, user],
    )?;
    Ok(())
}

/// `user` is no longer a member, by the action `act`: out of every encrypted
/// channel, and their devices with them.
pub fn drop_person(tx: &Connection, user: &str, act: &str) -> Result<()> {
    let channels: Vec<String> = {
        let mut stmt = tx.prepare_cached("SELECT channel FROM mls_people WHERE user = ?1")?;
        let rows = stmt.query_map([user], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for channel in channels {
        drop_from(tx, &channel, user, act)?;
    }
    tx.execute("DELETE FROM mls_devices WHERE user = ?1", [user])?;
    Ok(())
}

/// The encrypted channel `id` is deleted by the action `act`. Its id is not
/// taken again, and whoever was in it can still be shown who did it.
pub fn drop_channel(tx: &Connection, id: &str, act: &str) -> Result<()> {
    for user in list(tx, id)? {
        drop_from(tx, id, &user, act)?;
    }
    for table in [
        "mls_groups",
        "mls_leaves",
        "mls_log",
        "mls_waiting",
        "mls_people",
    ] {
        tx.execute(&format!("DELETE FROM {table} WHERE channel = ?1"), [id])?;
    }
    tx.execute("INSERT OR IGNORE INTO mls_ids (id) VALUES (?1)", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(db: &Db, sql: &str) -> i64 {
        db.conn().query_row(sql, [], |r| r.get(0)).unwrap()
    }

    /// A commit of `size` bytes out of `epoch`; with `to`, it added that
    /// device and has a welcome and a tree of the same size.
    fn commit(db: &Db, epoch: u64, size: usize, to: Option<&str>) {
        let bytes = vec![7u8; size];
        let devices = (0..3u32).map(|at| {
            let (key, user) = (format!("d{at}"), format!("u{at}"));
            let (kind, sig) = Default::default();
            (
                at,
                Statement {
                    key,
                    user,
                    kind,
                    sig,
                    ts: 0,
                },
            )
        });
        let roster = Roster {
            devices: devices.collect(),
            keepers: ["u0".to_owned()].into(),
        };
        db.write(|tx| {
            step(
                tx,
                &Step {
                    channel: "c",
                    from: At {
                        generation: 1,
                        epoch,
                    },
                    commit: &bytes,
                    info: b"info",
                    tree: &bytes,
                    mark: "",
                    roster: &roster,
                    added: to.into_iter().collect(),
                    welcome: to.map(|_| &bytes[..]),
                    renewed: None,
                },
            )
        })
        .unwrap();
    }

    #[test]
    fn the_log_has_an_end() {
        let db = Db::in_memory().unwrap();
        for epoch in 0..510 {
            commit(&db, epoch, 10, None);
        }
        assert_eq!(rows(&db, "SELECT COUNT(*) FROM mls_log"), MAX_LOG);
        assert_eq!(rows(&db, "SELECT MIN(epoch) FROM mls_log"), 10);
        let from = |epoch| At {
            generation: 1,
            epoch,
        };
        assert!(db.mls_log("c", from(9), 1000).unwrap().cut);
        let page = db.mls_log("c", from(10), 100).unwrap();
        assert!(!page.cut && page.commits.len() == 10);
        // Larger than a page is a page of its own.
        assert_eq!(db.mls_log("c", from(10), 1).unwrap().commits.len(), 1);
        let end = db.mls_log("c", from(510), 100).unwrap();
        assert!(!end.cut && end.commits.is_empty());

        // By their bytes: the welcomes go first, and the commits stay.
        const MB: usize = 1024 * 1024;
        for epoch in 510..520 {
            commit(&db, epoch, MB, Some(["d0", "d1"][epoch as usize % 2]));
        }
        assert_eq!(rows(&db, "SELECT COUNT(*) FROM mls_log"), MAX_LOG);
        let bytes =
            "SELECT SUM(length(data) + COALESCE(length(welcome) + length(tree), 0)) FROM mls_log";
        assert!(rows(&db, bytes) <= MAX_LOG_BYTES);
        // Only the last one for each device waits.
        assert_eq!(
            rows(
                &db,
                "SELECT COUNT(*) FROM mls_log WHERE welcome IS NOT NULL"
            ),
            2
        );
        assert_eq!(db.mls_welcome("c", "d1").unwrap().unwrap().0, from(520));
        assert!(db.mls_welcome("c", "d2").unwrap().is_none());
        db.mls_welcomed("c", "d1").unwrap();
        assert!(db.mls_waits("c", "d1").unwrap().is_none());
        assert_eq!(
            rows(
                &db,
                "SELECT COUNT(*) FROM mls_log WHERE welcome IS NOT NULL"
            ),
            1
        );
        for epoch in 520..540 {
            commit(&db, epoch, MB, None);
        }
        assert!(rows(&db, bytes) <= MAX_LOG_BYTES);
        assert!(
            db.mls_waits("c", "d0").unwrap().is_none(),
            "its welcome is gone"
        );
        assert!(db.mls_log("c", from(510), MB).unwrap().cut);
    }

    /// What fails in the middle leaves nothing behind, the list that came
    /// with the commit included.
    #[test]
    fn all_of_it_or_nothing() {
        let db = Db::in_memory().unwrap();
        let people = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect();
        db.write(|tx| set_list(tx, "c", &people(&["u0", "u1"]), "act"))
            .unwrap();
        commit(&db, 0, 10, None);
        let failed = db.write(|tx| {
            set_list(tx, "c", &people(&["u0"]), "act")?;
            tx.execute("DELETE FROM mls_log", [])?;
            tx.execute("UPDATE mls_groups SET epoch = 9", [])?;
            anyhow::bail!("here");
            #[allow(unreachable_code)]
            Ok(())
        });
        assert!(failed.is_err());
        assert_eq!(db.mls_list("c").unwrap(), people(&["u0", "u1"]));
        assert_eq!(db.mls_at("c").unwrap().unwrap().0.epoch, 1);
        assert_eq!(rows(&db, "SELECT COUNT(*) FROM mls_log"), 1);
        // And one that ends the transaction by a panic.
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            db.write(|tx| -> Result<()> {
                tx.execute("DELETE FROM mls_log", [])?;
                panic!("here");
            })
        }));
        assert!(failed.is_err());
        assert_eq!(rows(&db, "SELECT COUNT(*) FROM mls_log"), 1);
    }
}
