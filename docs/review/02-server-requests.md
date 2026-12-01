# Review 02: server request handlers — gap report

Reviewed at `bef43a4` (main). Nothing in the code was changed. Every finding
was checked in the code, and the "nothing changed, everyone told" findings
were also run as a scratch test against a real server. That test was not
committed.

## 1. Scope

Every client→server request after login, as parsed in `server/src/proto.rs`
(`ClientMsg`, `Action`) and handled in `server/src/ws.rs` (`Conn::dispatch`,
`Conn::apply`). The ones covered here:

- messages: `send`, `edit`, `delete`, `react`, `reactions_get`, `history`,
  `messages_get`
- ephemeral messages: `eph`, `eph_piece`, `eph_cancel` (`server/src/ephemeral.rs`)
- signed actions (`act`), every `Action` kind: `leave`, `role`, `timeout`,
  `kick`, `ban`, `unban`, `voice_mute`, `voice_kick`, `invite_create`,
  `invite_revoke`, `channel_create`, `channel_update`, `channel_delete`,
  `acl_set`, `group_create`, `group_update`, `group_delete`, `group_member`,
  `server_update`, `tables`, `cases`, `case_gift`, `file_move`, `file_delete`
- read marks and personal settings: `read`, `notify_set`, `dm_open`,
  `dm_policy`, `dm_archive`, `block`, `poke`
- names and pictures: `set_name`, `set_avatar`, `set_card`, `set_icon`
- lookups: `members_get`, `member_info`, `presence_get`, `acl_get`,
  `audit_get`, `invite_list`, `bans_get`
- soundboard: `sound_add`, `sound_update`, `sound_delete`, `sound_slots`
- cases: `case_open`, `case_wear`, `case_drop` (`server/src/cases.rs`,
  `App::cases_tick`)
- the unsigned frames from before `act` (`channel_create`, `channel_delete`,
  `server_rename`, `invite_create`, `set_role`) and `active`

Not covered here, because other reviews own them: the handshake, voice and
screen frames, tables, uploads (`file_begin`, `file_cancel`, `files_list`).
They appear only where a handler above calls into them.

The rules used are the ones in `CLAUDE.md` and in `docs/ARCHITECTURE.md` →
"Clients are not trusted" (numbered 1–9 there) and "Abuse resistance".

## 2. Findings

| ID | Severity | Where | Rule | Already a known gap? |
|---|---|---|---|---|
| R02-1 | medium | `server/src/app.rs:1587`, `server/src/ws.rs:2440`, `server/src/cases.rs:6`, `:30` | 7 (mislead), 5, 3 | no |
| R02-2 | low | `server/src/ws.rs:2157-2311` | 5 | no (gap 12 names the cost of a resync, not the no-op) |
| R02-3 | low | `server/src/ws.rs:929-938`, `:1054-1070`, `:1113-1125`, `:1355-1362` | 5 | no |
| R02-4 | low | `server/src/ws.rs:1341-1353`, `server/src/db.rs:1718-1767` | 2 | no |
| R02-5 | low | `server/src/ws.rs:1026-1125` | Protocol → Actions ("There is no other way to change the server") | partly, gap 10 (soundboard only) |
| R02-6 | low | `server/src/ws.rs:1238-1331` | 4, 5 | no |
| R02-7 | low | `server/src/ws.rs:2646-2652` | 4 (what is counted should be what is stored) | no |
| R02-8 | low | `server/src/ws.rs:1212-1236`, `server/src/db.rs:1256-1302` | 2 | no |
| R02-9 | info | `server/src/ws.rs:1757-1784` | 4 | no |

Count: 0 high, 1 medium, 7 low, 1 info.

### R02-1 — The `cases` group decides nothing, yet it is stored, logged and announced

- **Severity:** medium
- **Where:** `server/src/app.rs:1573-1595` (`cases_counting`),
  `server/src/ws.rs:2440-2473` (`Action::Cases`), `server/src/ws.rs:543`
  (`cases_group` in `ready`), `server/src/ws.rs:1887-1896` (who may give
  `regular`), `server/src/cases.rs:6-7`, `:30`
