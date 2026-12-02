# Review 05 — server budgets, limits and configuration

Reviewer area 05. A review only: no code was changed. Every finding below
was read in the code at the commit this branch starts from (`main`), and
the ones marked *confirmed* were also run against an in-process server
with a throwaway test in `server/tests/protocol.rs`, which was then
reverted.

## 1. Scope

Read in full: `server/src/budget.rs`, `server/src/limits.rs`,
`server/src/config.rs`, `server/src/ephemeral.rs`, `server/src/main.rs`,
`server/src/lib.rs`. To build the cost inventory, every arm of
`Conn::dispatch` (`server/src/ws.rs`), the login path (`handle`,
`handshake`, `admit`, `enter`), `Outbox` and the session registry
(`server/src/app.rs`), the HTTP routes (`server/src/web.rs`), the daily
counters (`server/src/db.rs`), and the media budgets in
`server/src/voice.rs`. Held against `CLAUDE.md` and
`docs/ARCHITECTURE.md` → "Clients are not trusted", "Abuse resistance"
and the 24 "Known gaps".

Questions asked of the area:

- Which operations store data, fan out or cost work, and what budget
  covers each one?
- Are budgets per member, shared across that member's connections and
  kept across reconnects?
- Can the refill arithmetic overflow, go negative or panic?
- Do the limits in `limits.rs` match the code and the architecture
  document?
- Is unsent data capped per connection?
- Does config parsing reject nonsense, and does it warn when a
  protection is switched off?
- Does time-based logic survive clock jumps?

## 2. Findings

| ID | Sev. | Where | In short | Known gap? |
|----|------|-------|----------|------------|
| R05-1 | medium | `web.rs:46-60`, `web.rs:153-160`, `lib.rs:342-351` | No rate budget at all for HTTP requests. Each anonymous keep-alive connection can ask as fast as it likes, and some routes hit the database every time. | partly 5; anonymous case no |
| R05-2 | medium | `ws.rs:899`, `911`, `1127`, `1302`, `1312` | `members_get`, `presence_get`, `member_info`, `acl_get` and `read` skip `reads` and the 1 MB unread check. `members_get` echoes duplicate ids. *Confirmed.* | contradicts 12 |
| R05-3 | low | `ws.rs:1312-1317`, `db.rs:1465`; also `ws.rs:1238`, `1266`, `1319` | `read` that moves nothing still writes and is told to every connection of the member. The same for unchanged `block`, `dm_policy` and `notify_set`. *Confirmed for `read`.* | no |
| R05-4 | low | `ws.rs:2946-2956`, `ws.rs:2993-3075` | The `relay` budget counts raw file bytes, not what is sent. Pieces may be 1 byte, each piece costs only `requests`, and per-frame overhead is not counted. | no |
| R05-5 | low | `ephemeral.rs:29-33`, `145-148`, `163-175`; `ws.rs:2929` | 128 members can hold all 256 ephemeral transfer slots for 15 minutes each by trickling 1-byte pieces to their own second connection. | no (same shape as 21) |
| R05-6 | low | `config.rs:268-299` | A `0` that switches off `--max-connections-per-ip`, `--max-connects-per-minute`, `--text-daily-kb` or `--max-bans` is not warned about. | no |
| R05-7 | low | `ARCHITECTURE.md:1312` vs `voice.rs:349-350`; `ARCHITECTURE.md:1247` vs `budget.rs:126-129` | Numbers in the doc that differ from the code: new streams, and table bytes going out. | no |
| R05-8 | info | `db.rs:535-559`, `ws.rs:1611`, `ws.rs:3135` | The daily text and upload counters use the wall-clock day. A clock step across midnight, backwards or forwards, gives everyone a fresh day. | no |
| R05-9 | info | `budget.rs:31-40`, `budget.rs:51-62` | `take_n` treats a negative `n` as success and takes nothing. `try_take` would panic on an extreme `per_second`. No caller can reach either today. | no |
| R05-10 | info | `ws.rs:181-191` | The `logins` token is taken after `admit` (signature check, database reads, invite redemption), so a refused login has already cost that work. | partly 8/9 |

