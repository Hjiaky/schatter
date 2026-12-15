# Review, round 2 (2026-12-15): summary

36 reviewers, one area each (`BRIEF.md`), review only: no code was changed.
The condensed reports are in `findings.md`; ids here point there. Every
number and every "run" is the reviewer's own measurement in its own
container; none was repeated by the coordinator.

**State:** all 36 reports are in. Report 09's mutation run of the server is
partial: six files in full, `ws.rs` in part, `db.rs`, `app.rs`, `files.rs`,
`voice.rs` and `web.rs` not at all.

Each finding is counted once. Where several reviewers found the same thing,
the ids are listed together. The order within a group is the order to fix in.

## What round 1 left standing

Round 1's fixes hold (area 32: every check in `CLAUDE.md` passes, no ignored
test left), with four exceptions, all found by running things:

- Two fixes were **lost in merges**: the native picture cache's
  `PICTURE_KEPT` (merge `6f09ba4`, R2-19-1) and the limiter on unknown upload
  tickets and the cap on `Arrivals` (merge `9cc210b`, R2-07-2, R2-07-4). The
  fix documents still describe both. Other merges were not all checked.
- Three fixes **brought a new problem**: migration 16's index (R2-04-1), the
  future-date guard on daily counters (R2-06-5 = R2-33-4), `block_in_place`
  for uploads (R2-31-1), punycode in native markup (R2-30-4), `deleted.by`
  (R2-13-1).
- Three **fuzz targets died** with round 1's fixes and nobody saw it
  (R2-30-1, -2, -3), because no workflow builds or runs them.
- One fix **does not do what it says**: the restart stagger (R2-31-2).

## A. Fix first: crashes, data loss, a server that stops answering

| # | what | ids | fix | size |
|---|---|---|---|---|
| A1 | A 52 KB first frame aborts core and native before the server proved its key (serde_json, RUSTSEC-2026-0650) | R2-29-1, -9 | `serde_json` 1.0.157 in every lock (`--precise`, never a plain `cargo update` in `native/`); a case in `hostile.rs` and `damaged.rs`; type `desktop`/`native` as structs | small |
| A2 | A 4 KB WebM or WAV sound aborts every native client that presses the pad; the server passes it on | R2-18-1 | Walk EBML and RIFF lengths before the probe, in native and on the server; both files as tests and fuzz seeds | medium |
| A3 | An empty or wrong `schatter.db` deletes every upload at start and makes a new server key; a plain `cp` of the live database is such a file; two servers can run on one data directory | R2-33-1, -2, -3, R2-04-7 | Refuse to start with no `server_key` but files present; sweep into `files/orphaned/`; `flock` on the data directory; `schatter --backup`; a "Back up and restore" section | medium |
| A4 | The channel-list query takes 1.8 to 2.3 s on 2 M messages since migration 16; it runs on every `ready` and resync | R2-04-1, -8 | `INDEXED BY messages_mention_all`; a plan test on that subquery; `PRAGMA optimize` | small |
| A5 | Core keeps `deleted.by` unbounded: 256 MB in one log | R2-13-1, R2-13-7, R2-30-5 | `Frame::Deleted` in `Frame::fits`; `Ready::fits` called; `State` stores only what fits | small |
| A6 | The native picture cache fetches every face again on every drawing from 401 faces | R2-19-1 | Bring fix-08's `PICTURE_KEPT` and its tests back; correct the fix document | small |

## B. The server at scale: the turn and memory

All measured on seeded databases (areas 04, 08, 10, 11). Today's limits, as
measured: comfortable to a few hundred online; at 2000 online a resync
freezes everything for half a minute and a restart is not survived.