- **Rules broken:**
  - Rule 7: *"Do not pass on what would mislead or break an honest client."*
  - Rule 5: *"A request that changes nothing is not broadcast and not logged."*
  - Rule 3: *"Decide authority at every request from the database"*, measured
    against the documented authority. The Roles section says the owner
    *"names the group that earns them"*.
- **What happens:** commit `7b21209` ("the role Mitglied (regular) earns
  cases") changed who earns. `cases_counting` now keeps whoever has
  `m.role >= Role::Regular` (`app.rs:1587-1593`) and never reads
  `cases_group`. The `cases` action still does all of the following with
  `group`:
  - checks it (`ws.rs:2442-2448`)
  - writes it (`db::set_cases_group`)
  - adds an audit entry
  - sends `ready` to everyone online (`ws.rs:2469-2471`)
  - lists it as `cases_group` in every `ready`

  The existing test says so itself: `time_in_voice_is_counted_by_the_server_for_members_only`
  (`server/tests/protocol.rs:9476`): *"Being in a group is nothing: the role
  "regular" (Mitglied) is what earns."*
- **Failure scenario:**
  1. The owner names group "friends" as the group that earns. The client
     tells everyone that.
  2. Nobody in "friends" earns anything.
  3. Every moderator can make anyone `regular` (`require(me, Role::Mod)` for
     `role <= Regular`, `ws.rs:1889-1896`), and that person earns.

  So deciding who earns has moved from the owner to every moderator, while
  the server still reports the owner's setting.
- **Documentation that no longer matches the code:**
  - `docs/ARCHITECTURE.md` → Cards and cases ("Who earns. The members of one
    group…", "at least one other member is in the same voice channel
    (`NEEDS_COMPANY`)").
  - Roles (four roles; `regular` is missing).
  - Abuse resistance ("group membership at every look at who is in voice").
  - Known gap 24 ("Earning asks only that two members are in one voice
    channel"). But `NEEDS_COMPANY` is `false` (`cases.rs:30`), so one person
    alone earns.
- **Suggested fix:** pick one model.
  - If the role is the model: refuse `group` in the `cases` action
    (`unsupported` or "Nothing to change") and stop listing `cases_group` in
    `ready`, or remove the feature. Say in the docs that moderators decide
    who earns by giving `regular`. Update Roles, Cards and cases, and gap 24.
  - If the group is the model: put the group check back into
    `cases_counting`.
- **Suggested test:** `a_cases_group_that_decides_nothing_is_not_taken`.
  The owner sends `{"k":"cases","group":G}`. Expect it refused, with no
  audit entry and no `ready` to others. Or, under the other model, a member
  of G earns and a `regular` outside G does not.

### R02-2 — Signed actions that change nothing are logged and send `ready` to everyone

- **Severity:** low
- **Where:**
  - `group_update`: `ws.rs:2248-2269`. No check for "nothing to change";
    `name` and `color` may both be absent or equal to what is stored.
  - `acl_set`: `ws.rs:2202-2225`. The same list again, or `null` where no
    list is set.
  - `channel_update`: `ws.rs:2185-2190`. Any `position` counts as a change,
    including the one the channel already has.
- **Rule broken:** rule 5, *"A request that changes nothing is not
  broadcast and not logged."* (Architecture: *"Asking for the state that
  already holds … is not broadcast and not logged."*)
- **Confirmed by scratch test:** with an owner and one member, each of
  these was answered with `acted`, the member received `ready` each time,
  and the audit log grew by one entry for each:
  - `{"k":"group_update","id":G}` with no fields
  - `acl_set` of `["r:member"]` twice
  - `acl_set` `null` on a permission with no list
  - `channel_update` with the channel's current `position`
- **Failure scenario:** each of these sends a full `ready` to every person
  online, about 7 ms each (gap 12). An admin's budget (30 at once, then
  1 a second) is enough to keep doing it without changing anything. The
  log also gets entries that record no change.
- **Suggested fix:** compare with what the database holds before
  committing, and refuse with "Nothing to change." like `role`,
  `voice_mute`, `group_member`, `server_update` and `tables` already do:
  - `group_update`: name and color against the stored group.
  - `acl_set`: the sorted, deduplicated list against `db.acl(channel)[perm]`.
  - `channel_update`: `position == current.position`. `Channel` carries
    `position`.
- **Suggested test:** extend `what_names_nothing_changes_nothing` with these
  four cases: refused, `expect_no("ready")` for another member, and no new
  audit entry.

### R02-3 — Name and pictures that stay the same are still written and told to everyone; so is a sound that stays the same

- **Severity:** low
- **Where:**
  - `set_name`: `ws.rs:1355-1362`. `db.set_user_name` always writes, and
    `broadcast_member` always sends.
  - `set_avatar`: `ws.rs:929-938`. `db.set_avatar` always writes and also
    runs `drop_unused_files`, a scan of `avatars` against four tables.
  - `set_icon`: `ws.rs:1113-1125`. `icon_changed` always sends `server` to
    everyone.
  - `sound_update`: `ws.rs:1054-1070`. `db.update_sound` returns the number
    of rows matched (`db.rs:1011-1022`), so the same name, color and role
    still count as a change, and everyone gets `resync(app, None)`.
- **Rule broken:** rule 5, quoted above.
- **Confirmed by scratch test:**
  - `set_name` with the current name: the other member got a `member` frame.
  - `set_icon` with no data while there is no icon: everyone got `server`.
  - `set_avatar` with no data while there is no avatar: everyone got `member`.
- **Failure scenario:** each member can make everyone receive a `member`
  frame three times at once, then once every 5 s (`profile`), without
  changing anything. For admins and the owner, `sound_update` and
  `set_icon` do the same with a whole `ready` or `server` frame.
- **Suggested fix:** do what `set_card` already does (`db.rs:779-800`):
  compare with the stored value inside the transaction, return
  `Ok(false)`, and skip the broadcast.
- **Suggested test:** `the_same_name_or_picture_again_tells_nobody`: each
  request is sent twice; another member sees only one frame.

### R02-4 — `reactions_get` answers with a list that has no fixed upper limit

- **Severity:** low
- **Where:** `ws.rs:1341-1353`; `db.rs:1718-1767` (`set_reaction` limits
  only the number of *different* emoji, to 20; `reactions` returns every
  row).
- **Rule broken:** rule 2, *"Give everything an end: every text, list and
  number … (a table, a list in `ready`, a frame)."*
- **Failure scenario:**
  1. Each member may add each of the 20 emoji to a message: 20 rows each.
  2. One serialised reaction (`user` 64 hex, `sig` 128 hex, `ts`, emoji,
     keys) is about 240 bytes. So the answer is about 4.8 kB per member who
     reacted.
  3. At about 1 700 such members, one `reactions` frame passes the 8 MB the
     server queues for a connection, and the connection that asked is
     closed.
  4. The web client asks for the signed reactions of the messages on
     screen. So everyone who scrolls to that message is disconnected, every
     time.

  On an `--open` server, identities are cheap (gap 2).

  `read()` checks the backlog before the answer is put together, not its
  size.
- **Suggested fix:** pick one:
  - limit the rows per message (for example 20 emoji × a per-emoji count);
  - page `reactions_get` (`before`, `limit`, `more`);
  - or answer with at most N rows and a `more` flag.

  Also list the limit in `limits`.
- **Suggested test:** `the_reactions_of_a_message_have_an_end`: fill a
  message past the limit, then check that the answer is under it and says
  `more` or refuses.

### R02-5 — Soundboard, sound slots and the server picture change the server without a signature and without the audit log

- **Severity:** low
- **Where:** `ws.rs:1026-1125` (`sound_add`, `sound_update`,
  `sound_delete`, `sound_slots`, `set_icon`).
- **Rule broken:** `docs/ARCHITECTURE.md` → Actions: *"Whatever changes the
  server itself … is stated the same way: an `act` frame … There is no
  other way to change the server."* and *"A connection alone … carries no
  authority over the server: that takes the key."*
- **Failure scenario:** a connection that was relayed under gap 10, or any
  admin or owner session, can do all of these with no signature and no
  entry in the log that admins read:
  - replace or delete every sound;
  - set the owner-only `sound_slots`;
  - replace the server picture.

  Gap 10 names "for an admin the soundboard". It does not name the owner's
  `sound_slots` or `set_icon`, and the Actions section says the opposite.
- **Suggested fix:** make these signed actions (`{"k":"sound_update",…}`
  and so on, with the file still in a separate frame or referenced by
  hash). Or, at least, write them in Known gaps and correct the Actions
  section.
- **Suggested test:** `what_changes_the_server_is_signed` should also cover
  sounds and the icon. A relayed or unsigned connection is refused, or the
  limitation is documented.

### R02-6 — Read marks and settings answer every device of the member even when nothing changed; `read` has no budget of its own

- **Severity:** low
- **Where:**
  - `read`: `ws.rs:1312-1317`. Only the general `requests` budget (60 at
    once, then 30 a second). Each one does an upsert in `set_read`
    (`db.rs:1465-1480`) and sends `read` to all of the member's
    connections, whether or not the mark moved.
  - `block`, `dm_policy`: `ws.rs:1238-1279`. Each sends `dm_settings` to
    all of the member's devices, carrying the whole block list (up to 1 000
    ids, about 66 kB), even when it was unchanged.
  - `notify_set`: `ws.rs:1319-1331`. Sends `notify` to all devices even
    when unchanged.
- **Rules broken:**
  - Rule 4: *"Put whatever is stored, fans out or costs work on a budget in
    `server/src/budget.rs`."*
  - Rule 5: *"A request that changes nothing is not broadcast …"*. The
    frames go only to the member's own devices, so this is the mild form.
- **Confirmed by scratch test:** 50 identical `read` frames with `seq: 0`
  were answered with 50 `read` frames.
- **Failure scenario:** `read` costs one database write per request, at up
  to 30 a second for each member, with 8 frames going out for each.
  `block` and `dm_policy` with a full list send 8 × 66 kB once a second
  after a burst of 30.
- **Suggested fix:**
  - Give `read` the `prefs` budget, or one of its own.
  - Have `set_read`, `set_block`, `set_dm_open` and `set_notify_pref`
    return whether anything changed. When nothing did, answer only the
    asking connection, or not at all.
- **Suggested test:** `a_read_mark_that_does_not_move_tells_no_device`.

### R02-7 — A reaction that is already there, or one refused for the emoji limit, still uses up the day's text

- **Severity:** low
- **Where:** `ws.rs:2646-2652`. `count_text("", None, 1)` runs before
  `set_reaction`. `set_reaction` then does `INSERT OR IGNORE` (no change)
  or returns `None` (20 different emoji already).
- **Rule broken:** rule 4, as the server itself words it for messages at
  `ws.rs:2802`: *"only what would be stored uses up the day"*.
- **Failure scenario:** an honest client that resends a reaction after a
  lost answer, or reacts to a full message, loses 250 bytes of
  `--text-daily-kb` each time for nothing that was stored.
- **Suggested fix:** count only when the row is actually inserted. For
  example, check whether it is present first, or count inside the same
  transaction and roll back if nothing was inserted.
- **Suggested test:** `a_reaction_given_twice_counts_once` with a small
  `--text-daily-kb`.

### R02-8 — A member can open as many empty conversations as there are members

- **Severity:** low
- **Where:** `ws.rs:1212-1236`, `db.rs:1256-1302`.
- **Rule broken:** rule 2, *"anything a member can add to (a table, …)"*
  must have an end.
- **What happens:**
  - Each new `dm_open` adds a `channels` row and two `dm_members` rows that
    are never removed.
  - The only limit is `new_dms`: 5 at once, then one every 2 minutes, which
    is about 720 a day with no total.
  - In total this is bounded by the number of members, not by a constant.
  - `dms()` (used by `ready`) reads every such row and only afterwards
    drops the empty ones (`dms_where`, then `retain`), so each `ready` of
    the member, and of each person they opened a conversation with, costs
    more.
- **Suggested fix:** cap the conversations a member has without messages
  (for example 100), or drop empty ones after a while.
- **Suggested test:** `a_member_opens_only_so_many_empty_conversations`.

### R02-9 — An action whose id was already used for something else still uses up the day's text

- **Severity:** info
- **Where:** `ws.rs:1757-1784`. For a member (`free == false`),
  `count_text` runs before `db.audited`. `audited` then returns `None`
  because the id exists, and the request is refused as "Duplicate action
  id."
- **Impact:** a few hundred bytes of the day's text for a refused request.
  An exact retry is caught earlier (`ws.rs:1715`) and costs nothing.
- **Suggested fix:** count after the `INSERT OR IGNORE` succeeds, inside
  the same transaction.

## 3. Per-request checklist

Legend: ✓ upheld · ✗ broken (finding) · ~ mild / see note · n/a

Columns:

- Fields: every field checked
- Bounded: every text, list and number has an end
- Auth DB: authority read from the database at the request
- Budget: a budget in `budget.rs`
- No-op silent: nothing changed → no broadcast, no log
- No panic: no panic or unchecked arithmetic on client input
- Forward ok: nothing passed on that misleads an honest client
- Errors: short, and what may not be seen is refused like what is not there

| Request | Fields | Bounded | Auth DB | Budget | No-op silent | No panic | Forward ok | Errors |
|---|---|---|---|---|---|---|---|---|
| `send` | ✓ id, ts, content, meta, sig, files, mentions | ✓ | ✓ channel `Send`, block, DM | ✓ messages, day text | ✓ duplicate refused before counting | ✓ | ✓ signed | ✓ |
| `edit` | ✓ (id looked up, not form-checked; harmless) | ✓ | ✓ author, `Send`, block | ✓ messages, day text | ~ same text is a new signed state | ✓ | ✓ | ✓ |
| `delete` | ✓ | ✓ | ✓ rank, `ManageMessages`, DM excluded | ✓ actions | ✓ a tombstone is not found | ✓ | ✓ | ✓ |
| `react` | ✓ emoji, ts, sig | ✓ 20 different emoji | ✓ `React`, block | ✓ reactions; ✗ R02-7 | ✓ not broadcast when unchanged | ✓ | ✓ | ✓ |
| `reactions_get` | ✓ | ✗ R02-4 | ✓ view; hidden = not found | ✓ reads | n/a | ✓ | ✓ | ✓ |
| `history` | ✓ limit clamped, seq any i64 (SQL only) | ✓ 50 | ✓ view | ✓ reads, backlog | n/a | ✓ | ✓ | ✓ |
| `messages_get` | ✓ | ✓ 50 | ✓ | ✓ reads | n/a | ✓ | ✓ | ✓ |
| `eph` | ✓ id, ts, clock, ttl, meta files only, content | ✓ 8 MB, 10 files | ✓ `Send`/`Attach`, block, DM | ✓ messages, relay bytes × connections | n/a | ✓ saturating | ✓ | ✓ |
| `eph_piece` | ✓ length before decoding, offset, hash | ✓ 192 kB, 2 per member / 256 per server | ✓ access checked again for every piece | ~ requests only; paid up front by `relay` | n/a | ✓ `checked_add` | ✓ | ✓ |
| `eph_cancel` | ✓ | ✓ | ✓ only one's own | ~ requests | ✓ | ✓ | ✓ | ✓ |
| `act` (envelope) | ✓ id, length ≤ 4096, no `\n`, ts, sig, JSON | ✓ | — | ✓ actions; member's day text | — | ✓ | ✓ | ✓ unknown → `unsupported` |
| `leave` | ✓ | ✓ | ✓ owner cannot | ✓ free | ✓ | ✓ | ✓ | ✓ |
| `role` | ✓ | ✓ | ✓ below me; `regular` by moderators (see R02-1) | ✓ | ✓ "already" | ✓ | ✓ | ✓ |
| `timeout` | ✓ until ≤ 28 d + 1 h, reason | ✓ | ✓ below | ✓ | ~ the same `until` again is logged | ✓ `until - now` with until > now | ✓ | ✓ |
| `kick` | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| `ban` | ✓ hex user, until, reason, purge > 0 | ✓ `--max-bans` | ✓ below | ✓ | ~ the same ban again is logged | ✓ saturating purge | ✓ | ✓ (gap 15: purge reaches unseen channels) |
| `unban` | ~ form not checked (SQL only) | ✓ | ✓ moderator | ✓ | ✓ not found | ✓ | ✓ | ✓ |
| `voice_mute` / `voice_kick` | ✓ | ✓ | ✓ below; kick: channel seen | ✓ | ✓ | ✓ | ✓ | ✓ same words |
| `invite_create` | ✓ expires saturating, valid_time | ✓ 50 / 1000 | ✓ `member_invites` | ✓ | n/a | ✓ | ✓ | ✓ |
| `invite_revoke` | ~ code form (SQL only) | ✓ | ✓ moderator | ✓ | ✓ `Gone` | ✓ | ✓ | ✓ |
| `channel_create` | ✓ name, kind ≠ dm, view subjects | ✓ 500, 100 subjects | ✓ admin | ✓ | n/a | ✓ | ✓ | ✓ |
| `channel_update` | ✓ name, topic, position 0..=100 000 | ✓ | ✓ admin, not DM | ✓ | ✗ R02-2 (position) | ✓ | ✓ | ✓ |
| `channel_delete` | ✓ | ✓ | ✓ | ✓ | ✓ duplicate checked before voice is emptied | ✓ | ✓ audience only | ✓ |
| `acl_set` | ✓ perm, subjects exist | ✓ 100 | ✓ admin, not DM | ✓ | ✗ R02-2 | ✓ | ✓ | ✓ |
| `group_create` | ✓ name, color | ✓ 250 | ✓ admin | ✓ | n/a | ✓ | ~ duplicate group names allowed | ✓ |
| `group_update` | ✓ | ✓ | ✓ | ✓ | ✗ R02-2 | ✓ | ✓ | ✓ |
| `group_delete` | ✓ in use refused | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| `group_member` | ✓ | ✓ 50 per member | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| `server_update` | ✓ | ✓ | ✓ owner | ✓ | ✓ | ✓ | ✓ | ✓ |
| `tables` | ✓ | ✓ | ✓ admin, `--no-tables` | ✓ | ✓ | ✓ | ✓ | ✓ |
| `cases` | ✓ group exists | ✓ | ✓ owner | ✓ | ~ | ✓ | ✗ R02-1 | ✓ |
| `case_gift` | ✓ 1..=10, member | ✓ 200 | ✓ owner, cases on | ✓ | n/a | ✓ saturating | ✓ receiver only | ✓ |
| `file_move` / `file_delete` | ✓ folder, name, place | ✓ | ✓ rank, `ManageMessages` | ✓ | ✓ the same place refused | ✓ | ✓ | ✓ |
| `read` | ✓ seq clamped | ✓ | ✓ view | ✗ R02-6 (requests only) | ✗ R02-6 (own devices) | ✓ | ✓ | ✓ |
| `notify_set` | ✓ scope viewable, level enum | ✓ rows ≤ channels | ✓ | ✓ prefs | ~ R02-6 | ✓ | ✓ | ✓ |
| `dm_open` | ✓ member, not self | ✗ R02-8 | ✓ policy, block | ✓ new_dms | ✓ existing conversation writes nothing | ✓ | ✓ | ~ "blocked" says more than "not found", by design |
| `dm_policy` | ✓ enum | ✓ | n/a | ✓ prefs | ~ R02-6 | ✓ | ✓ | ✓ |
| `dm_archive` | ✓ hex id, own conversation, seq clamped | ✓ | ✓ | ✓ prefs | ✓ | ✓ | ✓ | ✓ |
| `block` | ✓ hex, not self | ✓ 1000 | n/a | ✓ prefs | ~ R02-6 | ✓ | ✓ | ✓ |
| `poke` | ✓ | ✓ 100 chars | ✓ online, block, policy | ✓ pokes | n/a | ✓ | ✓ | ✓ |
| `set_name` | ✓ `clean_name` | ✓ 32 | ✓ active | ✓ profile | ✗ R02-3 | ✓ | ~ duplicate names (see section 6) | ✓ |
| `set_avatar` | ✓ format, size, sides | ✓ 256 kB | ✓ active | ✓ profile | ✗ R02-3 | ✓ | ✓ | ✓ |
| `set_card` | ✓ band 2–4:1, 1536 × 512 | ✓ | ✓ active | ✓ profile | ✓ | ✓ `u64` maths | ✓ | ✓ |
| `set_icon` | ✓ | ✓ | ✓ owner, active | ✓ profile | ✗ R02-3 | ✓ | ✓ | ✓ (R02-5: unsigned) |
| `members_get` | ✓ hex filter | ✓ 50 | n/a | ~ requests | n/a | ✓ | ✓ | ✓ |
| `member_info` | ~ form (SQL only) | ✓ | ✓ moderator | ~ requests | n/a | ✓ | ✓ | ✓ |
| `presence_get` | ~ form (SQL only) | ✓ | ✓ voice hidden when not viewable | ~ requests | n/a | ✓ | ✓ | ✓ |
| `acl_get` | ✓ | ✓ 8 × 100 | ✓ admin | ~ requests | n/a | ✓ | ✓ | ✓ |
| `audit_get` | ✓ limit clamped 1..=100 | ✓ | ✓ moderator, filtered by sight | ✓ reads | n/a | ✓ | ✓ | ✓ |
| `invite_list` / `bans_get` | ✓ | ✓ 1000 | ✓ moderator | ✓ reads | n/a | ✓ | ✓ | ✓ |
| `sound_add` | ✓ name, color, role ≤ admin, file | ✓ 48 sounds, 256 kB | ✓ admin, active | ✓ actions | n/a | ✓ | ✓ | ✓ (R02-5) |
| `sound_update` | ✓ | ✓ | ✓ | ✓ actions | ✗ R02-3 | ✓ | ✓ | ✓ (R02-5) |
| `sound_delete` | ~ id form (SQL only) | ✓ | ✓ | ✓ | ✓ not found | ✓ | ✓ | ✓ (R02-5) |
| `sound_slots` | ✓ ≤ 64 | ✓ | ✓ owner | ✓ | ✓ | ✓ | ✓ | ✓ (R02-5) |
| `case_open` | ✓ no fields read | ✓ 640 items | ✓ cases on, active | ✓ cases | n/a | ✓ | ✓ | ✓ `ref` |
| `case_wear` | ✓ hex 16 before DB | ✓ | ✓ own item only | ✓ cases | ✓ | ✓ | ✓ | ✓ same words |
| `case_drop` | ✓ | ✓ | ✓ | ✓ cases | ✓ an unshown row is dropped silently | ✓ | ✓ | ✓ |
| legacy unsigned frames | n/a | n/a | refused | ✓ requests | ✓ | ✓ | ✓ | ✓ `unsupported` |
| `active` | n/a | n/a | n/a | ✓ requests | ✓ | ✓ | n/a | n/a |

In every row: each request first reads the member from the database
(`ws.rs:775`), and a removed member's connection is closed. All requests go
through the member's `requests` budget and take their turn in the line
(`ws.rs:592-610`).

## 4. Missing tests (`server/tests/protocol.rs`)

- No-op actions: `group_update` with no change, `acl_set` with the same
  list or `null` on no list, `channel_update` to the current position. Each
  should be refused with no `ready` and no audit entry (R02-2).
  `what_names_nothing_changes_nothing` covers only ids that do not exist.
- No-op profile and board requests: `set_name` with the same name,
  `set_avatar` and `set_icon` with the same picture or none, `sound_update`
  with the same values (R02-3). Only `set_card` has such a test.
- `cases` action with `group` while earning ignores it (R02-1). The current
  test confirms that the group does nothing, but still expects the action
  to be `acted`.
- An upper limit for `reactions_get` (R02-4).
- A `read` flood, and a `read` that does not move (R02-6).
- A reaction given twice is counted once against the day (R02-7).
- A limit on empty conversations (R02-8).
- Unsigned changes to the server by sounds and the icon (R02-5): there is
  no test that says they are deliberately allowed.

## 5. Checked and upheld

- **Signatures** for `send`, `edit`, `delete`, `react`, `eph`, `poke`, `act`
  are verified over the exact signed string before anything is stored or
  passed on. `meta` is stored and passed on byte for byte.
- **Times:** `check_ts` (`0..=MAX_TIME_MS`) on every signed time. `eph`
  must also be within 10 minutes of the server's clock. Timeouts and bans
  are checked for range, with no overflow (`until > now` is checked before
  `until - now`; saturating maths for `expires_in` and `purge`).
- **`meta` checks** (`check_meta`, `check_eph_meta`):
  - ≤ 4096 bytes, one line, an object;
  - `re` is an id; `at` ≤ 20 hex keys; flags are booleans;
  - files 1–10, checked one by one (hash, name, size > 0, mime 1–100
    bytes, `w`/`ht` paired, `sp` true);
  - folder form; ephemeral meta holds `files` only, with 8 MB total and no
    hash twice.
- **Content:** ≤ 4000 characters, no NUL, not empty without files.
- **Edits** cannot add or change files, `dir` or the reply target. They are
  refused across a block, and an older `ts` than the last edit is refused.
- **Deletes:** moderators act only on those strictly below them;
  `ManageMessages` is decided per channel; no moderation in conversations
  (`allowed` limits DMs to `View`/`Send`/`React`); a tombstone is not found
  again, so there is no second log entry.
- **Reactions:** removing one that is not there, or adding one that is,
  tells nobody.
- **Who may see what:** channel lookups refuse what may not be seen as
  "not found" (`Conn::channel`). The same holds for `reactions_get`, a
  `history` `around` target, the `voice_kick` target, and wearing someone
  else's item.
- **Ephemeral relay:**
  - access is checked again for every piece;
  - recipients who lose access are removed and told;
  - there is no unchecked arithmetic (`checked_add`, `file` as `usize` via
    `try_from`);
  - base64 length is checked before decoding;
  - the transfer is bound to the sender's session.
- **Duplicate ids:** a duplicate message id is refused before the day is
  counted. An `act` id stands for one action. A retried `act` is confirmed
  without being applied again. `channel_delete` checks the duplicate id
  before emptying voice.
- **Settings that report "already so":** `role`, `voice_mute`,
  `group_member`, `server_update`, `tables`, `cases` (for `on`),
  `sound_slots`, `set_card`, `case_wear`, `dm_archive`, `file_move`.
- **Cases:**
  - item ids are checked for form before the database;
  - the roll is drawn from `getrandom` with the uneven end of the range
    rejected;
  - limits of 200 cases and 640 items; a gift is checked against 200 held
    and refused rather than cut;
  - `cases` frames go only to the member's own devices; `case_opened` goes
    only to the asking connection; errors carry `ref: "case_open"`.
- **Error text** is cut at 300 bytes on a character boundary. `ref` is not
  echoed beyond 64 bytes. Internal errors are logged, and the client is
  told only "Internal server error."
- **No `unwrap`, indexing or unchecked arithmetic on client input** was
  found in the handlers reviewed. The only slice, `check_color`'s
  `&c[1..]`, comes after `starts_with('#')`. `sound_slots` matches on a
  slice pattern, not an index.

## 6. Open questions

1. **Who earns cases (R02-1):** is the role `regular` the intended model
   from now on? If so, the `cases` group, `cases_group` in `ready`, the
   ARCHITECTURE sections Roles and Cards and cases, and gap 24 need to
   change. Separately: is it intended that moderators, not the owner, now
   decide who earns?
2. **Deleting one's own message while timed out:** this is allowed
   (`ws.rs:2684` does not call `active`). Is retracting meant to be outside
   "may read, not take part"? It looks deliberate but is not documented.
3. **Duplicate display names:** `clean_name` keeps out invisible
   characters, but nothing stops a member from taking exactly the name of
   the owner or an admin. Is telling them apart left to the client (key,
   role badge)? If so, it could be named next to gap 16.
4. **Revoking and lifting across ranks:** a moderator may revoke an
   admin's or the owner's invites, and lift bans that an admin set
   (`invite_revoke`, `unban` check only `Role::Mod`). The ranking rule is
   about acting on people, so this is probably intended, but it is not
   written down.
5. **Moving a channel to position 0:** `channel_update` then also shifts
   every conversation row (DMs have `position` 0 in `channels`,
   `db.rs:2093-2096`). This is harmless today but costs one write per
   conversation on the server.