### R05-1 — HTTP requests have no budget (medium)

- **Where:** `server/src/web.rs:46-60` is the router: `/api/info`,
  `/api/avatar/{hash}`, `/api/file/{hash}`, `/f/{hash}/{name}`,
  `/desktop/…`, `/api/upload/{ticket}` and static files. No rate layer
  is applied to it, here or in `lib.rs:342-351`, where only
  `http1_only` and `header_read_timeout` are set.
  `web.rs:153-160`: `avatar` runs `app.db.avatar(&hash)` for any
  64-hex-digit path, with no authentication. `web.rs:430-433`: an
  unknown upload ticket runs `tickets.expire`, a scan of every open
  ticket.
- **Rule broken:** "Put whatever is stored, fans out or costs work on a
  budget in `server/src/budget.rs`" (`CLAUDE.md`). Also "Whatever costs
  has a budget" (`ARCHITECTURE.md`, rule 4).
- **Failure scenario:** someone with no account opens 64 keep-alive
  connections from one address (the default per-address cap) and sends
  pipelined `GET /api/avatar/<random 64 hex>` in a loop. Each request
  is a SQLite lookup behind the one database lock, run on an async
  worker thread (gap 5). Only the number of connections and the arrival
  rate are limited, not the requests on a connection. Behind a proxy
  without `--trust-proxy` there is no per-address cap at all (gap 8).
  Chat, logins and history all wait behind the same lock. `/f/…`
  downloads are just as unbudgeted for a member who holds a file key:
  the same file can be fetched again and again with no per-member
  bandwidth budget.
- **Known gaps:** gap 5 names the single database lock for "identities
  asking for history". The anonymous HTTP path, and the lack of a
  per-connection request rate, are not listed.
- **Suggested fix:** a token bucket per `limits::group(ip)` (or per
  forwarded address with `--trust-proxy`) for HTTP requests other than
  the WebSocket upgrade, answering 429. Optionally, a maximum number of
  requests per keep-alive connection, and an in-memory cache of avatar
  hashes that are known not to exist.
- **Suggested test:** `protocol.rs`, "an address that asks too often
  over HTTP is slowed": 1000 pipelined `GET /api/avatar/<hex>` on one
  connection; after the bucket is empty, the answers are 429 and the
  WebSocket of a member still answers in time.

### R05-2 — reads that skip `reads` and the unread check (medium, confirmed)

- **Where:** `server/src/ws.rs`:
  - `MembersGet` (`:1127-1135`): up to 50 ids, one `SELECT` each
    (`db.rs:674-691`). Duplicates are neither removed nor refused.
  - `PresenceGet` (`:911-926`).
  - `MemberInfo` (`:899-907`, moderators).
  - `AclGet` (`:1302-1310`, admins).
  - `Read` (`:1312-1317`).

  None of them calls `self.read()` (`ws.rs:625-635`), so none draws on
  `budgets.reads`, and none is refused while more than
  `MAX_UNREAD_TO_ASK` (1 MB) lies unsent for the connection.
- **Rule broken:**
  - "Put whatever is stored, fans out or costs work on a budget"
    (`CLAUDE.md`).
  - `ARCHITECTURE.md:1281-1284`: "One with more than 1 MB unread is
    given nothing more that it has to ask for (history, lists), so
    asking and never reading keeps little."
  - Gap 12: "by asking alone it is about 1 MB a connection".
- **Failure scenario (confirmed):** a member sends
  `members_get` with their own id 50 times. The answer has 50 entries
  (4427 bytes) and costs 50 queries. 200 such frames in a row were all
  answered and none was refused. At the `requests` rate (30/s, shared
  across connections) that is 1500 database lookups a second and
  130 kB/s queued. A client that never reads fills its 8 MB backlog in
  about a minute, on each of its 8 connections (64 MB per member), on
  a server where nobody else writes anything. That is eight times what
  the document says asking alone can cost.
- **Known gaps:** contradicts gap 12 as written. The "eight times 8 MB"
  in gap 12 assumes that others write that much.
