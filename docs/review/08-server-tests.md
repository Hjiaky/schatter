# Review 08: server test coverage against the rules

Reviewed at `bef43a4` (main). Review only: no code or test was changed. The
mutation runs in section 4 were made to a local copy of `server/src/ws.rs`
and reverted (`git status` was clean afterwards).

## 1. Scope

- **Request types:** every variant of `ClientMsg` (`server/src/proto.rs:700-1016`,
  56 frames, 5 of them refused legacy frames) and its handler in
  `Conn::dispatch` (`server/src/ws.rs:769-1470`), plus the 24 `act` kinds
  (`server/src/proto.rs:1018-1163`).
- **Rules:** `CLAUDE.md` "The server trusts no client" and `docs/ARCHITECTURE.md`
  → "Clients are not trusted" (rules 1-9, `ARCHITECTURE.md:1144-1180`) and
  "Abuse resistance" (`ARCHITECTURE.md:1182-1350`).
- **Tests:** `server/tests/protocol.rs` (9 619 lines, 109 tests),
  `server/tests/rtc.rs` (983 lines, 2 tests), and the in-crate unit tests
  (93, mostly `voice.rs`, `limits.rs`, `tables.rs`, `ephemeral.rs`, `ws.rs`).
- **Method:** I read the handlers and grepped the tests for each frame
  (`"t": "<frame>"` and the client helpers `say`, `act`, `refused`, …). For
  ~30 checks I removed the check and ran the suite. Section 4 lists those
  runs (17 + 1 + 9 mutants survived, 2 controls were caught).
  "Covered" means a test fails when the check is removed, or a test plainly
  asserts the refusal. "Partial" means some of the behaviour is asserted
  but not all of it. "Missing" means I found no assertion, and where marked
  † a mutant confirmed that.

## 2. Coverage matrix

Columns:

- **Form/size:** rule 1/2, the type, length, range and form of fields.
- **Authority:** rule 3, role or ACL from the database, timeout (`active`).
- **Budget:** rule 4, exhaustion is refused.
- **No-op:** rule 5, a request that changes nothing tells nobody and logs nothing.
- **Hidden=absent:** rule 8.
- **Fuzz:** whether the frame is in the crowd fuzzer
  `a_crowd_of_broken_clients_breaks_nothing` (`protocol.rs:4748-4960`, rule 6).

C = covered, P = partial, M = missing, M† = missing and confirmed by a
surviving mutant, — = does not apply.