| # | what | ids | fix |
|---|---|---|---|
| B1 | A resync holds the turn 28 to 29 s at 2000 online; `actions` allows 30 in a row | R2-10-2 | Online set once, member list once per resync (tried: 9.5 s), then serialize once |
| B2 | Each WebSocket keeps a write buffer the size of its `ready` for life: 984 MB at 2000 online | R2-10-1 | Fragment large frames, or replace the buffer after one over 1 MB |
| B3 | Changes that alter nobody's view send everyone a whole `ready` (topic, rename, group, every sound) | R2-10-3, R2-03-9, R2-08 idea | `channel`, `groups`, `soundboard` frames behind a feature name |
| B4 | Every frame into a restricted channel reads the whole member table: 67 to 72 ms at 6000 members | R2-10-4 = R2-08-6, R2-10-6, R2-02-5 | Role and groups in `Session`; decide in memory |
| B5 | `ready` is built in the turn with about 8 `can` queries a channel | R2-10-5 = R2-08-5, R2-10-7, -8 | Read `channel_acl` once (21 → 8 ms); cached member list; later a read connection outside the turn |
| B6 | A reconnect storm past about 1500 members collapses: logins are served after the client gave up; the web client then gives up for good after 91 s | R2-11-1, R2-25-1 | Drop logins whose socket closed, refuse with `busy` past 10 s; clients keep trying slowly and wait longer after `challenge` |
| B7 | Queries that scan: `storage_of` on each `file_begin` (2.9 s at 1 M files), `files_of`, `unused_blobs`, downloads by hash, invites, `read_state`, `dms` | R2-06-1 = R2-04-4, R2-04-2, -3, -6, R2-07-1, R2-02-4 | One migration 17 with the indexes; check only the hashes just dropped; `GROUP BY channel_id` for downloads; cheap checks before database checks in `file_begin` |
| B8 | Long single turns: deleting a 500k-message channel 6.3 s; `audit_get` 24 ms a page; voice relay one turn an event; `Tables::join` scans seats; a `voice_join` 1 ms on the voice thread | R2-04-5, R2-03-8, R2-11-2, R2-21-3, R2-05-3, -5 | Batches; a `kind` column; drain up to 64; a map by user; build the `Rtc` off the thread |
| B9 | The upload flood leaves the server 4× larger since `4fbec0a` | R2-31-1 | `spawn_blocking` in place of `block_in_place`; hand over `Bytes`; a semaphore on pieces |

## C. Server: budgets and rules that leak

| # | what | ids | fix |
|---|---|---|---|
| C1 | A refused stranger leaves a `Budgets` entry for an hour (about 1.5 kB each, 6000/s) | R2-01-1 = R2-06-2 | `known_budgets` before admission; the test named in fix-01 |
| C2 | `/api/upload/*` is uncounted; an unknown ticket walks every ticket; empty pieces without end; `Arrivals` has no cap | R2-07-2 = R2-06-3 = R2-31-3, R2-07-3, -4 = R2-06-4 | Restore the lost limiter and cap; expire on a timer; a piece count per ticket |
| C3 | A clock that ran ahead pins daily limits and cases until real time catches up | R2-06-5 = R2-33-4, R2-33-5, -6, R2-03-6 | Keep a count only for a day at most one ahead; future claim stamps are stale |
| C4 | Requests that change nothing are still told or logged: `read` past the end, a repeated ban | R2-02-1 = R2-08-1, R2-03-1 | Use the `changed` result; `#[must_use]` on it |
| C5 | Moderation edges: `block_addr` locks out the owner behind the same address; ownership handed to a timed-out member; kick reason cut mid-text; `voice_kick` audit tells of hidden channels; `--reset-owner` keeps the old owner admin | R2-03-2, -3, -5, R2-08-2, R2-16-4 | One line to a few each |
| C6 | Conversations: an empty one still carries a first message past `dm_policy: nobody`; two colliding ids merge into a channel of four | R2-02-2, -3, -6, R2-15-2 | One `Db::dm_started`; refuse in `open_dm` when others are members |
| C7 | Voice: unwatch and watch again gets around the keyframe ration; no keyframe asked after a codec change; the restart stagger sets itself off | R2-05-1, -2, -4, R2-31-2 | Ration per (viewer, origin) on the `Peer`; a `keyframe_due` flag; an engine test with thresholds k, k+1, k+2 |
| C8 | Smaller: `case_wear` on the wrong budget, quota passed by one file at commit, purge goes on after unban, `--domain` with a port, config zeros, shutdown not graceful | R2-03-4, -7, R2-11-3, -4, -5, -6, R2-01-2, -5, R2-06-7, R2-07-5 | as listed |

## D. Clients against a lying server