- **Suggested fix:**
  - Call `self.read()?` in `MembersGet`, `PresenceGet`, `MemberInfo`
    and `AclGet`.
  - In `MembersGet`, dedup `ids` after the `is_hex` filter, or refuse
    duplicates, and use one `WHERE id IN (…)` query.
  - Give `Read` a budget (`prefs`) or the unread check; see also R05-3.
- **Suggested test:** in `protocol.rs`, a member who reads nothing sends
  `members_get` until refused. Expect `rate_limited` within the `reads`
  burst. With 50 copies of one id, expect one entry back.

### R05-3 — no-change requests are still written and told (low, confirmed for `read`)

- **Where:**
  - `ws.rs:1312-1317`, `db.rs:1465-1479`: `read` is an `INSERT … ON
    CONFLICT DO UPDATE SET seq = MAX(…)`, a write even when the mark
    does not move. The result is then always sent with
    `send_to_user` to every connection of the member.
  - The same holds for `block` (`:1238-1264`, `set_block` and then
    `send_dm_settings`), `dm_policy` (`:1266-1279`) and `notify_set`
    (`:1319-1331`). These three at least draw on `prefs`; `read` draws
    on nothing but `requests`.
- **Rule broken:** "A request that changes nothing is not broadcast and
  not logged" (`CLAUDE.md`), and rule 5.
- **Failure scenario (confirmed):** `{"t":"read","channel":…,"seq":0}`
  sent three times gave three `read` frames back. A member with 8
  connections sending 30 `read`/s causes 30 writes a second to the
  database and 240 frames a second to their own devices.
- **Known gaps:** no.
- **Suggested fix:**
  - Have `set_read` report whether the row changed (compare before and
    after, or `UPDATE … WHERE seq < excluded.seq` and check
    `changes()`), and answer only when it did, or only to the asking
    session.
  - Do the same for `set_block`, `set_dm_open` and `set_notify_pref`.
  - Put `read` on `prefs`.
- **Suggested test:** in `protocol.rs`, a second connection of the same
  member sees exactly one `read` for two identical marks.

### R05-4 — the `relay` budget does not count what is sent (low)

- **Where:** `ws.rs:2946-2956` charges `each = size + content + meta +
  512` per recipient, once, when the message is sent. `size` is the
  declared raw file size. The pieces (`ws.rs:2993-3075`) are passed on
  as the base64 text the client sent, inside a JSON frame, so each
  piece goes out as at least 4/3 of its size plus about 90 bytes.
  A piece may be 1 byte (`:3009-3017` checks only an upper bound). Each
  piece costs the sender nothing but a `requests` token, but costs the
  server the channel and conversation checks again (several queries)
  and one frame per recipient.
- **Rule broken:**
  - `ARCHITECTURE.md:1325-1327`: "paid for … from a budget of bytes
    counted once for each connection they go to".
  - `budget.rs:105-108`: "Bytes of ephemeral messages handed on,
    counted once for every connection they go to".
- **Failure scenario:** a member declares a 27 kB file and sends it in
  1-byte pieces at the `requests` rate (30/s, about 15 minutes, inside
  `LIFETIME`). The budget is charged about 27.5 kB per recipient, but
  about 27 000 frames of about 100 bytes (about 2.7 MB) go to each
  recipient, roughly 100 times what was paid. Large pieces are
  under-counted by a third (base64) all the time.
- **Known gaps:** no. Gap 19 is about bandwidth wasted on slow
  recipients, not about accounting.
- **Suggested fix:** charge `relay` per piece, for the length of the
  outgoing frame times the number of recipients, instead of (or as
  well as) the declared size up front. Or require every piece except
  the last of a file to be `PIECE` bytes. Either way, count the encoded
  length.
- **Suggested test:** in `protocol.rs`, a 1-byte-piece transfer to a
  second connection is refused (`rate_limited`) once its frames pass
  what the declared size paid for.

### R05-5 — a few members can hold every ephemeral slot (low)