| Request | Form/size | Authority (role / timeout) | Budget | No-op | Hidden=absent | Fuzz |
|---|---|---|---|---|---|---|
| `hello` / `auth` | C `login_is_bound_to_the_public_host` (415), `a_claim_link_works_for_a_day` (6495) | C invite needed (192, 383); ban (1347) | C logins `a_member_can_only_connect_so_often` (4065) | — | — | yes |
| `send` | C ts `times_are_dates_every_client_can_read` (4101), id `errors_do_not_echo_at_length` (4354), meta (2989) | C ACL (1655, 1838); timeout (1016, 5237) | C `budgets_belong_to_the_member…` (4008); daily text (4420) | C duplicate id (5613) | C (1714) | yes |
| `act` (envelope) | C ts (4101), signature (5302) | C `moderators_act_only_on_those_below_them` (957), timeout (5188) | P daily count (6407); `actions` bucket exhaustion M | C (4325, 5676, 6774, 7677) | C (5767) | yes |
| `delete` | C ts (4101) | C (957); timeout (5216) | M (`actions` bucket) | P | P | yes |
| `invite_list` | C list end (4222) | C (member refused, 4038) | M (`reads`) | — | — | yes |
| `bans_get` | C list end (4222, 4505) | C (caught by mutant W, `protocol.rs:1119`) | M (`reads`) | — | — | yes |
| `audit_get` | M† `limit` clamp (`ws.rs:871`) | C visibility (5332, unit `a_moderator_reads_of_people…`) | M (`reads`) | — | P | yes |
| `member_info` | M (no form check before DB, `ws.rs:899-907`) | M† member may ask (`ws.rs:900`) | — (none in code) | — | — | yes |
| `presence_get` | C unknown user (2405) | — | — (none in code) | — | C voice hidden (5382) | yes |
| `active` | — | — | C (generic `requests`) | — | — | yes |
| `set_avatar` | C format/size (2348-2356) | M† timeout (`ws.rs:931`) | M† `profile` (`ws.rs:930`) | M (sending the same picture again is broadcast; see R08-1) | — | yes |
| `set_card` | C (8625) | C timeout (8706) | P | C (8662) | — | yes |
| `case_open` | — | C timeout (8939), cases off (9243) | M† `cases` (`ws.rs:958`) | C (8929) | — | yes |
| `case_wear` | M† hex form (`ws.rs:988`; DB gives the same answer) | C (9081) | M | C (9111, 9144) | C (9081) | yes |
| `case_drop` | P | C | M | C (9221) | C | yes |
| `sound_add` | C (2475: `bad_request` ×3) | C role (2475); M† timeout (`ws.rs:1033`) | M | — | — | yes |
| `sound_update` / `sound_delete` | P | C role; C timeout for delete (5220) | M | — | P | yes |
| `sound_slots` | C range (2558) | C role (2544) | M | M (code returns early at `ws.rs:1104`, untested) | — | yes |
| `set_icon` | C (shares `check_image`) | C role (2361); M† timeout (`ws.rs:1115`) | M | M (broadcast unconditional; R08-1) | — | yes |
| `members_get` | M† count cap (`ws.rs:1128`); C non-hex filtered (817) | — | — (no `reads`) | — | — | yes |
| `history` | M† `limit` clamp (`ws.rs:1146`) | — | M `reads`; M backlog refusal (`ws.rs:627`) | — | C (1714) | yes |
| `messages_get` | M† count cap (`ws.rs:1173`) | — | M | — | C (1731) | yes |
| `edit` | M† ts (`ws.rs:2520`); C files may only shrink (3528) | C author (1381); block (5395); M† timeout (`ws.rs:2519`) | P (shares `messages`) | P | P | yes |
| `react` | C emoji (unit `reactions_are_emoji…`), ts (4101) | C block (5395); M† timeout (`ws.rs:2630`) | M† `reactions` (`ws.rs:2629`) | P | P | yes |
| `dm_open` | C self/unknown | C policy (2106), blocked; M† timeout (`ws.rs:1213`) | M† `new_dms` (`ws.rs:1229`) | — | — | yes |
| `block` | C cap (4222); M† self (`ws.rs:1240`) | — | M (`prefs`) | P | — | yes |
| `poke` | C (5458) | C timeout (5590), policy (5597) | C (5562) | — | C | yes |
| `dm_policy` | M† unknown value (`ws.rs:1268-1275`) | — | M | M | — | yes |
| `dm_archive` | C malformed (2254-2260) | C not own → not_found | C (2281) | C (2177) | C | yes |
| `acl_get` | — | C (1739, 2048, 5284) | — | — | C | yes |
| `read` | C seq clamp (5915) | — | — | M (always echoed to own connections, `ws.rs:1312-1317`) | C (8479) | yes |
| `notify_set` | C level (1600) | — | M† `prefs` (`ws.rs:1320`) | M | C (8480) | yes |
| `file_begin` | C (2662, 6882) | C timeout (2781), no-uploads (2947) | C (2789, 2907, 2924) | — | C | yes |
| `file_cancel` | — | C someone else's (2863) | — | C | — | yes |
| `eph` | C (7235) | C blocks/DMs (7440) | C relay (7517) | — | C | **no** |
| `eph_piece` / `eph_cancel` | C (7188, 7235, 7395) | C (7487) | C | — | — | **no** |
| `files_list` | — | C (3641-3652, 8421) | M (`reads`) | — | C | yes |
| `reactions_get` | — | — | M† `reads` (`ws.rs:1342`) | — | C (1734, 8493) | yes |
| `set_name` | C (5805) | C timeout (5218) | M† `profile` (`ws.rs:1356`) | M (broadcast unconditional; R08-1) | C (5767) | yes |
| legacy 5 (`channel_create` …) | C `unsupported` (722, 5309) | — | — | — | — | yes |
| `voice_join` | M† offer size (`ws.rs:1381`) | C timeout (6711), hidden (6449) | M† `voice` (`ws.rs:1378`) | — | C | yes |
| `voice_sdp` | M† answer size (`ws.rs:1400`); unit `malformed_offers_and_answers…` | — | — (by design) | — | — | yes |
| `voice_leave` / `screen_stop` | — | — | — | C (4175) | — | yes |
| `voice_state` | — | — | C (4175) | C (4175) | — | yes |
| `screen_start` | — | C silenced (6698, 6822); M† timeout (`ws.rs:1420`) | M | — | — | yes |
| `screen_watch` | P | — | M† `voice_signal` (`ws.rs:1443`) | — | P | yes |
| `table_join` / `table_leave` / `table_send` | C (7963, 8058) | C (8179, 8228) | C (8095, 8112) | C (7912, 7946) | C (8022) | **no** |