| # | what | ids | fix |
|---|---|---|---|
| D1 | A channel can be shown under a conversation's id and the reverse, with verified marks (web; gap 31 lists only core) | R2-22-1 | Refuse a `dm` for an id held as a channel now; sign the kind (message string v3) later; list the web half |
| D2 | Core's `Seen` fills and then drops every ephemeral message from anyone for a day | R2-12-1 = R2-14-1, R2-13-5 | One `ephemeral::Seen` with a cap per author |
| D3 | No pixel limit on pictures in the web client: 48 KB costs 2.1 GB | R2-23-1 | Refuse over 8192 px a side; one `MAX_PICTURE_SIDE` in `proto/` |
| D4 | One server chooses what another server's sound button plays (web cache key) | R2-24-1, -3 | Key by server; check the hash; `bodyUpTo` |
| D5 | The edit-order guard compares against an unverified edit (web and core) | R2-22-3 = R2-13-3 | Order against the last verified edit |
| D6 | `ChannelKind` has no `#[serde(other)]`: one new kind locks every native client of today out | R2-35-1 | `Unknown`, dropped in `Ready::mend` |
| D7 | Native: every queued upload held in memory (2.4 GB for 12 files); quadratic punycode on the UI thread; `std::fs::read` of a FIFO; a mid kept whole | R2-17-1, -2, R2-30-4, R2-13-4, R2-12-2 | Prepare lazily; refuse labels over 63; `read_up_to`; cap lists in `check` |
| D7b | Native grows without end on `notify` scopes and the `dm_settings` block list; a 40-byte `purged` costs 9 ms of the UI thread; every message pays for every log | R2-14-5, -6, -7 | Bound both in `check`; a count per author per log; a running byte total |
| D8 | Smaller: duplicate ids in a history page break the channel view; a `challenge` after login passed on; link userinfo shown as host; reaction "emoji" of any 64 characters; `Timeouts::idle` overflow; UTS 46 mapping missing in native | R2-22-2, R2-12-3, -5, R2-23-2, -3, R2-24-5, R2-19-7, R2-30 passing | as listed |

## E. Identity, signatures, privacy

| # | what | ids | fix |
|---|---|---|---|
| E1 | No Rust test pins `verify_strict`: swap it for `verify` and all 408 tests pass | R2-15-1, -8 | Four vectors in `proto`; one `proto/vectors.json` for Rust, web and games |
| E2 | "Trust the new key" shows no key and pins whatever answers next | R2-16-1, -7 | Keep the refused id, show both fingerprints, pin that id; tests |
| E3 | Importing an identity overwrites the one in use without a word; two tabs or instances overwrite each other; web import takes files core refuses | R2-16-2, -5, -6, R2-17-3 | Keep the old aside and ask; `v !== 1` refused; a lock |
| E4 | Names are the server's word and nothing remembers which key bore which name; a deletion's author is unsigned yet shown as signed | R2-16-3, R2-12-4, R2-15-4 | List under Known gaps; key→names record in clients; align web `verifyAudit` to core |
| E5 | Deleted text stays readable in `schatter.db` (2928 of 3000 messages) | R2-34-1 | `secure_delete = ON`; checkpoint after purges; a test that greps the file |
| E6 | Location data is stripped from JPEG and PNG only, and fails open | R2-34-2 = R2-17-5 | WebP chunks; warn for HEIC/AVIF; say when stripping failed |
| E7 | What stays behind: web `inbox`/`mine` after a purge, `.pre-vN` copies, a removed server in native, exact presence of anyone, the server key inside every backup | R2-34-3 to -8, R2-08-3, -4, R2-15 passing | Clear on `purged`; a "What a server keeps" section |
| E8 | Web signature checks cost 1.6 ms each, a third of it a torsion check; 2000 messages are 3.5 s | R2-15-6, -7 = R2-16-9 = R2-22 idea | Cofactorless check (agrees with Rust on 768 of 768 vectors, closes gap 30 on the web); needs E1's vectors first |

## F. Client performance