- **Where:**
  - `ephemeral.rs:29-30`: `OPEN_PER_MEMBER = 2`, `MAX_OPEN = 256`.
  - `ephemeral.rs:145-148`: a transfer is stale only after 30 s without
    a piece, or after 15 minutes.
  - `ws.rs:2928-2929`: the recipients are every session that may see
    the channel minus the sending one, so the sender's own other
    connections count.
  - `ws.rs:2944-2946`: a relay is opened when there is any recipient.
- **Rule broken:** "Give everything an end … anything a member can add
  to" (`CLAUDE.md`). The global cap is an end; that 128 members can take
  all of it, for 15 minutes at a time, is the same weakness gap 21 names
  for tables.
- **Failure scenario:** 128 identities (or fewer, while the server is
  busy) each keep two connections in one channel. Each opens two
  transfers to its own second connection, declares a small file and
  sends a 1-byte piece every 29 seconds. Every other member gets "The
  server is passing on too many files right now", for 15 minutes,
  repeatable. The `relay` cost is a few kB.
- **Known gaps:** no (gap 21 is the equivalent for tables).
- **Suggested fix:**
  - Do not count the sender's own connections when deciding whether to
    open a relay; they need the file no more than the sender does.
  - Demand progress: end a transfer whose bytes per second over its
    life fall below a floor.
  - List the residue under Known gaps.
- **Suggested test:** in `protocol.rs`, a member whose only audience is
  their own second connection sends an ephemeral message with files:
  `eph_sent.relay == false`, and no slot is used.

### R05-6 — protections switched off by `0` are not warned about (low)

- **Where:** `config.rs:268-299`. `warnings()` covers a proxy without
  `--trust-proxy`, `--trust-proxy` with built-in TLS, `--open` with no
  joins, and `--only-features`. It does not cover these, each of which
  turns a protection off when set to `0` (help text at `config.rs:73`,
  `79-83`, `118-120`, `123`):
  - `--max-connections-per-ip=0` (`per_ip_limit`, `:332`)
  - `--max-connects-per-minute=0` (`per_ip_rate`, `:345`)
  - `--text-daily-kb=0` (`ws.rs:3129-3131`)
  - `--max-bans=0`
- **Rule broken:** `ARCHITECTURE.md:1345-1346`: "Where a setting
  switches a protection off … the server says so at start." The review
  brief also asks for a warning whenever a protection is off.
- **Failure scenario:** `SCHATTER_TEXT_DAILY_KB=0` is left in a compose
  file from a test. The server starts silently with no daily cap on
  what members write.
- **Known gaps:** no.
- **Suggested fix:** one warning line in `warnings()` for each of the
  four.
- **Suggested test:** extend
  `config.rs::settings_are_checked_and_their_price_is_said`: each of the
  four set to `0` gives exactly one warning.

### R05-7 — numbers in the document differ from the code (low)

See section 4. Fix the document, or the constants, so they agree.

### R05-8 — daily counters follow the wall clock (info)

- **Where:** `ws.rs:1611` and `ws.rs:3135` compute
  `day = db::now_ms() / 86_400_000`. `db.rs:537-541` and `551-555`
  reset the count whenever the stored day is not that day, earlier or
  later.
- **Rule:** the review brief asks that time-based logic survive clock
  jumps. The in-memory buckets (`budget.rs`, `limits.rs`,
  `ephemeral.rs`, `app.rs` blocks and joins, `lib.rs` case ticks) all
  use `Instant`, which is monotonic, and are fine. Only the
  per-member daily counters move with the system clock.
- **Failure scenario:** NTP steps the clock back an hour just after
  00:00 UTC. Every member's text and upload count starts again from 0
  for "yesterday", then once more at midnight. This is not something a
  client can cause.
- **Suggested fix:** keep the count when the stored day is later than
  now (`CASE WHEN text_day >= ?2 THEN …`, writing
  `MAX(text_day, ?2)`).
- **Suggested test:** a unit test in `db.rs`: `count_text` for day 10,
  then day 9, keeps the count of day 10.

### R05-9 — edge cases of `TokenBucket` (info)

