# Review 03 — server database and stored state

Reviewer area: `server/src/db.rs`, `server/src/tables.rs`, `server/src/cases.rs`
and how `server/src/ws.rs` / `server/src/app.rs` call them. Reviewed at `main`
`bef43a4`. No code changed. Line numbers refer to that commit.

## 1. Scope

Checked against `CLAUDE.md` and `docs/ARCHITECTURE.md` ("Clients are not
trusted", "Abuse resistance", "Roles", "Who may see what", "Tables",
"Cards and cases", "Known gaps"):

- every table a member can add to, and what bounds it (§3);
- authority and visibility read from the database per request;
- SQL parameterisation;
- check-then-write atomicity (the `App::turn` lock plus the one `Mutex<Connection>`);
- migrations (order, transactions, backup, rollback);
- cascades on deleting a member, channel, group, message or ban;
- overflow and guessable ids;
- query cost under the single connection (Known gap 5);
- panics on error paths.

Method: read the code, then ran a scratch Python/SQLite harness that loads the
exact `MIGRATIONS` strings from `db.rs`. It ran `EXPLAIN QUERY PLAN` and timed
the queries named below. Nothing was committed apart from this file.

## 2. Findings

| ID | Sev | Where | In Known gaps? | Short |
|----|-----|-------|----------------|-------|
| R03-1 | medium | db.rs:1233, 1286, 1578, 2543 | no (related to 5/12) | Deleted-message tombstones are walked on every `channel()`, history page and `ready`; one member can make that cost grow without end |
| R03-2 | medium | app.rs:1573-1594, proto.rs:153-158, ws.rs:1885-1893, ARCHITECTURE.md:493, 1098-1124 | no | Role `regular` (Mitglied) is undocumented, decides who earns cases, and leaves `cases_group` stored, sent and settable while it means nothing |
| R03-3 | low | ws.rs:2776-2790, db.rs:1540-1545 | no | `here` stores one `mentions` row per online member, past the 20 rows that are charged and that the docs name |
| R03-4 | low | db.rs:2185-2222, ws.rs:1993 | partly (15 covers scope, not cost) | `purge` has no upper bound: one ban rewrites a member's whole history under the lock |
| R03-5 | low | ws.rs:929-938, 1355-1363; db.rs:749, 729 | no | `set_avatar` and `set_name` with what already holds write the row and broadcast to everyone |
| R03-6 | low | ws.rs:2034-2040, db.rs:2148 | no | A moderator can lift a ban that an admin or the owner made (`bans.banned_by` is never consulted) |
| R03-7 | low | ws.rs:1759-1761 | no | The day's text is charged before the audited transaction, and stays charged when the action is refused (duplicate id, `Gone`) |
| R03-8 | low | ws.rs:899, 911, 1148, 1341, 2034, 2110; ws.rs:461 | no | Ids and codes go to the database without a form check (no harm with bound parameters, but rule 1 asks for one) |
| R03-9 | low | ws.rs:461-470 | no | Redeeming an invite and admitting the member are two writes, not one transaction |
| R03-10 | info | db.rs:79-82, 2304-2337; proto.rs:153 | no | The new role value went in without a schema bump: an older binary on the same schema reads `regular` as `member` |
| R03-11 | info | db.rs:2081-2104, 1220-1230 | no (related to 6) | Unindexed scans over `channels` include every DM row (position shift, `channels(user)`) |
| R03-12 | info | ws.rs:1312-1331, 1238-1254 | no | `read`, `notify_set` and `block` with no change still write and echo to the member's own devices |
| R03-13 | info | db.rs:515 | no | `foreign_keys = ON` with no `REFERENCES` anywhere: every cascade is by hand (they were checked, §5) |

### R03-1 — Tombstones make the most common query cost without end (medium)