Rules from "Abuse resistance" that are not tied to one request:

| Rule | Test | State |
|---|---|---|
| Budgets shared by connections and kept across reconnects | `budgets_belong_to_the_member_not_to_the_connection` (4008) for `messages`; tables (8112); daily text (4480) | P: shown for one bucket only. The mechanism is shared (`Budgets`), so the risk is low |
| At most 8 connections per member | `a_member_can_only_connect_so_often` (4065) | C |
| Frames that say nothing still count | `frames_that_say_nothing_still_count` (4385) | C |
| Frame at most 354 kB | not found in `protocol.rs` | M (may be covered at the WS layer; not asserted) |
| Unsent data capped at 8 MB, disconnect | `a_connection_that_does_not_read_misses_table_data_and_stays` (8251) covers only 1 MB for tables | P |
| One with more than 1 MB unread gets nothing it asks for (`read()`) | none | M (`ws.rs:627-632`) |
| First byte within 10 s / idle 60 s | `a_connection_that_says_nothing_is_closed_soon` (6999); unit `limits.rs` | C |
| Per-address connects | `an_address_connects_only_so_often` (4553); unit | C |
| One at a time (TOCTOU) | `what_was_checked_still_holds_when_it_is_done` (6311), claim race (1248) | C |
| Limits on channels, groups, voice, groups per member | `more_things_have_an_end` (5881), 6525 | C |
| Names, topics, file names: invisibles and bidi | 5767, 5852, unit `names_are_trimmed_and_validated` | C |
| Voice: track cap, bitrate, timeouts, streams | unit tests in `voice.rs` (17), not in `protocol.rs`/`rtc.rs` | C (but outside the file CLAUDE.md names) |
| Voice port answers no stranger | `the_voice_port_answers_no_stranger` (6194) | C |
| No input ends the server (rule 6) | crowd fuzzer (4995), HTTP fuzzer `requests_no_browser_would_send` (6007) | P: fuzzer omits `eph*` and `table_*` (R08-6) |

## 3. Findings