- **Where:** `budget.rs:31-40`. `take_n(n)` with `n < 0` passes
  `n <= tokens`, subtracts `n.max(0.0)` (nothing) and returns `true`.
  NaN and infinity return `false`. `budget.rs:57`:
  `Duration::from_secs_f64((1.0 - tokens) / per_second)` panics if the
  result exceeds `Duration::MAX`, which needs `per_second < ~5e-20`.
- **Failure scenario:** none today. Every caller passes a length
  (`table_bytes`, `ws.rs:1551`) or a product of lengths (`relay`,
  `ws.rs:2952`), and every rate is a constant. A future caller that
  subtracts sizes could get a free pass.
- **Suggested fix:**
  - Return `false` for `!(n >= 0.0)`.
  - Use `Duration::try_from_secs_f64(…).unwrap_or(Duration::MAX)`.
- **Suggested test:** in `budget.rs`, `take_n(-1.0)` and
  `take_n(f64::NAN)` are refused.

### R05-10 — the login budget comes after the login's work (info)

- **Where:** `ws.rs:181-191`. `admit` runs before `budgets.logins.take()`
  and does the ban list, the Ed25519 check, `db.user`, `active_ban`, the
  claim check, and for a new identity `redeem_invite` and `admit_user`.
- **Failure scenario:** a member over their `logins` budget still costs a
  signature check and a few queries per attempt, inside the one turn.
  This is bounded by the per-address arrival rate (default 120 a
  minute), which is off behind a proxy without `--trust-proxy` (gap 8)
  and cheap to spread across a /48 (gap 9).
- **Suggested fix:** after the signature check, look the budget up by
  the claimed key and refuse before the database is asked. A key that
  is not a member creates no entry: only peek at the map.
- **Suggested test:** none needed beyond the existing
  `a_member_can_only_connect_so_often`.

## 3. Cost inventory

"requests" means only the general per-frame budget (60 at once, 30 a
second, per member), which every frame after login draws on
(`ws.rs:593`).