| # | what | ids | fix |
|---|---|---|---|
| F1 | Web chat rebuilds every row on every message: 225 to 255 ms at 2000 rows, the tab never catches up at 10 a second | R2-26-1, -8 = R2-22-5 | Row cache in a `WeakMap` (tried: p50 21.8 s → 50 ms); one trim rule |
| F2 | Native does the same in `make_rows`: 21 ms a message at 1900, 12 % of it `Debug`-formatting to hash | R2-20-4, R2-19-5 | Hash the pointer; keep rows per message id |
| F3 | Web: all 2000 messages in the DOM; member list sorted through proxies and not windowed (4 s at 20 000); `@` picker 300 ms a key | R2-26-2, -3, -4, -5, -7, -9 | `content-visibility`; plain snapshot; window; one pass; `field-sizing` |
| F4 | The bundle is sent uncompressed: 1.12 MB where gzip gives 0.43 MB | R2-07 perf = R2-26-6 | Precompressed assets by `Accept-Encoding`; `ETag` |
| F5 | Native: a 4K frame takes 36 ms to become pixels; echo canceller 7.8 % of a core on silence; Liquid metal theme uncapped; file browser sort | R2-18-4, R2-20-5, -6, R2-19-6 | RGBA at once; skip on silence; 30 fps cap |
| F6 | Web voice: RNNoise runs while muted; a game ended from outside keeps running in both clients | R2-24-6, R2-21-1 | Skip while the gate is closed; terminate the worker |

## G. Tests, CI, release

| # | what | ids | fix |
|---|---|---|---|
| G1 | Owner's settings: weekly audit red since 12-07 unheard; Dependabot off; `main` unprotected; private vulnerability reporting off though `SECURITY.md` points to it | R2-29-2, R2-28-1 | Four switches in the repository settings; an issue on a failed scheduled audit |
| G2 | Not in any workflow: `e2e/hostile.mjs`, `render.mjs`, `voice-local.mjs` (18 s); the `--locked` checks of fuzz and attack crates; any fuzz run; the game `.wasm` rebuild; `native/` on a pull request; the native word check (failing on main today) | R2-22-4 = R2-24-4 = R2-29-5, R2-29-6 = R2-30-6, R2-29-7, R2-29-4, R2-19-2 | Lines in `ci.yml`; a `native` job with fmt, clippy and the word check; a nightly 60 s a fuzz target |
| G3 | Three dead fuzz targets; coverage holes (ephemeral files, UDP media, WebP) | R2-30-1, -2, -3, -7 to -10 | The two-line and rule-calling fixes first |
| G4 | CI's Rust floats: 1.100 broke native clippy today with no code change | R2-29-3 | Pin the toolchain; fix the three places |
| G5 | The Linux release needs glibc ≥ 2.38 and a hard `libpipewire`; the release binary is never started in CI; Windows fuses never read; Electron three patches behind | R2-20-1, -2, -3, R2-25-4 = R2-29-8, R2-25-5 | Build on `ubuntu-22.04`; an `objdump` gate; `dlopen`; start the AppImage under Xvfb |
| G6 | Tests asked for in round 1 and still missing: five handshake cases, slow piece and header timeouts, `identity_changed`; a test that passes without its fix | R2-01-3, -4, R2-07-6, R2-16-7 | Add them |
| G7 | Across versions and clients: interop crosses one plain message; native never meets an older server and its feature checks differ from the web's; `older.mjs` checks 7 features not at all | R2-35-2 to -6 | Steps both ways; `--only-features` for native; a CI job across versions |
| G8 | CI compiles the tree cold four times a run (21 runner minutes) | R2-29 idea, R2-20-8 | `rust-cache` pinned by SHA |

| G9 | Core's tests let much through: 30 of 124 mutants of `state.rs` survive (`ready` taking in no member, `channel_deleted` keeping only the deleted channel); `damaged.rs` never reaches `session::check` and its state never nears a bound; 19 of 47 frames have no hostile test | R2-14-2, -3, -4, -5, -8 | One table-driven test of every frame against `honest_state()`; a `Checker` the tests can call; a large-state fixture; a `match` with no wildcard so a frame without its damaged line does not build |