| ID | Sev | What is untested | Where |
|---|---|---|---|
| R08-1 | medium | `set_name` / `set_avatar` / `set_icon` with the value that already holds. The code broadcasts anyway, which breaks rule 5 | `ws.rs:929-938`, `ws.rs:1113-1124`, `ws.rs:1355-1363`, `db.rs:729`, `db.rs:749`, `app.rs:502` |
| R08-2 | medium | Count caps of `members_get` / `messages_get` and `limit` clamps of `history` / `audit_get` | `ws.rs:1128`, `ws.rs:1173`, `ws.rs:1146`, `ws.rs:871` |
| R08-3 | medium | Timeout (`active`) on `edit`, `react`, `dm_open`, `set_avatar`, `set_icon`, `sound_add`/`sound_update`, `screen_start` | `ws.rs:2519`, `2630`, `1213`, `931`, `1115`, `1033`, `1061`, `1420` |
| R08-4 | medium | Exhaustion of most per-kind budgets: `reactions`, `new_dms`, `profile`, `prefs` (`notify_set`, `block`, `dm_policy`), `cases`, `voice`, `voice_signal`, `reads`, `actions` | `ws.rs:2629`, `1229`, `930`, `1356`, `1320`, `958`, `1378`, `1443`, `626`, `1698` |
| R08-5 | medium | Offer/answer size limits of `voice_join` (32 kB) and `voice_sdp` (128 kB) | `ws.rs:1381`, `ws.rs:1400` |
| R08-6 | medium | The crowd fuzzer never sends `eph`, `eph_piece`, `eph_cancel`, `table_join`, `table_leave` or `table_send` | `protocol.rs:4748-4960` |
| R08-7 | low | `edit` with an out-of-range `ts` | `ws.rs:2520` |
| R08-8 | low | `member_info` by a plain member | `ws.rs:899-900` |
| R08-9 | low | `read()` backlog refusal (more than 1 MB unread → `rate_limited`) | `ws.rs:627-632` |
| R08-10 | low | `dm_policy` with an unknown value; `block` of oneself | `ws.rs:1268-1275`, `ws.rs:1240` |
| R08-11 | low | Echo of a no-op `read`, `notify_set`, `block`, `dm_policy` to all of the member's own connections | `ws.rs:1312-1331`, `ws.rs:757-767` |
| R08-12 | low | `rtc.rs` has no misbehaving client. Voice abuse rules live in `voice.rs` unit tests, not where CLAUDE.md says they belong | `server/tests/rtc.rs` |
| R08-13 | low | Negative assertions (`expect_no`) wait only 300 ms | `protocol.rs:1648-1651` |
| R08-14 | low | Wall-clock windows that can flake under load | `protocol.rs:4097`, `7009-7013`, `6371`, `7542` |
| R08-15 | info | Hidden-vs-absent checks often compare only `code`, not `message` (rule 8 says "same words") | e.g. `protocol.rs:1714-1734` |
| R08-16 | info | `case_wear` hex check has no observable effect (the DB answers alike). Mutant survives by design | `ws.rs:988` |

### R08-1 (medium): the same name or picture again is broadcast to everyone

- **What is untested:** sending `set_name` with the current name, `set_avatar`
  with the current picture, or `set_icon` with the current icon.
- **Unchecked code:** `ws.rs:1355-1363` calls `db.set_user_name` (returns
  `()`, `db.rs:729-733`) and then `broadcast_member` every time.
  `ws.rs:929-938` and `db.rs:749` do the same for avatars.
  `ws.rs:1113-1124` → `app.icon_changed` (`app.rs:502-507`) broadcasts
  `server` to everyone every time. Compare `set_card`, which checks for a
  change (`ws.rs:949-951`), and its test (`protocol.rs:8662`).
- **Why it matters:** rule 5 says what changes nothing tells nobody. Each
  call fans a `member` or `server` frame out to every connection on the
  server. It is limited only by `profile` (3, then 0.2/s), and that budget
  is itself untested (R08-4). This is a rule violation in the code that a
  test would have caught.
- **Suggested test:** `the_same_name_or_picture_again_tells_nobody`. Mia sets
  name "Mia" (already hers) → `owner.expect_no("member")`. She sets picture P,
  everyone drains `member`, she sets P again → `expect_no("member")`. The
  owner sets icon I twice → the second time `mia.expect_no("server")`.