| Operation | Stores / fans out / works | Budget | Where |
|-----------|---------------------------|--------|-------|
| TCP accept, TLS handshake | work, a file descriptor | `Limits`: total, per address, arrivals per minute | `limits.rs:115-138`, `lib.rs:320-325` |
| WebSocket behind `--trust-proxy` | as above | `ws_limits` per forwarded address | `app.rs:372-378`, `web.rs:119-125` |
| `hello` / `auth` (pre-member) | Ed25519, DB, invite redemption, new member row | per address only; `max_joins_per_hour` and 3 per address on `--open` | `ws.rs:332-506`, `app.rs:586-601` |
| login (`ready`, member broadcast) | large frame, fan-out | `logins` (20, 0.5/s), max 8 sessions | `ws.rs:185-197`, `app.rs:605-616` |
| any frame, malformed, ping, binary | parsing | `requests` | `ws.rs:591-593` |
| `send` | store, fan-out | `messages` + `text_daily_kb` | `ws.rs:2743`, `3128` |
| `edit` | store, fan-out | `messages` + daily text | `ws.rs:2518` |
| `react` | store, fan-out | `reactions` + daily text (on) | `ws.rs:2629`, `2647` |
| `delete` | store, fan-out | `actions` | `ws.rs:2673` |
| `act` (all admin and mod actions) | store, audit, often resync | `actions` + daily text for members | `ws.rs:1698` |
| `eph` | fan-out | `messages` + `relay` (raw bytes, see R05-4) | `ws.rs:2896`, `2952` |
| `eph_piece` | fan-out, DB checks | **requests only** (see R05-4) | `ws.rs:2993` |
| `eph_cancel` | ends transfer, frames to recipients | requests | `ws.rs:826` |
| `file_begin` | ticket, disk later | `uploads` + daily upload + storage quota + 4 tickets | `ws.rs:1571-1620` |
| HTTP `PUT /api/upload/{ticket}` | disk | ticket (one piece at a time, 512 kB, 120 s) | `web.rs:417-466` |
| `file_cancel` | disk remove | requests | `ws.rs:805` |
| `history`, `messages_get`, `files_list`, `reactions_get`, `invite_list`, `bans_get`, `audit_get` | large reads | `reads` + 1 MB unread check | `ws.rs:625-635` |
| `members_get` | 50 queries, ~4.4 kB | **requests only** (see R05-2) | `ws.rs:1127` |
| `presence_get` | DB, frame | **requests only** | `ws.rs:911` |
| `member_info` (mod) | DB, frame | **requests only** | `ws.rs:899` |
| `acl_get` (admin) | DB, frame | **requests only** | `ws.rs:1302` |
| `read` | DB write, frame to all own sessions | **requests only** (see R05-3) | `ws.rs:1312` |
| `notify_set`, `block`, `dm_policy`, `dm_archive` | DB write, own sessions | `prefs` | `ws.rs:1239`, `1267`, `1282`, `1320` |
| `dm_open` (new) | store, frame to peer | `new_dms` | `ws.rs:1229` |
| `poke` | fan-out to peer's devices | `pokes` | `ws.rs:1659` |
| `set_name`, `set_avatar`, `set_card`, `set_icon` | store, broadcast | `profile` | `ws.rs:930`, `941`, `1116`, `1356` |
| `case_open`, `case_wear`, `case_drop` | store, frames | `cases` | `ws.rs:958`, `984`, `1004` |
| `sound_add`, `sound_update`, `sound_delete`, `sound_slots` | store, resync of all | `actions` | `ws.rs:1035`, `1063`, `1075`, `1098` |
| `voice_join`, `screen_start` | engine tracks for everyone | `voice` (10, 0.1/s) | `ws.rs:1378`, `1419` |
| `voice_state` | broadcast to channel | `voice_state` | `ws.rs:1413` |
| `screen_watch` | engine work | `voice_signal` | `ws.rs:1443` |
| `voice_sdp` | engine work | requests (deliberate; unasked answers are not read) | `ws.rs:1393` |
| `voice_leave`, `screen_stop` | broadcast | requests (a later join or share costs `voice`) | `ws.rs:1407`, `1437` |
| `table_join`, `table_leave`, `table_send` | fan-out | `tables` + `table_bytes`; nothing to a session with more than 1 MB unread | `ws.rs:1458`, `1493`, `1522`, `1551`; `app.rs:1488` |
| `active` | touch only | requests | `ws.rs:909` |
| upstream RTP | fan-out to listeners | per-track byte buckets (80 kB/s audio, `--screen-max-mbit`) + 64 B a packet | `voice.rs:402-413`, `1305-1309` |
| new RTP streams | engine state | 32 at once, 0.5/s, 2048 in all | `voice.rs:349-351` |
| HTTP `GET /api/avatar`, `/api/file`, `/api/info`, `/desktop`, static | DB / disk / CPU | **none per request**; connection caps only (R05-1) | `web.rs:46-60` |
| HTTP `GET /f/{hash}/{name}` | DB, disk, bandwidth | **none per request**; member's file key, connection caps | `web.rs:248-345` |
| Outbound queue per connection | memory | 8 MB cap, then disconnect | `app.rs:34`, `56-64`; `ws.rs:151` |
| Ephemeral transfers | memory (hash state, recipients) | 2 per member, 256 server, 30 s idle, 15 min life | `ephemeral.rs:29-33` |
| Budgets map | memory | one entry per member; full and unheld entries dropped hourly | `app.rs:453-464`, `lib.rs:292` |

## 4. Doc vs code mismatches in numbers