| G10 | The server's tests let these through: role changes on equals and the owner handover; a timeout on ephemeral messages; every end of an ephemeral transfer; 12 budget calls; the whole `member` frame of a removed member; `expect_none` is a bare 300 ms wait | R2-09-1 to -11 | Frames added to the two `fix14` loops; paused-clock tests for `ephemeral.rs` and `limits.rs`; a weekly mutants job on the six small files |

## H. Web and native: what people meet

| # | what | ids | fix |
|---|---|---|---|
| H1 | Opening the audit log sends `audit_get` 20 times and leaves "Slow down a little." under the composer | R2-36-1 | `untrack` (tried: 1 request) |
| H2 | A member on a new device finds no way to bring their identity | R2-36-2 (confirmed by 27) | "I already have an identity" on the welcome and invite-only screens |
| H3 | Server errors are English in the German UI (about 137 sentences) and are the server's own words | R2-27-1 | `core.err.<code>` table, server text as fallback |
| H4 | Emoji search is English only; focus goes to `<body>` after a dialog from a menu; follow-up messages have no author for a screen reader; 1920 tab stops in the picker | R2-27-2 to -10 | as listed |
| H5 | Native is behind the web of 1 to 5 December: raw keys on the person card, namesakes not told apart, the `regular` role unknown (a demotion drops two steps) | R2-19-2, -3, -4 | Port; a parity line in the PR template |
| H6 | Desktop shell: a crashed page stays blank; `APPIMAGE` from the environment believed | R2-25-2, -3, -7, -8 | `render-process-gone`; check `APPDIR` |
| H7 | Web voice: a mic test stopped during the permission prompt starts anyway, with nothing on screen | R2-24-2 | A `testPending` flag; a step in `voice-local.mjs` |
| H8 | Native: first game sound lost and the `net` thread stalled up to 3 s; two screen tracks of one user alternate; person card arrows restyled | R2-18-2, -3, R2-32-1 | as listed |
| H9 | Operating: start-up errors without path, ANSI codes in logs, `SCHATTER_OPEN=1` stops the server, a damaged table found only by logins | R2-33-7 to -11 | Context on each step; `is_terminal`; `--check` |

## I. Documents

Stale counts and sentences (R2-28-2 to -12, R2-25-9, R2-21-2, R2-06-6,
R2-32-2, R2-22-6); fix documents that describe code the merges dropped
(R2-07-2, R2-19-1); gap 12's "7 ms a person" (R2-10-7); "what a decoder
allocates by is checked first" (R2-18); the Encryption table and key lifetime
(R2-16-8). To add under Known gaps: R2-16-3, the web half of gap 31 (R2-22-1),
R2-23-1 until fixed, R2-26-9, R2-15-2, R2-08-3. The idea that would stop the
drift: a `docs.check.mjs` holding each count against the source, and a CI
check that every test name cited in `fixes/` exists.

## J. Ideas, not defects

In the order the product reviewer (36) gave for everyday use:

1. Notifications with no page open and an installable web app (Web Push,
   opt-in, contentless).
2. Search with FTS5 (measured at 1 M messages: file +64 %, a query 2.5 ms).
3. A report flow for channel messages.
4. Owner tools: `--backup` (also A3), a notice when guests join, a server
   description on the invite page that names the server (R2-36-3).
5. Moderator tools: purge on kick, slow mode, pinned messages; a filter in
   the member list (R2-36-4).

From the security reviewers: device keys signed by the identity key; a signed
succession from an old key to a new one; a passphrase on the export; servers
keyed by key, not address; a signed profile (area 16). From performance: a
`ready` that does not list everyone (gap 6), which shrinks B1, B2, B5 and F3
at once; a presence delta frame; the load harnesses kept as `attack/`
`pressure scale` and `e2e/perf.mjs`.

## Suggested order

1. A1 to A6, with their tests. A1 is a lock bump.
2. G1 (settings only the owner can change) and G2, so the next regression of
   this kind is seen: half of this round's findings would have been caught by
   checks that exist and do not run.
3. C1, C2 and the rest of what the merges dropped; then check the other fix
   merges the same way.
4. B1, B2, B4, B5, B7: the cheap half of the scale work (no protocol change).
5. D1 to D6, E1, E2, E5.
6. F1, F2, F4.
7. B3 and B6 (protocol and client changes), then the rest by table.