### R08-2 (medium): the ends of lists a member asks for

- **What is untested:** `members_get` with 51+ ids, `messages_get` with 51+
  ids, `history` with `limit: 100000`, and `audit_get` with
  `limit: 4294967295`.
- **Unchecked code:** `ws.rs:1128`, `ws.rs:1173`, `ws.rs:1146`, `ws.rs:871`.
  All four mutants survived (A, B, E, F).
- **Why it matters:** rule 2 and "what is large to put together". Without the
  clamp, one `history` frame makes the server read and serialize a whole
  channel, past `HISTORY_PAGE`. The fuzzer does send `vec!["x"; 3000]`, but
  it asserts only that nothing panics.
- **Suggested test:** `what_a_member_asks_for_has_an_end`. 51 ids → `bad_request`
  for both `*_get` frames. Insert 120 messages directly into the DB, then
  `history {limit: 1000}` → `messages.len() == 50` and `more == true`. Insert
  150 audit rows, then `audit_get {limit: 1000}` → `entries.len() == 100`.

### R08-3 (medium): a timeout is not tested for most requests that check it

- **What is untested:** a timed-out member doing `edit`, `react`, `dm_open`,
  `set_avatar`, `set_icon` (owner), `sound_add`, `sound_update` or
  `screen_start`.
- **Unchecked code:** `ws.rs:2519`, `2630`, `1213`, `931`, `1115`, `1033`,
  `1061`, `1420`. Mutants I, J, K, L, M, O and R all survived. The existing
  test `a_timeout_takes_authority_away_and_leaving_does_not_end_it`
  (`protocol.rs:5188-5238`) covers only `act`, `delete`, `set_name`,
  `sound_delete` and `send`.
- **Why it matters:** a timeout is a moderation tool. If someone dropped an
  `active()` from `edit` or `react`, a timed-out member could rewrite their
  messages or spam reactions, and no test would fail.