| Doc | Code | Note |
|-----|------|------|
| `ARCHITECTURE.md:1312`: "A peer starts 32 streams at once and one more every ten seconds" | `voice.rs:349-350`: `NEW_STREAMS_AT_ONCE = 32.0`, `NEW_STREAMS_PER_SECOND = 0.5` (one every **two** seconds) | The comment at `voice.rs:345-347` ("a share may be started every ten seconds") describes the `voice` bucket, not this one. |
| `ARCHITECTURE.md:1246-1248`, `budget.rs:126-129`: "at a full table … at most about 130 kB a second going out" | 8 kB/s × 16 = 128 kB/s **decoded**. `table_send` passes on the base64 text (`ws.rs:1556`), so it is ≥ 4/3 of that plus JSON, about 175 kB/s on the wire. | Say "decoded", or count the encoded length. |
| `ARCHITECTURE.md:1325-1327`, `budget.rs:105-108`: relay bytes "counted once for every connection they go to" | Raw declared size, not the frames sent (R05-4). | |
| `ARCHITECTURE.md:1282-1284`, gap 12: "by asking alone it is about 1 MB a connection" | Up to 8 MB per connection through `members_get` and the others in R05-2. | |
| `ARCHITECTURE.md:1345-1346`: the server says so at start where a setting switches a protection off | Four `0` settings are silent (R05-6). | |

Checked and equal: frame 354 kB (`proto.rs:37` = 353 620 B); 8 MB
unsent, 1 MB to ask; 8 sessions per member; FIRST_BYTE, handshake and
header 10 s; idle 60 s; upload piece 120 s; pokes 3 then 1/20 s;
`tables` 20, 10/s; `table_bytes` 32 kB, 8 kB/s; `cases` 20, 0.5/s;
`logins` 20, 0.5/s; `relay` 512 MB, 256 kB/s (≈ 900 MB an hour);
`new_dms` 5, 1/120 s; ephemeral 2 per member, 256, 8 MB, 15 s wait,
1 MB behind; audio 640 kbit/s (80 000 B/s), 64 B a packet, 128 lines;
tables 16 seats, 4 per member, 1024, 4096 B; `--text-daily-kb` 5 MB;
`ROW_COST` 250; 20 mentions; `--max-bans` 10 000; joins 3 an hour per
address; `--max-connects-per-minute` 120; per-address default 64.

## 5. Missing tests

- `protocol.rs`:
  - `members_get` and `presence_get` are refused while the connection
    has more than 1 MB unread, and draw on `reads` (R05-2).
  - `members_get` with duplicate ids returns each member once (R05-2).
  - `read` that does not move the mark tells nobody (R05-3); the same
    for an unchanged `block` and `notify_set`.
  - An ephemeral transfer in 1-byte pieces cannot pass on more than its
    `relay` charge (R05-4).
  - An ephemeral message whose only audience is the sender's own other
    connection opens no relay (R05-5).
  - Anonymous HTTP request rate (R05-1). There is no HTTP-level abuse
    test at all today beyond the connection limits in `limits.rs`.
- `config.rs` unit tests: a warning for each of
  `--max-connections-per-ip=0`, `--max-connects-per-minute=0`,
  `--text-daily-kb=0`, `--max-bans=0` (R05-6). No test checks that
  `--max-joins-per-hour`, `--storage-quota-gb`, `--upload-daily-mb` or
  `--max-upload-mb` at `u64::MAX` / `u32::MAX` neither panic nor wrap.
  Reading the code, they saturate (`ws.rs:518`, `1586`, `1594`, `1612`;
  `proto.rs:277`), but nothing pins that.
- `budget.rs` unit tests: negative and NaN `take_n` (R05-9). Refill over
  time is tested only with `per_second = 0`; a paused-clock test of
  refill and of `try_take`'s wait would pin the arithmetic.
- `db.rs`: `count_text` and `count_upload` with an earlier day than the
  stored one (R05-8).
- `app.rs`: `forget_idle_budgets` keeps a used budget of a member with no
  connection, and drops a full one. Today this is covered only
  indirectly by the reconnect test at `protocol.rs:~4000-4060`.

## 6. Checked and upheld

- **Budgets per member, shared, kept across reconnects.** They are keyed
  by member id (`app.rs:453-456`), handed to every connection (`ws.rs:185`,
  `Conn.budgets`). They are dropped only when no connection holds them
  *and* every bucket is full (`app.rs:461-464`), so a dropped budget is
  exactly what a new one would be: reconnecting refills nothing. This is
  tested (`protocol.rs` reconnect test and
  `a_member_can_only_connect_so_often`). The one line for turns
  (`Budgets.line`) is per member too (`ws.rs:608`).