- **Where.** `Db::channel` db.rs:1233-1246 (`MAX(seq) … AND m.del_ts IS NULL`), `dms_where` db.rs:1286-1315, `CHANNEL_COLUMNS` db.rs:2543-2552 (used in `ready` for every channel), and `history` db.rs:1578-1628 (both `fetch` and the two `exists` probes filter `del_ts IS NULL`).
- **Rule broken.** "Give everything an end: every text, list and number, and anything a member can add to" and "Put whatever … costs work on a budget". Also Known gap 5: "Reading is cheap but not free".
- **What happens.** A deleted message stays as a tombstone row (`delete_message` db.rs:2159). The only index is `messages_by_channel (channel_id, seq)`, which does not carry `del_ts`. So `MAX(seq) WHERE channel_id=? AND del_ts IS NULL` walks backwards through every trailing tombstone and does a table lookup for each. The scratch harness timed this:
  - 20 000 trailing tombstones (one member's day at `--text-daily-kb` 5 MB ÷ 250 B per row): 2.9 ms a call;
  - 200 000 trailing tombstones: 43 ms a call (`history` newest page: 46 ms).
- **Attack.** The writes are budgeted (2 messages/s, 1 delete/s, 20 000 rows/day). What nothing bounds is the *read* cost they leave behind:
  1. Two identities open a DM with each other (or one member uses a quiet channel).
  2. They write and delete there every day; nobody else writes there, so the tail stays tombstones.
  3. After a week or two, every `read`, `history`, `send`, `react` or `table_send` naming that channel holds the global turn and the connection lock for tens of milliseconds. So does every `ready` in which it appears.
  4. At 30 requests/s (`requests` budget), one member keeps the server's single turn busy all the time. That is gap 12's queue with no honest load needed.
- **Suggested fix.** Add a migration with a partial index `CREATE INDEX messages_live ON messages (channel_id, seq) WHERE del_ts IS NULL`. In the harness this brought the 20 000-tombstone case from 2.9 ms to 0.004 ms. The alternative is to keep `last_seq` in `channels`. Either way the history `exists` probes can use the same index.
- **Suggested test.** In `protocol.rs`, a member writes and deletes N messages in a DM. Then assert `ready`, `read` and `history` return the right `last_seq` and `more`. Add a `db.rs` unit test that `EXPLAIN QUERY PLAN` for `channel()` uses the partial index.

### R03-2 — Role `regular` is undocumented and makes `cases_group` misleading (medium)

- **Where.** `Role::Regular` proto.rs:153-158. Moderators give and take it (ws.rs:1885-1893). `cases_counting` keeps only `role >= Role::Regular` (app.rs:1586-1593) and never looks at `cases_group`.
- **The docs say otherwise.** "Who earns. The members of one group, which the owner names (`cases_group` …); no group, nobody" (ARCHITECTURE.md:493). The Roles section (1096-1124) lists `owner > admin > mod > member` only and does not say moderators hand out a role. `NEEDS_COMPANY` is `false` (cases.rs), while the docs say "at least one other member is in the same voice channel".
- **Rule broken.** "Do not pass on what would mislead or break an honest client". `ready` still carries `cases_group` (ws.rs:543), and the owner can still set it (ws.rs:2440-2470, with a resync to everyone). A client that shows "group X earns cases" is telling its user something false. `CLAUDE.md` asks that `docs/ARCHITECTURE.md` be read "before changing the protocol". Its Roles and Cards and cases sections now describe authority the server does not have.
- **Scenario.** The owner names group "Friends" and expects only Friends to earn. A moderator makes anyone `regular`; they earn and the Friends setting does nothing. The reverse also holds: a member of "Friends" who is not `regular` earns nothing.
- **Suggested fix.** One of two:
  - Retire `cases_group`: stop sending it, refuse the field, and drop the meta key in a migration.
  - Or make earning require both conditions.

  Either way, document `regular` in Roles, Who may see what (`r:regular` is a valid list subject) and Cards and cases, including `NEEDS_COMPANY`, and add a Known-gaps line if the group setting stays inert.
- **Suggested test.** The existing tests at protocol.rs:9476 and 9588 already pin "role earns". Add one that says what `cases_group` does now (refused, or required), so code and docs cannot drift again.

### R03-3 — `here` stores uncharged rows past the documented 20 (low)

- **Where.** ws.rs:2776-2790 adds every online member who may view to `mentions`; ws.rs:2809 charges `mentions.len().min(MAX_MENTIONS) + 1` rows. `insert_message` writes one `mentions` row each (db.rs:1540-1545).
- **Rule broken.** "Every row counts as 250 bytes besides what is in it: … each person it pings (at most twenty of them)" (Abuse resistance, Text). It also breaks "Put whatever is stored … on a budget".
- **Scenario.** On a server with 2 000 online, a moderator (or a member a channel's list gives `mention_everyone`) sends `here` at 2/s. That is 4 000 stored rows a second, paid as 21.
  - The rows stay until the message is deleted; `mentions` has no other cleanup.
  - Each send also does `db.user` + `allowed` per online member under the lock.
  - The code comment explains why the author is not charged, but nothing else bounds the table.
- **Suggested fix.** Store `here` like `mention_all`: a flag on the message plus the set of who was online, or a time window compared against presence. Otherwise charge the rows to a server-wide budget, and document whichever is chosen.
- **Suggested test.** With `text_daily_kb` small and many members online, `here` messages are refused once a stated bound is reached; or assert the count of `mentions` rows written.

### R03-4 — `purge` is unbounded (low)

- **Where.** `purge.filter(|s| *s > 0)` ws.rs:1993 is the only check. `purge_messages` db.rs:2185-2222 runs four statements over `seq > since_seq` with `author = ?` (no index on `author`). `since_seq` scans back by rowid to the first message older than the cutoff.
- **Rule broken.** "every number a range" and "any query that is unbounded in cost".
- **Scenario.** `purge: 9e15` makes `since_seq` 0. All four statements then walk the whole `messages` table inside one transaction, under the turn: seconds on a large server, during which nothing else is served. Only a moderator can do it (budget `actions` 1/s), but moderators are not trusted with the server's availability. Known gap 15 names the *scope* of a purge, not its cost.
- **Suggested fix.** Cap `purge` (to, say, 7 days), refuse anything larger, and add an index on `messages(author, seq)`.
- **Suggested test.** A ban with `purge` above the cap is `bad_request`, and nothing is deleted.

### R03-5 — Same avatar or name rewrites and broadcasts (low)

- **Where.** `SetAvatar` ws.rs:929-938 and `SetName` ws.rs:1355-1363 write and `broadcast_member` unconditionally. `set_card` (db.rs:779) does check for "the one they have already".
- **Rule broken.** "A request that changes nothing is not broadcast and not logged."
- **Scenario.** A client resends its avatar or name, 3 at once and then 1 every 5 s (`profile`). Each one fans a `member` frame out to every connection on the server, and the avatar case also runs `drop_unused_files`.
- **Suggested fix.** Compare with `users.avatar` / `users.name` first, the same way `set_card` does.
- **Suggested test.** Setting the same avatar and the same name twice: the second time nobody else receives a `member` frame.

### R03-6 — A moderator lifts an owner's ban (low)

- **Where.** `Action::Unban` ws.rs:2034-2040 only does `require(me, Role::Mod)`. `Action::Ban` on someone already banned goes through `below()`, which ranks a non-member lowest (ws.rs:1790-1800), so a moderator can also *shorten* an admin's ban by banning again with an earlier `until`.
- **Rule broken.** Roles: "whoever acts on a person by their role acts only on someone below them". This is about decisions rather than people. `bans.banned_by` is stored and never used for authority.
- **Scenario.** The owner bans X for good. A moderator who is friends with X unbans them (or re-bans until tomorrow). X then needs only an invite, and moderators make those.
- **Suggested fix.** Allow lifting or replacing a ban only by someone at or above the rank of `banned_by` (as it is now), or say in Roles that bans are shared by all moderators.
- **Suggested test.** An admin bans; a moderator's `unban` and re-`ban` of the same key are `forbidden`.

### R03-7 — Text charged for actions that are then refused (low)

- **Where.** `commit_dropping` ws.rs:1759-1761 calls `count_text` before `db.audited`. A duplicate id, or `Gone` from inside the transaction, rolls back the audit row but not the charge.
- **Rule broken.** "Last, so that only what would be stored uses up the day". The send path follows this (ws.rs:2803-2809); actions do not.
- **Scenario.** A member's client retries `invite_create` with a reused id, or revokes an invite that is already gone. Each attempt spends the day's text without storing anything. This cannot be done to someone else.
- **Suggested fix.** Charge inside the `audited` closure, or after `inserted == 1`.
- **Suggested test.** With a tiny `text_daily_kb`, repeat a refused action N times; a later valid action still succeeds.

### R03-8 — Fields reach the database without a form check (low)

- **Where.**
  - `MemberInfo.user` (ws.rs:899), `PresenceGet.user` (911), `History.around` (1148), `ReactionsGet.id` (1341) are not checked with `auth::is_hex`/`valid_id`.
  - `Unban.user` (2034) is not checked either, and `active_ban` writes (a `DELETE`) with it.
  - `InviteRevoke.code` (2110) and the login `invite` (461) have no length check.
- **Rule broken.** "Check every field on the server (type, length, range, form) before it is used". Cards and cases states the standard: "an item's id by its form before the database is asked".
- **Effect today.** None found: all SQL is bound parameters (only `format!` of constant column lists and the table names in `delete_channel`), refusals drop a `ref` over 64 bytes, and up to 354 kB is looked up once. This is a gap in consistency, not an exploit.
- **Suggested fix.** Check the form at the top of each handler.
- **Suggested test.** For each field, a 300 kB value and a non-hex value are refused as `not_found` / `bad_request` without touching the database.

### R03-9 — Invite redemption and admission are not one transaction (low)

- **Where.** `redeem_invite` (db.rs:1826) and `admit_user` (db.rs:716) are two autocommitted statements (ws.rs:461-470). The turn keeps them in order, so there is no race.
- **What can go wrong.** If `admit_user` fails (disk full, I/O error), the invite's use is spent and nobody was admitted. A one-use invite is then lost.
- **Suggested fix.** Add a `Db::admit_with_invite` that does both in one transaction.

### R03-10 — New role value without a schema bump (info)

- **What.** MIGRATIONS says "only additive changes … so that what is kept means the same to every version that reads it". The value `regular` was added to `users.role` and `channel_acl.subject` (`r:regular`) without a migration.
- **Effect.** A binary from before it has the same `user_version` (14), so it starts on such a database. It reads those members as `member` (`unwrap_or(Role::Member)`), and its `names()` treats `r:regular` as naming nobody. That fails closed for access lists, but `regular` members lose their standing.
- **Suggested fix.** Add an empty migration (or a meta marker) whenever a stored enum gains a value, so that an older binary refuses the database.

### R03-11 — DM rows in `channels` are scanned (info)

- **What.** DMs are rows of `channels` with `position 0`. Two queries scan them all:
  - `update_channel` shifts `position >= p` with a scan, and for `p = 0` it updates every DM row;
  - `channels(user)` filters `kind != 'dm'` with a scan (no index on `kind`).
- **How it grows.** DMs grow with member pairs (`new_dms` 5 + one every 2 min per member), so this follows gap 6.
- **Suggested fix.** Add an index on `(kind, position)`, or keep DMs out of `channels`.

### R03-12 — No-op preference requests still write and echo (info)

- **What.** `read` (always upserts and sends `read` to all of the member's devices), `notify_set` and `block` on/off with no change. These go only to the member's own connections, never broadcast, and they are budgeted (`prefs`, `requests`).
- **Note.** "tells nobody" is honoured in spirit. Each one still causes a WAL write.

### R03-13 — `foreign_keys = ON` enforces nothing (info)

- **What.** No table declares `REFERENCES`, so the pragma does nothing, and every cascade is hand-written: `delete_channel`, `set_user_gone`, `delete_group`, `delete_message`, `purge_messages`. They were checked (§5).
- **Risk.** A future table that forgets its line in those functions leaves orphans silently.
- **Suggested fix.** A unit test that lists `sqlite_master` and fails on a table not named in a cascade list.

## 3. Table-by-table bounds inventory

| Table | Who adds | What bounds it |
|-------|----------|----------------|
| `meta` | server; owner/admin via fixed keys (`server_name`, `invites_by`, `icon`, `tables`, `cases`, `cases_group`, `sound_slots`, claim) | fixed key set; no client-chosen key |
| `users` | every admitted key | invites (gap 1), `--open` join throttle (gap 2); rows never deleted (gone members keep names) |
| `channels` (non-DM) | admin | `MAX_CHANNELS` 500 (checked in turn before commit) |
| `channels` (DM) + `dm_members` | any member via `dm_open` | `new_dms` budget (5, then 1/120 s); at most one per pair; never deleted (R03-11) |
| `messages` | members | `messages` budget 2/s; `--text-daily-kb` (250 B/row min); tombstones kept for good (R03-1); hard-deleted only with their channel |
| `mentions` | `send` | ≤ 20 from `at` (charged); `here` unbounded by online count (R03-3); removed with the message/channel |
| `reactions` | members | ≤ 20 distinct emoji per message (`MAX_REACTION_EMOJI`) × members; `reactions` budget; 250 B each charged |
| `read_state` | members | one per (member, channel they may view); removed with the channel |
| `notify_prefs` | members | scope = `server` or a channel they may view; one per (member, scope); removed with the channel |
| `blocks` | members | `MAX_BLOCKS` 1000 per member (any 64-hex key, member or not) |
| `invites` | mods, or members if allowed | 50 live per member / 1000 per mod; dead unused ones dropped on the creator's next create; used ones kept |
| `bans` | mods | `--max-bans` (10 000; `0` = no limit, operator's choice); expired rows dropped on each ban |
| `audit_log` | mods+ / every signed action | gap 7 (grows for good); a member's actions charged to the day's text |
| `groups` | admin | `MAX_GROUPS` 250 |
| `group_members` | admin | `MAX_GROUPS_PER_MEMBER` 50; cleared when a member leaves or the group is deleted |
| `channel_acl` | admin | `MAX_ACL_SUBJECTS` 100 × 8 perms × (channels + default); subjects must exist |
| `avatars` | members (avatar, card), admin (icon, sounds) | 256 kB each; `profile` budget; unused rows dropped in the same transaction (`drop_unused_files`) |
| `sounds` | admins / members by slot | `MAX_SOUNDS` 48 board-wide (checked inside the transaction) |
| `blobs` / `uploads` | members | `--upload-daily-mb` per member per UTC day, `max_upload_mb`, storage quota; unattached uploads swept hourly after 24 h; blobs removed when no file/upload names them |
| `files` | `send` with attachments | one per uploaded blob consumed (the `uploads` row is deleted atomically); removed with message/channel |
| `items` | `case_open` only | `MAX_ITEMS` 640 per member, checked in the same transaction as the insert; `cases` budget; kept with a gone key |
| `users.cases` etc. | tick, gift | `MAX_CASES` 200, `DAILY_CASES` 4; gift ≤ 10 and refused past 200 |
| tables (memory) | members | 16 seats, 4 per member, 1024 total; removed when emptied |

## 4. Missing tests (`server/tests/protocol.rs`)

- R03-1: tombstone-heavy channel or DM; `ready`/`read`/`history` stay correct (and a db unit test for the index).
- R03-2: what `cases_group` does now that the role decides.
- R03-3: a `here` message's stored rows are bounded or charged.
- R03-4: `ban` with an oversized `purge` is refused.
- R03-5: the same avatar or name a second time tells nobody.
- R03-6: a moderator cannot unban or re-ban over an admin's ban (or a test pinning that they can, if that is the decision).
- R03-7: a refused action does not spend the day's text.
- R03-8: oversized or non-hex `member_info.user`, `presence_get.user`, `history.around`, `reactions_get.id`, `unban.user`, `invite_revoke.code`.
- No test exercises the migration path in `protocol.rs`. The `db.rs` unit tests cover 10-12 and backup/refusal, which is enough for the rules as written.

## 5. Checked and upheld

- **Parameterised SQL.** Every query binds its values. The only `format!`s splice constant column lists, `<`/`>`/`ASC`/`DESC`, and table names from a fixed array (`delete_channel`).
- **Authority per request.** `dispatch` re-reads the member (`db.user`) at every frame and closes the connection if they are gone (ws.rs:769-779). Roles, ACLs, groups, DM membership, bans and blocks are all read from the database at use. `table_send` re-checks view at every frame. The case tick re-reads every counted member. `tables_reconcile` re-reads after a resync.
- **Check-then-write.** Every request, and login, runs inside `App::turn` (ws.rs:118, 609; lib.rs:232, 272). Where the work matters, the check and the write also share one SQLite transaction: `open_case` (count + cap + insert), `add_sound` (count + insert), `audited` (log + change), `claim_ownership`, `add_files` (an upload row backs exactly one attachment). The hourly upload sweep runs outside the turn, but loses to `add_files` cleanly (`UploadUsed`), and blob unlinks are rechecked under the store lock.
- **Cascades.**
  - Deleting a channel removes messages, reactions, mentions, read state, ACL rows, notify prefs and files, and unlinks blobs, all in one transaction; tables on it end.
  - A member who goes loses their role, groups, ACL entries (with an `r:admin` placeholder so a list never empties), live invites, avatar and card.
  - Deleting a group is refused while an ACL names it, and takes `cases_group` and memberships along.
  - Deleting a message removes reactions, mentions and files.
  - No orphan found that still grants access: `channels_of_blob` joins `channels`, so a file row of a deleted channel cannot authorise a download.
- **Migrations.** Each runs in its own transaction with `user_version`. A newer schema is refused. A private (0600) `VACUUM INTO` copy is renamed into place only when complete, and an existing copy is kept. Migration 12's data step keeps lists non-empty.
- **Ids.** Channel (12 B), group (8 B), item (8 B), file (16 B) and audit (16 B) ids and invite codes are server-random. A DM id is derivable, but every DM path checks membership and refuses in the same words as "not there". `seq` disclosure is gap 14.
- **Overflow.**
  - Counters are read through `try_from` + `saturating`; `Tally` saturates; `count_upload` gets `try_from(size)` after a cap.
  - `set_read` and `set_dm_archived` clamp with `max(0)` and to the channel's newest message.
  - `cases` and `heat`/`tier` rows that are out of range are shown to nobody (`skin_of`, `item_columns`).
- **Panics.** No `unwrap` or indexing on stored or client data outside tests. The poisoned mutex is recovered with `into_inner`. `&member.id[..8]` is on a verified 64-hex key. Database errors become `internal` with a fixed message.
- **Bounded reads.** History ≤ `HISTORY_PAGE`; bans and invites ≤ `MAX_LIST`; files ≤ 2000; the audit log scans ≤ 5000 a page; items ≤ 640; ids lists ≤ 50.

## 6. Open questions

1. R03-2: is `cases_group` meant to be retired, or to apply together with `regular`? The tests and docs disagree; the owner should decide, then the docs follow.
2. R03-6: are bans meant to be shared by all moderators? If so, Roles should say so.
3. R03-3: is `here` meant to store per-recipient rows at all, given `mention_all` manages with a flag?
4. Should tombstones (R03-1) ever be dropped, e.g. after a year, once replay protection could come from something cheaper (a Bloom filter or a per-author high-water `ts`)?