- **Suggested test:** extend 5188 with a loop over frames. For each of
  `edit` (of Ada's own earlier message), `react`, `dm_open`, `set_avatar`,
  `sound_add` and `sound_update`, assert `error.code == "timed_out"`. Put
  `screen_start` in `a_refusal_in_voice_says_what_was_refused` (6698), with
  the member timed out while in voice before the voice kick lands, or join
  after `until` is set in the DB directly.

### R08-4 (medium): most budgets are never exhausted in a test

- **What is untested:** exhaustion (`rate_limited`) of `reactions`,
  `new_dms`, `profile`, `prefs` (via `notify_set`, `block`, `dm_policy`),
  `cases`, `voice`, `voice_signal`, `reads` and `actions`. Only `messages`,
  `voice_state`, `pokes`, `uploads`, `relay`, `tables`, `table_bytes`, `logins`
  and `prefs` via `dm_archive` are exhausted somewhere (grep for
  `rate_limited`, section 2).
- **Unchecked code:** budget calls at `ws.rs:2629` (AB), `1229` (AA), `930` (X),
  `1356` (U), `1320` (T), `958` (Z), `1378` (AC) and `1443` (Y). Each of
  these mutants survived. `reads` (`ws.rs:626`, N) also survived.
- **Why it matters:** rule 4. These budgets are the only end on fan-out
  (`member` frames, `new_dms` against the whole member list, voice tracks
  that "are never given back"). Removing any of them goes unnoticed.
- **Suggested test:** `every_budget_runs_out`, a table-driven test. For each
  `(frame builder, burst)`, send `burst + 2` valid frames, then an
  `invite_list` (or `members_get`) as a fence. Assert that at least one
  `rate_limited` came before the fence, and that it carries the right `ref`
  where the handler sets one (`case_open`, `voice_join`). Repeat one entry
  on a fresh connection to show it is not refilled (generalizes 4008).

### R08-5 (medium): SDP sizes

- **What is untested:** `voice_join` with `sdp` of 33 kB, and `voice_sdp` of 129 kB.
- **Unchecked code:** `ws.rs:1381` (C) and `ws.rs:1400` (D). Both mutants
  survived. The engine's parser does get fuzzed by
  `voice.rs::malformed_offers_and_answers_never_crash_the_engine`, but not at
  these sizes through the protocol.
- **Why it matters:** this is the only end on what is handed to the str0m
  SDP parser on the engine's single thread (gap 3/13 territory).
- **Suggested test:** `an_offer_too_large_is_refused_by_name`. 33 kB of
  `a=x\r\n` → `error.code == "bad_request"`, `ref == "voice_join"`, and the
  member is not in voice. For `voice_sdp`, 129 kB after a real join →
  `bad_request`, and the call keeps working.

### R08-6 (medium): the fuzzer leaves out ephemeral messages and tables

- **What is untested:** spoiled `eph`, `eph_piece`, `eph_cancel`,
  `table_join`, `table_leave` and `table_send` under concurrency.
- **Where:** `some_frame` (`protocol.rs:4748-4960`) has 52 frame kinds. None of
  these 6 is among them. The crowd server is started without tables on.
- **Why it matters:** these frames carry base64, offsets (`at: u64`) and file
  indexes (`file: u32`): the arithmetic rule 6 is about
  (`ws.rs:822`, `ephemeral.rs`). Their dedicated tests are honest-shaped
  plus a fixed list of bad values.
- **Suggested test:** add the 6 frames to `some_frame`, with `known.table`
  and a live `eph` id per crowd member. Start the crowd server with tables
  on (`server_with_tables`), and spoil `at`/`file`/`data` with
  `u64::MAX`, `-1`, and non-canonical base64.

### R08-7 (low): `edit` with a time no browser can show

- **What is untested:** an `edit` with an out-of-range `ts`.
- **Where:** `ws.rs:2520`, `check_ts`. Mutant Q survived.
  `times_are_dates_every_client_can_read` (4101) covers `send`, `act`,
  `delete` and `react`, but not `edit`, `poke` or `eph`.
- **Why it matters:** rule 7. An edit signed at `ts = 2^53+1` would be
  stored and passed on to clients that cannot verify it.
- **Suggested test:** add `edit` (and `poke`) with `ts ∈ {-1, LAST+1, 2^53+1}`
  to 4101 and expect `bad_request`.

### R08-8 (low): `member_info` by a plain member

- **What is untested:** a member asking for `member_info`.
- **Where:** `ws.rs:900`. Mutant V survived. `bans_get` is covered (mutant W
  was caught at `protocol.rs:1119-1121`), but its neighbour `member_info` is
  not.
- **Why it matters:** `member_info` is mod-only data. Which invite someone
  came through, among other things, would be exposed to every member.
- **Suggested test:** in 957, add `mia.send(member_info)` → `forbidden`.

### R08-9 (low): asking without reading

- **What is untested:** the refusal for a connection with more than 1 MB
  unread.
- **Where:** `ws.rs:627-632`. No test reaches `"Read what you were sent"`.
- **Why it matters:** "Memory" in Abuse resistance says asking and never
  reading keeps little. That holds only through this check.
- **Suggested test:** `asking_and_never_reading_keeps_little`. Use a raw
  socket that stops reading, fill one channel with large messages, send
  `history` 50 times, and resume reading. Expect `rate_limited` errors among
  the answers and no more than about 1 MB of `history` frames.

### R08-10 (low): small form checks

- **What is untested:** `dm_policy {allow: "friends"}` (`ws.rs:1268-1275`,
  mutant G) and `block {user: <own id>}` (`ws.rs:1240`, mutant H).
- **Suggested test:** two lines each, in `direct_messages_belong_to_two_people`
  (2009).

### R08-11 (low): no-op echoes to the member's own connections

- **What happens:** `read` (`ws.rs:1312-1317`), `notify_set`
  (`ws.rs:1319-1331`), `block` and `dm_policy` (via `send_dm_settings`,
  `ws.rs:757-767`) always send to all of the member's connections, even
  when nothing changed. `dm_archive` (`ws.rs:1294`) and `set_card` do not.
- **Why it matters:** this is not a broadcast to others, so it may be
  intended. It is inconsistent with rule 5 as `dm_archive` reads it, and no
  test pins either reading. See open question 1.

### R08-12 (low): `rtc.rs` tests only the honest path

- **What happens:** both tests in `server/tests/rtc.rs`
  (`a_rust_client_talks_and_shares_its_screen`,
  `real_sound_and_pictures_come_out_as_they_went_in`) are honest clients.
- **Where the voice rules are tested:** the voice abuse rules (track cap,
  bitrate, 20 s / 15 s timeouts, stream starts, contained panics) are
  tested in `server/src/voice.rs` unit tests, and they are good. CLAUDE.md
  asks for `server/tests/protocol.rs`.
- **Suggested change:** none for code. Either state in CLAUDE.md that the
  engine's rules are tested in `voice.rs`, or add one end-to-end
  `protocol.rs` test that a forged RTP flood over a real join is cut at
  640 kbit/s.

### R08-13 (low): negative assertions wait 300 ms

- **What happens:** `expect_no` (`protocol.rs:1648-1651`) is used 96 times
  and waits 300 ms. On a loaded CI box, a frame that should not be sent
  but arrives after 300 ms passes. This makes the no-op tests weaker, not
  flaky.
- **Suggested change:** before `expect_no`, send a fence request on the
  sending side and drain the observer up to a frame it is known to
  receive. For example, make the observer itself ask `members_get` after
  the actor's request has been answered. This makes "nothing came" a
  statement about order instead of time.

### R08-14 (low): wall-clock windows

These can flake under load:

- `a_member_can_only_connect_so_often` asserts 15..=25 admitted
  (`protocol.rs:4097`). `logins` refills at 0.5/s, so more than about 10 s
  for 60 connects lets more in.
- `a_connection_that_says_nothing_is_closed_soon` requires closing within
  8-15 s (`protocol.rs:7009-7013`).
- `sleep(300)` before the ban race outcome (`protocol.rs:6371`).
- `sleep(600)` waiting for `messages` refill (`protocol.rs:7542`).

None failed in my run. The first is the most likely to flake. It could
count only up to the first refusal and assert `admitted >= 15`.

### R08-15 (info): "same words" is mostly checked as "same code"

- **What happens:** most hidden-vs-absent tests (e.g. `protocol.rs:1714-1734`)
  compare `error.code` only. `turned_away` (`protocol.rs:8342`) returns
  `message` too, and the voice-channel test uses it. That is the stronger
  form.
- **Suggested change:** use `turned_away` for the hidden channel, message
  and file cases. Compare against the same request for a random id.

### R08-16 (info): a check whose removal is invisible

- **What happens:** `case_wear` refuses a non-hex id before asking the DB
  (`ws.rs:988`). The DB then answers `None` → the same `not_found`. Mutant
  P survives by design.
- **Why it matters:** the check exists for rule "an item's id by its form
  before the database is asked" (ARCHITECTURE "Cards and cases"). It saves
  a query, and no protocol test can observe that. Mention it so that nobody
  "simplifies" it away. A unit test on the id check would pin it.

## 4. Weak tests (mutations that survived)

All mutants are in `server/src/ws.rs`. Each batch was applied, then
`cargo test -p schatter-server --test protocol` was run (plus `--lib` for
batch 1). After that I reverted.

**Batch 1:** 17 mutants together. All 109 protocol tests and 93 unit tests
passed, so every mutant survived.

| ID | Mutation | Line |
|---|---|---|
| A | `members_get` cap disabled | 1128 |
| B | `messages_get` cap disabled | 1173 |
| C | `voice_join` SDP size disabled | 1381 |
| D | `voice_sdp` size disabled | 1400 |
| E | `audit_get` limit unclamped above | 871 |
| F | `history` limit unclamped above | 1146 |
| G | `dm_policy` unknown value → open | 1268-1275 |
| H | `block` of oneself allowed | 1240 |
| I | `set_avatar` without `active` | 931 |
| J | `set_icon` without `active` | 1115 |
| K | `dm_open` without `active` | 1213 |
| L | `edit` without `active` | 2519 |
| M | `react` without `active` | 2630 |
| N | `reactions_get` without `read()` budget | 1342 |
| O | `sound_add` without `active` | 1033 |
| P | `case_wear` hex form check removed | 988 |
| R | `screen_start` without `active` | 1420 |

**Batch 2:** two mutants together.

| ID | Mutation | Line | Result |
|---|---|---|---|
| Q | `edit` without `check_ts` | 2520 | survived |
| control | `set_card` broadcast made unconditional | 949-951 | **caught** by `the_picture_behind_a_card_is_checked_and_told_only_when_it_changes` |

**Batch 3:** 10 mutants. W was caught by
`moderators_act_only_on_those_below_them` (`protocol.rs:1119`). Rerun
without W, the other 9 all survived.

| ID | Mutation | Line |
|---|---|---|
| T | `notify_set` without `prefs` budget | 1320 |
| U | `set_name` without `profile` budget | 1356 |
| V | `member_info` without role check | 900 |
| W | `bans_get` without role check (**caught**) | 861 |
| X | `set_avatar` without `profile` budget | 930 |
| Y | `screen_watch` without `voice_signal` budget | 1443 |
| Z | `case_open` without `cases` budget | 958 |
| AA | `dm_open` without `new_dms` budget | 1229 |
| AB | `react` without `reactions` budget | 2629 |
| AC | `voice_join` without `voice` budget | 1378 |

In total, 27 mutants survived and 2 were caught (one of them a control).
The suite is strong where a test was written for a rule: cards, cases,
tables, ephemeral messages, pokes and DM archive all have thorough
tests. Coverage drops off for the older requests, whose checks predate the
"each rule gets a test" convention.

## 5. Test run results

`cargo test -p schatter-server`, unmodified tree, cold build:

| Target | Result | Time |
|---|---|---|
| unit (`src/lib.rs`) | 93 passed | 9.5 s |
| `src/main.rs` | 0 | — |
| `tests/protocol.rs` | 109 passed | 25.0 s |
| `tests/rtc.rs` | 2 passed | 3.9 s |
| doctests | 0 | — |

Total wall time was 2 m 38 s, mostly compilation (user 6 m 37 s). Nothing
failed and nothing is ignored. The protocol suite gave the same 24.5-25.1 s
in each of the 4 mutation runs, so I saw no flakiness in 5 runs.

## 6. Open questions

1. **Own-connection echoes:** is echoing a no-op `read` / `notify_set` /
   `block` / `dm_policy` to the member's own connections intended (R08-11)?
   If so, rule 5 should say "nobody else". If not, `dm_archive` shows the
   pattern to follow.
2. **`members_get` and `presence_get`:** these build lists or look up the DB
   but draw on neither `reads` nor a budget of their own (`ws.rs:911`,
   `ws.rs:1127`). Is the generic `requests` bucket meant to be enough for
   them?
3. **Where voice tests belong:** should CLAUDE.md's "each rule gets a test
   in `server/tests/protocol.rs`" accept engine-level unit tests in
   `voice.rs` (R08-12)? If so, it should say so.
4. **Fixing R08-1:** making `set_name`, `set_avatar` and `set_icon`
   compare-and-skip is a code change outside this review. I am flagging it
   for whoever owns `ws.rs`.