- **Refill arithmetic.** It uses `Instant` (monotonic). `duration_since`
  saturates, `min(capacity)` caps the refill, and tokens never go below 0
  (a take happens only when `n <= tokens`). There is no integer
  arithmetic. `Arrivals` (`limits.rs:73-102`) uses
  `saturating_duration_since` and is capped at `per_minute`; its map is
  swept every 10 s of the entries that are full again. In `Admission::drop`
  (`limits.rs:150-159`) the count cannot underflow: an entry exists only
  while it is ≥ 1.
- **Every frame counts.** Malformed frames, pings and binary frames take
  a `requests` token before they are matched (`ws.rs:591-594`), and
  reading pauses rather than buffering.
- **Unsent data per connection.** `Outbox::push` refuses past 8 MB and
  notifies. The connection's `select!` ends it on `overflowed`
  (`ws.rs:149-155`), and `Leaving` aborts the writer and unregisters it.
  Table frames and ephemeral flow control look at the backlog before
  queuing (`app.rs:1488`, `eph_caught_up`). The read and write buffers of
  a WebSocket are 8 kB until a frame needs more (`web.rs:128-134`).
- **Connection limits.** A total cap (clamped 16..1 000 000, and to file
  descriptors − 64), per address or /64, and arrivals per minute all
  apply before any byte is read. TLS handshake 10 s, first byte 10 s,
  idle 60 s counting writes that make progress, headers 10 s, HTTP/1.1
  only. Unit tests are in `limits.rs`.
- **Config "held to what can be counted".**
  - `--max-connections` is clamped.
  - `u64` sizes are multiplied with `saturating_mul` and converted with
    `try_from(…).unwrap_or(i64::MAX)`.
  - `--screen-max-mbit` is `max(1)` and converted to `f64` without
    overflow.
  - An empty `--public-url` or `--domain` counts as not given.
  - A malformed public URL is refused before anything listens.
  - `checked()` runs twice (`main.rs:31`, `lib.rs:145`) and is
    idempotent.
- **Warnings that exist.** A proxy without `--trust-proxy`,
  `--trust-proxy` on a port anyone reaches, `--open` with no joins, and
  `--only-features` all warn. So do no TLS without a public URL, no
  host binding, and a data directory open to other users.
- **Clock jumps (in memory).** Token buckets, arrivals, address bans,
  the join window (`Instant - Instant` saturates), ephemeral idle and
  lifetime, upload tickets, and the case ticker are all monotonic. The
  case ticker counts at most two ticks after a pause (`lib.rs:270`).
- **Background loops survive.** The eph sweep, the voice relay, the case
  ticker and the hourly clean-up each run under `catch_unwind` and go on
  (`lib.rs:227-303`).
- **Voice media budgets.** These are per track and per voice
  connection, with a one-second burst; reconnecting gains at most that
  burst, and joining itself costs `voice`.
- **Ephemeral arithmetic.** It uses `checked_add` for offsets and the
  total of files, a file index from `u32` via `try_from`, and base64
  length checked before decoding (`ephemeral.rs:116-137`,
  `ws.rs:3009-3017`, `ws.rs:3581`).

## 7. Open questions

1. Are anonymous HTTP costs (R05-1) meant to be covered only by the
   connection limits? If so, the document should say so, and gap 5
   should name the anonymous path.
2. Should `voice_sdp`, `voice_leave` and `screen_stop` stay on
   `requests` only? `voice_leave` and `screen_stop` broadcast once per
   state change, and a new join or share costs `voice`, so they look
   bounded. This review found no way to make them fan out without a
   paid-for join in between, but did not test it.
3. `/f/…` downloads have no per-member bandwidth budget. Is that
   intended, given gap 11 (one key for all files, shared by URL)?
4. Is the `logins` budget meant to be taken before `admit` (R05-10)? The
   comment at `ws.rs:183-184` reads as if the budget should stop the
   work, not only the `ready`.
